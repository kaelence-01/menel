//! Scrollback search of one session (Ctrl+Shift+F). Pure state: the query, the matches found by
//! `TerminalEngine::search` and the current one. The app runs the search on the session's engine,
//! paints the matches into the pane's grid with [`Search::paint`] and scrolls with
//! [`offset_to_show`].

use menel_core::{Rgb, SearchMatch};
use menel_ipc::msg::SessionId;
use menel_render::GridSnapshot;

use crate::input::{Key, Mods};
use crate::view::vm::SearchView;

/// Background of every match except the current one.
pub const MATCH_BG: Rgb = Rgb::hex(0x5A4A1E);
/// Background and foreground of the current match.
pub const CURRENT_BG: Rgb = Rgb::hex(0xE3B55B);
pub const CURRENT_FG: Rgb = Rgb::hex(0x11151C);

/// Result of a key press while the search bar is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchOutcome {
    /// Nothing changed that needs the app (a redraw is still fine).
    Stay,
    /// Close the bar.
    Close,
    /// The query changed: run the search again and call [`Search::set_matches`] with
    /// `keep = false`.
    QueryChanged,
    /// The current match changed: scroll it into view.
    Moved,
}

#[derive(Debug, Clone)]
pub struct Search {
    session: SessionId,
    query: String,
    matches: Vec<SearchMatch>,
    current: Option<usize>,
}

impl Search {
    pub fn new(session: SessionId) -> Self {
        Self {
            session,
            query: String::new(),
            matches: Vec::new(),
            current: None,
        }
    }

    pub fn session(&self) -> SessionId {
        self.session
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Esc closes. Enter and Up go to the previous (older) match, Shift+Enter and Down to the
    /// next (newer) one, both wrapping around. Backspace and text keys (no Ctrl, no Alt) edit the
    /// query.
    pub fn key(&mut self, key: &Key, mods: Mods) -> SearchOutcome {
        match key {
            Key::Escape => SearchOutcome::Close,
            Key::Enter if mods.shift => self.step(true),
            Key::Enter | Key::Up => self.step(false),
            Key::Down => self.step(true),
            Key::Backspace => {
                if self.query.pop().is_some() {
                    SearchOutcome::QueryChanged
                } else {
                    SearchOutcome::Stay
                }
            }
            Key::Char(s) if !mods.ctrl && !mods.alt => self.insert_text(s),
            _ => SearchOutcome::Stay,
        }
    }

    fn step(&mut self, newer: bool) -> SearchOutcome {
        let Some(cur) = self.current else {
            return SearchOutcome::Stay;
        };
        let len = self.matches.len();
        self.current = Some(if newer {
            (cur + 1) % len
        } else {
            (cur + len - 1) % len
        });
        SearchOutcome::Moved
    }

    /// Appends committed text (IME, paste), dropping control characters.
    pub fn insert_text(&mut self, text: &str) -> SearchOutcome {
        let before = self.query.len();
        self.query.extend(text.chars().filter(|c| !c.is_control()));
        if self.query.len() > before {
            SearchOutcome::QueryChanged
        } else {
            SearchOutcome::Stay
        }
    }

    /// Stores the matches of the current query, oldest first. `keep = false` (new query) makes
    /// the newest match current; `keep = true` (the same query run again after new output) keeps
    /// the current index, clamped.
    pub fn set_matches(&mut self, matches: Vec<SearchMatch>, keep: bool) {
        let len = matches.len();
        self.matches = matches;
        self.current = match (len, self.current) {
            (0, _) => None,
            (_, Some(c)) if keep => Some(c.min(len - 1)),
            _ => Some(len - 1),
        };
    }

    pub fn current(&self) -> Option<SearchMatch> {
        self.current.and_then(|i| self.matches.get(i)).copied()
    }

    pub fn view(&self) -> SearchView {
        let counter = match self.current {
            Some(i) => format!("{}/{}", i + 1, self.matches.len()),
            None if self.query.is_empty() => String::new(),
            None => "No results".to_string(),
        };
        SearchView {
            session: self.session,
            query: self.query.clone(),
            counter,
        }
    }

    /// Paints the matches that fall on the shown rows of `grid` (line = row - display_offset):
    /// [`MATCH_BG`] for all, [`CURRENT_BG`] / [`CURRENT_FG`] for the current one. A match that
    /// crosses rows covers the end of its first row and the start of the next.
    pub fn paint(&self, grid: &mut GridSnapshot) {
        if grid.cols == 0 || grid.rows == 0 {
            return;
        }
        let top = -(grid.display_offset as i64);
        let bottom = top + grid.rows as i64 - 1;
        let last_col = grid.cols - 1;
        // Matches are sorted and do not overlap, so their end lines are sorted too.
        let first = self.matches.partition_point(|m| m.end.1 < top);
        for (i, m) in self.matches.iter().enumerate().skip(first) {
            if m.start.1 > bottom {
                break;
            }
            let is_current = self.current == Some(i);
            for line in m.start.1.max(top)..=m.end.1.min(bottom) {
                let from = if line == m.start.1 { m.start.0 } else { 0 };
                let to = if line == m.end.1 { m.end.0 } else { last_col };
                let (from, to) = (from.min(last_col), to.min(last_col));
                if from > to {
                    continue;
                }
                let base = (line - top) as usize * grid.cols as usize;
                for cell in &mut grid.cells[base + from as usize..=base + to as usize] {
                    if is_current {
                        cell.bg = CURRENT_BG;
                        cell.fg = CURRENT_FG;
                    } else {
                        cell.bg = MATCH_BG;
                    }
                }
            }
        }
    }
}

/// The display offset that brings absolute `line` into view, placing it about a third of the
/// way down, clamped to `0..=history`; `None` when the line is already shown with `offset`.
pub fn offset_to_show(line: i64, rows: u16, offset: usize, history: usize) -> Option<usize> {
    let shown = line + offset as i64;
    if (0..rows as i64).contains(&shown) {
        return None;
    }
    let target = (rows / 3) as i64;
    Some((target - line).clamp(0, history as i64) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_core::{CellFlags, RenderCell};

    fn m(sc: u16, sl: i64, ec: u16, el: i64) -> SearchMatch {
        SearchMatch {
            start: (sc, sl),
            end: (ec, el),
        }
    }

    fn search(n: usize) -> Search {
        let mut s = Search::new(SessionId(1));
        s.insert_text("a");
        s.set_matches((0..n as i64).map(|i| m(0, i, 0, i)).collect(), false);
        s
    }

    fn key(s: &mut Search, k: Key, shift: bool) -> SearchOutcome {
        s.key(
            &k,
            Mods {
                shift,
                ..Mods::default()
            },
        )
    }

    fn cur(s: &Search) -> i64 {
        s.current().unwrap().start.1
    }

    #[test]
    fn escape_closes_and_unknown_keys_stay() {
        let mut s = search(2);
        assert_eq!(key(&mut s, Key::Escape, false), SearchOutcome::Close);
        assert_eq!(key(&mut s, Key::Tab, false), SearchOutcome::Stay);
    }

    #[test]
    fn enter_goes_older_and_wraps_shift_enter_goes_newer_and_wraps() {
        let mut s = search(3);
        assert_eq!(cur(&s), 2);
        assert_eq!(key(&mut s, Key::Enter, false), SearchOutcome::Moved);
        assert_eq!(cur(&s), 1);
        key(&mut s, Key::Up, false);
        assert_eq!(cur(&s), 0);
        key(&mut s, Key::Enter, false);
        assert_eq!(cur(&s), 2);
        key(&mut s, Key::Enter, true);
        assert_eq!(cur(&s), 0);
        key(&mut s, Key::Down, false);
        assert_eq!(cur(&s), 1);
    }

    #[test]
    fn navigation_without_matches_stays() {
        let mut s = search(0);
        assert_eq!(key(&mut s, Key::Enter, false), SearchOutcome::Stay);
        assert_eq!(key(&mut s, Key::Down, false), SearchOutcome::Stay);
    }

    #[test]
    fn typing_and_backspace_edit_the_query() {
        let mut s = Search::new(SessionId(1));
        assert_eq!(key(&mut s, Key::Backspace, false), SearchOutcome::Stay);
        assert_eq!(
            key(&mut s, Key::Char("e".into()), false),
            SearchOutcome::QueryChanged
        );
        assert_eq!(s.query(), "e");
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        assert_eq!(s.key(&Key::Char("x".into()), ctrl), SearchOutcome::Stay);
        assert_eq!(
            key(&mut s, Key::Backspace, false),
            SearchOutcome::QueryChanged
        );
        assert_eq!(s.query(), "");
    }

    #[test]
    fn insert_text_drops_control_chars() {
        let mut s = Search::new(SessionId(1));
        assert_eq!(s.insert_text("a\nb\t"), SearchOutcome::QueryChanged);
        assert_eq!(s.query(), "ab");
        assert_eq!(s.insert_text("\r\n"), SearchOutcome::Stay);
    }

    #[test]
    fn set_matches_keep_clamps_and_new_query_picks_newest() {
        let mut s = search(5);
        key(&mut s, Key::Enter, false);
        key(&mut s, Key::Enter, false);
        assert_eq!(cur(&s), 2);
        s.set_matches((0..4).map(|i| m(0, i, 0, i)).collect(), true);
        assert_eq!(cur(&s), 2);
        s.set_matches((0..2).map(|i| m(0, i, 0, i)).collect(), true);
        assert_eq!(cur(&s), 1);
        s.set_matches((0..4).map(|i| m(0, i, 0, i)).collect(), false);
        assert_eq!(cur(&s), 3);
        s.set_matches(Vec::new(), true);
        assert_eq!(s.current(), None);
    }

    #[test]
    fn counter_strings() {
        let mut s = Search::new(SessionId(7));
        assert_eq!(s.view().counter, "");
        s.insert_text("zz");
        assert_eq!(s.view().counter, "No results");
        s.set_matches((0..17).map(|i| m(0, i, 0, i)).collect(), false);
        let v = s.view();
        assert_eq!((v.counter.as_str(), v.query.as_str()), ("17/17", "zz"));
        assert_eq!(v.session, SessionId(7));
        key(&mut s, Key::Enter, false);
        assert_eq!(s.view().counter, "16/17");
    }

    fn grid(cols: u16, rows: u16, display_offset: usize) -> GridSnapshot {
        let cell = RenderCell {
            ch: ' ',
            fg: Rgb::hex(0xFFFFFF),
            bg: Rgb::hex(0),
            flags: CellFlags::default(),
        };
        GridSnapshot {
            cols,
            rows,
            cells: vec![cell; cols as usize * rows as usize],
            cursor: None,
            display_offset,
            history: 100,
            background: Rgb::hex(0),
        }
    }

    fn painted(g: &GridSnapshot) -> Vec<Vec<bool>> {
        g.cells
            .chunks(g.cols as usize)
            .map(|r| r.iter().map(|c| c.bg != Rgb::hex(0)).collect())
            .collect()
    }

    #[test]
    fn paint_marks_matches_and_the_current_one() {
        let mut s = Search::new(SessionId(1));
        s.insert_text("a");
        s.set_matches(vec![m(1, 0, 2, 0), m(0, 2, 3, 2)], false);
        let mut g = grid(5, 3, 0);
        s.paint(&mut g);
        assert_eq!(g.cells[1].bg, MATCH_BG);
        assert_eq!(g.cells[2].bg, MATCH_BG);
        assert_eq!(g.cells[0].bg, Rgb::hex(0));
        for c in 0..4 {
            assert_eq!(g.cells[10 + c].bg, CURRENT_BG);
            assert_eq!(g.cells[10 + c].fg, CURRENT_FG);
        }
        assert_eq!(g.cells[14].bg, Rgb::hex(0));
    }

    #[test]
    fn paint_covers_a_match_that_crosses_rows() {
        let mut s = Search::new(SessionId(1));
        s.insert_text("a");
        s.set_matches(vec![m(3, 0, 1, 2)], false);
        let mut g = grid(5, 3, 0);
        s.paint(&mut g);
        assert_eq!(
            painted(&g),
            vec![
                vec![false, false, false, true, true],
                vec![true; 5],
                vec![true, true, false, false, false],
            ]
        );
    }

    #[test]
    fn paint_uses_the_display_offset_and_skips_hidden_matches() {
        let mut s = Search::new(SessionId(1));
        s.insert_text("a");
        // Shown lines are -2..=0 with offset 2.
        s.set_matches(
            vec![
                m(0, -10, 1, -10),
                m(0, -3, 4, -2),
                m(2, -1, 2, -1),
                m(0, 5, 1, 5),
            ],
            false,
        );
        let mut g = grid(5, 3, 2);
        s.paint(&mut g);
        assert_eq!(
            painted(&g),
            vec![
                vec![true; 5],
                vec![false, false, true, false, false],
                vec![false; 5],
            ]
        );
    }

    #[test]
    fn paint_clamps_columns() {
        let mut s = Search::new(SessionId(1));
        s.insert_text("a");
        s.set_matches(vec![m(3, 0, 40, 0)], false);
        let mut g = grid(5, 1, 0);
        s.paint(&mut g);
        assert_eq!(painted(&g), vec![vec![false, false, false, true, true]]);
    }

    #[test]
    fn offset_to_show_cases() {
        assert_eq!(offset_to_show(5, 24, 0, 100), None);
        assert_eq!(offset_to_show(-5, 24, 10, 100), None);
        // Above the view: placed at rows / 3 = 8.
        assert_eq!(offset_to_show(-30, 24, 0, 100), Some(38));
        // Below the view while scrolled up: clamped by 0.
        assert_eq!(offset_to_show(20, 24, 50, 100), Some(0));
        assert_eq!(offset_to_show(-2, 24, 0, 100), Some(10));
        // Clamped by history.
        assert_eq!(offset_to_show(-500, 24, 0, 100), Some(100));
        assert_eq!(offset_to_show(24, 24, 0, 100), Some(0));
    }
}
