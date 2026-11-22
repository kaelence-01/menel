//! Mouse selection: coordinates, text extraction, word/line picking and click counting.
//!
//! Pure: no windowing, no clipboard. A selection lives in **absolute line** coordinates
//! (`line = row - display_offset`, so line 0 is the first row of the live screen and scrollback
//! lines are negative); scrolling the view therefore does not move it.
//!
//! M4 limit: copying covers only the lines currently on screen.

use std::time::{Duration, Instant};

use menel_core::{CellFlags, GridSnapshot};
use menel_ipc::msg::SessionId;
use menel_render::Rect;

/// Characters that end a word besides whitespace.
const WORD_DELIMITERS: &str = "()[]{}<>\"'`,;|";
/// Maximum time between clicks of a double or triple click.
const MULTI_CLICK_WINDOW: Duration = Duration::from_millis(500);

/// A selected range of cells of one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    /// Session the selection belongs to.
    pub session: SessionId,
    /// Where the selection started: `(column, absolute line)`.
    pub anchor: (u16, i64),
    /// Where it ends now: `(column, absolute line)`.
    pub head: (u16, i64),
}

impl Selection {
    /// `(start, end)` ordered by line, then column; both cells are included.
    pub fn normalized(&self) -> ((u16, i64), (u16, i64)) {
        let key = |p: (u16, i64)| (p.1, p.0);
        if key(self.anchor) <= key(self.head) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    /// Selected columns of absolute `line` as `start..end` (end exclusive) for a screen `cols`
    /// wide; `None` when the line is outside the selection.
    pub fn span(&self, line: i64, cols: u16) -> Option<(u16, u16)> {
        let ((c0, l0), (c1, l1)) = self.normalized();
        if line < l0 || line > l1 || cols == 0 {
            return None;
        }
        let start = if line == l0 { c0 } else { 0 };
        let end = if line == l1 {
            c1.saturating_add(1)
        } else {
            cols
        };
        let (start, end) = (start.min(cols), end.min(cols));
        (start < end).then_some((start, end))
    }
}

/// Absolute line of a shown row.
pub fn line_of_row(row: u16, display_offset: usize) -> i64 {
    i64::from(row) - display_offset as i64
}

/// Columns and rows that fit in `rect` for cells of `cell` pixels.
fn dims(rect: &Rect, cell: (f32, f32)) -> (u16, u16) {
    let cols = (rect.w / cell.0.max(1.0) + 1e-4).floor().max(0.0) as u16;
    let rows = (rect.h / cell.1.max(1.0) + 1e-4).floor().max(0.0) as u16;
    (cols, rows)
}

/// Cell `(col, row)` under pixel `(x, y)`; `None` outside the rect (right and bottom edges
/// excluded).
pub fn cell_at(rect: &Rect, cell: (f32, f32), x: f32, y: f32) -> Option<(u16, u16)> {
    if !rect.contains(x, y) {
        return None;
    }
    let (cols, rows) = dims(rect, cell);
    if cols == 0 || rows == 0 {
        return None;
    }
    Some(cell_clamped(rect, cell, x, y))
}

/// Cell nearest to pixel `(x, y)`: outside the rect the position is clamped to its edge (used
/// while dragging past the pane).
pub fn cell_clamped(rect: &Rect, cell: (f32, f32), x: f32, y: f32) -> (u16, u16) {
    let (cols, rows) = dims(rect, cell);
    let col = ((x - rect.x) / cell.0.max(1.0)).floor().max(0.0) as u16;
    let row = ((y - rect.y) / cell.1.max(1.0)).floor().max(0.0) as u16;
    (
        col.min(cols.saturating_sub(1)),
        row.min(rows.saturating_sub(1)),
    )
}

/// Text of the selected cells that are on screen: lines joined with `\n`, trailing spaces
/// trimmed, `SPACER` cells omitted.
pub fn selected_text(grid: &GridSnapshot, sel: &Selection) -> String {
    let cols = usize::from(grid.cols);
    let mut lines = Vec::new();
    for row in 0..grid.rows {
        let line = line_of_row(row, grid.display_offset);
        let Some((a, b)) = sel.span(line, grid.cols) else {
            continue;
        };
        let start = usize::from(row) * cols;
        let text: String = grid.cells[start + usize::from(a)..start + usize::from(b)]
            .iter()
            .filter(|c| !c.flags.has(CellFlags::SPACER))
            .map(|c| c.ch)
            .collect();
        lines.push(text.trim_end().to_string());
    }
    lines.join("\n")
}

/// Inclusive column range of the word (or the run of delimiters and blanks) at `(col, row)`.
pub fn word_span(grid: &GridSnapshot, row: u16, col: u16) -> (u16, u16) {
    let cols = usize::from(grid.cols);
    let start = usize::from(row) * cols;
    let cells = &grid.cells[start..start + cols];
    // The second half of a wide character belongs to the first half.
    let class_at = |i: usize| {
        let i = if cells[i].flags.has(CellFlags::SPACER) && i > 0 {
            i - 1
        } else {
            i
        };
        let c = cells[i].ch;
        !(c.is_whitespace() || WORD_DELIMITERS.contains(c))
    };
    let col = usize::from(col).min(cols.saturating_sub(1));
    let class = class_at(col);
    let mut a = col;
    while a > 0 && class_at(a - 1) == class {
        a -= 1;
    }
    let mut b = col;
    while b + 1 < cols && class_at(b + 1) == class {
        b += 1;
    }
    (a as u16, b as u16)
}

/// Selection of the word at `(col, row)`.
pub fn word_selection(session: SessionId, grid: &GridSnapshot, col: u16, row: u16) -> Selection {
    let (a, b) = word_span(grid, row, col);
    let line = line_of_row(row, grid.display_offset);
    Selection {
        session,
        anchor: (a, line),
        head: (b, line),
    }
}

/// Selection of the whole line at `row`.
pub fn line_selection(session: SessionId, grid: &GridSnapshot, row: u16) -> Selection {
    let line = line_of_row(row, grid.display_offset);
    Selection {
        session,
        anchor: (0, line),
        head: (grid.cols.saturating_sub(1), line),
    }
}

/// Counts consecutive clicks on the same cell: 1 (single), 2 (double), 3 (triple), then 1 again.
#[derive(Debug, Default)]
pub struct ClickTracker {
    last: Option<(Instant, SessionId, (u16, u16), u8)>,
}

impl ClickTracker {
    /// Registers a left press and returns its click count.
    pub fn register(&mut self, now: Instant, session: SessionId, cell: (u16, u16)) -> u8 {
        let count = match self.last {
            Some((at, s, c, n))
                if s == session
                    && c == cell
                    && now.saturating_duration_since(at) <= MULTI_CLICK_WINDOW =>
            {
                n % 3 + 1
            }
            _ => 1,
        };
        self.last = Some((now, session, cell, count));
        count
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use menel_core::{RenderCell, Rgb};

    pub(crate) fn grid(rows: &[&str], cols: u16) -> GridSnapshot {
        let mut cells = Vec::new();
        for r in rows {
            let mut chars = r.chars();
            for _ in 0..cols {
                cells.push(RenderCell {
                    ch: chars.next().unwrap_or(' '),
                    fg: Rgb::default(),
                    bg: Rgb::default(),
                    flags: CellFlags::default(),
                });
            }
        }
        GridSnapshot {
            cols,
            rows: rows.len() as u16,
            cells,
            cursor: None,
            display_offset: 0,
            history: 0,
            background: Rgb::default(),
        }
    }

    fn sel(a: (u16, i64), h: (u16, i64)) -> Selection {
        Selection {
            session: SessionId(1),
            anchor: a,
            head: h,
        }
    }

    #[test]
    fn normalizes_backwards_selections() {
        assert_eq!(sel((5, 2), (1, 0)).normalized(), ((1, 0), (5, 2)));
        assert_eq!(sel((5, 1), (2, 1)).normalized(), ((2, 1), (5, 1)));
        assert_eq!(sel((2, 1), (5, 1)).normalized(), ((2, 1), (5, 1)));
    }

    #[test]
    fn span_per_line() {
        let s = sel((3, 0), (4, 2));
        assert_eq!(s.span(-1, 10), None);
        assert_eq!(s.span(0, 10), Some((3, 10)));
        assert_eq!(s.span(1, 10), Some((0, 10)));
        assert_eq!(s.span(2, 10), Some((0, 5)));
        assert_eq!(s.span(3, 10), None);
        assert_eq!(sel((2, 1), (5, 1)).span(1, 10), Some((2, 6)));
    }

    #[test]
    fn text_of_one_line() {
        let g = grid(&["hello world   "], 14);
        assert_eq!(selected_text(&g, &sel((6, 0), (10, 0))), "world");
        // Trailing spaces are trimmed.
        assert_eq!(selected_text(&g, &sel((6, 0), (13, 0))), "world");
    }

    #[test]
    fn text_of_several_lines() {
        let g = grid(&["first line", "second", "third one"], 12);
        assert_eq!(
            selected_text(&g, &sel((6, 0), (4, 2))),
            "line\nsecond\nthird"
        );
        // Backwards gives the same text.
        assert_eq!(
            selected_text(&g, &sel((4, 2), (6, 0))),
            "line\nsecond\nthird"
        );
    }

    #[test]
    fn text_uses_absolute_lines_when_scrolled() {
        let mut g = grid(&["old", "mid", "new"], 5);
        g.display_offset = 2;
        // Row 0 is line -2, row 2 is line 0.
        assert_eq!(selected_text(&g, &sel((0, -2), (2, -1))), "old\nmid");
        assert_eq!(selected_text(&g, &sel((0, 1), (2, 3))), "");
    }

    #[test]
    fn spacer_cells_are_omitted() {
        let mut g = grid(&["a世 b"], 5);
        g.cells[1].flags = CellFlags(CellFlags::WIDE);
        g.cells[2] = RenderCell {
            ch: ' ',
            flags: CellFlags(CellFlags::SPACER),
            ..g.cells[2]
        };
        assert_eq!(selected_text(&g, &sel((0, 0), (4, 0))), "a世b");
    }

    #[test]
    fn double_click_picks_a_word() {
        let g = grid(&["ls (foo-bar) \"x\" y"], 20);
        assert_eq!(word_span(&g, 0, 0), (0, 1));
        assert_eq!(word_span(&g, 0, 5), (4, 10));
        assert_eq!(word_span(&g, 0, 4), (4, 10));
        assert_eq!(word_span(&g, 0, 10), (4, 10));
        // A delimiter or blank selects its own run.
        assert_eq!(word_span(&g, 0, 3), (2, 3));
        assert_eq!(word_span(&g, 0, 11), (11, 13));
        let s = word_selection(SessionId(1), &g, 5, 0);
        assert_eq!(selected_text(&g, &s), "foo-bar");
    }

    #[test]
    fn triple_click_picks_the_line() {
        let g = grid(&["one", "two words"], 12);
        let s = line_selection(SessionId(1), &g, 1);
        assert_eq!(s.anchor, (0, 1));
        assert_eq!(s.head, (11, 1));
        assert_eq!(selected_text(&g, &s), "two words");
    }

    #[test]
    fn pixel_to_cell_at_rect_edges() {
        let r = Rect {
            x: 100.0,
            y: 50.0,
            w: 80.0,
            h: 32.0,
        };
        let cell = (8.0, 16.0);
        assert_eq!(cell_at(&r, cell, 100.0, 50.0), Some((0, 0)));
        assert_eq!(cell_at(&r, cell, 107.9, 65.9), Some((0, 0)));
        assert_eq!(cell_at(&r, cell, 108.0, 66.0), Some((1, 1)));
        assert_eq!(cell_at(&r, cell, 179.9, 81.9), Some((9, 1)));
        // Right and bottom edges are outside; so is anything before the origin.
        assert_eq!(cell_at(&r, cell, 180.0, 60.0), None);
        assert_eq!(cell_at(&r, cell, 120.0, 82.0), None);
        assert_eq!(cell_at(&r, cell, 99.9, 60.0), None);
        // Clamping while dragging outside.
        assert_eq!(cell_clamped(&r, cell, 500.0, 500.0), (9, 1));
        assert_eq!(cell_clamped(&r, cell, -5.0, -5.0), (0, 0));
    }

    #[test]
    fn click_counts_cycle_and_reset() {
        let mut t = ClickTracker::default();
        let t0 = Instant::now();
        let s = SessionId(1);
        assert_eq!(t.register(t0, s, (3, 1)), 1);
        assert_eq!(t.register(t0 + Duration::from_millis(200), s, (3, 1)), 2);
        assert_eq!(t.register(t0 + Duration::from_millis(400), s, (3, 1)), 3);
        assert_eq!(t.register(t0 + Duration::from_millis(600), s, (3, 1)), 1);
        // Another cell, another session or too slow: a new single click.
        assert_eq!(t.register(t0 + Duration::from_millis(700), s, (4, 1)), 1);
        assert_eq!(
            t.register(t0 + Duration::from_millis(800), SessionId(2), (4, 1)),
            1
        );
        assert_eq!(
            t.register(t0 + Duration::from_secs(5), SessionId(2), (4, 1)),
            1
        );
    }
}
