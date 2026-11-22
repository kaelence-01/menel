//! Connection to a `menel-host`: handshake, a reader thread and small request helpers.

use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use menel_ipc::PROTOCOL_VERSION;
use menel_ipc::codec::{read_frame, write_frame};
use menel_ipc::msg::{ClientMsg, ErrorCode, HostMsg, SessionInfo};
use menel_ipc::transport::Connection;

/// Exit code: generic failure (the host replied `Error`, unknown session, ...).
pub const EXIT_ERROR: i32 = 1;
/// Exit code: command-line usage error.
pub const EXIT_USAGE: i32 = 2;
/// Exit code: the host is not running (connect failed).
pub const EXIT_NO_HOST: i32 = 3;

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

/// A host message with the instant it was received.
pub type Stamped = (Instant, HostMsg);

/// Result of waiting for the next host message.
#[derive(Debug)]
pub enum Recv {
    /// A message arrived.
    Msg(Stamped),
    /// Nothing arrived in time.
    Timeout,
    /// The host closed the connection.
    Closed,
}

/// A handshaken connection. Messages are read by a background thread.
pub struct Client {
    /// Write half.
    pub conn: Connection,
    /// Messages from the host, in order, timestamped on receipt.
    pub rx: Receiver<Stamped>,
    /// Process id of the host.
    pub host_pid: u32,
}

impl Client {
    /// Connects to host `host`, sends `Hello { client: who }` and checks the host's `Hello`.
    pub fn connect(host: &str, who: &str) -> Result<Client, CliError> {
        let conn = Connection::connect(host)
            .map_err(|e| CliError::no_host(format!("host `{host}` is not running ({e})")))?;
        let mut reader = conn
            .try_clone()
            .map_err(|e| CliError::error(format!("cannot clone connection: {e}")))?;
        let (tx, rx) = channel();
        thread::spawn(move || {
            loop {
                match read_frame::<_, HostMsg>(&mut reader) {
                    Ok(Some(m)) => {
                        if tx.send((Instant::now(), m)).is_err() {
                            break;
                        }
                    }
                    // An undecodable payload (a variant from a newer host) leaves the stream
                    // aligned on the next frame: skip it.
                    Err(e)
                        if e.kind() == io::ErrorKind::InvalidData
                            && e.to_string().starts_with("decode") => {}
                    _ => break,
                }
            }
        });
        let mut c = Client {
            conn,
            rx,
            host_pid: 0,
        };
        c.send(ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            client: who.to_string(),
        })?;
        loop {
            match c.recv(Duration::from_secs(10)) {
                Recv::Msg((_, HostMsg::Hello { version, host_pid })) => {
                    if version != PROTOCOL_VERSION {
                        return Err(CliError::error(format!(
                            "host speaks protocol {version}, this client {PROTOCOL_VERSION}"
                        )));
                    }
                    c.host_pid = host_pid;
                    return Ok(c);
                }
                Recv::Msg((_, HostMsg::Error { code, message })) => {
                    return Err(host_error(code, &message));
                }
                Recv::Msg(_) => {}
                Recv::Timeout => return Err(CliError::error("host did not answer Hello")),
                Recv::Closed => return Err(CliError::error("host closed the connection")),
            }
        }
    }

    /// Sends one message.
    pub fn send(&mut self, msg: ClientMsg) -> Result<(), CliError> {
        write_frame(&mut self.conn, &msg)
            .map_err(|e| CliError::error(format!("connection to host lost: {e}")))
    }

    /// Waits up to `t` for the next host message.
    pub fn recv(&self, t: Duration) -> Recv {
        match self.rx.recv_timeout(t) {
            Ok(m) => Recv::Msg(m),
            Err(RecvTimeoutError::Timeout) => Recv::Timeout,
            Err(RecvTimeoutError::Disconnected) => Recv::Closed,
        }
    }

    /// Sends `List` and waits for the answer. Doubles as a barrier: the host handles one
    /// client's requests in order, so an `Error` caused by an earlier request arrives before the
    /// answer and is returned as an error. The host also pushes its state right after `Hello`
    /// (a `Sessions` that is not an answer), so `List` is sent twice and the second `Sessions`
    /// is awaited: it follows any `Error` however many state pushes preceded it.
    /// Returns the sessions and every other message seen meanwhile.
    pub fn list(&mut self) -> Result<(Vec<SessionInfo>, Vec<Stamped>), CliError> {
        self.send(ClientMsg::List)?;
        self.send(ClientMsg::List)?;
        let mut side = Vec::new();
        let mut seen = 0;
        loop {
            match self.recv(Duration::from_secs(10)) {
                Recv::Msg((_, HostMsg::Sessions(v))) => {
                    seen += 1;
                    if seen == 2 {
                        return Ok((v, side));
                    }
                }
                Recv::Msg((_, HostMsg::Error { code, message })) => {
                    return Err(host_error(code, &message));
                }
                Recv::Msg(m) => side.push(m),
                Recv::Timeout => return Err(CliError::error("host did not answer List")),
                Recv::Closed => return Err(CliError::error("host closed the connection")),
            }
        }
    }
}
