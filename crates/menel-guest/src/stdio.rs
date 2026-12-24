//! The guest protocol over stdin/stdout.
//!
//! Frames are `menel-ipc` codec frames: `GuestRequest` in, `GuestEvent` out. Everything the
//! guest sends goes through ONE writer thread fed by a bounded channel, so a slow host blocks
//! the session readers (the PTY fills up and the child blocks) and no output byte is dropped.
//! Logs go to stderr only: stdout carries frames.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use menel_ipc::codec::{Frame, read_frame, read_message, write_frame};
use menel_ipc::msg::PROTOCOL_VERSION;
use menel_ipc::msg::guest::{GuestEvent, GuestRequest, ProcEntry};
use menel_proc::{descendants, git_command, run_limited, sample, snapshot};
use menel_pty::backend::spawn_native;
use menel_pty::{Pty, PtyCommand, PtySize};

/// Events queued for the writer thread before senders block.
const EVENT_QUEUE: usize = 256;
/// Metrics and process-tree cadence.
const OBSERVE_EVERY: Duration = Duration::from_secs(1);
/// After the leader exited, this much output silence means the stream is drained.
const DRAIN_IDLE: Duration = Duration::from_millis(100);
/// How long shutdown waits for killed session trees (the PTY escalates HUP to KILL after 2 s).
const SHUTDOWN_WAIT: Duration = Duration::from_secs(4);

/// A PTY shared between the control loop and the session's pump thread.
type SharedPty = Arc<dyn Pty + Send + Sync>;
type Events = SyncSender<GuestEvent>;
type Sessions = Arc<Mutex<HashMap<u64, Session>>>;

struct Session {
    pty: SharedPty,
    /// Input goes through a per-session thread so a child that does not read cannot stall the
    /// control loop (and with it `Kill`).
    input: Sender<Vec<u8>>,
}

/// Runs the guest on the process's own stdin and stdout.
pub fn run_stdio() -> io::Result<()> {
    // A private duplicate of fd 1 as a plain `File`: no line buffering, one `write(2)` per
    // buffer flush.
    let out = File::from(rustix::stdio::stdout().try_clone_to_owned()?);
    serve(io::stdin().lock(), out)
}

/// Serves one host connection until `input` ends or a `Shutdown` request arrives. Kills every
/// session tree before returning.
pub fn serve<R: Read, W: Write + Send + 'static>(mut input: R, output: W) -> io::Result<()> {
    let (events, rx) = sync_channel::<GuestEvent>(EVENT_QUEUE);
    let writer = thread::Builder::new()
        .name("guest-writer".into())
        .spawn(move || writer_loop(rx, output))?;
    let sessions: Sessions = Arc::default();

    let sent = events.send(GuestEvent::Hello {
        version: PROTOCOL_VERSION,
        guest_pid: std::process::id(),
    });
    let result = match sent {
        Ok(()) => handshake(&mut input, &events)
            .and_then(|()| control_loop(&mut input, &events, &sessions)),
        Err(_) => Err(io::Error::new(io::ErrorKind::BrokenPipe, "writer ended")),
    };

    let drained = shutdown(&sessions);
    drop(events);
    // A running exec holds a sender; waiting for the writer would wait for that git call.
    if drained && EXECS_RUNNING.load(Ordering::SeqCst) == 0 {
        // Flush the final events (Exited of every session).
        let _ = writer.join();
    }
    result
}

/// Writer thread: the only code that touches the output stream.
fn writer_loop<W: Write>(rx: Receiver<GuestEvent>, out: W) {
    // `write_frame` flushes after every frame; flush only once the queue is empty instead.
    struct NoFlush<'a, W: Write>(&'a mut BufWriter<W>);
    impl<W: Write> Write for NoFlush<'_, W> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut out = BufWriter::with_capacity(256 * 1024, out);
    while let Ok(event) = rx.recv() {
        let mut next = Some(event);
        while let Some(event) = next {
            if let Err(e) = write_frame(&mut NoFlush(&mut out), &event) {
                eprintln!("menel-guest: write failed: {e}");
                return;
            }
            next = rx.try_recv().ok();
        }
        if let Err(e) = out.flush() {
            eprintln!("menel-guest: flush failed: {e}");
            return;
        }
    }
    let _ = out.flush();
}

fn handshake<R: Read>(input: &mut R, events: &Events) -> io::Result<()> {
    match read_frame::<_, GuestRequest>(input)? {
        Some(GuestRequest::Hello { version }) if version == PROTOCOL_VERSION => Ok(()),
        Some(GuestRequest::Hello { version }) => {
            let message =
                format!("protocol version mismatch: host {version}, guest {PROTOCOL_VERSION}");
            let _ = events.send(GuestEvent::Error {
                message: message.clone(),
            });
            Err(io::Error::new(io::ErrorKind::InvalidData, message))
        }
        Some(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "first frame was not Hello",
        )),
        None => Ok(()), // host went away before saying anything
    }
}

fn control_loop<R: Read>(input: &mut R, events: &Events, sessions: &Sessions) -> io::Result<()> {
    while let Some(frame) = read_message::<_, GuestRequest>(input)? {
        let request = match frame {
            Frame::Msg(request) => request,
            Frame::Unknown => {
                let _ = events.send(GuestEvent::Error {
                    message: "unknown request".into(),
                });
                continue;
            }
        };
        match request {
            GuestRequest::Hello { .. } => report(events, "unexpected second Hello".into()),
            GuestRequest::Spawn {
                id,
                argv,
                cwd,
                env,
                size,
            } => spawn(id, argv, cwd, env, size, events, sessions),
            GuestRequest::Input { id, bytes } => {
                if let Some(s) = sessions.lock().unwrap().get(&id) {
                    let _ = s.input.send(bytes);
                }
            }
            GuestRequest::Resize { id, size } => {
                let pty = sessions
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map(|s| Arc::clone(&s.pty));
                if let (Some(pty), Some(size)) = (pty, PtySize::new(size.rows, size.cols)) {
                    let _ = pty.resize(size);
                }
            }
            GuestRequest::Kill { id } => {
                let pty = sessions
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map(|s| Arc::clone(&s.pty));
                if let Some(pty) = pty {
                    let _ = pty.kill();
                }
            }
            GuestRequest::Exec {
                id,
                argv,
                cwd,
                timeout_ms,
                max_output,
            } => exec(id, argv, cwd, timeout_ms, max_output, events),
            GuestRequest::Shutdown => break,
        }
    }
    Ok(())
}

/// `Exec` threads still running; `serve` does not wait for the writer while any is.
static EXECS_RUNNING: AtomicUsize = AtomicUsize::new(0);

/// Largest per-stream output an `Exec` may ask for.
const EXEC_MAX_OUTPUT: u32 = 1 << 20;

/// Runs `git` on its own thread so the control loop keeps serving while it works.
fn exec(
    id: u64,
    argv: Vec<String>,
    cwd: Option<String>,
    timeout_ms: u32,
    max_output: u32,
    events: &Events,
) {
    let done = move |code, stdout, stderr: &[u8], timed_out| GuestEvent::ExecDone {
        id,
        code,
        stdout,
        stderr: stderr.to_vec(),
        timed_out,
    };
    if argv.first().map(String::as_str) != Some("git") {
        let _ = events.send(done(None, vec![], b"menel-guest only runs git", false));
        return;
    }
    EXECS_RUNNING.fetch_add(1, Ordering::SeqCst);
    let spawned = thread::Builder::new().name("guest-exec".into()).spawn({
        let events = events.clone();
        move || {
            let mut cmd = git_command("git");
            cmd.args(&argv[1..]);
            if let Some(c) = cwd {
                cmd.current_dir(expand_home(&c, std::env::var("HOME").ok().as_deref()));
            }
            let cap = max_output.min(EXEC_MAX_OUTPUT) as usize;
            let timeout = Duration::from_millis(u64::from(timeout_ms));
            let ev = match run_limited(&mut cmd, timeout, cap) {
                Ok(o) => done(o.code, o.stdout, &o.stderr, o.timed_out),
                Err(e) => done(None, vec![], e.to_string().as_bytes(), false),
            };
            let _ = events.send(ev);
            EXECS_RUNNING.fetch_sub(1, Ordering::SeqCst);
        }
    });
    if let Err(e) = spawned {
        EXECS_RUNNING.fetch_sub(1, Ordering::SeqCst);
        let _ = events.send(done(None, vec![], e.to_string().as_bytes(), false));
    }
}

fn report(events: &Events, message: String) {
    eprintln!("menel-guest: {message}");
    let _ = events.send(GuestEvent::Error { message });
}

/// Expands a leading `~` against the guest's home. The host passes `~/x` through unchanged
/// because only this side knows the Linux home; `~user/x` is deliberately not expanded.
fn expand_home(cwd: &str, home: Option<&str>) -> String {
    let Some(home) = home.filter(|h| !h.is_empty()) else {
        return cwd.to_owned();
    };
    if cwd == "~" {
        return home.to_owned();
    }
    match cwd.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", home.trim_end_matches('/')),
        None => cwd.to_owned(),
    }
}

fn spawn(
    id: u64,
    argv: Vec<String>,
    cwd: Option<String>,
    env: Vec<(String, String)>,
    size: menel_ipc::msg::Size,
    events: &Events,
    sessions: &Sessions,
) {
    let failed = |events: &Events, message: String| {
        report(events, format!("session {id}: {message}"));
        let _ = events.send(GuestEvent::Exited { id, code: None });
    };
    if sessions.lock().unwrap().contains_key(&id) {
        // Same id as a live session: refuse without touching it (the host owns id allocation).
        return report(events, format!("session {id}: duplicate id"));
    }
    let Some((program, args)) = argv.split_first() else {
        return failed(events, "empty argv".into());
    };
    let Some(size) = PtySize::new(size.rows, size.cols) else {
        return failed(events, "zero-sized terminal".into());
    };
    let home = std::env::var("HOME").ok();
    let cwd = match cwd {
        Some(c) => Some(PathBuf::from(expand_home(&c, home.as_deref()))),
        // Our own folder is the one `wsl.exe` was started from, often `/mnt/c/Windows/System32`.
        // An unusable home must not fail a spawn that named no folder.
        None => home.map(PathBuf::from).filter(|h| h.is_dir()),
    };
    // A missing folder fails the spawn with the same ENOENT as a missing program, which reads as
    // "cannot spawn \"sh\"": name the folder instead.
    if let Some(dir) = cwd.as_ref().filter(|d| !d.is_dir()) {
        return failed(
            events,
            format!("cannot start in folder {:?}: not found", dir.display()),
        );
    }
    let cmd = PtyCommand {
        program: program.clone(),
        args: args.to_vec(),
        cwd,
        env,
    };
    let (pty, output): (SharedPty, _) = match spawn_native(&cmd, size) {
        Ok((pty, output)) => (Arc::from(pty), output),
        Err(e) => return failed(events, format!("cannot spawn {program:?}: {e}")),
    };
    let (input, input_rx) = channel::<Vec<u8>>();
    let writer_pty = Arc::clone(&pty);
    thread::spawn(move || {
        for bytes in input_rx {
            if writer_pty.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    sessions.lock().unwrap().insert(
        id,
        Session {
            pty: Arc::clone(&pty),
            input,
        },
    );
    let (events, sessions) = (events.clone(), Arc::clone(sessions));
    thread::spawn(move || pump(id, pty, output, events, sessions));
}

/// Forwards one session's output, metrics and process tree until it ends, then `Exited`.
fn pump(id: u64, pty: SharedPty, output: Receiver<Vec<u8>>, events: Events, sessions: Sessions) {
    let finish = |sessions: &Sessions| {
        sessions.lock().unwrap().remove(&id);
    };
    let mut seq = 0u64;
    let mut next_observe = Instant::now() + OBSERVE_EVERY;
    let code = loop {
        match output.recv_timeout(DRAIN_IDLE) {
            Ok(bytes) => {
                if events.send(GuestEvent::Output { id, seq, bytes }).is_err() {
                    // Host is gone: nothing may outlive its owner.
                    let _ = pty.kill();
                    return finish(&sessions);
                }
                seq += 1;
            }
            // Leader gone and nothing arrived for a while: drained (a background process that
            // kept the slave open does not hold the session hostage).
            Err(RecvTimeoutError::Timeout) => {
                if let Ok(Some(code)) = pty.try_wait() {
                    break code;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                if let Ok(Some(code)) = pty.try_wait() {
                    break code;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
        if Instant::now() >= next_observe {
            next_observe = Instant::now() + OBSERVE_EVERY;
            if pty.try_wait().ok().flatten().is_none()
                && let Some((metrics, tree)) = observe(pty.child_id(), id)
                && (events.send(metrics).is_err() || events.send(tree).is_err())
            {
                let _ = pty.kill();
                return finish(&sessions);
            }
        }
    };
    finish(&sessions);
    let _ = events.send(GuestEvent::Exited {
        id,
        code: Some(code as i32),
    });
}

/// Samples the tree rooted at `leader`: a `Metrics` and a `ProcTree` event (leader first).
/// `None` if the leader is not visible.
fn observe(leader: u32, id: u64) -> Option<(GuestEvent, GuestEvent)> {
    let snap = snapshot().ok()?;
    let root = snap.iter().find(|e| e.pid == leader)?;
    let tree: Vec<&menel_proc::ProcEntry> = std::iter::once(root)
        .chain(descendants(leader, &snap))
        .collect();

    let (mut cpu_ms, mut rss_bytes, mut procs) = (0u64, 0u64, 0u32);
    let (mut io_read, mut io_write): (Option<u64>, Option<u64>) = (None, None);
    for e in &tree {
        if let Ok(s) = sample(e.pid) {
            cpu_ms = cpu_ms.saturating_add(s.cpu_ms);
            rss_bytes = rss_bytes.saturating_add(s.rss_bytes);
            procs += 1;
            if let Some(r) = s.io_read_bytes {
                io_read = Some(io_read.unwrap_or(0).saturating_add(r));
            }
            if let Some(w) = s.io_write_bytes {
                io_write = Some(io_write.unwrap_or(0).saturating_add(w));
            }
        }
    }
    let procs_list = tree
        .iter()
        .map(|e| ProcEntry {
            pid: e.pid,
            ppid: e.ppid,
            name: e.name.clone(),
            argv: e.argv.clone().unwrap_or_default(),
            start_time: e.start_time,
        })
        .collect();
    Some((
        GuestEvent::Metrics {
            id,
            cpu_ms,
            rss_bytes,
            io_read_bytes: io_read,
            io_write_bytes: io_write,
            procs,
        },
        GuestEvent::ProcTree {
            id,
            procs: procs_list,
        },
    ))
}

/// Kills every session tree and waits (bounded) for their pumps to report. Returns true when
/// all sessions ended.
fn shutdown(sessions: &Sessions) -> bool {
    for s in sessions.lock().unwrap().values() {
        let _ = s.pty.kill();
    }
    let deadline = Instant::now() + SHUTDOWN_WAIT;
    while !sessions.lock().unwrap().is_empty() {
        if Instant::now() >= deadline {
            eprintln!("menel-guest: sessions still alive after {SHUTDOWN_WAIT:?}");
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::expand_home;

    #[test]
    fn expands_tilde_alone_and_with_rest() {
        assert_eq!(expand_home("~", Some("/home/u")), "/home/u");
        assert_eq!(expand_home("~/src/app", Some("/home/u")), "/home/u/src/app");
    }

    #[test]
    fn no_double_slash_when_home_ends_with_slash() {
        assert_eq!(expand_home("~/x", Some("/home/u/")), "/home/u/x");
    }

    #[test]
    fn leaves_other_paths_unchanged() {
        for p in ["~user/x", "/abs", "rel", "a/~/b", ""] {
            assert_eq!(expand_home(p, Some("/home/u")), p);
        }
    }

    #[test]
    fn missing_or_empty_home_leaves_cwd_unchanged() {
        assert_eq!(expand_home("~/x", None), "~/x");
        assert_eq!(expand_home("~", Some("")), "~");
    }
}
