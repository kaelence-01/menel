//! Conversion of the Alacritty grid into the renderable [`GridSnapshot`] (ADR-0004).

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape as AlacrittyShape, NamedColor};

use crate::grid::{
    CellFlags, CursorShape, CursorView, GridSnapshot, Modes, RenderCell, Rgb as OutRgb, Theme,
};

/// xterm cube levels for indexed colours 16-231.
const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

/// Attenuation applied to dim colours (SGR 2 and the `Dim*` named colours).
fn dim(c: OutRgb) -> OutRgb {
    // 0.66 as 169/256.
    let f = |v: u8| ((u16::from(v) * 169) >> 8) as u8;
    OutRgb {
        r: f(c.r),
        g: f(c.g),
        b: f(c.b),
    }
}

fn from_alacritty(c: alacritty_terminal::vte::ansi::Rgb) -> OutRgb {
    OutRgb {
        r: c.r,
        g: c.g,
        b: c.b,
    }
}

/// Resolves a cell colour to RGB. Colours the program redefined (OSC 4/10/11/12) win over the
/// theme. Bold promotes ANSI 0-7 to 8-15 (as xterm); it only matters for foregrounds, so callers
/// pass empty flags for backgrounds. `DIM`, `INVERSE` and `HIDDEN` are applied by the caller.
pub(super) fn resolve(color: Color, theme: &Theme, term_colors: &Colors, flags: Flags) -> OutRgb {
    let bold = flags.contains(Flags::BOLD);
    let overridden = |i: usize| term_colors[i].map(from_alacritty);
    match color {
        Color::Spec(rgb) => from_alacritty(rgb),
        Color::Indexed(i) => {
            let i = if bold && i < 8 { i + 8 } else { i };
            if let Some(c) = overridden(usize::from(i)) {
                return c;
            }
            match i {
                0..16 => theme.ansi[usize::from(i)],
                16..232 => {
                    let i = usize::from(i - 16);
                    OutRgb {
                        r: LEVELS[i / 36],
                        g: LEVELS[i / 6 % 6],
                        b: LEVELS[i % 6],
                    }
                }
                232..=255 => {
                    let v = 8 + 10 * (i - 232);
                    OutRgb { r: v, g: v, b: v }
                }
            }
        }
        Color::Named(n) => {
            let idx = n as usize;
            let idx = if bold && idx < 8 { idx + 8 } else { idx };
            if let Some(c) = overridden(idx) {
                return c;
            }
            match n {
                NamedColor::Foreground | NamedColor::BrightForeground => theme.foreground,
                NamedColor::Background => theme.background,
                NamedColor::Cursor => theme.cursor,
                NamedColor::DimForeground => dim(theme.foreground),
                NamedColor::DimBlack
                | NamedColor::DimRed
                | NamedColor::DimGreen
                | NamedColor::DimYellow
                | NamedColor::DimBlue
                | NamedColor::DimMagenta
                | NamedColor::DimCyan
                | NamedColor::DimWhite => {
                    // Dim variants sit in the same order as ANSI 0-7.
                    let base = n as usize - NamedColor::DimBlack as usize;
                    dim(overridden(base).unwrap_or_else(|| theme.ansi[base]))
                }
                // Black..BrightWhite.
                _ => theme.ansi[idx],
            }
        }
    }
}

fn cell_flags(flags: Flags) -> CellFlags {
    let mut out = 0;
    let mut set = |on: bool, bit: u8| {
        if on {
            out |= bit;
        }
    };
    set(flags.contains(Flags::BOLD), CellFlags::BOLD);
    set(flags.contains(Flags::ITALIC), CellFlags::ITALIC);
    set(
        flags.intersects(Flags::ALL_UNDERLINES),
        CellFlags::UNDERLINE,
    );
    set(flags.contains(Flags::STRIKEOUT), CellFlags::STRIKEOUT);
    set(flags.contains(Flags::WIDE_CHAR), CellFlags::WIDE);
    set(flags.contains(Flags::WIDE_CHAR_SPACER), CellFlags::SPACER);
    CellFlags(out)
}

/// Builds the grid of the rows currently shown (honouring the display offset).
pub(super) fn grid<L: alacritty_terminal::event::EventListener>(
    term: &Term<L>,
    cols: u16,
    rows: u16,
    theme: &Theme,
) -> GridSnapshot {
    let g = term.grid();
    let colors = term.colors();
    let offset = g.display_offset();
    let mut cells = Vec::with_capacity(usize::from(cols) * usize::from(rows));
    for row in 0..i32::from(rows) {
        let line = &g[Line(row - offset as i32)];
        for col in 0..usize::from(cols) {
            let cell = &line[Column(col)];
            if cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
                let bg = resolve(cell.bg, theme, colors, Flags::empty());
                cells.push(RenderCell {
                    ch: ' ',
                    fg: bg,
                    bg,
                    flags: CellFlags::default(),
                });
                continue;
            }
            let mut fg = resolve(cell.fg, theme, colors, cell.flags);
            let mut bg = resolve(cell.bg, theme, colors, Flags::empty());
            if cell.flags.contains(Flags::DIM) {
                fg = dim(fg);
            }
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if cell.flags.contains(Flags::HIDDEN) {
                fg = bg;
            }
            let ch = if cell.c.is_control() { ' ' } else { cell.c };
            cells.push(RenderCell {
                ch,
                fg,
                bg,
                flags: cell_flags(cell.flags),
            });
        }
    }

    GridSnapshot {
        cols,
        rows,
        cells,
        cursor: cursor(term, cols, rows, offset),
        display_offset: offset,
        history: g.history_size(),
        background: resolve(
            Color::Named(NamedColor::Background),
            theme,
            colors,
            Flags::empty(),
        ),
    }
}

fn cursor<L: alacritty_terminal::event::EventListener>(
    term: &Term<L>,
    cols: u16,
    rows: u16,
    offset: usize,
) -> Option<CursorView> {
    if !term.mode().contains(TermMode::SHOW_CURSOR) {
        return None;
    }
    let shape = match term.cursor_style().shape {
        AlacrittyShape::Hidden => return None,
        AlacrittyShape::Block | AlacrittyShape::HollowBlock => CursorShape::Block,
        AlacrittyShape::Underline => CursorShape::Underline,
        AlacrittyShape::Beam => CursorShape::Beam,
    };
    let p = term.grid().cursor.point;
    let row = p.line.0 + offset as i32;
    if row < 0 || row >= i32::from(rows) {
        return None;
    }
    let mut col = p.column.0;
    if term.grid()[p].flags.contains(Flags::WIDE_CHAR_SPACER) {
        col = col.saturating_sub(1);
    }
    Some(CursorView {
        col: col.min(usize::from(cols) - 1) as u16,
        row: row as u16,
        shape,
    })
}

pub(super) fn modes(mode: TermMode) -> Modes {
    Modes {
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        app_keypad: mode.contains(TermMode::APP_KEYPAD),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        alt_screen: mode.contains(TermMode::ALT_SCREEN),
        mouse_reporting: mode.intersects(
            TermMode::MOUSE_REPORT_CLICK | TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION,
        ),
        mouse_drag: mode.contains(TermMode::MOUSE_DRAG),
        mouse_motion: mode.contains(TermMode::MOUSE_MOTION),
        sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
        focus_reporting: mode.contains(TermMode::FOCUS_IN_OUT),
    }
}
