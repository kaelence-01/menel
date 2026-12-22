//! [`TerminalEngine`] implementation over `alacritty_terminal`. No Alacritty type escapes this
//! module.

use std::io::Write as _;
use std::sync::{Arc, Mutex, MutexGuard};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor, Rgb};

use crate::grid::{GridSnapshot, Modes, Theme};
use crate::signals;
use crate::{EngineEvent, Link, MAX_CLIPBOARD_BYTES, MAX_TEXT_RANGE_LINES, TerminalEngine};

mod render;

/// Default scrollback size, in lines.
pub const DEFAULT_SCROLLBACK: usize = 10_000;

/// Alacritty never goes below these sizes; the engine clamps instead of panicking.
const MIN_COLS: u16 = 2;
const MIN_ROWS: u16 = 1;

/// Flags that change how a cell is drawn (everything the VT snapshot reproduces).
fn style_mask() -> Flags {
    Flags::INVERSE
        | Flags::BOLD
        | Flags::ITALIC
        | Flags::DIM
        | Flags::HIDDEN
        | Flags::STRIKEOUT
        | Flags::ALL_UNDERLINES
}

/// Cell size assumed when answering text-area size queries (`CSI 14 t`, `CSI 16 t`).
pub const CELL_SIZE_PX: (u16, u16) = (8, 16);

type ColorFmt = Arc<dyn Fn(Rgb) -> String + Send + Sync>;
type SizeFmt = Arc<dyn Fn(WindowSize) -> String + Send + Sync>;

/// An event as received; query requests are resolved against the terminal after each `feed`.
enum Pending {
    Ready(EngineEvent),
    Color(usize, ColorFmt),
    Size(SizeFmt),
}

#[derive(Default)]
struct Shared {
    events: Vec<Pending>,
    title: Option<String>,
}

/// Collects the Alacritty events MENEL cares about.
#[derive(Clone, Default)]
struct Listener(Arc<Mutex<Shared>>);

impl Listener {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let mut shared = self.lock();
        match event {
            Event::Title(t) => {
                shared.title = Some(t.clone());
                shared.events.push(Pending::Ready(EngineEvent::Title(t)));
            }
            Event::ResetTitle => {
                shared.title = None;
                shared.events.push(Pending::Ready(EngineEvent::ResetTitle));
            }
            Event::Bell => shared.events.push(Pending::Ready(EngineEvent::Bell)),
            Event::PtyWrite(text) => shared
                .events
                .push(Pending::Ready(EngineEvent::Reply(text.into_bytes()))),
            Event::ColorRequest(index, fmt) => shared.events.push(Pending::Color(index, fmt)),
            Event::TextAreaSizeRequest(fmt) => shared.events.push(Pending::Size(fmt)),
            Event::ClipboardStore(_, text) if text.len() <= MAX_CLIPBOARD_BYTES => shared
                .events
                .push(Pending::Ready(EngineEvent::ClipboardStore(text))),
            // Answering would leak what the user copied elsewhere to the program (and to a
            // remote host over SSH); OSC 52 reads stay unanswered.
            Event::ClipboardLoad(..) => {}
            _ => {}
        }
    }
}

struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Built-in palette used to answer colour queries the program has not overridden: xterm's ANSI
/// colours, the 6x6x6 cube and grayscale ramp, light-gray foreground on black, cursor = foreground.
fn default_rgb(index: usize) -> Rgb {
    const ANSI: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (205, 0, 0),
        (0, 205, 0),
        (205, 205, 0),
        (0, 0, 238),
        (205, 0, 205),
        (0, 205, 205),
        (229, 229, 229),
        (127, 127, 127),
        (255, 0, 0),
        (0, 255, 0),
        (255, 255, 0),
        (92, 92, 255),
        (255, 0, 255),
        (0, 255, 255),
        (255, 255, 255),
    ];
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let (r, g, b) = match index {
        0..16 => ANSI[index],
        16..232 => {
            let i = index - 16;
            (LEVELS[i / 36], LEVELS[i / 6 % 6], LEVELS[i % 6])
        }
        232..=255 => {
            let v = 8 + 10 * (index - 232) as u8;
            (v, v, v)
        }
        257 => (0, 0, 0),
        _ => (229, 229, 229),
    };
    Rgb { r, g, b }
}

/// Terminal engine backed by `alacritty_terminal` (ADR-003).
///
/// Queries from the program (device attributes, cursor position, colours, size) are reported as
/// [`EngineEvent::Reply`]; the engine never writes to the PTY itself.
pub struct AlacrittyEngine {
    term: Term<Listener>,
    parser: Processor,
    listener: Listener,
    /// Events already resolved, in order.
    ready: Vec<EngineEvent>,
    /// Alacritty ignores OSC 7 and OSC 9;9, so working-directory reports are read from the raw
    /// stream.
    cwd_scanner: signals::Scanner,
    cols: u16,
    rows: u16,
    /// Shown content may have changed since the last `take_dirty`.
    dirty: bool,
}

impl std::fmt::Debug for AlacrittyEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlacrittyEngine")
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .finish_non_exhaustive()
    }
}

impl AlacrittyEngine {
    /// Creates an engine of `cols` x `rows` with [`DEFAULT_SCROLLBACK`] lines of scrollback.
    pub fn new(cols: u16, rows: u16) -> Self {
        Self::with_scrollback(cols, rows, DEFAULT_SCROLLBACK)
    }

    /// Creates an engine with an explicit scrollback size in lines.
    pub fn with_scrollback(cols: u16, rows: u16, scrollback: usize) -> Self {
        let cols = cols.max(MIN_COLS);
        let rows = rows.max(MIN_ROWS);
        let listener = Listener::default();
        let config = Config {
            scrolling_history: scrollback,
            // Copies are surfaced as events; reads are refused by the terminal itself.
            osc52: Osc52::OnlyCopy,
            ..Config::default()
        };
        let size = Size {
            cols: cols.into(),
            rows: rows.into(),
        };
        Self {
            term: Term::new(config, &size, listener.clone()),
            parser: Processor::new(),
            listener,
            ready: Vec::new(),
            cwd_scanner: signals::Scanner::new(),
            cols,
            rows,
            dirty: true,
        }
    }

    /// Resolves colour and size requests received so far into `Reply` events, keeping order.
    fn resolve_pending(&mut self) {
        let pending = std::mem::take(&mut self.listener.lock().events);
        for p in pending {
            let event = match p {
                Pending::Ready(e) => e,
                Pending::Color(index, fmt) => {
                    let rgb = self.term.colors()[index].unwrap_or_else(|| default_rgb(index));
                    EngineEvent::Reply(fmt(rgb).into_bytes())
                }
                Pending::Size(fmt) => EngineEvent::Reply(
                    fmt(WindowSize {
                        num_lines: self.rows,
                        num_cols: self.cols,
                        cell_width: CELL_SIZE_PX.0,
                        cell_height: CELL_SIZE_PX.1,
                    })
                    .into_bytes(),
                ),
            };
            self.ready.push(event);
        }
    }

    fn cell(&self, row: usize, col: usize) -> &Cell {
        &self.term.grid()[Line(row as i32)][Column(col)]
    }

    #[cfg(test)]
    fn cell_for_test(&self, row: usize, col: usize) -> (char, Vec<char>, Color, Color, Flags) {
        let c = self.cell(row, col);
        (
            c.c,
            c.zerowidth().map(<[char]>::to_vec).unwrap_or_default(),
            c.fg,
            c.bg,
            c.flags & (style_mask() | Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER),
        )
    }
}

/// Appends the text of `cell` (nothing for a wide-character spacer, zero-width marks included).
fn push_cell_text(out: &mut String, cell: &Cell) {
    if is_spacer(cell) {
        return;
    }
    out.push(cell.c);
    if let Some(zw) = cell.zerowidth() {
        out.extend(zw);
    }
}

/// Finds a query in logical lines given as one `char` per cell, with the position of each.
pub(crate) struct LineMatcher {
    needle: Vec<char>,
    ignore_case: bool,
    matches: Vec<crate::SearchMatch>,
}

impl LineMatcher {
    /// Smart case: case-insensitive unless `query` has an uppercase character.
    pub(crate) fn new(query: &str) -> Self {
        Self {
            needle: query.chars().collect(),
            ignore_case: !query.chars().any(char::is_uppercase),
            matches: Vec::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.needle.is_empty()
    }

    fn same(&self, a: char, b: char) -> bool {
        // Char by char (never a lowercased String) so indexes keep mapping to cells.
        a == b || (self.ignore_case && a.to_lowercase().eq(b.to_lowercase()))
    }

    /// Appends the non-overlapping matches of one logical line. `cells[i]` is the position of
    /// `text[i]`; trailing blanks are ignored.
    pub(crate) fn scan(&mut self, text: &[char], cells: &[(u16, i64)]) {
        let len = text.iter().rposition(|&c| c != ' ').map_or(0, |i| i + 1);
        let m = self.needle.len();
        let mut i = 0;
        while i + m <= len {
            if (0..m).all(|k| self.same(text[i + k], self.needle[k])) {
                self.matches.push(crate::SearchMatch {
                    start: cells[i],
                    end: cells[i + m - 1],
                });
                i += m;
            } else {
                i += 1;
            }
        }
    }

    /// The matches found, capped to the newest [`crate::MAX_SEARCH_MATCHES`].
    pub(crate) fn finish(mut self) -> Vec<crate::SearchMatch> {
        let extra = self.matches.len().saturating_sub(crate::MAX_SEARCH_MATCHES);
        self.matches.drain(..extra);
        self.matches
    }
}

fn is_spacer(cell: &Cell) -> bool {
    cell.flags
        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
}

/// True when the cell is a plain blank that a cleared screen already shows.
fn is_default_blank(cell: &Cell) -> bool {
    cell.c == ' '
        && cell.fg == Color::Named(NamedColor::Foreground)
        && cell.bg == Color::Named(NamedColor::Background)
        && !cell.flags.intersects(style_mask())
        && cell.zerowidth().is_none_or(<[char]>::is_empty)
}

/// Appends the SGR parameters selecting `color` as foreground (`base` 30) or background (40).
fn push_color(params: &mut String, color: Color, base: u8) {
    use std::fmt::Write as _;
    let _ = match color {
        Color::Named(n) => match n as usize {
            i @ 0..8 => write!(params, ";{}", usize::from(base) + i),
            i @ 8..16 => write!(params, ";{}", usize::from(base) + 60 + (i - 8)),
            // Foreground, Background, Cursor and the Dim*/Bright foreground pseudo-colors are
            // drawn with the terminal defaults (dimming is carried by the DIM flag).
            _ => write!(params, ";{}", base + 9),
        },
        Color::Indexed(i) => write!(params, ";{};5;{i}", base + 8),
        Color::Spec(rgb) => write!(params, ";{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b),
    };
}

/// Builds a full SGR sequence (starting with a reset) for the given style.
fn sgr(fg: Color, bg: Color, flags: Flags) -> String {
    let mut p = String::from("\x1b[0");
    if flags.contains(Flags::BOLD) {
        p.push_str(";1");
    }
    if flags.contains(Flags::DIM) {
        p.push_str(";2");
    }
    if flags.contains(Flags::ITALIC) {
        p.push_str(";3");
    }
    if flags.contains(Flags::UNDERLINE) {
        p.push_str(";4");
    } else if flags.contains(Flags::DOUBLE_UNDERLINE) {
        p.push_str(";21");
    } else if flags.contains(Flags::UNDERCURL) {
        p.push_str(";4:3");
    } else if flags.contains(Flags::DOTTED_UNDERLINE) {
        p.push_str(";4:4");
    } else if flags.contains(Flags::DASHED_UNDERLINE) {
        p.push_str(";4:5");
    }
    if flags.contains(Flags::INVERSE) {
        p.push_str(";7");
    }
    if flags.contains(Flags::HIDDEN) {
        p.push_str(";8");
    }
    if flags.contains(Flags::STRIKEOUT) {
        p.push_str(";9");
    }
    push_color(&mut p, fg, 30);
    push_color(&mut p, bg, 40);
    p.push('m');
    p
}

impl TerminalEngine for AlacrittyEngine {
    fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        self.resolve_pending();
        // Bell comes from Alacritty and notifications belong to the host's agent detector.
        for signal in self.cwd_scanner.push(bytes) {
            if let signals::Signal::WorkingDir(path) = signal {
                self.ready.push(EngineEvent::WorkingDir(path));
            }
        }
        self.dirty |= !bytes.is_empty();
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(MIN_COLS);
        let rows = rows.max(MIN_ROWS);
        self.term.resize(Size {
            cols: cols.into(),
            rows: rows.into(),
        });
        self.cols = cols;
        self.rows = rows;
        self.dirty = true;
    }

    fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    fn snapshot_text(&self) -> Vec<String> {
        (0..usize::from(self.rows))
            .map(|row| {
                let mut line = String::new();
                for col in 0..usize::from(self.cols) {
                    push_cell_text(&mut line, self.cell(row, col));
                }
                line.truncate(line.trim_end_matches(' ').len());
                line
            })
            .collect()
    }

    fn tail_text(&self, max: usize) -> Vec<String> {
        let grid = self.term.grid();
        let rows = usize::from(self.rows);
        let total = grid.history_size() + rows;
        let first = rows as i64 - max.min(total) as i64;
        (first..rows as i64)
            .map(|line| {
                let row = &grid[Line(line as i32)];
                let mut text = String::new();
                for col in 0..usize::from(self.cols) {
                    push_cell_text(&mut text, &row[Column(col)]);
                }
                // A tab is kept in its first cell; the cells it jumped over are already blank.
                let mut text = text.replace('\t', " ");
                text.truncate(text.trim_end_matches(' ').len());
                text
            })
            .collect()
    }

    fn snapshot_vt(&self) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let alt = self.alt_screen();
        if alt {
            out.extend_from_slice(b"\x1b[?1049h");
        }
        // Reset attributes, scroll region and origin mode, then clear and home.
        out.extend_from_slice(b"\x1b[0m\x1b[?6l\x1b[r\x1b[2J\x1b[H");

        let default_fg = Color::Named(NamedColor::Foreground);
        let default_bg = Color::Named(NamedColor::Background);
        let mut cur = (default_fg, default_bg, Flags::empty());
        for row in 0..usize::from(self.rows) {
            let cols = usize::from(self.cols);
            let end = (0..cols)
                .rev()
                .find(|&c| !is_spacer(self.cell(row, c)) && !is_default_blank(self.cell(row, c)))
                .map_or(0, |c| c + 1);
            if end == 0 {
                continue;
            }
            let _ = write!(out, "\x1b[{};1H", row + 1);
            for col in 0..end {
                let cell = self.cell(row, col);
                if is_spacer(cell) {
                    continue;
                }
                let want = (cell.fg, cell.bg, cell.flags & style_mask());
                if want != cur {
                    out.extend_from_slice(sgr(want.0, want.1, want.2).as_bytes());
                    cur = want;
                }
                let mut buf = [0u8; 4];
                out.extend_from_slice(cell.c.encode_utf8(&mut buf).as_bytes());
                if let Some(zw) = cell.zerowidth() {
                    for ch in zw {
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                }
            }
        }
        out.extend_from_slice(b"\x1b[0m");
        let (col, row) = self.cursor();
        let _ = write!(out, "\x1b[{};{}H", row + 1, col + 1);
        let visible = self.term.mode().contains(TermMode::SHOW_CURSOR);
        out.extend_from_slice(if visible { b"\x1b[?25h" } else { b"\x1b[?25l" });
        out
    }

    fn title(&self) -> Option<String> {
        self.listener.lock().title.clone()
    }

    fn alt_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    fn cursor(&self) -> (u16, u16) {
        let p = self.term.grid().cursor.point;
        (p.column.0 as u16, p.line.0 as u16)
    }

    fn drain_events(&mut self) -> Vec<EngineEvent> {
        std::mem::take(&mut self.ready)
    }

    fn grid(&self, theme: &Theme) -> GridSnapshot {
        render::grid(&self.term, self.cols, self.rows, theme)
    }

    fn text_range(&self, start: (u16, i64), end: (u16, i64)) -> String {
        let (first, last) = if (start.1, start.0) <= (end.1, end.0) {
            (start, end)
        } else {
            (end, start)
        };
        let grid = self.term.grid();
        let lo = -(grid.history_size() as i64);
        let hi = i64::from(self.rows) - 1;
        let max_col = usize::from(self.cols) - 1;
        let mut out = String::new();
        let mut wrapped_prev = false;
        let top = first.1.max(lo);
        let bottom = last
            .1
            .min(hi)
            .min(first.1.saturating_add(MAX_TEXT_RANGE_LINES as i64 - 1));
        for line in top..=bottom {
            let from = if line == first.1 {
                usize::from(first.0).min(max_col)
            } else {
                0
            };
            let to = if line == last.1 {
                usize::from(last.0).min(max_col)
            } else {
                max_col
            };
            if line != top && !wrapped_prev {
                out.push('\n');
            }
            let row = &grid[Line(line as i32)];
            let mut text = String::new();
            for col in from..=to {
                push_cell_text(&mut text, &row[Column(col)]);
            }
            wrapped_prev = row[Column(max_col)].flags.contains(Flags::WRAPLINE) && line < bottom;
            if !wrapped_prev {
                text.truncate(text.trim_end_matches(' ').len());
            }
            out.push_str(&text);
        }
        out
    }

    fn search(&self, query: &str) -> Vec<crate::SearchMatch> {
        let mut matcher = LineMatcher::new(query);
        if matcher.is_empty() {
            return Vec::new();
        }
        let grid = self.term.grid();
        let lo = -(grid.history_size() as i64);
        let hi = i64::from(self.rows) - 1;
        let max_col = usize::from(self.cols) - 1;
        let mut text: Vec<char> = Vec::new();
        let mut cells: Vec<(u16, i64)> = Vec::new();
        for line in lo..=hi {
            let row = &grid[Line(line as i32)];
            for col in 0..=max_col {
                let cell = &row[Column(col)];
                if !is_spacer(cell) {
                    text.push(cell.c);
                    cells.push((col as u16, line));
                }
            }
            if !row[Column(max_col)].flags.contains(Flags::WRAPLINE) || line == hi {
                matcher.scan(&text, &cells);
                text.clear();
                cells.clear();
            }
        }
        matcher.finish()
    }

    fn link_at(&self, at: (u16, i64)) -> Option<Link> {
        let grid = self.term.grid();
        let lo = -(grid.history_size() as i64);
        let hi = i64::from(self.rows) - 1;
        if at.1 < lo || at.1 > hi || at.0 >= self.cols {
            return None;
        }
        let max_col = usize::from(self.cols) - 1;
        let wraps = |line: i64| {
            grid[Line(line as i32)][Column(max_col)]
                .flags
                .contains(Flags::WRAPLINE)
        };

        let mut col = usize::from(at.0);
        if col > 0
            && grid[Line(at.1 as i32)][Column(col)]
                .flags
                .contains(Flags::WIDE_CHAR_SPACER)
        {
            col -= 1;
        }
        let at_cell = (col as u16, at.1);

        // A spacer takes the hyperlink of the wide character it belongs to, so a run never
        // starts or ends in the middle of one.
        let hyperlink = |(c, line): (u16, i64)| {
            let row = &grid[Line(line as i32)];
            let c = usize::from(c);
            if c > 0 && row[Column(c)].flags.contains(Flags::WIDE_CHAR_SPACER) {
                row[Column(c - 1)].hyperlink()
            } else {
                row[Column(c)].hyperlink()
            }
        };

        if let Some(target) = hyperlink(at_cell) {
            let prev = |(c, line): (u16, i64)| {
                if c > 0 {
                    Some((c - 1, line))
                } else if line > lo && wraps(line - 1) {
                    Some((max_col as u16, line - 1))
                } else {
                    None
                }
            };
            let next = |(c, line): (u16, i64)| {
                if usize::from(c) < max_col {
                    Some((c + 1, line))
                } else if line < hi && wraps(line) {
                    Some((0, line + 1))
                } else {
                    None
                }
            };
            let (mut start, mut end) = (at_cell, at_cell);
            while let Some(p) = prev(start).filter(|&p| hyperlink(p).as_ref() == Some(&target)) {
                start = p;
            }
            while let Some(n) = next(end).filter(|&n| hyperlink(n).as_ref() == Some(&target)) {
                end = n;
            }
            return Some(Link {
                uri: target.uri().to_owned(),
                start,
                end,
            });
        }

        let mut first = at.1;
        while first > lo && wraps(first - 1) {
            first -= 1;
        }
        let mut last = at.1;
        while last < hi && wraps(last) {
            last += 1;
        }
        let mut text: Vec<char> = Vec::new();
        let mut cells: Vec<(u16, i64)> = Vec::new();
        for line in first..=last {
            let row = &grid[Line(line as i32)];
            for c in 0..=max_col {
                let cell = &row[Column(c)];
                if !is_spacer(cell) {
                    text.push(cell.c);
                    cells.push((c as u16, line));
                }
            }
        }
        let idx = cells.iter().position(|&p| p == at_cell)?;
        let (a, b) = crate::links::find_urls(&text)
            .into_iter()
            .find(|&(a, b)| (a..=b).contains(&idx))?;
        Some(Link {
            uri: text[a..=b].iter().collect(),
            start: cells[a],
            end: cells[b],
        })
    }

    fn scroll_display(&mut self, delta: i32) {
        self.term.scroll_display(Scroll::Delta(delta));
        self.dirty = true;
    }

    fn scroll_to_bottom(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
        self.dirty = true;
    }

    fn modes(&self) -> Modes {
        render::modes(*self.term.mode())
    }

    fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

#[cfg(test)]
mod tests;
