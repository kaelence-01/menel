//! Local, same-user transport: named pipes on Windows, Unix domain sockets elsewhere.
//!
//! Both back ends expose the same API: [`Listener::bind`], [`Listener::accept`],
//! [`Connection::connect`] and a [`Connection`] implementing `Read + Write` with `try_clone`, so
//! one thread can read while another writes. All I/O is blocking; use one thread per connection.

#[cfg(windows)]
mod named_pipe;
#[cfg(unix)]
mod uds;

#[cfg(windows)]
pub use named_pipe::{Connection, Listener};
#[cfg(unix)]
pub use uds::{Connection, Listener};

/// Name of the transport used on this platform.
pub fn transport_name() -> &'static str {
    if cfg!(windows) {
        "named-pipe"
    } else {
        "unix-socket"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::thread;

    fn unique(tag: &str) -> String {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        format!(
            "test-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        )
    }

    #[test]
    fn transport_matches_platform() {
        let expected = if cfg!(windows) {
            "named-pipe"
        } else {
            "unix-socket"
        };
        assert_eq!(transport_name(), expected);
    }

    #[test]
    fn echo_two_clients_concurrently() {
        let name = unique("echo");
        let listener = Listener::bind(&name).unwrap();
        let server = thread::spawn(move || {
            let mut handlers = Vec::new();
            for _ in 0..2 {
                let mut conn = listener.accept().unwrap();
                handlers.push(thread::spawn(move || {
                    let mut buf = [0u8; 64];
                    loop {
                        let n = conn.read(&mut buf).unwrap();
                        if n == 0 {
                            break;
                        }
                        conn.write_all(&buf[..n]).unwrap();
                    }
                }));
            }
            for h in handlers {
                h.join().unwrap();
            }
        });
        // Both clients connect before either talks, so the two connections overlap.
        let mut a = Connection::connect(&name).unwrap();
        let mut b = Connection::connect(&name).unwrap();
        for (conn, msg) in [(&mut a, b"hello from a"), (&mut b, b"hello from b")] {
            conn.write_all(msg).unwrap();
            let mut got = vec![0u8; msg.len()];
            conn.read_exact(&mut got).unwrap();
            assert_eq!(&got, msg);
        }
        drop(a);
        drop(b);
        server.join().unwrap();
    }

    #[test]
    fn read_and_write_from_different_threads() {
        let name = unique("split");
        let listener = Listener::bind(&name).unwrap();
        let server = thread::spawn(move || {
            let mut conn = listener.accept().unwrap();
            let mut buf = [0u8; 5];
            conn.read_exact(&mut buf).unwrap();
            conn.write_all(&buf).unwrap();
        });
        let mut writer = Connection::connect(&name).unwrap();
        let mut reader = writer.try_clone().unwrap();
        // The reader blocks first; the writer must not be blocked by it.
        let r = thread::spawn(move || {
            let mut got = [0u8; 5];
            reader.read_exact(&mut got).unwrap();
            got
        });
        thread::sleep(std::time::Duration::from_millis(100));
        writer.write_all(b"ping!").unwrap();
        assert_eq!(&r.join().unwrap(), b"ping!");
        server.join().unwrap();
    }

    #[test]
    fn second_bind_fails_while_first_alive() {
        let name = unique("dup");
        let _first = Listener::bind(&name).unwrap();
        assert!(Listener::bind(&name).is_err());
    }

    #[test]
    fn frames_over_transport() {
        use crate::codec::{read_frame, write_frame};
        use crate::msg::{ClientMsg, HostMsg, PROTOCOL_VERSION};
        let name = unique("frames");
        let listener = Listener::bind(&name).unwrap();
        let server = thread::spawn(move || {
            let mut conn = listener.accept().unwrap();
            let m: ClientMsg = read_frame(&mut conn).unwrap().unwrap();
            assert!(matches!(m, ClientMsg::Hello { .. }));
            write_frame(
                &mut conn,
                &HostMsg::Hello {
                    version: PROTOCOL_VERSION,
                    host_pid: 1,
                    features: Vec::new(),
                },
            )
            .unwrap();
        });
        let mut c = Connection::connect(&name).unwrap();
        write_frame(
            &mut c,
            &ClientMsg::Hello {
                version: PROTOCOL_VERSION,
                client: "t".into(),
            },
        )
        .unwrap();
        let h: HostMsg = read_frame(&mut c).unwrap().unwrap();
        assert!(matches!(h, HostMsg::Hello { host_pid: 1, .. }));
        server.join().unwrap();
    }

    /// Fills the peer's pipe/socket buffers until the write blocks, from a helper thread.
    /// Returns once the helper is (very likely) blocked.
    fn spawn_blocked_writer(mut w: Connection) -> thread::JoinHandle<std::io::Result<()>> {
        let h = thread::spawn(move || {
            let chunk = vec![0u8; 64 * 1024];
            loop {
                w.write_all(&chunk)?;
            }
        });
        thread::sleep(std::time::Duration::from_millis(500));
        h
    }

    #[test]
    fn shutdown_unblocks_a_stuck_write_and_a_blocked_read() {
        let name = unique("shutdown");
        let listener = Listener::bind(&name).unwrap();
        // The peer connects but never reads nor writes: our writes fill up and block.
        let peer = Connection::connect(&name).unwrap();
        let conn = listener.accept().unwrap();
        let writer = conn.try_clone().unwrap();
        let mut reader = conn.try_clone().unwrap();
        let w = spawn_blocked_writer(writer);
        let r = thread::spawn(move || {
            let mut buf = [0u8; 16];
            reader.read(&mut buf)
        });
        assert!(!w.is_finished(), "the write should be blocked");
        assert!(!r.is_finished(), "the read should be blocked");

        let t = std::time::Instant::now();
        conn.shutdown().unwrap();
        assert!(w.join().unwrap().is_err(), "blocked write must fail");
        assert!(matches!(r.join().unwrap(), Ok(0) | Err(_)));
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        // Idempotent, and later I/O fails or reports EOF instead of blocking.
        conn.shutdown().unwrap();
        drop(peer);
    }

    #[test]
    fn shutdown_ends_the_stream_for_the_peer() {
        let name = unique("shutdown-peer");
        let listener = Listener::bind(&name).unwrap();
        let mut peer = Connection::connect(&name).unwrap();
        let conn = listener.accept().unwrap();
        conn.shutdown().unwrap();
        let mut buf = [0u8; 8];
        // EOF or a broken-pipe style error, never a hang.
        assert!(matches!(peer.read(&mut buf), Ok(0) | Err(_)));
    }
}
