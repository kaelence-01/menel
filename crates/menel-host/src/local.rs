//! Sessions on the host's own operating system: a PTY from `menel-pty` plus process metrics
//! from `menel-proc`.
//!
//! Per session two threads run: a *pump* that forwards PTY output, notices the child's exit and
//! reports it strictly after the last output chunk, and a 1 s *sampler* that reports resource
//! totals and the process tree.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use menel_ipc::msg::{Metrics, MetricsScope, SessionId, SessionKind, SessionSpec, Size};
use menel_pty::{Pty, PtyCommand, PtySize};

use crate::backend::{Backend, BackendEvent, ExecRequest, ProcObservation, SessionHandle};

/// How long the pump waits for output before checking whether the child exited.
const POLL: Duration = Duration::from_millis(100);
/// After the child exited, how long the pump keeps draining trailing output.
const DRAIN_QUIET: Duration = Duration::from_millis(150);
/// Time between metric samples.
const SAMPLE_EVERY: Duration = Duration::from_secs(1);

/// Backend for [`SessionKind::Native`] sessions.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalBackend;

impl LocalBackend {
    /// Creates the backend.
    pub fn new() -> Self {
        Self
    }
}

struct LocalSession {
    pty: Arc<dyn Pty + Send + Sync>,
}

impl SessionHandle for LocalSession {
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        self.pty.write_all(bytes)
    }

    fn resize(&self, size: Size) -> io::Result<()> {
        self.pty.resize(pty_size(size)?)
    }

    fn kill(&self) -> io::Result<()> {
        self.pty.kill()
    }

    fn pid(&self) -> Option<u32> {
        Some(self.pty.child_id())
    }

    fn exec(&self, req: &ExecRequest) -> io::Result<menel_proc::ExecOutput> {
        let Some((program, args)) = req.argv.split_first() else {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty argv"));
        };
        let mut cmd = menel_proc::git_command(program);
        cmd.args(args).current_dir(&req.cwd);
        menel_proc::run_limited(&mut cmd, req.timeout, req.max_output)
    }
}

fn pty_size(size: Size) -> io::Result<PtySize> {
    PtySize::new(size.rows, size.cols).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "terminal size must be non-zero",
        )
    })
}

impl Backend for LocalBackend {
    fn name(&self) -> &'static str {
        menel_pty::backend::backend_name()
    }

    fn spawn(
        &self,
        session: SessionId,
        spec: &SessionSpec,
        events: Sender<BackendEvent>,
    ) -> io::Result<Box<dyn SessionHandle>> {
        if spec.kind != SessionKind::Native {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the local backend only runs native sessions",
            ));
        }
        let cmd = PtyCommand {
            program: spec.program.clone(),
            args: spec.args.clone(),
            cwd: spec.cwd.as_ref().map(PathBuf::from),
            env: spec.env.clone(),
        };
        let (pty, output) = menel_pty::spawn_native(&cmd, pty_size(spec.size)?)?;
        let pty: Arc<dyn Pty + Send + Sync> = pty.into();
        let done = Arc::new(AtomicBool::new(false));

        {
            let (pty, events, done) = (pty.clone(), events.clone(), done.clone());
            thread::Builder::new()
                .name(format!("menel-pump-{}", session.0))
                .spawn(move || pump(session, pty, output, events, done))?;
        }
        {
            let pty = pty.clone();
            thread::Builder::new()
                .name(format!("menel-sampler-{}", session.0))
                .spawn(move || sampler(session, pty.child_id(), events, done))?;
        }
        Ok(Box::new(LocalSession { pty }))
    }
}

/// Forwards output, then reports the exit after the output ended.
fn pump(
    session: SessionId,
    pty: Arc<dyn Pty + Send + Sync>,
    output: Receiver<Vec<u8>>,
    events: Sender<BackendEvent>,
    done: Arc<AtomicBool>,
) {
    let mut exited: Option<u32> = None;
    loop {
        // After the exit only drain what is left; a grandchild may keep the PTY open forever.
        let timeout = if exited.is_some() { DRAIN_QUIET } else { POLL };
        match output.recv_timeout(timeout) {
            Ok(bytes) => {
                if events
                    .send(BackendEvent::Output { session, bytes })
                    .is_err()
                {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if exited.is_some() {
                    break;
                }
                if let Ok(Some(code)) = pty.try_wait() {
                    exited = Some(code);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let code = match exited {
        Some(c) => Some(c),
        None => pty.wait().ok(),
    };
    done.store(true, Ordering::Release);
    let _ = events.send(BackendEvent::Exited {
        session,
        code: code.map(|c| c as i32),
    });
}

/// Samples the process tree once per second until the session is done. Silent on platforms
/// where `menel-proc` is unsupported.
fn sampler(session: SessionId, root: u32, events: Sender<BackendEvent>, done: Arc<AtomicBool>) {
    loop {
        let mut waited = Duration::ZERO;
        while waited < SAMPLE_EVERY {
            if done.load(Ordering::Acquire) {
                return;
            }
            thread::sleep(Duration::from_millis(50));
            waited += Duration::from_millis(50);
        }
        let snap = match menel_proc::snapshot() {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::Unsupported => return,
            Err(_) => continue,
        };
        let Some(leader) = snap.iter().find(|e| e.pid == root) else {
            continue;
        };
        let mut procs = vec![observation(leader)];
        procs.extend(
            menel_proc::descendants(root, &snap)
                .into_iter()
                .map(observation),
        );
        let tm = menel_proc::tree_metrics(root, &snap);
        let (mut io_read, mut io_write) = (None, None);
        for p in &procs {
            if let Ok(s) = menel_proc::sample(p.pid) {
                if let Some(r) = s.io_read_bytes {
                    *io_read.get_or_insert(0u64) += r;
                }
                if let Some(w) = s.io_write_bytes {
                    *io_write.get_or_insert(0u64) += w;
                }
            }
        }
        let metrics = Metrics {
            scope: MetricsScope::Session(session),
            cpu_ms: tm.cpu_ms,
            rss_bytes: tm.rss_bytes,
            io_read_bytes: io_read,
            io_write_bytes: io_write,
            procs: tm.procs,
        };
        if events
            .send(BackendEvent::Metrics { session, metrics })
            .is_err()
            || events
                .send(BackendEvent::ProcTree { session, procs })
                .is_err()
        {
            return;
        }
    }
}

fn observation(e: &menel_proc::ProcEntry) -> ProcObservation {
    ProcObservation {
        pid: e.pid,
        ppid: e.ppid,
        name: e.name.clone(),
        argv: e.argv.clone(),
        start_time: e.start_time,
    }
}
