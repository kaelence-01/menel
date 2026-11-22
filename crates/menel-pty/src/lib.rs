//! Pseudo-terminal abstraction.
//!
//! Responsibility: spawn a child process attached to a PTY and expose resize, wait and kill.
//! Backends are ConPTY on Windows ([`backend::ConPty`]) and a POSIX PTY on Unix
//! (`backend::UnixPty`).
//!
//! OS-specific code: ALLOWED here (ADR-006), confined to the [`backend`] module.

pub mod backend;
pub mod cmdline;
pub mod text;

pub use backend::spawn_native;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

/// Size of a PTY in character cells. Both dimensions are always non-zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtySize {
    rows: u16,
    cols: u16,
}

impl PtySize {
    /// Creates a size, returning `None` if either dimension is zero.
    pub fn new(rows: u16, cols: u16) -> Option<Self> {
        (rows > 0 && cols > 0).then_some(Self { rows, cols })
    }

    /// Number of rows.
    pub fn rows(&self) -> u16 {
        self.rows
    }

    /// Number of columns.
    pub fn cols(&self) -> u16 {
        self.cols
    }
}

/// Description of the process to spawn inside a PTY.
///
/// Arguments are quoted for the Windows command line by [`cmdline::command_line`]; the program
/// is resolved through `PATH` when it has no directory part.
#[derive(Debug, Clone, Default)]
pub struct PtyCommand {
    /// Program to execute.
    pub program: String,
    /// Arguments passed to the program.
    pub args: Vec<String>,
    /// Working directory; inherits the parent's when `None`.
    pub cwd: Option<PathBuf>,
    /// Extra environment variables as `(name, value)` pairs.
    pub env: Vec<(String, String)>,
}

impl PtyCommand {
    /// Creates a command for `program` with no arguments.
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            ..Self::default()
        }
    }
}

/// A live pseudo-terminal with a child process attached.
///
/// Output is delivered as byte chunks over a bounded channel: when the consumer is slow the
/// backend's reader thread blocks (backpressure), so bytes are never dropped. The channel
/// disconnects when the output stream ends.
///
/// The output receiver is handed out exactly once with [`Pty::take_output`]; the receiver is
/// `Send` but not `Sync`, so it lives with a single consumer thread while the control object
/// (everything else here) stays shareable between threads. Keep draining (or drop) the receiver
/// while the control object is being dropped, otherwise the backend's shutdown may wait on a full
/// channel.
pub trait Pty {
    /// Hands out the receiving end of the output channel. Returns `None` after the first call.
    fn take_output(&self) -> Option<Receiver<Vec<u8>>>;

    /// Writes all of `data` to the child's input.
    fn write_all(&self, data: &[u8]) -> io::Result<()>;

    /// Resizes the PTY.
    fn resize(&self, size: PtySize) -> io::Result<()>;

    /// Process id of the child.
    fn child_id(&self) -> u32;

    /// Blocks until the child exits and returns its exit code.
    fn wait(&self) -> io::Result<u32>;

    /// Non-blocking check: `Ok(None)` if the child is still running.
    fn try_wait(&self) -> io::Result<Option<u32>>;

    /// Terminates the child and every descendant.
    fn kill(&self) -> io::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_rejects_zero() {
        assert!(PtySize::new(0, 80).is_none());
        assert!(PtySize::new(24, 0).is_none());
    }

    #[test]
    fn size_accepts_non_zero() {
        let s = PtySize::new(24, 80).unwrap();
        assert_eq!((s.rows(), s.cols()), (24, 80));
    }

    #[test]
    fn command_builder_defaults() {
        let c = PtyCommand::new("sh");
        assert_eq!(c.program, "sh");
        assert!(c.args.is_empty() && c.cwd.is_none() && c.env.is_empty());
    }
}
