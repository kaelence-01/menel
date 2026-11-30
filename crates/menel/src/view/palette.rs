//! Command palette overlay: dims the window and draws a centred box over it.

use super::canvas::{Canvas, Style, rect};
use super::theme::{CYAN, NEBULA_2, OBSIDIAN, SILVER, STAR, VOID};
use super::vm::{Hit, PaletteView};

const MAX_ROWS: usize = 12;
const INPUT_H: f32 = 44.0;
const ROW_H: f32 = 30.0;

pub(super) fn draw(c: &mut Canvas<'_>, p: &PaletteView, width: f32, height: f32) {
    c.fill(rect(0.0, 0.0, width, height), VOID.with_alpha(170), 0.0);

    let (input_h, row_h) = (c.px(INPUT_H), c.px(ROW_H));
    let box_w = c.px(640.0).min(width - c.px(64.0)).max(0.0);
    let x = (width - box_w) / 2.0;
    let y = height * 0.12;

    let sep = c.px(1.0);
    let below_input = y + input_h + sep;
    let room = (height - c.px(24.0) - below_input).max(0.0);
    let rows = p
        .items
        .len()
        .min(MAX_ROWS)
        .min((room / row_h).floor() as usize);
    let list_h = if !p.items.is_empty() {
        sep + rows as f32 * row_h
    } else if !p.query.is_empty() {
        row_h
    } else {
        0.0
    };
    let area = rect(x, y, box_w, input_h + list_h);

    // The app picks the last registered hit under the pointer, so the dismiss regions are four
    // strips around the box and not the whole window: a click inside the box but between items
    // must not close the palette.
    let (right, bottom) = (area.x + area.w, area.y + area.h);
    let strips = [
        rect(0.0, 0.0, width, area.y),
        rect(0.0, bottom, width, height - bottom),
        rect(0.0, area.y, area.x, area.h),
        rect(right, area.y, width - right, area.h),
    ];
    for s in strips {
        if s.w > 0.0 && s.h > 0.0 {
            c.hit(s, Hit::PaletteDismiss);
        }
    }

    c.fill(area, OBSIDIAN, 8.0);
    c.outline(area, NEBULA_2);

    let pad = c.px(16.0);
    let cy = y + input_h / 2.0;
    let inner = (box_w - 2.0 * pad).max(0.0);
    let mut tx = x + pad;
    tx += c.text(tx, cy, &p.prompt, Style::ui(CYAN, 13.0).bold(), Some(inner)) + c.px(10.0);
    let room = (x + box_w - pad - tx).max(0.0);
    let caret_x = if p.query.is_empty() {
        c.text(tx, cy, &p.placeholder, Style::ui(SILVER, 13.0), Some(room));
        tx
    } else {
        tx + c.text(tx, cy, &p.query, Style::ui(STAR, 14.0), Some(room))
    };
    let (cw, ch) = (c.px(2.0), c.px(18.0));
    let caret_x = caret_x.min(x + box_w - pad);
    c.fill(rect(caret_x, cy - ch / 2.0, cw, ch), CYAN, 0.0);

    if p.items.is_empty() {
        if !p.query.is_empty() {
            c.text(
                x + pad,
                y + input_h + row_h / 2.0,
                "No matching command",
                Style::ui(SILVER, 12.0),
                Some(inner),
            );
        }
        return;
    }

    c.fill(rect(x, y + input_h, box_w, sep), NEBULA_2, 0.0);
    let selected = p.selected.map(|s| s.min(p.items.len() - 1));
    let first = match selected {
        Some(s) if s >= rows => s + 1 - rows,
        _ => 0,
    };
    for (slot, (i, item)) in p
        .items
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .enumerate()
    {
        let row = rect(x, below_input + slot as f32 * row_h, box_w, row_h);
        let rcy = row.y + row_h / 2.0;
        if selected == Some(i) {
            c.fill(row, NEBULA_2, 4.0);
        }
        let hint_left = if item.hint.is_empty() {
            x + box_w - pad
        } else {
            c.text_right(x + box_w - pad, rcy, &item.hint, Style::ui(SILVER, 12.0))
        };
        let label_room = (hint_left - c.px(12.0) - (x + pad)).max(0.0);
        c.text(
            x + pad,
            rcy,
            &item.label,
            Style::ui(STAR, 13.0),
            Some(label_room),
        );
        c.hit(row, Hit::PaletteItem(i));
    }
}
