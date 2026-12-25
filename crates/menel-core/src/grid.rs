//! Renderable view of a terminal screen (ADR-0004).
//!
//! [`GridSnapshot`] is what the UI draws: the visible rows (at the current scroll position) with
//! colours already resolved to RGB through a [`Theme`], the cursor, and nothing from
//! `alacritty_terminal` (ADR-0003). [`Modes`] tells the UI how to encode keys and paste.
//!
//! Contract owned by the TL: the types here are shared by `menel-core`, `menel-render` and `menel`.

/// A 24-bit colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

impl Rgb {
    /// Builds a colour from `0xRRGGBB`.
    pub const fn hex(v: u32) -> Self {
        Self {
            r: (v >> 16) as u8,
            g: (v >> 8) as u8,
            b: v as u8,
        }
    }
}

/// Text attributes of a cell, as bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellFlags(pub u8);

impl CellFlags {
    /// Bold text.
    pub const BOLD: u8 = 1;
    /// Italic text.
    pub const ITALIC: u8 = 1 << 1;
    /// Underlined (any underline style).
    pub const UNDERLINE: u8 = 1 << 2;
    /// Struck through.
    pub const STRIKEOUT: u8 = 1 << 3;
    /// First half of a double-width character: it covers this cell and the next.
    pub const WIDE: u8 = 1 << 4;
    /// Second half of a double-width character: draw its background only.
    pub const SPACER: u8 = 1 << 5;

    /// Whether every bit of `bit` is set.
    pub const fn has(self, bit: u8) -> bool {
        self.0 & bit == bit
    }
}

/// One cell, ready to draw. Inverse, dim and hidden are already applied to `fg`/`bg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RenderCell {
    /// The character (`' '` for blank cells; combining marks are dropped in M4).
    pub ch: char,
    /// Foreground colour.
    pub fg: Rgb,
    /// Background colour.
    pub bg: Rgb,
    /// Attributes.
    pub flags: CellFlags,
}

/// Cursor shape requested by the program (DECSCUSR) or the default block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CursorShape {
    /// Filled block.
    #[default]
    Block,
    /// Underline.
    Underline,
    /// Vertical bar.
    Beam,
}

/// The cursor, when visible on the shown rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CursorView {
    /// Zero-based column.
    pub col: u16,
    /// Zero-based row of the shown rows.
    pub row: u16,
    /// Shape.
    pub shape: CursorShape,
}

/// The shown rows of a terminal: the screen, or part of the scrollback when scrolled up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridSnapshot {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
    /// `rows * cols` cells, row-major (`cells[row * cols + col]`).
    pub cells: Vec<RenderCell>,
    /// The cursor, `None` when hidden (DECTCEM) or scrolled out of view.
    pub cursor: Option<CursorView>,
    /// How many lines the view is scrolled up into the scrollback (0 = following output).
    pub display_offset: usize,
    /// Lines of scrollback available above the screen.
    pub history: usize,
    /// The theme background, for padding around the grid.
    pub background: Rgb,
}

impl GridSnapshot {
    /// The text of row `row` with trailing spaces trimmed (for copy and tests).
    pub fn row_text(&self, row: u16) -> String {
        let start = row as usize * self.cols as usize;
        let line: String = self.cells[start..start + self.cols as usize]
            .iter()
            .filter(|c| !c.flags.has(CellFlags::SPACER))
            .map(|c| c.ch)
            .collect();
        line.trim_end().to_string()
    }
}

/// Terminal modes that change how the UI encodes input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modes {
    /// DECCKM: cursor keys send `ESC O A` instead of `ESC [ A`.
    pub app_cursor: bool,
    /// DECKPAM: the keypad sends application sequences.
    pub app_keypad: bool,
    /// Bracketed paste (2004): wrap pasted text in `ESC [200~` … `ESC [201~`.
    pub bracketed_paste: bool,
    /// The alternate screen is active (full-screen programs).
    pub alt_screen: bool,
    /// Any mouse reporting mode (1000/1002/1003) is on.
    pub mouse_reporting: bool,
    /// Button-event tracking (1002): report motion while a button is held.
    pub mouse_drag: bool,
    /// Any-event tracking (1003): report all motion, buttons held or not.
    pub mouse_motion: bool,
    /// SGR mouse encoding (1006) is on.
    pub sgr_mouse: bool,
    /// Focus in/out reporting (1004) is on.
    pub focus_reporting: bool,
}

/// Colours used to resolve a screen. Indexed colours 16–255 follow xterm's cube and ramp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Theme {
    /// Default foreground.
    pub foreground: Rgb,
    /// Default background.
    pub background: Rgb,
    /// Cursor colour.
    pub cursor: Rgb,
    /// Selection background.
    pub selection: Rgb,
    /// ANSI colours 0–15.
    pub ansi: [Rgb; 16],
}

impl Theme {
    /// MENEL's identity palette (ADR-0009, ADR-0019): the pane's Obsidian surface as background,
    /// Star foreground, Cyan cursor, and ANSI colours tuned to the agent-state colours.
    pub const fn menel() -> Self {
        Self {
            foreground: Rgb::hex(0xE3E3E3),
            background: Rgb::hex(0x303030),
            cursor: Rgb::hex(0x8FBBC0),
            selection: Rgb::hex(0x444444),
            ansi: [
                Rgb::hex(0x383838), // black (Elevated)
                Rgb::hex(0xE8A59E), // red (failed)
                Rgb::hex(0x9DBD8E), // green (done)
                Rgb::hex(0xCFAE74), // yellow (waiting)
                Rgb::hex(0xA6B8D9), // blue
                Rgb::hex(0xC0ADCD), // magenta
                Rgb::hex(0x8FBBC0), // cyan
                Rgb::hex(0xE3E3E3), // white (Star)
                Rgb::hex(0xB2B2B2), // bright black (Dim)
                Rgb::hex(0xF0B8B2), // bright red
                Rgb::hex(0xB5D0A8), // bright green
                Rgb::hex(0xDFC391), // bright yellow
                Rgb::hex(0xBCCAE4), // bright blue
                Rgb::hex(0xD2C2DC), // bright magenta
                Rgb::hex(0xADD1D5), // bright cyan
                Rgb::hex(0xF2F2F2), // bright white
            ],
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::menel()
    }
}
