//! Pseudo-terminal abstraction.
//!
//! Responsibility: spawn a child process attached to a PTY and expose resize, wait and kill.
//! Backends are ConPTY on Windows and `openpty` on Unix; they land in milestone M2.
//!
//! OS-specific code: ALLOWED here (ADR-006), confined to the [`backend`] module.

pub mod backend;

use std::path::PathBuf;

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
// DRAFT(M2): the final shape depends on the ConPTY/openpty spikes (env inheritance, args quoting).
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
// DRAFT(M2): error type, reader/writer handles and exit status type are placeholders.
pub trait Pty {
    /// Error type of this backend.
    type Error;

    /// Resizes the PTY.
    fn resize(&mut self, size: PtySize) -> Result<(), Self::Error>;

    /// Process id of the child, if still known.
    fn child_id(&self) -> Option<u32>;

    /// Blocks until the child exits and returns its exit code, if any.
    fn wait(&mut self) -> Result<Option<i32>, Self::Error>;

    /// Non-blocking check: `Ok(None)` if the child is still running.
    fn try_wait(&mut self) -> Result<Option<Option<i32>>, Self::Error>;

    /// Terminates the child process.
    fn kill(&mut self) -> Result<(), Self::Error>;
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
