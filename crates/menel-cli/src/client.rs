//! Error type and exit codes of the CLI; the connection itself lives in `menel-client`.

pub use menel_client::{Client, ClientError, Recv, Stamped};
use menel_ipc::msg::ErrorCode;

/// Exit code: generic failure (the host replied `Error`, unknown session, ...).
pub const EXIT_ERROR: i32 = 1;
/// Exit code: command-line usage error.
pub const EXIT_USAGE: i32 = 2;
/// Exit code: the host is not running (connect failed).
pub const EXIT_NO_HOST: i32 = 3;
/// Exit code: `wait` ran out of `--timeout`.
pub const EXIT_TIMEOUT: i32 = 4;
/// Exit code: a session `wait` was watching is unknown, removed or lost.
pub const EXIT_GONE: i32 = 5;

/// A failure carrying the process exit code it maps to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError {
    /// Process exit code.
    pub code: i32,
    /// Message printed on stderr.
    pub msg: String,
}

impl CliError {
    /// Generic error (exit 1).
    pub fn error(msg: impl Into<String>) -> Self {
        Self {
            code: EXIT_ERROR,
            msg: msg.into(),
        }
    }

    /// Usage error (exit 2).
    pub fn usage(msg: impl Into<String>) -> Self {
        Self {
            code: EXIT_USAGE,
            msg: msg.into(),
        }
    }

    /// Host not running (exit 3).
    pub fn no_host(msg: impl Into<String>) -> Self {
        Self {
            code: EXIT_NO_HOST,
            msg: msg.into(),
        }
    }
}

/// Converts a host `Error` reply into a [`CliError`].
pub fn host_error(code: ErrorCode, message: &str) -> CliError {
    CliError::error(format!("{message} ({code:?})"))
}

impl From<ClientError> for CliError {
    fn from(e: ClientError) -> Self {
        match e {
            ClientError::NoHost(m) => CliError::no_host(m),
            ClientError::Host { code, message } => host_error(code, &message),
            ClientError::Protocol(m) | ClientError::Io(m) => CliError::error(m),
        }
    }
}
