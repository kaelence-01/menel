use crate::grid::{CellFlags, GridSnapshot, Modes, RenderCell, Theme};
use crate::{EngineEvent, TerminalEngine};

/// Trivial test double: treats input as UTF-8 text split on `\n`, with no VT parsing.
#[derive(Debug)]
pub struct NullEngine {
    lines: Vec<String>,
    size: (u16, u16),
    dirty: bool,
}

impl Default for NullEngine {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            size: (0, 0),
            dirty: true,
        }
    }
}

impl NullEngine {
    /// Creates an empty engine.
    pub fn new() -> Self {
        Self::default()
    }
}

impl TerminalEngine for NullEngine {
    fn feed(&mut self, bytes: &[u8]) {
        self.dirty |= !bytes.is_empty();
        let text = String::from_utf8_lossy(bytes);
        for (i, part) in text.split('\n').enumerate() {
            if i == 0 {
                match self.lines.last_mut() {
                    Some(last) => last.push_str(part),
                    None => self.lines.push(part.to_string()),
                }
            } else {
                self.lines.push(part.to_string());
            }
        }
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.size = (cols, rows);
        self.dirty = true;
    }

    fn size(&self) -> (u16, u16) {
        self.size
    }

    fn snapshot_text(&self) -> Vec<String> {
        self.lines.clone()
    }

    fn tail_text(&self, max: usize) -> Vec<String> {
        self.lines[self.lines.len().saturating_sub(max)..].to_vec()
    }

    /// The lines joined with CRLF, no attributes.
    fn snapshot_vt(&self) -> Vec<u8> {
        self.lines.join("\r\n").into_bytes()
    }

    fn title(&self) -> Option<String> {
        None
    }

    fn alt_screen(&self) -> bool {
        false
    }

    fn cursor(&self) -> (u16, u16) {
        let row = self.lines.len().saturating_sub(1);
        let col = self.lines.last().map_or(0, |l| l.chars().count());
        (col as u16, row as u16)
    }

    fn drain_events(&mut self) -> Vec<EngineEvent> {
        Vec::new()
    }

    /// Blank cells in the theme colours, no cursor.
    fn grid(&self, theme: &Theme) -> GridSnapshot {
        let (cols, rows) = self.size;
        let blank = RenderCell {
            ch: ' ',
            fg: theme.foreground,
            bg: theme.background,
            flags: CellFlags::default(),
        };
        GridSnapshot {
            cols,
            rows,
            cells: vec![blank; usize::from(cols) * usize::from(rows)],
            cursor: None,
            display_offset: 0,
            history: 0,
            background: theme.background,
        }
    }

    fn text_range(&self, _start: (u16, i64), _end: (u16, i64)) -> String {
        String::new()
    }

    fn search(&self, query: &str) -> Vec<crate::SearchMatch> {
        let mut matcher = crate::alacritty::LineMatcher::new(query);
        if matcher.is_empty() {
            return Vec::new();
        }
        for (row, line) in self.lines.iter().enumerate() {
            let text: Vec<char> = line.chars().collect();
            let cells: Vec<(u16, i64)> = (0..text.len())
                .map(|col| (col as u16, row as i64))
                .collect();
            matcher.scan(&text, &cells);
        }
        matcher.finish()
    }

    fn link_at(&self, _at: (u16, i64)) -> Option<crate::Link> {
        None
    }

    fn scroll_display(&mut self, _delta: i32) {}

    fn scroll_to_bottom(&mut self) {}

    fn modes(&self) -> Modes {
        Modes::default()
    }

    fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_fed_lines() {
        let mut e = NullEngine::new();
        e.feed(b"hello\nworld");
        assert_eq!(e.snapshot_text(), ["hello", "world"]);
        assert_eq!(e.cursor(), (5, 1));
    }

    #[test]
    fn search_finds_matches_per_line() {
        let mut e = NullEngine::new();
        e.feed(b"Foo bar\nfoo foo");
        let hits: Vec<_> = e.search("foo").iter().map(|m| (m.start, m.end)).collect();
        assert_eq!(hits, [((0, 0), (2, 0)), ((0, 1), (2, 1)), ((4, 1), (6, 1))]);
        assert_eq!(e.search("Foo").len(), 1);
        assert!(e.search("").is_empty());
    }

    #[test]
    fn continues_partial_line_across_feeds() {
        let mut e = NullEngine::new();
        e.feed(b"foo");
        e.feed(b"bar\nbaz");
        assert_eq!(e.snapshot_text(), ["foobar", "baz"]);
        assert_eq!(e.snapshot_vt(), b"foobar\r\nbaz");
    }

    #[test]
    fn records_resize() {
        let mut e = NullEngine::new();
        e.resize(120, 30);
        assert_eq!(e.size(), (120, 30));
        assert!(e.drain_events().is_empty());
        assert!(!e.alt_screen());
        assert_eq!(e.title(), None);
    }

    #[test]
    fn grid_is_blank_and_dirty_tracks_feed_and_resize() {
        let mut e = NullEngine::new();
        e.resize(4, 2);
        let theme = Theme::menel();
        let g = e.grid(&theme);
        assert_eq!((g.cols, g.rows, g.cells.len()), (4, 2, 8));
        assert!(g.cursor.is_none());
        assert!(
            g.cells
                .iter()
                .all(|c| c.ch == ' ' && c.fg == theme.foreground && c.bg == theme.background)
        );
        assert_eq!(e.modes(), Modes::default());
        assert!(e.take_dirty());
        assert!(!e.take_dirty());
        e.feed(b"");
        assert!(!e.take_dirty());
        e.feed(b"x");
        assert!(e.take_dirty());
    }
}
