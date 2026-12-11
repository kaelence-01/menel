//! Session backends: how the host runs a session's process tree.
//!
//! Two backends implement [`Backend`]:
//!
//! - [`LocalBackend`](crate::local) — a PTY on this machine (`ConPty` on Windows, `UnixPty` on
//!   Unix) with metrics and process snapshots from `menel-proc`.
//! - [`GuestBackend`](crate::guest) — WSL2 sessions through `menel-guest` speaking the guest
//!   protocol over the stdio of `wsl.exe` (ADR-0002).
//!
//! A session handle can also run `git` next to its session ([`SessionHandle::exec`]).
//!
//! The host core (registry, buffers, engines, IPC) only sees this trait, so both backends are
//! interchangeable and the core stays OS-agnostic.
//!
//! Contract owned by the TL: change it only through the TL (it is shared by two tasks).

use std::io;
use std::sync::mpsc::Sender;
use std::time::Duration;

use menel_ipc::msg::{Metrics, SessionId, SessionSpec, Size};

/// One process observed in a session's tree (same shape for local and guest backends).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcObservation {
    /// Process id (inside the session's OS: a Linux pid for guest sessions).
    pub pid: u32,
    /// Parent process id.
    pub ppid: u32,
    /// Executable name.
    pub name: String,
    /// Argument vector when readable.
    pub argv: Option<Vec<String>>,
    /// Opaque start time; `(pid, start_time)` identifies a process.
    pub start_time: u64,
}

/// Something that happened in a session, reported by a backend to the host core.
#[derive(Debug, Clone, PartialEq)]
pub enum BackendEvent {
    /// Output bytes, in order. The core assigns sequence numbers.
    Output {
        /// Session that produced the output.
        session: SessionId,
        /// The bytes exactly as read from the PTY.
        bytes: Vec<u8>,
    },
    /// The session leader exited; `code: None` when the platform did not report one.
    Exited {
        /// Session that ended.
        session: SessionId,
        /// Exit code when known.
        code: Option<i32>,
    },
    /// Resource totals for the session's process tree (about once per second).
    Metrics {
        /// Session measured.
        session: SessionId,
        /// Totals; `scope` must be `MetricsScope::Session(session)`.
        metrics: Metrics,
    },
    /// The session's current process tree (about once per second), root first, for agent
    /// detection.
    ProcTree {
        /// Session observed.
        session: SessionId,
        /// Processes in the tree, the session leader first.
        procs: Vec<ProcObservation>,
    },
    /// The backend lost the session's process tree without seeing it exit, for example because
    /// the WSL guest died. Final, like `Exited`: the session becomes `SessionState::Lost`.
    Lost {
        /// Session that ended.
        session: SessionId,
        /// Why, for the host log (for example the guest's last error and exit status).
        reason: String,
    },
    /// The backend (or one of its sessions) failed without ending it, for example output chunks
    /// were lost. The core only logs it.
    BackendError {
        /// Session concerned when known; `None` for failures of the backend as a whole.
        session: Option<SessionId>,
        /// Human-readable reason.
        message: String,
    },
}

/// One `git` run in a session's own environment (ADR-0014 §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecRequest {
    /// Starts with `git`; nothing else is run.
    pub argv: Vec<String>,
    /// Folder as the session sees it (a WSL path for a WSL session).
    pub cwd: String,
    pub timeout: Duration,
    /// Cap in bytes per output stream.
    pub max_output: usize,
}

/// A running session owned by a backend.
pub trait SessionHandle: Send + Sync {
    /// Writes input bytes to the session.
    fn write(&self, bytes: &[u8]) -> io::Result<()>;
    /// Resizes the session's PTY.
    fn resize(&self, size: Size) -> io::Result<()>;
    /// Terminates the session's whole process tree. Idempotent.
    fn kill(&self) -> io::Result<()>;
    /// Process id of the session leader, when known (a Linux pid for guest sessions).
    fn pid(&self) -> Option<u32>;
    /// Runs `req` where the session runs, never through its PTY. Blocks until the process ends
    /// or the timeout passes, so only worker threads may call it.
    fn exec(&self, req: &ExecRequest) -> io::Result<menel_proc::ExecOutput>;
}

/// A way to run sessions.
pub trait Backend: Send + Sync {
    /// Short name for logs and `SessionInfo` (for example `"conpty"`, `"unix-pty"`, `"guest"`).
    fn name(&self) -> &'static str;

    /// Starts a session. Every event for it (output, metrics, process trees, exit) is sent on
    /// `events` from backend-owned threads, until `Exited` or `Lost` has been sent. Must not
    /// block on the session's output.
    fn spawn(
        &self,
        session: SessionId,
        spec: &SessionSpec,
        events: Sender<BackendEvent>,
    ) -> io::Result<Box<dyn SessionHandle>>;
}
