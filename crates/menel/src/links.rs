//! Links in the terminal (Ctrl+hover, Ctrl+click): which ones MENEL opens and how a hovered one
//! is drawn. Finding them is `TerminalEngine::link_at`; opening them is `menel_proc::open_url`.

use menel_core::{CellFlags, Link, Rgb};
use menel_render::GridSnapshot;

/// Foreground of a hovered link (the theme's cyan).
pub const LINK_FG: Rgb = Rgb::hex(0x64C7D8);

/// Whether MENEL opens `uri`: only `http://` and `https://`, scheme in any case, with something
/// after `//`. Other schemes stay closed on purpose: the Windows shell would run a `file://`
/// program or hand an unknown scheme to whatever app registered it.
pub fn openable(uri: &str) -> bool {
    let rest = ["http://", "https://"].iter().find_map(|scheme| {
        uri.get(..scheme.len())
            .filter(|head| head.eq_ignore_ascii_case(scheme))
            .map(|_| &uri[scheme.len()..])
    });
    rest.is_some_and(|r| !r.is_empty())
}

/// Draws `link` on the shown rows of `grid` (line = row - display_offset): [`LINK_FG`] and
/// [`CellFlags::UNDERLINE`] on its cells. Rows of the link that are not shown are skipped, and
/// columns are clamped to the grid, as in `Search::paint`.
pub fn paint(link: &Link, grid: &mut GridSnapshot) {
    if grid.cols == 0 || grid.rows == 0 {
        return;
    }
    let top = -(grid.display_offset as i64);
    let bottom = top + grid.rows as i64 - 1;
    let last_col = grid.cols - 1;
    for line in link.start.1.max(top)..=link.end.1.min(bottom) {
        let from = if line == link.start.1 {
            link.start.0
        } else {
            0
        };
        let to = if line == link.end.1 {
            link.end.0
        } else {
            last_col
        };
        let (from, to) = (from.min(last_col), to.min(last_col));
        if from > to {
            continue;
        }
        let base = (line - top) as usize * grid.cols as usize;
        for cell in &mut grid.cells[base + from as usize..=base + to as usize] {
            cell.fg = LINK_FG;
            cell.flags.0 |= CellFlags::UNDERLINE;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_core::RenderCell;

    #[test]
    fn openable_accepts_only_http_and_https_with_a_host() {
        assert!(openable("http://x"));
        assert!(openable("HTTPS://x"));
        for uri in [
            "https://",
            "http://",
            "file:///C:/x.exe",
            "javascript:alert(1)",
            "mailto:a@b",
            "ftp://x",
            "",
            "é",
        ] {
            assert!(!openable(uri), "{uri}");
        }
    }

    fn link(sc: u16, sl: i64, ec: u16, el: i64) -> Link {
        Link {
            uri: "https://x".into(),
            start: (sc, sl),
            end: (ec, el),
        }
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
            .map(|r| {
                r.iter()
                    .map(|c| c.fg == LINK_FG && c.flags.has(CellFlags::UNDERLINE))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn paint_covers_the_cells_of_the_link() {
        let mut g = grid(5, 2, 0);
        paint(&link(1, 0, 3, 0), &mut g);
        assert_eq!(
            painted(&g),
            vec![vec![false, true, true, true, false], vec![false; 5]]
        );
    }

    #[test]
    fn paint_covers_a_link_that_crosses_rows() {
        let mut g = grid(5, 3, 0);
        paint(&link(3, 0, 1, 2), &mut g);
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
    fn paint_uses_the_display_offset_and_skips_hidden_rows() {
        // Shown lines are -2..=0 with offset 2.
        let mut g = grid(5, 3, 2);
        paint(&link(0, -3, 4, -2), &mut g);
        assert_eq!(
            painted(&g),
            vec![vec![true; 5], vec![false; 5], vec![false; 5]]
        );
        let mut g = grid(5, 3, 2);
        paint(&link(0, 5, 1, 5), &mut g);
        assert!(painted(&g).iter().flatten().all(|p| !p));
    }

    #[test]
    fn paint_clamps_columns() {
        let mut g = grid(5, 1, 0);
        paint(&link(3, 0, 40, 0), &mut g);
        assert_eq!(painted(&g), vec![vec![false, false, false, true, true]]);
    }
}
