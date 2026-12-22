//! Terminal engine boundary.
//!
//! Responsibility: the [`TerminalEngine`] trait, the seam over `alacritty_terminal` (ADR-003) so
//! the rest of MENEL never depends on the VT parser directly, plus [`signals::Scanner`], a pure
//! stream scanner for the notification (OSC 9 / OSC 777) and working-directory (OSC 7 / OSC 9;9)
//! sequences Alacritty ignores.
//!
//! `menel-host` keeps one engine per session. On attach or reattach it sends
//! [`TerminalEngine::snapshot_vt`] (a byte stream that redraws the current screen) followed by
//! live output, like tmux.
//!
//! OS-specific code: NOT allowed (ADR-006). This crate is OS-agnostic.
#![forbid(unsafe_code)]

mod alacritty;
pub mod grid;
mod links;
mod null;
pub mod signals;

pub use alacritty::{AlacrittyEngine, CELL_SIZE_PX, DEFAULT_SCROLLBACK};
/// Upper bound of matches returned by [`TerminalEngine::search`].
pub const MAX_SEARCH_MATCHES: usize = 10_000;

/// One match of [`TerminalEngine::search`]: its first and last cell as `(column, absolute line)`,
/// in the coordinates of [`TerminalEngine::text_range`]. Both ends are included; `end` may be on
/// a later line when the match crosses a soft wrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SearchMatch {
    pub start: (u16, i64),
    pub end: (u16, i64),
}

/// Upper bound of lines read by [`TerminalEngine::text_range`].
pub const MAX_TEXT_RANGE_LINES: usize = 100_000;

/// Largest text accepted from an OSC 52 copy, in bytes once decoded; larger copies are dropped.
pub const MAX_CLIPBOARD_BYTES: usize = 1 << 20;

/// A link found by [`TerminalEngine::link_at`]: its target and its first and last cell, both
/// included, as `(column, absolute line)` like [`SearchMatch`]. `end` may be on a later line
/// when the link crosses a soft wrap.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Link {
    pub uri: String,
    pub start: (u16, i64),
    pub end: (u16, i64),
}

pub use grid::{CellFlags, CursorShape, CursorView, GridSnapshot, Modes, RenderCell, Rgb, Theme};
pub use null::NullEngine;

/// A typed terminal event surfaced by the engine without altering the byte stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    /// The window title changed (OSC 0 / OSC 2).
    Title(String),
    /// The window title was reset to the default.
    ResetTitle,
    /// The terminal bell rang (BEL, 0x07).
    Bell,
    /// Bytes the terminal must write back to the PTY in answer to a query from the program
    /// (device attributes, cursor position report, OSC 10/11/4 colour queries, `CSI 14/18 t`
    /// size queries). The engine only reports them; it never writes. See [`TerminalEngine`] for
    /// the host policy.
    Reply(Vec<u8>),
    /// The program asked to copy this text to the clipboard (OSC 52, clipboard or primary
    /// selection). Copies over [`MAX_CLIPBOARD_BYTES`] are dropped. Requests to read the
    /// clipboard are never answered: a program must not see what the user copied elsewhere.
    ClipboardStore(String),
    /// The shell reported its working directory (OSC 7 or OSC 9;9), as a path in the session's
    /// own system (a Linux path for WSL). Reported on every report, changed or not; see
    /// [`signals::Signal::WorkingDir`] for the accepted forms.
    WorkingDir(String),
}

/// A terminal emulation engine: consumes PTY output and exposes the resulting screen.
///
/// Scrollback is kept by the engine but is not part of any snapshot.
///
/// # Replies to terminal queries
///
/// Programs query the terminal (DA, DSR/CPR, colours, text-area size) and may stall until they get
/// an answer. The engine reports the answers as [`EngineEvent::Reply`] and never writes anything.
/// Host policy: write the replies to the PTY **only while no client with a real terminal is
/// attached**; an attached client's own terminal answers the queries it receives through the
/// stream, so the host discards the replies then (answering twice would corrupt the input).
/// Colour queries answer with the colour set by the program (OSC 4/10/11) or a built-in default
/// palette; size queries assume a fixed cell of 8x16 pixels.
pub trait TerminalEngine {
    /// Feeds raw bytes produced by the child process.
    fn feed(&mut self, bytes: &[u8]);

    /// Resizes the screen to `cols` x `rows`.
    fn resize(&mut self, cols: u16, rows: u16);

    /// Current `(cols, rows)`.
    fn size(&self) -> (u16, u16);

    /// Visible rows as text, one string per row, trailing spaces trimmed.
    fn snapshot_text(&self) -> Vec<String>;

    /// The last `max` rows of the scrollback and the live screen, oldest first, ending at the
    /// bottom row of the screen whatever the view's scroll position. One string per row (soft
    /// wraps are not joined), trailing spaces trimmed, tabs as spaces. Fewer than `max` when
    /// there are not that many rows. The alternate screen has no scrollback.
    fn tail_text(&self, max: usize) -> Vec<String>;

    /// VT bytes that, fed into a fresh engine of the same size, reproduce the visible screen
    /// (including cell attributes, cursor and alternate-screen state). Scrollback is not included.
    fn snapshot_vt(&self) -> Vec<u8>;

    /// Last window title set by the program, if any.
    fn title(&self) -> Option<String>;

    /// Whether the alternate screen is active.
    fn alt_screen(&self) -> bool;

    /// Cursor position as zero-based `(col, row)` on the visible screen.
    fn cursor(&self) -> (u16, u16);

    /// Takes the events collected since the last call, in order.
    fn drain_events(&mut self) -> Vec<EngineEvent>;

    /// The shown rows (screen, or scrollback when scrolled up) resolved with `theme`.
    fn grid(&self, theme: &Theme) -> GridSnapshot;

    /// Text of the cells from `start` to `end`, both included, as `(column, absolute line)`.
    ///
    /// Absolute lines match the UI's selection coordinates: line 0 is the first row of the live
    /// screen, scrollback lines are negative (`line = row - display_offset` for a shown row).
    /// The ends may come in any order. Columns are clamped to the screen width. Lines outside the
    /// scrollback and the screen are skipped. Spacer cells of wide characters are omitted,
    /// zero-width characters are kept, and trailing spaces of each line are trimmed. Lines are
    /// joined with `\n`, except a soft-wrapped line (the program's text continued on the next
    /// row), which is joined to the next one directly and not trimmed. At most
    /// [`MAX_TEXT_RANGE_LINES`] lines are read from `start`.
    fn text_range(&self, start: (u16, i64), end: (u16, i64)) -> String;

    /// Every occurrence of `query` in the scrollback and the screen, oldest first.
    ///
    /// Plain text, no regex. Case-insensitive unless `query` has an uppercase letter (smart
    /// case). Soft-wrapped rows are searched as one line, so a match can cross rows; hard line
    /// ends are never crossed. Matches do not overlap. An empty query finds nothing. When there
    /// are more than [`MAX_SEARCH_MATCHES`], the newest ones (nearest the screen bottom) are kept.
    fn search(&self, query: &str) -> Vec<SearchMatch>;

    /// The link covering cell `at` (`(column, absolute line)`, as in [`Self::text_range`]).
    ///
    /// An OSC 8 hyperlink on the cell wins; its range is the run of adjacent cells with the same
    /// hyperlink, following soft wraps. Otherwise an `http://` or `https://` URL is looked for in
    /// the cell's line, soft-wrapped rows joined. A URL ends before whitespace, a control
    /// character or one of `<>"'` and the backtick; trailing `.,;:!?` and closing brackets
    /// without a matching opening one inside the URL are left out. `None` for a cell outside the
    /// scrollback and the screen. The URI is not checked: callers decide which schemes they open.
    fn link_at(&self, at: (u16, i64)) -> Option<Link>;

    /// Scrolls the view: positive = up into the scrollback, negative = down. Clamped.
    fn scroll_display(&mut self, delta: i32);

    /// Returns the view to the live screen (display offset 0).
    fn scroll_to_bottom(&mut self);

    /// Modes that change input encoding.
    fn modes(&self) -> Modes;

    /// True when the shown content may have changed since the last call (feed, resize or
    /// scroll); resets the flag.
    fn take_dirty(&mut self) -> bool;
}
