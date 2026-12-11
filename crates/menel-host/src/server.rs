//! IPC server: accepts connections and runs one reader and one writer thread per client.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use menel_ipc::codec::{Frame, read_frame, read_message, write_frame};
use menel_ipc::msg::{ClientMsg, ErrorCode, HostMsg, PROTOCOL_VERSION};
use menel_ipc::transport::{Connection, Listener};

use crate::Limits;
use crate::registry::{ClientId, Cmd, Sink};

/// Accepts clients until `stop` is set (the host wakes the loop with a dummy connection).
pub(crate) fn accept_loop(
    listener: Listener,
    cmd_tx: Sender<Cmd>,
    limits: Limits,
    stop: Arc<AtomicBool>,
) {
    let next_id = AtomicU64::new(1);
    loop {
        let conn = match listener.accept() {
            Ok(c) => c,
            Err(e) => {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                hlog!("accept failed: {e}");
                thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        if stop.load(Ordering::Acquire) {
            return;
        }
        let id = next_id.fetch_add(1, Ordering::Relaxed);
        let cmd_tx = cmd_tx.clone();
        let spawned = thread::Builder::new()
            .name(format!("menel-client-{id}"))
            .spawn(move || {
                if let Err(e) = serve_connection(conn, id, cmd_tx, limits) {
                    hlog!("client {id}: {e}");
                }
            });
        if let Err(e) = spawned {
            hlog!("cannot start client thread: {e}");
        }
    }
}

fn serve_connection(
    mut reader: Connection,
    id: ClientId,
    cmd_tx: Sender<Cmd>,
    limits: Limits,
) -> io::Result<()> {
    let mut writer = reader.try_clone()?;
    let name = match read_frame::<_, ClientMsg>(&mut reader)? {
        Some(ClientMsg::Hello { version, client }) if version == PROTOCOL_VERSION => client,
        Some(ClientMsg::Hello { version, .. }) => {
            return write_frame(
                &mut writer,
                &HostMsg::Error {
                    code: ErrorCode::VersionMismatch,
                    message: format!("host speaks protocol {PROTOCOL_VERSION}, client {version}"),
                },
            );
        }
        Some(_) => {
            return write_frame(
                &mut writer,
                &HostMsg::Error {
                    code: ErrorCode::BadRequest,
                    message: "the first message must be Hello".into(),
                },
            );
        }
        None => return Ok(()),
    };

    let (mut sink, outbox) = Sink::channel(&limits);
    sink.set_closer(reader.try_clone()?);
    let alive = sink.alive.clone();
    if cmd_tx.send(Cmd::Connect { id, name, sink }).is_err() {
        return Ok(());
    }
    thread::Builder::new()
        .name(format!("menel-writer-{id}"))
        .spawn(move || {
            while let Some(msg) = outbox.next() {
                if write_frame(&mut writer, &msg).is_err() {
                    break;
                }
            }
        })?;

    let result = loop {
        match read_message::<_, ClientMsg>(&mut reader) {
            Ok(Some(frame)) => {
                let cmd = match frame {
                    Frame::Msg(msg) => Cmd::Client(id, msg),
                    // Goes through the core so the answer keeps its order among the client's
                    // other messages and uses the client's own writer.
                    Frame::Unknown => Cmd::UnknownRequest(id),
                };
                // The core dropped this client (too slow): stop on its next request.
                if !alive.load(Ordering::Acquire) || cmd_tx.send(cmd).is_err() {
                    break Ok(());
                }
            }
            Ok(None) => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    let _ = cmd_tx.send(Cmd::Disconnect(id));
    result
}
