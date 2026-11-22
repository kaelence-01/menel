//! Client side of the control channel: a library for the spike harness and a small CLI.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpStream};
use std::os::fd::AsFd;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use rustix::termios::{OptionalActions, isatty, tcgetattr, tcgetwinsize, tcsetattr};

use crate::frame::{Frame, MAX_CHUNK, VERSION, read_frame, write_frame};

/// A connection to a `menel-guest` server. Frames from the server arrive on [`Client::rx`].
pub struct Client {
    stream: TcpStream,
    /// Frames received from the server, in order. Closes when the connection ends.
    pub rx: Receiver<Frame>,
}

impl Client {
    /// Connects to `127.0.0.1:port` and checks the server's `Hello`.
    pub fn connect(port: u16) -> io::Result<Self> {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        stream.set_nodelay(true)?;
        let mut reader = stream.try_clone()?;
        match read_frame(&mut reader)? {
            Some(Frame::Hello { version }) if version == VERSION => {}
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("bad greeting: {other:?}"),
                ));
            }
        }
        let (tx, rx) = channel();
        thread::spawn(move || {
            while let Ok(Some(frame)) = read_frame(&mut reader) {
                if tx.send(frame).is_err() {
                    break;
                }
            }
        });
        Ok(Self { stream, rx })
    }

    /// Sends one frame.
    pub fn send(&self, frame: &Frame) -> io::Result<()> {
        write_frame(&mut &self.stream, frame)
    }

    /// Starts a session.
    pub fn spawn(&self, id: u32, cols: u16, rows: u16, argv: &[&str]) -> io::Result<()> {
        self.send(&Frame::Spawn {
            id,
            cols,
            rows,
            argv: argv.iter().map(|s| s.to_string()).collect(),
        })
    }

    /// Sends input bytes, split into protocol-sized frames.
    pub fn input(&self, id: u32, bytes: &[u8]) -> io::Result<()> {
        for part in bytes.chunks(MAX_CHUNK) {
            self.send(&Frame::Input {
                id,
                bytes: part.to_vec(),
            })?;
        }
        Ok(())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // Closing the connection makes the server kill this client's sessions.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// Puts the terminal on `fd` in raw mode and restores it on drop.
struct RawMode<Fd: AsFd> {
    fd: Fd,
    saved: rustix::termios::Termios,
}

impl<Fd: AsFd> RawMode<Fd> {
    fn enter(fd: Fd) -> io::Result<Self> {
        let saved = tcgetattr(&fd)?;
        let mut raw = saved.clone();
        raw.make_raw();
        tcsetattr(&fd, OptionalActions::Now, &raw)?;
        Ok(Self { fd, saved })
    }
}

impl<Fd: AsFd> Drop for RawMode<Fd> {
    fn drop(&mut self) {
        let _ = tcsetattr(&self.fd, OptionalActions::Now, &self.saved);
    }
}

/// `menel-guest client`: runs `argv` in one remote session, wired to this terminal.
/// Returns the session's exit code.
pub fn run_cli(port: u16, argv: &[String]) -> io::Result<i32> {
    let client = Client::connect(port)?;
    let (cols, rows) = tcgetwinsize(io::stdout())
        .map(|w| (w.ws_col, w.ws_row))
        .ok()
        .filter(|&(c, r)| c > 0 && r > 0)
        .unwrap_or((80, 24));
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    client.spawn(1, cols, rows, &refs)?;

    let _raw = if isatty(io::stdin()) {
        RawMode::enter(io::stdin()).ok()
    } else {
        None
    };

    let mut tx = client.stream.try_clone()?;
    thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut buf = [0u8; 4096];
        while let Ok(n) = stdin.read(&mut buf) {
            let frame = Frame::Input {
                id: 1,
                bytes: buf[..n].to_vec(),
            };
            if n == 0 || write_frame(&mut tx, &frame).is_err() {
                break;
            }
        }
    });

    let mut stdout = io::stdout().lock();
    loop {
        match client.rx.recv_timeout(Duration::from_secs(3600)) {
            Ok(Frame::Output { bytes, .. }) => {
                stdout.write_all(&bytes)?;
                stdout.flush()?;
            }
            Ok(Frame::Exited { code, .. }) => return Ok(code),
            Ok(_) => {}
            Err(_) => return Err(io::Error::other("connection closed")),
        }
    }
}
