//! Pure helpers: how grid rows turn into rectangles and text spans, and text fitting.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use menel_core::grid::{CellFlags, CursorShape, GridSnapshot, RenderCell, Rgb};

use crate::types::{GridLayer, Rect, RectPrim, Rgba};

/// Runs of consecutive cells with the same background different from `background`, as
/// `(start column, length, colour)`.
pub fn bg_runs(row: &[RenderCell], background: Rgb) -> Vec<(u16, u16, Rgb)> {
    let mut runs: Vec<(u16, u16, Rgb)> = Vec::new();
    for (i, cell) in row.iter().enumerate() {
        if cell.bg == background {
            continue;
        }
        let col = i as u16;
        match runs.last_mut() {
            Some((start, len, color)) if *color == cell.bg && *start + *len == col => *len += 1,
            _ => runs.push((col, 1, cell.bg)),
        }
    }
    runs
}

/// Runs of consecutive cells with `flag` set and the same foreground, as
/// `(start column, length, foreground)`.
fn flag_runs(row: &[RenderCell], flag: u8) -> Vec<(u16, u16, Rgb)> {
    let mut runs: Vec<(u16, u16, Rgb)> = Vec::new();
    for (i, cell) in row.iter().enumerate() {
        if !cell.flags.has(flag) {
            continue;
        }
        let col = i as u16;
        match runs.last_mut() {
            Some((start, len, color)) if *color == cell.fg && *start + *len == col => *len += 1,
            _ => runs.push((col, 1, cell.fg)),
        }
    }
    runs
}

/// Text of a row grouped by `(foreground, bold, italic)`. `SPACER` cells add no character and
/// blanks are kept so columns stay aligned.
pub fn text_spans(row: &[RenderCell]) -> Vec<(String, Rgb, bool, bool)> {
    text_spans_with(row, None)
}

/// Like [`text_spans`], with the foreground of one column replaced (the character under a block
/// cursor).
pub(crate) fn text_spans_with(
    row: &[RenderCell],
    fg_override: Option<(u16, Rgb)>,
) -> Vec<(String, Rgb, bool, bool)> {
    let mut spans: Vec<(String, Rgb, bool, bool)> = Vec::new();
    for (i, cell) in row.iter().enumerate() {
        if cell.flags.has(CellFlags::SPACER) {
            continue;
        }
        push_span(&mut spans, cell, cell_fg(cell, i, fg_override));
    }
    spans
}

fn cell_fg(cell: &RenderCell, col: usize, fg_override: Option<(u16, Rgb)>) -> Rgb {
    match fg_override {
        Some((c, rgb)) if c as usize == col => rgb,
        _ => cell.fg,
    }
}

fn push_span(spans: &mut Vec<(String, Rgb, bool, bool)>, cell: &RenderCell, fg: Rgb) {
    let bold = cell.flags.has(CellFlags::BOLD);
    let italic = cell.flags.has(CellFlags::ITALIC);
    match spans.last_mut() {
        Some((text, color, b, it)) if *color == fg && *b == bold && *it == italic => {
            text.push(cell.ch);
        }
        _ => spans.push((cell.ch.to_string(), fg, bold, italic)),
    }
}

/// Cells of one row shaped together and drawn from column `col`, `cells` columns wide.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RowSegment {
    pub col: u16,
    pub cells: u16,
    /// Every character advances exactly one cell, so the run is laid out as is. Otherwise the
    /// segment holds a single character that is placed in its own cells.
    pub fitted: bool,
    pub spans: Vec<(String, Rgb, bool, bool)>,
}

/// Splits a row into [`RowSegment`]s. Characters for which `fits` is true (their shaped advance
/// is one cell) are grouped; a wide character or one that does not fit, typically from a
/// fallback font, gets a segment of its own so its advance cannot shift the columns after it.
pub(crate) fn row_segments(
    row: &[RenderCell],
    fg_override: Option<(u16, Rgb)>,
    mut fits: impl FnMut(char) -> bool,
) -> Vec<RowSegment> {
    let mut segs: Vec<RowSegment> = Vec::new();
    for (i, cell) in row.iter().enumerate() {
        if cell.flags.has(CellFlags::SPACER) {
            continue;
        }
        let col = i as u16;
        let fg = cell_fg(cell, i, fg_override);
        let wide = cell.flags.has(CellFlags::WIDE);
        if !wide && fits(cell.ch) {
            match segs.last_mut() {
                Some(s) if s.fitted && s.col + s.cells == col => {
                    push_span(&mut s.spans, cell, fg);
                    s.cells += 1;
                }
                _ => {
                    let mut spans = Vec::new();
                    push_span(&mut spans, cell, fg);
                    segs.push(RowSegment {
                        col,
                        cells: 1,
                        fitted: true,
                        spans,
                    });
                }
            }
        } else {
            let mut spans = Vec::new();
            push_span(&mut spans, cell, fg);
            segs.push(RowSegment {
                col,
                cells: if wide { 2 } else { 1 },
                fitted: false,
                spans,
            });
        }
    }
    segs
}

/// Hash of everything that affects a row's shaped text (characters, foreground, flags and the
/// cursor-cell override).
pub(crate) fn row_hash(row: &[RenderCell], fg_override: Option<(u16, Rgb)>) -> u64 {
    let mut h = DefaultHasher::new();
    for c in row {
        c.ch.hash(&mut h);
        c.fg.hash(&mut h);
        c.flags.hash(&mut h);
    }
    fg_override.hash(&mut h);
    h.finish()
}

/// Longest prefix of `text` that, followed by `…`, fits in `max` according to `measure`. Returns
/// `text` unchanged when it already fits, and `…` alone when nothing else fits.
pub fn fit_with_ellipsis(text: &str, max: f32, mut measure: impl FnMut(&str) -> f32) -> String {
    if measure(text) <= max {
        return text.to_string();
    }
    // Byte offsets of char boundaries; binary search for the largest prefix that fits.
    let mut ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let chars = ends.len();
    ends.push(text.len());
    // Prefix lengths in chars: `lo` always fits, the whole text never does.
    let (mut lo, mut hi) = (0usize, chars.saturating_sub(1));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate = format!("{}…", &text[..ends[mid]]);
        if measure(&candidate) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    format!("{}…", &text[..ends[lo]])
}

/// Intersection of two rectangles, `None` when empty.
pub(crate) fn clip_rect(r: Rect, clip: Rect) -> Option<Rect> {
    let x0 = r.x.max(clip.x);
    let y0 = r.y.max(clip.y);
    let x1 = (r.x + r.w).min(clip.x + clip.w);
    let y1 = (r.y + r.h).min(clip.y + clip.h);
    (x1 > x0 && y1 > y0).then_some(Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

/// Rectangles of one grid. `behind` goes under the text (background, cell backgrounds, filled
/// cursor); `above` goes over it (underline, strikeout, hollow, beam and underline cursors).
#[derive(Debug, Default)]
pub(crate) struct GridRects {
    pub behind: Vec<RectPrim>,
    pub above: Vec<RectPrim>,
}

/// Whether the focused block cursor replaces the character colour, and where.
pub(crate) fn cursor_fg_override(layer: &GridLayer) -> Option<(u16, u16, Rgb)> {
    let cur = layer.grid.cursor?;
    (layer.focused && cur.shape == CursorShape::Block).then_some((
        cur.row,
        cur.col,
        layer.grid.background,
    ))
}

/// Builds the rectangles of a grid for cell size `(cw, ch)`, clipped to `layer.clip`.
pub(crate) fn grid_rects(layer: &GridLayer, cw: f32, ch: f32) -> GridRects {
    let grid: &GridSnapshot = &layer.grid;
    let (ox, oy) = layer.origin;
    let mut out = GridRects::default();
    let cols = grid.cols as usize;
    let thickness = (layer.font_size / 16.0).round().max(1.0);

    let push = |list: &mut Vec<RectPrim>, rect: Rect, color: Rgba| {
        if let Some(rect) = clip_rect(rect, layer.clip) {
            list.push(RectPrim {
                rect,
                color,
                radius: 0.0,
                border: None,
            });
        }
    };

    push(
        &mut out.behind,
        Rect {
            x: ox,
            y: oy,
            w: cols as f32 * cw,
            h: grid.rows as f32 * ch,
        },
        grid.background.into(),
    );

    for r in 0..grid.rows as usize {
        let row = &grid.cells[r * cols..(r + 1) * cols];
        let y = oy + r as f32 * ch;
        if y + ch <= layer.clip.y || y >= layer.clip.y + layer.clip.h {
            continue;
        }
        for (start, len, color) in bg_runs(row, grid.background) {
            let rect = Rect {
                x: ox + start as f32 * cw,
                y,
                w: len as f32 * cw,
                h: ch,
            };
            push(&mut out.behind, rect, color.into());
        }
        for (start, len, color) in flag_runs(row, CellFlags::UNDERLINE) {
            let rect = Rect {
                x: ox + start as f32 * cw,
                y: y + ch - thickness - 1.0,
                w: len as f32 * cw,
                h: thickness,
            };
            push(&mut out.above, rect, color.into());
        }
        for (start, len, color) in flag_runs(row, CellFlags::STRIKEOUT) {
            let rect = Rect {
                x: ox + start as f32 * cw,
                y: y + (ch / 2.0).floor(),
                w: len as f32 * cw,
                h: thickness,
            };
            push(&mut out.above, rect, color.into());
        }
    }

    if let Some(cur) = grid
        .cursor
        .filter(|c| c.col < grid.cols && c.row < grid.rows)
    {
        let idx = cur.row as usize * cols + cur.col as usize;
        let wide = grid.cells[idx].flags.has(CellFlags::WIDE);
        let w = if wide { 2.0 * cw } else { cw };
        let x = ox + cur.col as f32 * cw;
        let y = oy + cur.row as f32 * ch;
        let color = layer.cursor_color;
        match cur.shape {
            CursorShape::Block if layer.focused => {
                push(&mut out.behind, Rect { x, y, w, h: ch }, color);
            }
            CursorShape::Block => {
                for rect in [
                    Rect { x, y, w, h: 1.0 },
                    Rect {
                        x,
                        y: y + ch - 1.0,
                        w,
                        h: 1.0,
                    },
                    Rect {
                        x,
                        y,
                        w: 1.0,
                        h: ch,
                    },
                    Rect {
                        x: x + w - 1.0,
                        y,
                        w: 1.0,
                        h: ch,
                    },
                ] {
                    push(&mut out.above, rect, color);
                }
            }
            CursorShape::Beam => push(
                &mut out.above,
                Rect {
                    x,
                    y,
                    w: 2.0,
                    h: ch,
                },
                color,
            ),
            CursorShape::Underline => push(
                &mut out.above,
                Rect {
                    x,
                    y: y + ch - 2.0,
                    w,
                    h: 2.0,
                },
                color,
            ),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_core::grid::CursorView;
    use std::sync::Arc;

    fn cell(ch: char, fg: u32, bg: u32, flags: u8) -> RenderCell {
        RenderCell {
            ch,
            fg: Rgb::hex(fg),
            bg: Rgb::hex(bg),
            flags: CellFlags(flags),
        }
    }

    const BG: u32 = 0x11151C;

    #[test]
    fn bg_runs_merge_equal_neighbours_and_skip_background() {
        let row = [
            cell('a', 1, BG, 0),
            cell('b', 1, 0xFF0000, 0),
            cell('c', 1, 0xFF0000, 0),
            cell('d', 1, 0x00FF00, 0),
            cell('e', 1, BG, 0),
            cell('f', 1, 0x00FF00, 0),
        ];
        assert_eq!(
            bg_runs(&row, Rgb::hex(BG)),
            vec![
                (1, 2, Rgb::hex(0xFF0000)),
                (3, 1, Rgb::hex(0x00FF00)),
                (5, 1, Rgb::hex(0x00FF00)),
            ]
        );
        assert!(bg_runs(&[], Rgb::hex(BG)).is_empty());
    }

    #[test]
    fn text_spans_split_on_colour_and_keep_blanks() {
        let row = [
            cell('a', 0xAAAAAA, BG, 0),
            cell('b', 0xAAAAAA, BG, 0),
            cell(' ', 0xAAAAAA, BG, 0),
            cell('c', 0xBBBBBB, BG, CellFlags::BOLD),
            cell('d', 0xBBBBBB, BG, CellFlags::BOLD | CellFlags::ITALIC),
        ];
        assert_eq!(
            text_spans(&row),
            vec![
                ("ab ".to_string(), Rgb::hex(0xAAAAAA), false, false),
                ("c".to_string(), Rgb::hex(0xBBBBBB), true, false),
                ("d".to_string(), Rgb::hex(0xBBBBBB), true, true),
            ]
        );
    }

    #[test]
    fn text_spans_skip_spacers_of_wide_cells() {
        let row = [
            cell('x', 1, BG, 0),
            cell('世', 1, BG, CellFlags::WIDE),
            cell(' ', 1, BG, CellFlags::SPACER),
            cell('y', 1, BG, 0),
        ];
        let spans = text_spans(&row);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].0, "x世y");
    }

    #[test]
    fn text_spans_override_changes_one_cell_colour() {
        let row = [
            cell('a', 1, BG, 0),
            cell('b', 1, BG, 0),
            cell('c', 1, BG, 0),
        ];
        let spans = text_spans_with(&row, Some((1, Rgb::hex(9))));
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[1], ("b".to_string(), Rgb::hex(9), false, false));
        assert_ne!(row_hash(&row, None), row_hash(&row, Some((1, Rgb::hex(9)))));
    }

    #[test]
    fn row_segments_isolate_wide_and_unfitting_characters() {
        let row = [
            cell('a', 1, BG, 0),
            cell('b', 2, BG, 0),
            cell('世', 1, BG, CellFlags::WIDE),
            cell(' ', 1, BG, CellFlags::SPACER),
            cell('c', 1, BG, 0),
            cell('\u{f120}', 1, BG, 0),
            cell('d', 1, BG, 0),
            cell('e', 1, BG, 0),
        ];
        let segs = row_segments(&row, None, |c| c.is_ascii());
        let shape: Vec<(u16, u16, bool, String)> = segs
            .iter()
            .map(|s| {
                let text = s.spans.iter().map(|(t, ..)| t.as_str()).collect();
                (s.col, s.cells, s.fitted, text)
            })
            .collect();
        assert_eq!(
            shape,
            vec![
                (0, 2, true, "ab".to_string()),
                (2, 2, false, "世".to_string()),
                (4, 1, true, "c".to_string()),
                (5, 1, false, "\u{f120}".to_string()),
                (6, 2, true, "de".to_string()),
            ]
        );
        assert_eq!(segs[0].spans.len(), 2, "colours still split spans");
    }

    #[test]
    fn row_segments_apply_the_cursor_override() {
        let row = [cell('a', 1, BG, 0), cell('b', 1, BG, 0)];
        let segs = row_segments(&row, Some((1, Rgb::hex(9))), |_| true);
        assert_eq!(segs.len(), 1);
        assert_eq!(
            segs[0].spans[1],
            ("b".to_string(), Rgb::hex(9), false, false)
        );
    }

    #[test]
    fn fit_with_ellipsis_cuts_to_width() {
        let measure = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(fit_with_ellipsis("hello", 50.0, measure), "hello");
        assert_eq!(fit_with_ellipsis("hello world", 50.0, measure), "hell…");
        assert_eq!(fit_with_ellipsis("hello", 10.0, measure), "…");
        assert_eq!(fit_with_ellipsis("hello", 0.0, measure), "…");
        assert_eq!(fit_with_ellipsis("héllo wörld", 60.0, measure), "héllo…");
    }

    #[test]
    fn clip_rect_intersects() {
        let clip = Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        };
        let r = Rect {
            x: 5.0,
            y: 5.0,
            w: 10.0,
            h: 10.0,
        };
        let c = clip_rect(r, clip).unwrap();
        assert_eq!((c.x, c.y, c.w, c.h), (5.0, 5.0, 5.0, 5.0));
        let far = Rect { x: 20.0, ..r };
        assert!(clip_rect(far, clip).is_none());
    }

    fn layer(cursor: Option<CursorView>, focused: bool) -> GridLayer {
        let cells = vec![cell('a', 0xFFFFFF, BG, 0); 4];
        GridLayer {
            id: 1,
            origin: (0.0, 0.0),
            grid: Arc::new(GridSnapshot {
                cols: 2,
                rows: 2,
                cells,
                cursor,
                display_offset: 0,
                history: 0,
                background: Rgb::hex(BG),
            }),
            font_size: 16.0,
            focused,
            cursor_color: Rgba::hex(0x64C7D8),
            clip: Rect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 100.0,
            },
        }
    }

    #[test]
    fn cursor_shapes_produce_expected_rects() {
        let cur = |shape| {
            Some(CursorView {
                col: 1,
                row: 0,
                shape,
            })
        };
        let block = grid_rects(&layer(cur(CursorShape::Block), true), 8.0, 16.0);
        assert_eq!(block.behind.len(), 2); // background + filled cursor
        assert!(block.above.is_empty());
        let hollow = grid_rects(&layer(cur(CursorShape::Block), false), 8.0, 16.0);
        assert_eq!(hollow.above.len(), 4);
        let beam = grid_rects(&layer(cur(CursorShape::Beam), true), 8.0, 16.0);
        assert_eq!(beam.above[0].rect.w, 2.0);
        let under = grid_rects(&layer(cur(CursorShape::Underline), true), 8.0, 16.0);
        assert_eq!(under.above[0].rect.h, 2.0);
        assert_eq!(under.above[0].rect.y, 14.0);
    }
}
