//! Scrollback search bar: a display-only card at the top right of the searched pane.

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::theme::{CYAN, OBSIDIAN, SILVER, radius, size, space, text};
use super::vm::SearchView;

pub(super) fn draw(c: &mut Canvas<'_>, s: &SearchView, pane: Rect) {
    let inset = c.px(space::M);
    let w = c.px(size::SEARCH_W).min(pane.w - 2.0 * inset);
    if w < c.px(size::SEARCH_MIN_W) {
        return;
    }
    let h = c.px(size::CONTROL_H);
    let (x, y) = (
        pane.x + pane.w - inset - w,
        pane.y + c.px(size::PANE_HEADER_H) + inset,
    );
    // CYAN border: the bar holds the keyboard focus.
    c.fill_bordered(rect(x, y, w, h), OBSIDIAN, radius::CONTROL, CYAN);

    let pad = c.px(space::L);
    let cy = y + h / 2.0;
    let right = x + w - pad;
    let counter_left = if s.counter.is_empty() {
        right
    } else {
        let left = c.text_right(right, cy, &s.counter, text::DATA.color(SILVER));
        left - c.px(space::L)
    };

    let tx = x + pad;
    let room = (counter_left - tx).max(0.0);
    let caret_x = if s.query.is_empty() {
        c.text(tx, cy, "Find", text::META, Some(room));
        tx
    } else {
        tx + c.text(tx, cy, &s.query, text::DATA, Some(room))
    };
    let (cw, ch) = (c.px(size::FOCUS_RING), c.px(space::XL));
    let caret_x = caret_x.min(counter_left.max(tx));
    c.fill(rect(caret_x, cy - ch / 2.0, cw, ch), CYAN, 0.0);
}
