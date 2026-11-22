//! Wire format between the Windows host and `menel-guest`.
//!
//! Every frame is `u32 len (LE) | u8 kind | payload`, where `len` counts the kind byte plus the
//! payload. All integers are little-endian. Encoding and decoding are pure functions.

use std::fmt;
use std::io::{self, Read, Write};

/// Protocol version announced in [`Frame::Hello`].
pub const VERSION: u32 = 1;

/// Largest accepted `len` field (kind byte + payload). Guards against hostile or corrupt input.
pub const MAX_FRAME_LEN: usize = 1 << 20;

/// Largest `Output`/`Input` byte chunk a sender should put in one frame.
pub const MAX_CHUNK: usize = 64 * 1024;

const K_HELLO: u8 = 1;
const K_SPAWN: u8 = 2;
const K_INPUT: u8 = 3;
const K_RESIZE: u8 = 4;
const K_KILL: u8 = 5;
const K_OUTPUT: u8 = 6;
const K_EXITED: u8 = 7;
const K_METRICS: u8 = 8;

/// One protocol message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// First frame sent by the server on every connection.
    Hello {
        /// Protocol version of the sender.
        version: u32,
    },
    /// Host to guest: start a session running `argv` on a new PTY.
    Spawn {
        /// Host-chosen session id, unique per connection.
        id: u32,
        /// Initial terminal width.
        cols: u16,
        /// Initial terminal height.
        rows: u16,
        /// Program and arguments.
        argv: Vec<String>,
    },
    /// Host to guest: bytes for the session's PTY master.
    Input {
        /// Session id.
        id: u32,
        /// Raw bytes.
        bytes: Vec<u8>,
    },
    /// Host to guest: new terminal size.
    Resize {
        /// Session id.
        id: u32,
        /// Terminal width.
        cols: u16,
        /// Terminal height.
        rows: u16,
    },
    /// Host to guest: terminate the session's process group.
    Kill {
        /// Session id.
        id: u32,
    },
    /// Guest to host: a chunk of PTY output.
    Output {
        /// Session id.
        id: u32,
        /// Per-session chunk counter starting at 0; a jump means lost data.
        seq: u64,
        /// Raw bytes.
        bytes: Vec<u8>,
    },
    /// Guest to host: the session's process ended (no more `Output` follows).
    Exited {
        /// Session id.
        id: u32,
        /// Exit code, or `128 + signal` when killed by a signal, or 127 if the spawn failed.
        code: i32,
    },
    /// Guest to host: resource usage of the session's process tree, sent every second.
    Metrics {
        /// Session id.
        id: u32,
        /// Accumulated CPU time (user + system) of the live processes in the tree.
        cpu_ms: u64,
        /// Resident set size of the tree in bytes.
        rss_bytes: u64,
        /// Number of processes in the tree.
        procs: u32,
        /// Bytes the tree read from storage (`/proc/<pid>/io` `read_bytes`).
        io_read_bytes: u64,
        /// Bytes the tree wrote to storage (`/proc/<pid>/io` `write_bytes`).
        io_write_bytes: u64,
    },
}

/// Why a frame could not be encoded or decoded.
#[derive(Debug, PartialEq, Eq)]
pub enum FrameError {
    /// `len` exceeds [`MAX_FRAME_LEN`] (or the payload to encode would).
    Oversize(usize),
    /// `len` was zero, so there is no kind byte.
    Empty,
    /// Unknown kind byte.
    UnknownKind(u8),
    /// The payload ended before all fields were read.
    Truncated,
    /// The payload had bytes left after all fields were read.
    Trailing,
    /// An `argv` entry was not valid UTF-8.
    BadUtf8,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Oversize(n) => write!(f, "frame of {n} bytes exceeds {MAX_FRAME_LEN}"),
            Self::Empty => write!(f, "frame without kind byte"),
            Self::UnknownKind(k) => write!(f, "unknown frame kind {k}"),
            Self::Truncated => write!(f, "truncated frame payload"),
            Self::Trailing => write!(f, "trailing bytes in frame payload"),
            Self::BadUtf8 => write!(f, "argv entry is not UTF-8"),
        }
    }
}

impl std::error::Error for FrameError {}

impl From<FrameError> for io::Error {
    fn from(e: FrameError) -> Self {
        io::Error::new(io::ErrorKind::InvalidData, e)
    }
}

impl Frame {
    /// Appends the encoded frame (length prefix included) to `out`.
    pub fn encode(&self, out: &mut Vec<u8>) -> Result<(), FrameError> {
        let start = out.len();
        out.extend_from_slice(&[0; 4]);
        match self {
            Self::Hello { version } => {
                out.push(K_HELLO);
                out.extend_from_slice(&version.to_le_bytes());
            }
            Self::Spawn {
                id,
                cols,
                rows,
                argv,
            } => {
                out.push(K_SPAWN);
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&cols.to_le_bytes());
                out.extend_from_slice(&rows.to_le_bytes());
                out.extend_from_slice(&(argv.len() as u16).to_le_bytes());
                for a in argv {
                    out.extend_from_slice(&(a.len() as u32).to_le_bytes());
                    out.extend_from_slice(a.as_bytes());
                }
            }
            Self::Input { id, bytes } => {
                out.push(K_INPUT);
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(bytes);
            }
            Self::Resize { id, cols, rows } => {
                out.push(K_RESIZE);
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&cols.to_le_bytes());
                out.extend_from_slice(&rows.to_le_bytes());
            }
            Self::Kill { id } => {
                out.push(K_KILL);
                out.extend_from_slice(&id.to_le_bytes());
            }
            Self::Output { id, seq, bytes } => {
                out.push(K_OUTPUT);
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&seq.to_le_bytes());
                out.extend_from_slice(bytes);
            }
            Self::Exited { id, code } => {
                out.push(K_EXITED);
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&code.to_le_bytes());
            }
            Self::Metrics {
                id,
                cpu_ms,
                rss_bytes,
                procs,
                io_read_bytes,
                io_write_bytes,
            } => {
                out.push(K_METRICS);
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&cpu_ms.to_le_bytes());
                out.extend_from_slice(&rss_bytes.to_le_bytes());
                out.extend_from_slice(&procs.to_le_bytes());
                out.extend_from_slice(&io_read_bytes.to_le_bytes());
                out.extend_from_slice(&io_write_bytes.to_le_bytes());
            }
        }
        let len = out.len() - start - 4;
        if len > MAX_FRAME_LEN {
            out.truncate(start);
            return Err(FrameError::Oversize(len));
        }
        out[start..start + 4].copy_from_slice(&(len as u32).to_le_bytes());
        Ok(())
    }

    /// Decodes one frame from the start of `buf`.
    ///
    /// Returns `Ok(None)` when `buf` holds only part of a frame, otherwise the frame and the
    /// number of bytes it consumed. An oversize length is rejected as soon as the header is
    /// readable, before any payload is buffered.
    #[cfg_attr(not(test), allow(dead_code))] // buffered decoding is the host-side API
    pub fn decode(buf: &[u8]) -> Result<Option<(Self, usize)>, FrameError> {
        let Some(header) = buf.first_chunk::<4>() else {
            return Ok(None);
        };
        let len = u32::from_le_bytes(*header) as usize;
        check_len(len)?;
        if buf.len() < 4 + len {
            return Ok(None);
        }
        Ok(Some((Self::decode_body(&buf[4..4 + len])?, 4 + len)))
    }

    /// Decodes `kind | payload` (the bytes after the length prefix).
    pub fn decode_body(body: &[u8]) -> Result<Self, FrameError> {
        let (&kind, payload) = body.split_first().ok_or(FrameError::Empty)?;
        let mut c = Cursor(payload);
        let frame = match kind {
            K_HELLO => Self::Hello { version: c.u32()? },
            K_SPAWN => {
                let id = c.u32()?;
                let cols = c.u16()?;
                let rows = c.u16()?;
                let argc = c.u16()?;
                let mut argv = Vec::with_capacity(argc.into());
                for _ in 0..argc {
                    let n = c.u32()? as usize;
                    let s = std::str::from_utf8(c.take(n)?).map_err(|_| FrameError::BadUtf8)?;
                    argv.push(s.to_owned());
                }
                Self::Spawn {
                    id,
                    cols,
                    rows,
                    argv,
                }
            }
            K_INPUT => Self::Input {
                id: c.u32()?,
                bytes: c.rest().to_vec(),
            },
            K_RESIZE => Self::Resize {
                id: c.u32()?,
                cols: c.u16()?,
                rows: c.u16()?,
            },
            K_KILL => Self::Kill { id: c.u32()? },
            K_OUTPUT => Self::Output {
                id: c.u32()?,
                seq: c.u64()?,
                bytes: c.rest().to_vec(),
            },
            K_EXITED => Self::Exited {
                id: c.u32()?,
                code: c.u32()? as i32,
            },
            K_METRICS => Self::Metrics {
                id: c.u32()?,
                cpu_ms: c.u64()?,
                rss_bytes: c.u64()?,
                procs: c.u32()?,
                io_read_bytes: c.u64()?,
                io_write_bytes: c.u64()?,
            },
            other => return Err(FrameError::UnknownKind(other)),
        };
        if !c.0.is_empty() {
            return Err(FrameError::Trailing);
        }
        Ok(frame)
    }
}

fn check_len(len: usize) -> Result<(), FrameError> {
    match len {
        0 => Err(FrameError::Empty),
        n if n > MAX_FRAME_LEN => Err(FrameError::Oversize(n)),
        _ => Ok(()),
    }
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FrameError> {
        if self.0.len() < n {
            return Err(FrameError::Truncated);
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }

    fn u16(&mut self) -> Result<u16, FrameError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32, FrameError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, FrameError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }
}

/// Reads one frame from a stream. `Ok(None)` means a clean EOF between frames.
pub fn read_frame<R: Read>(r: &mut R) -> io::Result<Option<Frame>> {
    let mut header = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match r.read(&mut header[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let len = u32::from_le_bytes(header) as usize;
    check_len(len)?;
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok(Some(Frame::decode_body(&body)?))
}

/// Encodes `frame` and writes it with a single `write_all`.
pub fn write_frame<W: Write>(w: &mut W, frame: &Frame) -> io::Result<()> {
    let mut buf = Vec::new();
    frame.encode(&mut buf)?;
    w.write_all(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<Frame> {
        vec![
            Frame::Hello { version: VERSION },
            Frame::Spawn {
                id: 7,
                cols: 80,
                rows: 24,
                argv: vec!["bash".into(), "--norc".into(), "-c".into(), "echo é".into()],
            },
            Frame::Spawn {
                id: 0,
                cols: 1,
                rows: 1,
                argv: vec![],
            },
            Frame::Input {
                id: 1,
                bytes: vec![0, 3, 255],
            },
            Frame::Input {
                id: 1,
                bytes: vec![],
            },
            Frame::Resize {
                id: 2,
                cols: 132,
                rows: 40,
            },
            Frame::Kill { id: 9 },
            Frame::Output {
                id: 3,
                seq: u64::MAX,
                bytes: b"hello\r\n".to_vec(),
            },
            Frame::Exited { id: 4, code: -1 },
            Frame::Exited { id: 4, code: 130 },
            Frame::Metrics {
                id: 5,
                cpu_ms: 1234,
                rss_bytes: 1 << 30,
                procs: 3,
                io_read_bytes: 11,
                io_write_bytes: 22,
            },
        ]
    }

    #[test]
    fn round_trip() {
        for f in samples() {
            let mut buf = Vec::new();
            f.encode(&mut buf).unwrap();
            let (back, used) = Frame::decode(&buf).unwrap().unwrap();
            assert_eq!(back, f);
            assert_eq!(used, buf.len());
        }
    }

    #[test]
    fn hello_layout_is_stable() {
        let mut buf = Vec::new();
        Frame::Hello { version: 1 }.encode(&mut buf).unwrap();
        assert_eq!(buf, [5, 0, 0, 0, 1, 1, 0, 0, 0]);
    }

    #[test]
    fn partial_frames_need_more_bytes() {
        for f in samples() {
            let mut buf = Vec::new();
            f.encode(&mut buf).unwrap();
            for cut in 0..buf.len() {
                assert_eq!(Frame::decode(&buf[..cut]), Ok(None), "cut {cut} of {f:?}");
            }
        }
    }

    #[test]
    fn two_frames_back_to_back() {
        let mut buf = Vec::new();
        Frame::Kill { id: 1 }.encode(&mut buf).unwrap();
        Frame::Kill { id: 2 }.encode(&mut buf).unwrap();
        let (a, n) = Frame::decode(&buf).unwrap().unwrap();
        let (b, m) = Frame::decode(&buf[n..]).unwrap().unwrap();
        assert_eq!((a, b), (Frame::Kill { id: 1 }, Frame::Kill { id: 2 }));
        assert_eq!(n + m, buf.len());
    }

    #[test]
    fn oversize_is_rejected_from_the_header_alone() {
        let header = ((MAX_FRAME_LEN + 1) as u32).to_le_bytes();
        assert_eq!(
            Frame::decode(&header),
            Err(FrameError::Oversize(MAX_FRAME_LEN + 1))
        );
        let mut r = &header[..];
        assert!(read_frame(&mut r).is_err());
        let mut out = vec![1];
        let big = Frame::Input {
            id: 0,
            bytes: vec![0; MAX_FRAME_LEN],
        };
        assert!(matches!(big.encode(&mut out), Err(FrameError::Oversize(_))));
        assert_eq!(out, [1], "failed encode must not leave bytes behind");
    }

    #[test]
    fn malformed_bodies() {
        assert_eq!(Frame::decode(&[0, 0, 0, 0]), Err(FrameError::Empty));
        assert_eq!(
            Frame::decode(&[1, 0, 0, 0, 99]),
            Err(FrameError::UnknownKind(99))
        );
        assert_eq!(
            Frame::decode(&[2, 0, 0, 0, K_KILL, 1]),
            Err(FrameError::Truncated)
        );
        assert_eq!(
            Frame::decode(&[6, 0, 0, 0, K_KILL, 1, 0, 0, 0, 9][..10]),
            Err(FrameError::Trailing)
        );
    }

    #[test]
    fn stream_reader_handles_eof_and_split_reads() {
        let mut buf = Vec::new();
        Frame::Hello { version: 1 }.encode(&mut buf).unwrap();
        let mut r = &buf[..];
        assert!(matches!(read_frame(&mut r), Ok(Some(Frame::Hello { .. }))));
        assert!(matches!(read_frame(&mut r), Ok(None)));
        let mut cut = &buf[..6];
        assert!(read_frame(&mut cut).is_err());
    }
}
