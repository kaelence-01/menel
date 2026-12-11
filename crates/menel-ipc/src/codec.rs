//! Frame codec: `u32` little-endian length followed by a postcard payload.

use std::io::{self, Read, Write};

use serde::{Serialize, de::DeserializeOwned};

/// Largest accepted payload length (16 MiB), enforced when reading and when writing.
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// Serialises `msg` and writes it as one frame, then flushes.
///
/// Fails with `InvalidData` if the encoded payload exceeds [`MAX_FRAME`]; nothing is written then.
pub fn write_frame<W: Write, T: Serialize>(w: &mut W, msg: &T) -> io::Result<()> {
    let payload = postcard::to_stdvec(msg).map_err(|e| invalid(format!("encode: {e}")))?;
    if payload.len() > MAX_FRAME {
        return Err(invalid(format!(
            "frame of {} bytes exceeds MAX_FRAME",
            payload.len()
        )));
    }
    // Single write so concurrent writers sharing a lock never interleave header and body.
    let mut buf = Vec::with_capacity(4 + payload.len());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(&payload);
    w.write_all(&buf)?;
    w.flush()
}

/// Reads the next frame's payload. `Ok(None)` is a clean EOF at a frame boundary.
fn read_payload<R: Read>(r: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut hdr = [0u8; 4];
    let mut got = 0;
    while got < hdr.len() {
        match r.read(&mut hdr[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let len = u32::from_le_bytes(hdr) as usize;
    if len > MAX_FRAME {
        return Err(invalid(format!("frame of {len} bytes exceeds MAX_FRAME")));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    Ok(Some(payload))
}

/// Reads one frame and deserialises it, strictly.
///
/// Returns `Ok(None)` on a clean EOF at a frame boundary, `UnexpectedEof` if the stream ends
/// inside a frame, and `InvalidData` for an oversize length or an undecodable payload.
///
/// Use it for handshakes (`Hello`), where a message that does not decode means the peers do not
/// speak the same protocol. Steady-state loops use [`read_message`].
pub fn read_frame<R: Read, T: DeserializeOwned>(r: &mut R) -> io::Result<Option<T>> {
    match read_payload(r)? {
        None => Ok(None),
        Some(payload) => postcard::from_bytes(&payload)
            .map(Some)
            .map_err(|e| invalid(format!("decode: {e}"))),
    }
}

/// Result of [`read_message`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame<T> {
    /// A decoded message.
    Msg(T),
    /// A whole frame whose payload does not decode, such as a variant added by a newer peer
    /// (ADR-0014). It was consumed, so the stream is aligned on the next frame.
    Unknown,
}

/// Like [`read_frame`], but a payload that does not decode gives [`Frame::Unknown`] instead of
/// an error, so a connection survives messages from a newer peer.
///
/// I/O errors, a truncated frame and an oversize length still fail. Use it in steady-state
/// loops, after the handshake.
pub fn read_message<R: Read, T: DeserializeOwned>(r: &mut R) -> io::Result<Option<Frame<T>>> {
    Ok(
        read_payload(r)?.map(|payload| match postcard::from_bytes(&payload) {
            Ok(msg) => Frame::Msg(msg),
            Err(_) => Frame::Unknown,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msg::{ClientMsg, HostMsg, Size};

    struct OneByte<R>(R);
    impl<R: Read> Read for OneByte<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(1);
            self.0.read(&mut buf[..n])
        }
    }

    #[test]
    fn round_trip() {
        let mut buf = Vec::new();
        let a = ClientMsg::Resize {
            session: crate::msg::SessionId(3),
            size: Size { cols: 80, rows: 24 },
        };
        let b = ClientMsg::Input {
            session: crate::msg::SessionId(3),
            bytes: vec![0, 1, 255],
        };
        write_frame(&mut buf, &a).unwrap();
        write_frame(&mut buf, &b).unwrap();
        let mut r = &buf[..];
        assert_eq!(read_frame::<_, ClientMsg>(&mut r).unwrap(), Some(a));
        assert_eq!(read_frame::<_, ClientMsg>(&mut r).unwrap(), Some(b));
        assert_eq!(read_frame::<_, ClientMsg>(&mut r).unwrap(), None);
    }

    #[test]
    fn partial_reads() {
        let mut buf = Vec::new();
        let m = HostMsg::Output {
            session: crate::msg::SessionId(1),
            seq: 9,
            bytes: vec![7; 1000],
        };
        write_frame(&mut buf, &m).unwrap();
        let mut r = OneByte(&buf[..]);
        assert_eq!(read_frame::<_, HostMsg>(&mut r).unwrap(), Some(m));
        assert_eq!(read_frame::<_, HostMsg>(&mut r).unwrap(), None);
    }

    #[test]
    fn oversize_read_rejected() {
        let hdr = ((MAX_FRAME + 1) as u32).to_le_bytes();
        let err = read_frame::<_, ClientMsg>(&mut &hdr[..]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn oversize_write_rejected() {
        let mut buf = Vec::new();
        let m = ClientMsg::Input {
            session: crate::msg::SessionId(1),
            bytes: vec![0; MAX_FRAME + 1],
        };
        let err = write_frame(&mut buf, &m).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(buf.is_empty());
    }

    #[test]
    fn truncated_frames() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &ClientMsg::Shutdown).unwrap();
        // Truncated header.
        let err = read_frame::<_, ClientMsg>(&mut &buf[..2]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        // Truncated payload.
        let err = read_frame::<_, ClientMsg>(&mut &buf[..buf.len() - 1]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn garbage_payload_is_invalid_data() {
        let buf = [1, 0, 0, 0, 0xff];
        let err = read_frame::<_, ClientMsg>(&mut &buf[..]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn unknown_variant_is_skipped() {
        // Variant index 100 does not exist in `ClientMsg`.
        let mut buf = vec![2, 0, 0, 0, 100, 0];
        write_frame(&mut buf, &ClientMsg::List).unwrap();
        let mut r = &buf[..];
        assert_eq!(
            read_message::<_, ClientMsg>(&mut r).unwrap(),
            Some(Frame::Unknown)
        );
        assert_eq!(
            read_message::<_, ClientMsg>(&mut r).unwrap(),
            Some(Frame::Msg(ClientMsg::List))
        );
        assert_eq!(read_message::<_, ClientMsg>(&mut r).unwrap(), None);
    }

    #[test]
    fn read_message_still_fails_on_truncation_and_oversize() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &ClientMsg::Shutdown).unwrap();
        let err = read_message::<_, ClientMsg>(&mut &buf[..2]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        let err = read_message::<_, ClientMsg>(&mut &buf[..buf.len() - 1]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        let hdr = ((MAX_FRAME + 1) as u32).to_le_bytes();
        let err = read_message::<_, ClientMsg>(&mut &hdr[..]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
