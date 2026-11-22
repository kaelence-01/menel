//! TCP control channel: one connection carries many sessions.

use std::collections::HashMap;
use std::io;
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::frame::{Frame, MAX_CHUNK, VERSION, read_frame, write_frame};
use crate::procfs;
use crate::pty::PtySession;

type Writer = Arc<Mutex<TcpStream>>;
type Sessions = Arc<Mutex<HashMap<u32, Arc<PtySession>>>>;

const METRICS_EVERY: Duration = Duration::from_secs(1);
/// After the child exited, output idle for this long means the stream is drained.
const DRAIN_IDLE: Duration = Duration::from_millis(100);

/// Accepts connections forever, one thread per connection.
pub fn serve(listener: TcpListener) -> io::Result<()> {
    for conn in listener.incoming() {
        let stream = conn?;
        thread::spawn(move || {
            let _ = handle_connection(stream);
        });
    }
    Ok(())
}

fn send(writer: &Writer, frame: &Frame) -> io::Result<()> {
    write_frame(&mut *writer.lock().unwrap(), frame)
}

fn handle_connection(stream: TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    let mut reader = stream.try_clone()?;
    let writer: Writer = Arc::new(Mutex::new(stream));
    let sessions: Sessions = Arc::default();
    send(&writer, &Frame::Hello { version: VERSION })?;

    let result = control_loop(&mut reader, &writer, &sessions);

    // Connection gone (or protocol error): nothing may outlive its owner.
    for s in sessions.lock().unwrap().values() {
        s.kill();
    }
    result
}

fn control_loop(reader: &mut TcpStream, writer: &Writer, sessions: &Sessions) -> io::Result<()> {
    while let Some(frame) = read_frame(reader)? {
        match frame {
            Frame::Spawn {
                id,
                cols,
                rows,
                argv,
            } => {
                if sessions.lock().unwrap().contains_key(&id) {
                    continue; // duplicate id: ignore, the host owns id allocation
                }
                match PtySession::spawn(&argv, cols, rows) {
                    Ok((session, rx)) => {
                        let session = Arc::new(session);
                        sessions.lock().unwrap().insert(id, Arc::clone(&session));
                        let (writer, sessions) = (Arc::clone(writer), Arc::clone(sessions));
                        thread::spawn(move || pump(id, session, rx, writer, sessions));
                    }
                    Err(_) => send(writer, &Frame::Exited { id, code: 127 })?,
                }
            }
            Frame::Input { id, bytes } => {
                if let Some(s) = lookup(sessions, id) {
                    let _ = s.write_input(&bytes);
                }
            }
            Frame::Resize { id, cols, rows } => {
                if let Some(s) = lookup(sessions, id) {
                    let _ = s.resize(cols, rows);
                }
            }
            Frame::Kill { id } => {
                if let Some(s) = lookup(sessions, id) {
                    s.kill();
                }
            }
            // Server-to-host frames are not valid from the host.
            Frame::Hello { .. }
            | Frame::Output { .. }
            | Frame::Exited { .. }
            | Frame::Metrics { .. } => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected frame from host",
                ));
            }
        }
    }
    Ok(())
}

fn lookup(sessions: &Sessions, id: u32) -> Option<Arc<PtySession>> {
    sessions.lock().unwrap().get(&id).cloned()
}

/// Forwards one session's output (with sequence numbers) and metrics until it ends.
fn pump(
    id: u32,
    session: Arc<PtySession>,
    rx: Receiver<Vec<u8>>,
    writer: Writer,
    sessions: Sessions,
) {
    let mut seq = 0u64;
    let mut last_metrics = Instant::now();
    let code = loop {
        match rx.recv_timeout(DRAIN_IDLE) {
            Ok(chunk) => {
                for part in chunk.chunks(MAX_CHUNK) {
                    let frame = Frame::Output {
                        id,
                        seq,
                        bytes: part.to_vec(),
                    };
                    seq += 1;
                    if send(&writer, &frame).is_err() {
                        session.kill();
                        sessions.lock().unwrap().remove(&id);
                        return;
                    }
                }
            }
            // The child is gone and nothing arrived for a while: drained (a background
            // process that kept the slave open does not hold the session hostage).
            Err(RecvTimeoutError::Timeout) => {
                if let Some(code) = session.try_exit() {
                    break code;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                break session.wait_exit(Duration::from_secs(5)).unwrap_or(-1);
            }
        }
        if last_metrics.elapsed() >= METRICS_EVERY {
            last_metrics = Instant::now();
            if session.try_exit().is_none() {
                let m = procfs::collect(session.pid());
                if m.procs > 0 {
                    let frame = Frame::Metrics {
                        id,
                        cpu_ms: m.cpu_ms,
                        rss_bytes: m.rss_bytes,
                        procs: m.procs,
                        io_read_bytes: m.io_read_bytes,
                        io_write_bytes: m.io_write_bytes,
                    };
                    if send(&writer, &frame).is_err() {
                        session.kill();
                        sessions.lock().unwrap().remove(&id);
                        return;
                    }
                }
            }
        }
    };
    sessions.lock().unwrap().remove(&id);
    let _ = send(&writer, &Frame::Exited { id, code });
}
