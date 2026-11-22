//! Host/UI IPC protocol and transports.
//!
//! Responsibility: the messages exchanged between the session host and its clients (UI, CLI) and
//! between the host and `menel-guest` ([`msg`]), the length-prefixed postcard framing
//! ([`codec`]) and the local same-user transport ([`transport`]).
//!
//! OS-specific code: ALLOWED here (ADR-006), confined to the [`transport`] module.

pub mod codec;
pub mod msg;
pub mod transport;

pub use msg::{PROTOCOL_VERSION, SeqTracker, is_contiguous};
