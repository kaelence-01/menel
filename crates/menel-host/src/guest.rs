//! WSL2 sessions through `menel-guest` (ADR-0002).
//!
//! The host starts one guest process per distro, lazily, with plain pipes (no ConPTY):
//! `wsl.exe -d <distro> -e <guest> --stdio` for WSL, or `<guest> --stdio` for a direct launch
//! (Linux tests). Frames are the `menel-ipc` guest protocol over the child's stdin/stdout. Only
//! the host holds those pipes, so unlike the spike's TCP channel nobody else can open shells.
//!
//! A reader thread per guest turns `GuestEvent`s into [`BackendEvent`]s. If the guest dies, every
//! session it owned gets `Lost` with the reason and the guest's exit status, and the next spawn
//! for that distro starts a fresh guest. The guest's stderr goes to the host log.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use menel_ipc::PROTOCOL_VERSION;
use menel_ipc::codec::{Frame, read_frame, read_message, write_frame};
use menel_ipc::msg::guest::{GuestEvent, GuestRequest};
use menel_ipc::msg::{
    Metrics, MetricsScope, SeqCheck, SeqTracker, SessionId, SessionKind, SessionSpec, Size,
};
use menel_proc::wsl_guest::{decode_wsl_list, guest_install_args, guest_probe_args};

use crate::backend::{Backend, BackendEvent, ExecRequest, ProcObservation, SessionHandle};

/// How long to wait for the guest's `Hello` (a cold WSL distro can take a few seconds to boot).
const HELLO_TIMEOUT: Duration = Duration::from_secs(30);
/// Largest `Input` payload per frame.
const INPUT_CHUNK: usize = 64 * 1024;
/// Extra time an `Exec` waits for its answer beyond the timeout the guest enforces itself.
const EXEC_GRACE: Duration = Duration::from_secs(2);
/// Limit for each `wsl.exe` call that probes or installs the guest; a cold distro boots first.
const WSL_TIMEOUT: Duration = Duration::from_secs(60);
const WSL_MAX_OUTPUT: usize = 64 * 1024;

/// How the guest process is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestLauncher {
    /// `<wsl_exe> -d <distro> -e <guest_path> --stdio` (`-d` omitted for an empty distro).
    Wsl {
        /// Path or name of `wsl.exe`.
        wsl_exe: String,
        /// Path of `menel-guest` inside the distro.
        guest_path: String,
        /// Windows path of the guest kept in the install folder, installed into a distro that
        /// has none.
        guest_copy: Option<String>,
    },
    /// `<guest_path> --stdio`, directly on this machine (Linux tests).
    Direct {
        /// Path of the `menel-guest` binary.
        guest_path: String,
    },
}

/// Arguments for `wsl.exe` (without the executable) that start the guest in `distro`.
///
/// `wsl.exe -e` does not expand `~`, so a `~/` path is resolved by a shell in the distro through
/// `$HOME`. Characters the shell would interpret inside the double quotes are rejected.
pub fn wsl_guest_args(distro: &str, guest_path: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    if !distro.is_empty() {
        args.extend(["-d".to_string(), distro.to_string()]);
    }
    if let Some(rest) = guest_path.strip_prefix("~/") {
        if rest.contains(['"', '$', '`', '\\', '\n']) {
            return Err(format!(
                "unsupported characters in guest path `{guest_path}` (no quotes, `$`, backticks, backslashes or newlines after `~/`)"
            ));
        }
        args.extend(
            ["-e", "sh", "-c"]
                .map(String::from)
                .into_iter()
                .chain([format!("exec \"$HOME/{rest}\" --stdio")]),
        );
    } else {
        args.extend(["-e", guest_path, "--stdio"].map(String::from));
    }
    Ok(args)
}

/// What to do after a guest failed to start.
#[derive(Debug, PartialEq, Eq)]
enum Recovery<'a> {
    /// Install the guest from this Windows path and start again.
    Provision(&'a str),
    GiveUp,
}

/// `probe` says whether the distro has the guest; it runs only when there is a copy to install.
fn recovery(launcher: &GuestLauncher, probe: impl FnOnce() -> bool) -> Recovery<'_> {
    match launcher {
        GuestLauncher::Wsl {
            guest_copy: Some(copy),
            ..
        } if !probe() => Recovery::Provision(copy),
        _ => Recovery::GiveUp,
    }
}

/// Runs `wsl_exe` to completion; `Err` says why it did not succeed.
fn run_wsl(wsl_exe: &str, args: &[String]) -> Result<(), String> {
    let mut command = Command::new(wsl_exe);
    command.args(args).env("WSL_UTF8", "1");
    // `run_limited` also hides the console window.
    let out = menel_proc::run_limited(&mut command, WSL_TIMEOUT, WSL_MAX_OUTPUT)
        .map_err(|e| format!("{wsl_exe}: {e}"))?;
    if out.timed_out {
        return Err(format!("{wsl_exe} did not finish in time"));
    }
    if out.code == Some(0) {
        return Ok(());
    }
    let mut said = decode_wsl_list(&out.stderr);
    said.extend(decode_wsl_list(&out.stdout));
    let code = out.code.map_or("none".to_string(), |c| c.to_string());
    Err(format!("exit code {code}: {}", said.join(" ")))
}

/// What the user reads when a WSL session cannot start. An empty `distro` is the default one,
/// whose name the host does not know.
fn start_error_text(distro: &str, reason: &str) -> String {
    let (shown, flag) = if distro.is_empty() {
        ("default".to_string(), String::new())
    } else {
        (distro.to_string(), format!(" --distro {distro}"))
    };
    format!(
        "menel-guest did not start in WSL distro `{shown}`: {reason}. \
         Run `menel-cli setup guest{flag}` and try again."
    )
}

/// Configuration of a [`GuestBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestConfig {
    /// How to start a guest.
    pub launcher: GuestLauncher,
}

/// Backend that runs sessions inside a WSL distro through `menel-guest`.
pub struct GuestBackend {
    config: GuestConfig,
    guests: Mutex<HashMap<String, Arc<Guest>>>,
}

impl GuestBackend {
    /// Creates a backend; no guest is started until the first session is spawned.
    pub fn new(config: GuestConfig) -> Self {
        Self {
            config,
            guests: Mutex::new(HashMap::new()),
        }
    }

    /// Process ids of the guests currently alive (the `guest_pid` they announced in `Hello`).
    pub fn guest_pids(&self) -> Vec<u32> {
        let guests = self.guests.lock().unwrap();
        guests
            .values()
            .filter(|g| !g.shared.state.lock().unwrap().dead)
            .map(|g| g.pid.load(Ordering::Relaxed))
            .collect()
    }

    fn command(&self, distro: &str) -> io::Result<Command> {
        match &self.config.launcher {
            GuestLauncher::Wsl {
                wsl_exe,
                guest_path,
                ..
            } => {
                let args = wsl_guest_args(distro, guest_path)
                    .map_err(|m| io::Error::new(io::ErrorKind::InvalidInput, m))?;
                let mut c = Command::new(wsl_exe);
                c.args(args);
                // wsl.exe's own messages (for example "the instance has terminated") are UTF-16
                // on a pipe unless asked for UTF-8; they end up in the host log.
                c.env("WSL_UTF8", "1");
                // The host is usually windowless: do not flash a console for `wsl.exe`.
                menel_proc::hide_console_window(&mut c);
                Ok(c)
            }
            GuestLauncher::Direct { guest_path } => {
                let mut c = Command::new(guest_path);
                c.arg("--stdio");
                Ok(c)
            }
        }
    }

    /// Starts a guest; in a WSL distro that has none, installs it first and tries once more.
    fn start_guest(&self, distro: &str, label: &str) -> io::Result<Arc<Guest>> {
        let error = match Guest::start(self.command(distro)?, label.to_string()) {
            Ok(guest) => return Ok(guest),
            Err(e) => e,
        };
        let GuestLauncher::Wsl { wsl_exe, .. } = &self.config.launcher else {
            return Err(error);
        };
        let probe = || run_wsl(wsl_exe, &guest_probe_args(distro)).is_ok();
        let Recovery::Provision(copy) = recovery(&self.config.launcher, probe) else {
            return Err(error);
        };
        hlog!("guest {label} is missing ({error}); installing it from {copy}");
        let target = Some(distro).filter(|d| !d.is_empty());
        run_wsl(wsl_exe, &guest_install_args(target, copy)).map_err(|reason| {
            io::Error::new(
                error.kind(),
                format!("{error}; installing the guest failed: {reason}"),
            )
        })?;
        hlog!("guest {label} installed");
        Guest::start(self.command(distro)?, label.to_string())
    }

    /// The live guest for `distro`, starting one if there is none (or it died).
    fn guest_for(&self, distro: &str) -> io::Result<Arc<Guest>> {
        let mut guests = self.guests.lock().unwrap();
        if let Some(g) = guests.get(distro)
            && !g.shared.state.lock().unwrap().dead
        {
            return Ok(Arc::clone(g));
        }
        let shown = if distro.is_empty() { "default" } else { distro };
        let label = match &self.config.launcher {
            GuestLauncher::Wsl { .. } => format!("WSL `{shown}`"),
            GuestLauncher::Direct { .. } => "direct".to_string(),
        };
        let guest = self.start_guest(distro, &label).map_err(|e| {
            hlog!("guest {label} did not start: {e}");
            match &self.config.launcher {
                GuestLauncher::Wsl { .. } => {
                    io::Error::new(e.kind(), start_error_text(distro, &e.to_string()))
                }
                GuestLauncher::Direct { .. } => e,
            }
        })?;
        hlog!(
            "guest {label} started (guest pid {})",
            guest.pid.load(Ordering::Relaxed)
        );
        guests.insert(distro.to_string(), Arc::clone(&guest));
        Ok(guest)
    }
}

impl Backend for GuestBackend {
    fn name(&self) -> &'static str {
        "guest"
    }

    fn spawn(
        &self,
        session: SessionId,
        spec: &SessionSpec,
        events: Sender<BackendEvent>,
    ) -> io::Result<Box<dyn SessionHandle>> {
        // `Native` is accepted as "the default distro" so a direct launch works on Linux.
        let distro = match &spec.kind {
            SessionKind::Wsl { distro } => distro.as_str(),
            SessionKind::Native => "",
        };
        let guest = self.guest_for(distro)?;
        let leader = Arc::new(AtomicU32::new(0));
        guest.register(session.0, events, Arc::clone(&leader))?;

        let mut argv = Vec::with_capacity(1 + spec.args.len());
        argv.push(spec.program.clone());
        argv.extend(spec.args.iter().cloned());
        let sent = guest.send(&GuestRequest::Spawn {
            id: session.0,
            argv,
            cwd: spec.cwd.clone(),
            env: spec.env.clone(),
            size: spec.size,
        });
        if let Err(e) = sent {
            guest
                .shared
                .state
                .lock()
                .unwrap()
                .sessions
                .remove(&session.0);
            return Err(e);
        }
        Ok(Box::new(GuestSession {
            guest,
            id: session.0,
            leader,
        }))
    }
}

struct Entry {
    events: Sender<BackendEvent>,
    seq: SeqTracker,
    leader: Arc<AtomicU32>,
}

#[derive(Default)]
struct State {
    sessions: HashMap<u64, Entry>,
    /// Waiting `Exec` calls by id. Dropping a sender fails its call at once.
    execs: HashMap<u64, Sender<menel_proc::ExecOutput>>,
    next_exec: u64,
    dead: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
}

struct Guest {
    /// `None` once closed.
    stdin: Mutex<Option<ChildStdin>>,
    shared: Arc<Shared>,
    /// Guest process id announced in its `Hello`.
    pid: AtomicU32,
}

impl Guest {
    /// Starts the process, sends the host `Hello` and waits for the guest's. `label` names the
    /// guest in host log lines.
    fn start(mut command: Command, label: String) -> io::Result<Arc<Self>> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("guest pipes unavailable"));
        };
        let child = Arc::new(Mutex::new(child));
        let shared = Arc::new(Shared::default());
        let (hello_tx, hello_rx) = channel::<io::Result<u32>>();
        {
            let label = label.clone();
            thread::Builder::new()
                .name("guest-stderr".into())
                .spawn(move || forward_stderr(stderr, &label))?;
        }
        {
            let (shared, child) = (Arc::clone(&shared), Arc::clone(&child));
            thread::Builder::new()
                .name("guest-reader".into())
                .spawn(move || reader(stdout, shared, child, hello_tx, &label))?;
        }
        let guest = Arc::new(Self {
            stdin: Mutex::new(Some(stdin)),
            shared,
            pid: AtomicU32::new(0),
        });
        let hello = guest
            .send(&GuestRequest::Hello {
                version: PROTOCOL_VERSION,
            })
            .and_then(|()| {
                hello_rx.recv_timeout(HELLO_TIMEOUT).map_err(|_| {
                    io::Error::new(io::ErrorKind::TimedOut, "guest did not answer Hello")
                })?
            });
        match hello {
            Ok(pid) => {
                guest.pid.store(pid, Ordering::Relaxed);
                Ok(guest)
            }
            Err(e) => {
                let _ = child.lock().unwrap().kill();
                Err(e)
            }
        }
    }

    fn register(
        &self,
        id: u64,
        events: Sender<BackendEvent>,
        leader: Arc<AtomicU32>,
    ) -> io::Result<()> {
        let mut st = self.shared.state.lock().unwrap();
        if st.dead {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "guest is not running",
            ));
        }
        if st.sessions.contains_key(&id) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("session {id} already exists"),
            ));
        }
        st.sessions.insert(
            id,
            Entry {
                events,
                seq: SeqTracker::new(),
                leader,
            },
        );
        Ok(())
    }

    /// Reserves an exec id and the channel its `ExecDone` will arrive on.
    fn register_exec(&self) -> io::Result<(u64, Receiver<menel_proc::ExecOutput>)> {
        let mut st = self.shared.state.lock().unwrap();
        if st.dead {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "guest is not running",
            ));
        }
        st.next_exec += 1;
        let id = st.next_exec;
        let (tx, rx) = channel();
        st.execs.insert(id, tx);
        Ok((id, rx))
    }

    fn forget_exec(&self, id: u64) {
        self.shared.state.lock().unwrap().execs.remove(&id);
    }

    fn send(&self, request: &GuestRequest) -> io::Result<()> {
        let mut stdin = self.stdin.lock().unwrap();
        match stdin.as_mut() {
            Some(w) => write_frame(w, request),
            None => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "guest stdin closed",
            )),
        }
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        // Nobody holds the guest any more: ask it to stop; closing stdin makes it kill every
        // session tree and exit even if the frame is lost.
        let _ = self.send(&GuestRequest::Shutdown);
        self.stdin.lock().unwrap().take();
    }
}

/// Copies the guest's stderr (its own diagnostics, and wsl.exe's when the distro goes away) into
/// the host log, one line at a time, until the pipe closes.
fn forward_stderr(err: ChildStderr, label: &str) {
    for line in BufReader::new(err).split(b'\n') {
        let Ok(line) = line else { break };
        // NULs survive from a wsl.exe that still wrote UTF-16 despite `WSL_UTF8`.
        let text: String = String::from_utf8_lossy(&line)
            .chars()
            .filter(|&c| c != '\0' && c != '\r')
            .collect();
        if !text.trim().is_empty() {
            hlog!("guest {label}: {}", text.trim_end());
        }
    }
}

/// How long a guest whose stdout closed gets to exit on its own, so its real exit status can be
/// logged before it is killed.
const EXIT_GRACE: Duration = Duration::from_secs(2);

/// Waits up to [`EXIT_GRACE`] for the child to exit, then kills it; describes what happened.
fn reap(child: &Mutex<Child>) -> String {
    let deadline = std::time::Instant::now() + EXIT_GRACE;
    loop {
        let mut c = child.lock().unwrap();
        match c.try_wait() {
            Ok(Some(status)) => return format!("guest process exited ({status})"),
            Ok(None) if std::time::Instant::now() < deadline => {}
            Ok(None) | Err(_) => {
                let _ = c.kill();
                let _ = c.wait();
                return "guest process still running; killed".into();
            }
        }
        drop(c);
        thread::sleep(Duration::from_millis(50));
    }
}

/// Reads the guest's frames until its stdout ends, then fails every remaining session.
fn reader(
    mut out: ChildStdout,
    shared: Arc<Shared>,
    child: Arc<Mutex<Child>>,
    hello_tx: Sender<io::Result<u32>>,
    label: &str,
) {
    let reason = match read_frame::<_, GuestEvent>(&mut out) {
        Ok(Some(GuestEvent::Hello { version, guest_pid })) if version == PROTOCOL_VERSION => {
            let _ = hello_tx.send(Ok(guest_pid));
            read_events(&mut out, &shared)
        }
        Ok(Some(GuestEvent::Hello { version, .. })) => {
            let msg = format!("guest speaks protocol {version}, host {PROTOCOL_VERSION}");
            let _ = hello_tx.send(Err(io::Error::new(io::ErrorKind::InvalidData, msg.clone())));
            msg
        }
        Ok(other) => {
            let msg = format!("guest did not start with Hello: {other:?}");
            let _ = hello_tx.send(Err(io::Error::new(io::ErrorKind::InvalidData, msg.clone())));
            msg
        }
        Err(e) => {
            let msg = format!("cannot read guest Hello: {e}");
            let _ = hello_tx.send(Err(io::Error::new(e.kind(), msg.clone())));
            msg
        }
    };
    // Dead now, so no new session registers during the grace period; reap before failing the
    // sessions so their log lines carry the exit status. `wsl.exe` may outlive a dead guest,
    // hence the kill after the grace period.
    shared.state.lock().unwrap().dead = true;
    let reason = format!("{reason}; {}", reap(&child));
    match fail_all(&shared, &reason) {
        0 => hlog!("guest {label} stopped: {reason}"),
        n => hlog!("guest {label} lost: {reason}; {n} session(s) ended with it"),
    }
}

fn read_events(out: &mut ChildStdout, shared: &Shared) -> String {
    loop {
        match read_message::<_, GuestEvent>(out) {
            Ok(Some(Frame::Msg(event))) => handle(event, shared),
            Ok(Some(Frame::Unknown)) => hlog!("guest sent an event this host does not know"),
            Ok(None) => return "guest process ended (stdout closed)".into(),
            Err(e) => return format!("guest stream failed: {e}"),
        }
    }
}

/// Marks the guest dead and ends every remaining session with `Lost`; returns how many.
fn fail_all(shared: &Shared, reason: &str) -> usize {
    let mut st = shared.state.lock().unwrap();
    st.dead = true;
    st.execs.clear();
    let mut ended = 0;
    for (id, entry) in st.sessions.drain() {
        let _ = entry.events.send(BackendEvent::Lost {
            session: SessionId(id),
            reason: reason.to_string(),
        });
        ended += 1;
    }
    ended
}

fn handle(event: GuestEvent, shared: &Shared) {
    let mut st = shared.state.lock().unwrap();
    match event {
        GuestEvent::Output { id, seq, bytes } => {
            let Some(entry) = st.sessions.get_mut(&id) else {
                return;
            };
            match entry.seq.observe(seq) {
                SeqCheck::Duplicate => return,
                SeqCheck::Gap { missing } => {
                    let _ = entry.events.send(BackendEvent::BackendError {
                        session: Some(SessionId(id)),
                        message: format!(
                            "session {id}: {missing} output chunk(s) lost (seq {seq})"
                        ),
                    });
                }
                SeqCheck::Ok => {}
            }
            let _ = entry.events.send(BackendEvent::Output {
                session: SessionId(id),
                bytes,
            });
        }
        GuestEvent::Exited { id, code } => {
            if let Some(entry) = st.sessions.remove(&id) {
                let _ = entry.events.send(BackendEvent::Exited {
                    session: SessionId(id),
                    code,
                });
            }
        }
        GuestEvent::Metrics {
            id,
            cpu_ms,
            rss_bytes,
            io_read_bytes,
            io_write_bytes,
            procs,
        } => {
            if let Some(entry) = st.sessions.get(&id) {
                let session = SessionId(id);
                let _ = entry.events.send(BackendEvent::Metrics {
                    session,
                    metrics: Metrics {
                        scope: MetricsScope::Session(session),
                        cpu_ms,
                        rss_bytes,
                        io_read_bytes,
                        io_write_bytes,
                        procs,
                    },
                });
            }
        }
        GuestEvent::ProcTree { id, procs } => {
            if let Some(entry) = st.sessions.get(&id) {
                if let Some(first) = procs.first() {
                    entry.leader.store(first.pid, Ordering::Relaxed);
                }
                let procs = procs
                    .into_iter()
                    .map(|p| ProcObservation {
                        pid: p.pid,
                        ppid: p.ppid,
                        name: p.name,
                        argv: (!p.argv.is_empty()).then_some(p.argv),
                        start_time: p.start_time,
                    })
                    .collect();
                let _ = entry.events.send(BackendEvent::ProcTree {
                    session: SessionId(id),
                    procs,
                });
            }
        }
        GuestEvent::Error { message } => {
            // Request-level failure without a session id: report it once (every session of
            // this guest shares the same events channel).
            if let Some(entry) = st.sessions.values().next() {
                let _ = entry.events.send(BackendEvent::BackendError {
                    session: None,
                    message,
                });
            }
        }
        GuestEvent::ExecDone {
            id,
            code,
            stdout,
            stderr,
            timed_out,
        } => {
            // The waiter may have given up already; its answer is then dropped.
            if let Some(tx) = st.execs.remove(&id) {
                let _ = tx.send(menel_proc::ExecOutput {
                    code,
                    stdout,
                    stderr,
                    timed_out,
                });
            }
        }
        GuestEvent::Hello { .. } => {}
    }
}

struct GuestSession {
    guest: Arc<Guest>,
    id: u64,
    leader: Arc<AtomicU32>,
}

impl GuestSession {
    /// A dead guest has no sessions left to act on: treat a closed pipe as success.
    fn request(&self, request: &GuestRequest) -> io::Result<()> {
        match self.guest.send(request) {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            other => other,
        }
    }
}

impl SessionHandle for GuestSession {
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        for chunk in bytes.chunks(INPUT_CHUNK) {
            self.guest.send(&GuestRequest::Input {
                id: self.id,
                bytes: chunk.to_vec(),
            })?;
        }
        Ok(())
    }

    fn resize(&self, size: Size) -> io::Result<()> {
        self.guest.send(&GuestRequest::Resize { id: self.id, size })
    }

    fn kill(&self) -> io::Result<()> {
        self.request(&GuestRequest::Kill { id: self.id })
    }

    fn pid(&self) -> Option<u32> {
        match self.leader.load(Ordering::Relaxed) {
            0 => None,
            pid => Some(pid),
        }
    }

    fn exec(&self, req: &ExecRequest) -> io::Result<menel_proc::ExecOutput> {
        let (id, rx) = self.guest.register_exec()?;
        let sent = self.guest.send(&GuestRequest::Exec {
            id,
            argv: req.argv.clone(),
            cwd: Some(req.cwd.clone()),
            timeout_ms: u32::try_from(req.timeout.as_millis()).unwrap_or(u32::MAX),
            max_output: u32::try_from(req.max_output).unwrap_or(u32::MAX),
        });
        if let Err(e) = sent {
            self.guest.forget_exec(id);
            return Err(e);
        }
        match rx.recv_timeout(req.timeout + EXEC_GRACE) {
            Ok(out) => Ok(out),
            Err(RecvTimeoutError::Timeout) => {
                self.guest.forget_exec(id);
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the guest did not answer in time",
                ))
            }
            Err(RecvTimeoutError::Disconnected) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the guest ended before it answered",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn plain_path_with_and_without_distro() {
        assert_eq!(
            wsl_guest_args("Ubuntu", "/usr/bin/g").unwrap(),
            v(&["-d", "Ubuntu", "-e", "/usr/bin/g", "--stdio"])
        );
        assert_eq!(
            wsl_guest_args("", "/usr/bin/g").unwrap(),
            v(&["-e", "/usr/bin/g", "--stdio"])
        );
    }

    #[test]
    fn home_path_goes_through_sh() {
        let want = "exec \"$HOME/.local/share/menel/bin/menel-guest\" --stdio";
        assert_eq!(
            wsl_guest_args("Debian", "~/.local/share/menel/bin/menel-guest").unwrap(),
            v(&["-d", "Debian", "-e", "sh", "-c", want])
        );
        assert_eq!(
            wsl_guest_args("", "~/.local/share/menel/bin/menel-guest").unwrap(),
            v(&["-e", "sh", "-c", want])
        );
    }

    #[test]
    fn home_path_rejects_shell_metacharacters() {
        for bad in ["~/a\"b", "~/a$b", "~/a`b", "~/a\\b", "~/a\nb"] {
            let e = wsl_guest_args("", bad).unwrap_err();
            assert!(e.contains("unsupported characters in guest path"), "{e}");
        }
    }

    fn wsl_launcher(guest_copy: Option<&str>) -> GuestLauncher {
        GuestLauncher::Wsl {
            wsl_exe: "wsl.exe".into(),
            guest_path: "~/g".into(),
            guest_copy: guest_copy.map(String::from),
        }
    }

    #[test]
    fn provisions_only_a_missing_guest_with_a_copy_at_hand() {
        let with_copy = wsl_launcher(Some("C:\\m\\menel-guest"));
        assert_eq!(
            recovery(&with_copy, || false),
            Recovery::Provision("C:\\m\\menel-guest")
        );
        assert_eq!(recovery(&with_copy, || true), Recovery::GiveUp);
        let no_probe = || -> bool { panic!("probed without anything to install") };
        assert_eq!(recovery(&wsl_launcher(None), no_probe), Recovery::GiveUp);
        let direct = GuestLauncher::Direct {
            guest_path: "g".into(),
        };
        assert_eq!(recovery(&direct, no_probe), Recovery::GiveUp);
    }

    #[test]
    fn start_error_suggests_the_setup_command() {
        assert_eq!(
            start_error_text("Ubuntu-26.04", "boom"),
            "menel-guest did not start in WSL distro `Ubuntu-26.04`: boom. \
             Run `menel-cli setup guest --distro Ubuntu-26.04` and try again."
        );
        assert!(start_error_text("", "boom").contains("`menel-cli setup guest`"));
    }

    fn registered(shared: &Shared) -> (u64, Receiver<menel_proc::ExecOutput>) {
        let mut st = shared.state.lock().unwrap();
        st.next_exec += 1;
        let id = st.next_exec;
        let (tx, rx) = channel();
        st.execs.insert(id, tx);
        (id, rx)
    }

    #[test]
    fn exec_done_reaches_its_waiter_and_ignores_unknown_ids() {
        let shared = Shared::default();
        let (id, rx) = registered(&shared);
        let done = |id| GuestEvent::ExecDone {
            id,
            code: Some(0),
            stdout: b"out".to_vec(),
            stderr: vec![],
            timed_out: false,
        };
        handle(done(id + 100), &shared);
        assert!(rx.try_recv().is_err());
        handle(done(id), &shared);
        let out = rx.try_recv().unwrap();
        assert_eq!((out.code, out.stdout.as_slice()), (Some(0), &b"out"[..]));
        assert!(shared.state.lock().unwrap().execs.is_empty());
    }

    #[test]
    fn a_dead_guest_fails_waiting_execs() {
        let shared = Shared::default();
        let (_, rx) = registered(&shared);
        fail_all(&shared, "gone");
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(1)),
            Err(RecvTimeoutError::Disconnected)
        ));
    }
}
