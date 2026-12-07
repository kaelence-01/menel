use std::time::{Duration, Instant};

use menel_client::{Client, ClientError, Recv};
use menel_ipc::msg::{ClientMsg, HostMsg, SessionState};
use menel_ipc::transport::Connection;

use crate::UpdateError;

/// Asks the host to exit and waits up to 15 s for it to close the connection. A host that is not
/// running is `Ok`. Ends every session it has.
pub fn stop_host(host: &str) -> Result<(), UpdateError> {
    let mut c = match Client::connect(host, "menel-update") {
        Ok(c) => c,
        Err(ClientError::NoHost(_)) => return Ok(()),
        Err(e) => return Err(UpdateError::Host(e.to_string())),
    };
    c.send(ClientMsg::Shutdown)
        .map_err(|e| UpdateError::Host(e.to_string()))?;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if Instant::now() >= deadline {
            return Err(UpdateError::Host("host did not exit within 15 s".into()));
        }
        match c.recv(Duration::from_millis(100)) {
            Recv::Closed => return Ok(()),
            // An in-process host (tests) keeps the connection open: "cannot connect any more"
            // also means it is gone.
            Recv::Timeout => {
                if Connection::connect(host).is_err() {
                    return Ok(());
                }
            }
            Recv::Msg((_, HostMsg::Error { message, .. })) => {
                return Err(UpdateError::Host(message));
            }
            Recv::Msg(_) => {}
        }
    }
}

/// Running (or booting) sessions of the host; `None` when it is not running or does not answer.
pub fn running_sessions(host: &str) -> Option<usize> {
    let mut c = Client::connect(host, "menel-update").ok()?;
    let (sessions, _) = c.list().ok()?;
    Some(
        sessions
            .iter()
            .filter(|s| matches!(s.state, SessionState::Booting | SessionState::Running))
            .count(),
    )
}
