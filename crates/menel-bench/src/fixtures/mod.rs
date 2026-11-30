//! Deterministic output fixtures.
//!
//! Every unit of output embeds a zero-padded sequence number (`"{seq:010} "` at the start of a
//! line or of the status row), so loss and reordering can be detected later with
//! [`crate::parse_seq`] and [`crate::find_gaps`] after [`crate::strip_ansi`].
//!
//! Modes:
//! - plain: unstyled lines from [`crate::fixture_line`] (scenario B1).
//! - ansi: [`ansi_line`], the same text as plain but in SGR-styled segments (B2, parser cost).
//! - tui: [`tui_frame`], full-screen redraws between [`TUI_ENTER`] and [`TUI_LEAVE`] (B2,
//!   renderer cost).
//! - burst: [`write_bursts`], groups of lines separated by pauses (B8, recovery and bursts).
//!
//! [`Pacer`] throttles any mode to a target rate.

pub mod ansi;
pub mod burst;
pub mod pace;
pub mod tui;

pub use ansi::ansi_line;
pub use burst::write_bursts;
pub use pace::Pacer;
pub use tui::{TUI_ENTER, TUI_LEAVE, tui_frame};
