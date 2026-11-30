//! Scrollback search bar: a display-only box at the top right of the searched pane.

use menel_render::Rect;

use super::canvas::{Canvas, Style, rect};
use super::theme::{CYAN, NEBULA_2, OBSIDIAN, SILVER, STAR};
use super::vm::SearchView;

pub(super) fn draw(c: &mut Canvas<'_>, s: &SearchView, pane: Rect) {
    let inset = c.px(8.0);
    let w = c.px(420.0).min(pane.w - 2.0 * inset);
    if w < c.px(120.0) {
        return;
    }
    let h = c.px(36.0);
    let (x, y) = (pane.x + pane.w - inset - w, pane.y + inset);
    let area = rect(x, y, w, h);
    c.fill(area, OBSIDIAN, 6.0);
    c.outline(area, NEBULA_2);

    let pad = c.px(12.0);
    let cy = y + h / 2.0;
    let right = x + w - pad;
    let counter_left = if s.counter.is_empty() {
        right
    } else {
        let left = c.text_right(right, cy, &s.counter, Style::ui(SILVER, 12.0));
        left - c.px(10.0)
    };

    let mut tx = x + pad;
    tx += c.text(
        tx,
        cy,
        "Find",
        Style::ui(CYAN, 12.0).bold(),
        Some(c.px(60.0)),
    ) + c.px(10.0);
    let room = (counter_left - tx).max(0.0);
    let caret_x = if s.query.is_empty() {
        c.text(
            tx,
            cy,
            "Search the scrollback",
            Style::ui(SILVER, 13.0),
            Some(room),
        );
        tx
    } else {
        tx + c.text(tx, cy, &s.query, Style::ui(STAR, 13.0), Some(room))
    };
    let (cw, ch) = (c.px(2.0), c.px(16.0));
    let caret_x = caret_x.min(counter_left.max(tx));
    c.fill(rect(caret_x, cy - ch / 2.0, cw, ch), CYAN, 0.0);
}
