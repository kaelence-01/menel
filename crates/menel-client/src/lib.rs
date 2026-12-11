//! MENEL host client (`menel-client`): connection, handshake and host autostart.
//!
//! Responsibility: everything a client of `menel-host` needs: connect and handshake, a reader
//! thread that timestamps host messages, the `List` barrier helper and [`ensure_host`], which
//! starts the host in the background when none is running. Shared by the CLI, the UI and the
//! workspace commands.
//!
//! OS-specific code: NOT allowed (ADR-006); the platform is read at runtime from
//! [`std::env::consts`] and process detaching lives in `menel-proc`.
#![forbid(unsafe_code)]

use std::fmt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use menel_ipc::PROTOCOL_VERSION;
use menel_ipc::codec::{Frame, read_message, write_frame};
use menel_ipc::msg::{ClientMsg, ErrorCode, HostMsg, SessionInfo};
use menel_ipc::transport::Connection;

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

/// A client failure.
#[derive(Debug)]
pub enum ClientError {
    /// No host is listening under that name.
    NoHost(String),
    /// The host replied with an `Error` message.
    Host {
        /// Error category reported by the host.
        code: ErrorCode,
        /// Human-readable message from the host.
        message: String,
    },
    /// Protocol mismatch, unexpected `Hello` or handshake timeout.
    Protocol(String),
    /// Lost connection or failure to launch the host.
    Io(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHost(m) | Self::Protocol(m) | Self::Io(m) => f.write_str(m),
            Self::Host { code, message } => write!(f, "{message} ({code:?})"),
        }
    }
}

impl std::error::Error for ClientError {}

/// A handshaken connection. Messages are read by a background thread.
pub struct Client {
    /// Write half.
    pub conn: Connection,
    /// Messages from the host, in order, timestamped on receipt.
    pub rx: Receiver<Stamped>,
    /// Process id of the host.
    pub host_pid: u32,
    features: Vec<String>,
}

type Notify = Box<dyn Fn() + Send + 'static>;

fn reader_loop(mut reader: Connection, tx: Sender<Stamped>, notify: Option<Notify>) {
    loop {
        match read_message::<_, HostMsg>(&mut reader) {
            Ok(Some(Frame::Msg(m))) => {
                if tx.send((Instant::now(), m)).is_err() {
                    break;
                }
                if let Some(n) = &notify {
                    n();
                }
            }
            // A message from a newer host: skip it, the stream is aligned on the next frame.
            Ok(Some(Frame::Unknown)) => {}
            _ => break,
        }
    }
    if let Some(n) = &notify {
        n();
    }
}

impl Client {
    /// Connects to host `host`, sends `Hello { client: who }` and checks the host's `Hello`.
    pub fn connect(host: &str, who: &str) -> Result<Client, ClientError> {
        Self::connect_inner(host, who, None)
    }

    /// Like [`Client::connect`], but the reader thread calls `notify()` after queueing each
    /// message and once more when the connection closes (a UI uses it to wake its event loop).
    pub fn connect_notify(
        host: &str,
        who: &str,
        notify: Box<dyn Fn() + Send + 'static>,
    ) -> Result<Client, ClientError> {
        Self::connect_inner(host, who, Some(notify))
    }

    fn connect_inner(host: &str, who: &str, notify: Option<Notify>) -> Result<Client, ClientError> {
        let conn = Connection::connect(host)
            .map_err(|e| ClientError::NoHost(format!("host `{host}` is not running ({e})")))?;
        let reader = conn
            .try_clone()
            .map_err(|e| ClientError::Io(format!("cannot clone connection: {e}")))?;
        let (tx, rx) = channel();
        thread::spawn(move || reader_loop(reader, tx, notify));
        let mut c = Client {
            conn,
            rx,
            host_pid: 0,
            features: Vec::new(),
        };
        c.send(ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            client: who.to_string(),
        })?;
        loop {
            match c.recv(Duration::from_secs(10)) {
                Recv::Msg((
                    _,
                    HostMsg::Hello {
                        version,
                        host_pid,
                        features,
                    },
                )) => {
                    if version != PROTOCOL_VERSION {
                        return Err(ClientError::Protocol(format!(
                            "host speaks protocol {version}, this client {PROTOCOL_VERSION}"
                        )));
                    }
                    c.host_pid = host_pid;
                    c.features = features;
                    return Ok(c);
                }
                Recv::Msg((_, HostMsg::Error { code, message })) => {
                    return Err(ClientError::Host { code, message });
                }
                Recv::Msg(_) => {}
                Recv::Timeout => {
                    return Err(ClientError::Protocol("host did not answer Hello".into()));
                }
                Recv::Closed => return Err(ClientError::Io("host closed the connection".into())),
            }
        }
    }

    /// Optional abilities the host announced in its `Hello`.
    pub fn features(&self) -> &[String] {
        &self.features
    }

    /// Sends one message.
    pub fn send(&mut self, msg: ClientMsg) -> Result<(), ClientError> {
        write_frame(&mut self.conn, &msg)
            .map_err(|e| ClientError::Io(format!("connection to host lost: {e}")))
    }

    /// Waits up to `t` for the next host message.
    pub fn recv(&self, t: Duration) -> Recv {
        match self.rx.recv_timeout(t) {
            Ok(m) => Recv::Msg(m),
            Err(RecvTimeoutError::Timeout) => Recv::Timeout,
            Err(RecvTimeoutError::Disconnected) => Recv::Closed,
        }
    }

    /// Returns the next queued message without blocking: `None` when nothing is queued.
    pub fn try_recv(&self) -> Option<Recv> {
        match self.rx.try_recv() {
            Ok(m) => Some(Recv::Msg(m)),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Recv::Closed),
        }
    }

    /// Sends `List` and waits for the answer. Doubles as a barrier: the host handles one
    /// client's requests in order, so an `Error` caused by an earlier request arrives before the
    /// answer and is returned as an error. The host also pushes its state right after `Hello`
    /// (a `Sessions` that is not an answer), so `List` is sent twice and the second `Sessions`
    /// is awaited: it follows any `Error` however many state pushes preceded it.
    /// Returns the sessions and every other message seen meanwhile.
    pub fn list(&mut self) -> Result<(Vec<SessionInfo>, Vec<Stamped>), ClientError> {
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
                    return Err(ClientError::Host { code, message });
                }
                Recv::Msg(m) => side.push(m),
                Recv::Timeout => {
                    return Err(ClientError::Protocol("host did not answer List".into()));
                }
                Recv::Closed => return Err(ClientError::Io("host closed the connection".into())),
            }
        }
    }
}

/// How to launch the host process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostLaunch {
    /// Host executable.
    pub exe: PathBuf,
    /// Command-line arguments.
    pub args: Vec<String>,
}

/// Default path of `menel-guest` inside WSL, used when the client runs on Windows.
const DEFAULT_WSL_GUEST: &str = "~/.local/share/menel/bin/menel-guest";

/// Builds the `menel-host` arguments: `serve --name <name>`, plus `--wsl-guest <path>` when
/// `os` is `"windows"` (`wsl_guest` overrides the default path), plus the whitespace-separated
/// words of `extra`.
fn launch_args(name: &str, os: &str, wsl_guest: Option<&str>, extra: Option<&str>) -> Vec<String> {
    let mut args = vec!["serve".to_string(), "--name".to_string(), name.to_string()];
    if os == "windows" {
        args.push("--wsl-guest".to_string());
        args.push(wsl_guest.unwrap_or(DEFAULT_WSL_GUEST).to_string());
    }
    if let Some(e) = extra {
        args.extend(e.split_whitespace().map(str::to_string));
    }
    args
}

impl HostLaunch {
    /// `menel-host` next to the current executable (or `MENEL_HOST_EXE` when set) with the
    /// arguments `serve --name <name>`; on Windows also `--wsl-guest <MENEL_WSL_GUEST or
    /// ~/.local/share/menel/bin/menel-guest>`. The words of `MENEL_HOST_ARGS`, if set, are
    /// appended.
    pub fn default_for(name: &str) -> Result<HostLaunch, ClientError> {
        let exe = match std::env::var_os("MENEL_HOST_EXE") {
            Some(p) => PathBuf::from(p),
            None => std::env::current_exe()
                .map_err(|e| ClientError::Io(format!("cannot locate the current executable: {e}")))?
                .with_file_name(format!("menel-host{}", std::env::consts::EXE_SUFFIX)),
        };
        let guest = std::env::var("MENEL_WSL_GUEST").ok();
        let extra = std::env::var("MENEL_HOST_ARGS").ok();
        Ok(HostLaunch {
            exe,
            args: launch_args(
                name,
                std::env::consts::OS,
                guest.as_deref(),
                extra.as_deref(),
            ),
        })
    }
}

fn spawn_host(launch: &HostLaunch) -> Result<Child, ClientError> {
    let mut cmd = Command::new(&launch.exe);
    cmd.args(&launch.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    menel_proc::hide_console_window(&mut cmd);
    menel_proc::detach_background(&mut cmd);
    cmd.spawn()
        .map_err(|e| ClientError::Io(format!("cannot start `{}`: {e}", launch.exe.display())))
}

/// Connects; when no host is running, starts `launch` in the background (null stdio, no console
/// window, detached from the caller's terminal) and retries every 50 ms until `timeout`.
/// Returns the client and whether this call started the host.
///
/// If the launched process exits before a connection is possible, it keeps retrying until
/// `timeout` (two clients racing: the loser's host fails to bind and exits while both end up
/// connected to the winner) and only then fails with [`ClientError::Io`] carrying its exit code.
pub fn ensure_host(
    name: &str,
    who: &str,
    launch: &HostLaunch,
    timeout: Duration,
) -> Result<(Client, bool), ClientError> {
    match Client::connect(name, who) {
        Ok(c) => return Ok((c, false)),
        Err(ClientError::NoHost(_)) => {}
        Err(e) => return Err(e),
    }
    let mut child = spawn_host(launch)?;
    let deadline = Instant::now() + timeout;
    let mut exited: Option<String> = None;
    loop {
        match Client::connect(name, who) {
            Ok(c) => {
                // The child is intentionally not waited on: it is the persistent host. Reap it
                // if it already ended (the lost-race case) to avoid a zombie.
                let _ = child.try_wait();
                return Ok((c, exited.is_none()));
            }
            Err(ClientError::NoHost(_)) => {}
            Err(e) => return Err(e),
        }
        if exited.is_none()
            && let Ok(Some(status)) = child.try_wait()
        {
            exited = Some(format!(
                "host exited before accepting connections ({status})"
            ));
        }
        if Instant::now() >= deadline {
            return Err(match exited {
                Some(m) => ClientError::Io(m),
                None => ClientError::Io(format!(
                    "host `{name}` did not accept connections within {} ms",
                    timeout.as_millis()
                )),
            });
        }
        thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_on_unix_like_hosts() {
        assert_eq!(
            launch_args("d", "linux", Some("/g"), None),
            ["serve", "--name", "d"]
        );
    }

    #[test]
    fn args_on_windows_add_wsl_guest() {
        assert_eq!(
            launch_args("d", "windows", None, None),
            ["serve", "--name", "d", "--wsl-guest", DEFAULT_WSL_GUEST]
        );
        assert_eq!(
            launch_args("d", "windows", Some("/x/guest"), None),
            ["serve", "--name", "d", "--wsl-guest", "/x/guest"]
        );
    }

    #[test]
    fn extra_args_are_split_and_appended() {
        assert_eq!(
            launch_args("d", "linux", None, Some("--state-dir  /t  --x")),
            ["serve", "--name", "d", "--state-dir", "/t", "--x"]
        );
    }

    #[test]
    fn error_display() {
        let e = ClientError::Host {
            code: ErrorCode::Internal,
            message: "boom".into(),
        };
        assert!(e.to_string().starts_with("boom ("));
    }
}
