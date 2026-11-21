//! Host/UI IPC protocol and transports.
//!
//! Responsibility: the messages exchanged between the session host and its clients (UI, CLI).
//! Transports land in M3: named pipes on Windows, Unix domain sockets elsewhere.
//!
//! OS-specific code: ALLOWED here (ADR-006), confined to the [`transport`] module.

pub mod transport;

/// Identifier of a terminal session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);

/// Terminal size in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
}

/// Event emitted by the host for a session.
///
/// Every output chunk carries a sequence number so clients can detect gaps (see
/// [`is_contiguous`]) and resynchronise instead of silently rendering corrupt state.
// DRAFT(M3): variants and payloads will be shaped by the host/UI spike.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// The session was created.
    Created,
    /// A chunk of raw PTY output.
    Output {
        /// Monotonic sequence number of this chunk.
        seq: u64,
        /// Raw bytes read from the PTY.
        bytes: Vec<u8>,
    },
    /// The session was resized.
    Resized(Size),
    /// Metrics were updated (payload defined in M4).
    Metrics,
    /// The session's process exited.
    Exited {
        /// Exit code, if the platform reported one.
        code: Option<i32>,
    },
}

/// Returns true if `next` directly follows `prev` in the output sequence.
pub fn is_contiguous(prev: u64, next: u64) -> bool {
    prev.checked_add(1) == Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contiguous_sequences() {
        assert!(is_contiguous(0, 1));
        assert!(is_contiguous(41, 42));
    }

    #[test]
    fn detects_gaps_duplicates_and_overflow() {
        assert!(!is_contiguous(1, 3));
        assert!(!is_contiguous(5, 5));
        assert!(!is_contiguous(5, 4));
        assert!(!is_contiguous(u64::MAX, 0));
    }

    #[test]
    fn output_event_carries_seq() {
        let e = SessionEvent::Output {
            seq: 7,
            bytes: vec![1],
        };
        assert!(matches!(e, SessionEvent::Output { seq: 7, .. }));
    }
}
