//! Command palette overlay: dims the window and draws a centred card over it.

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::theme::{CYAN, ELEVATED, NEBULA, SCRIM, SILVER, radius, size, space, text};
use super::ui;
use super::vm::{Hit, PaletteView};

const MAX_ROWS: usize = 12;

pub(super) fn draw(c: &mut Canvas<'_>, p: &PaletteView, width: f32, height: f32) {
    if let Some(sw) = &p.switcher {
        return super::switcher::draw(c, sw, width, height);
    }
    if let Some(f) = &p.folder {
        return super::folder::draw(c, f, width, height);
    }
    c.fill(rect(0.0, 0.0, width, height), SCRIM, 0.0);

    let (input_h, row_h) = (c.px(size::ROW_H), c.px(size::SECTION_H));
    let margin = c.px(space::XXL);
    let box_w = c.px(size::PALETTE_W).min(width - 2.0 * margin).max(0.0);
    let x = (width - box_w) / 2.0;
    let y = c.px(size::PALETTE_TOP);

    let sep = c.px(size::BORDER);
    let list_pad = c.px(space::XS);
    let below_input = y + input_h + sep + list_pad;
    let room = (height - margin - below_input - list_pad).max(0.0);
    let rows = p
        .items
        .len()
        .min(MAX_ROWS)
        .min((room / row_h).floor() as usize);
    let list_h = if !p.items.is_empty() {
        sep + 2.0 * list_pad + rows as f32 * row_h
    } else if !p.query.is_empty() {
        row_h
    } else {
        0.0
    };
    let area = rect(x, y, box_w, input_h + list_h);

    dismiss_outside(c, area, width, height);

    c.fill_bordered(area, ELEVATED, radius::CARD, NEBULA);

    let pad = c.px(space::XL);
    let inner = (box_w - 2.0 * pad).max(0.0);
    input_line(c, x, y, box_w, input_h, &p.prompt, &p.query, &p.placeholder);

    if p.items.is_empty() {
        if !p.query.is_empty() {
            c.text(
                x + pad,
                y + input_h + row_h / 2.0,
                "No matching command",
                text::META,
                Some(inner),
            );
        }
        return;
    }

    c.fill(rect(x, y + input_h, box_w, sep), NEBULA, 0.0);
    let selected = p.selected.map(|s| s.min(p.items.len() - 1));
    let first = match selected {
        Some(s) if s >= rows => s + 1 - rows,
        _ => 0,
    };
    let row_x = x + list_pad;
    let row_w = (box_w - 2.0 * list_pad).max(0.0);
    for (slot, (i, item)) in p
        .items
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .enumerate()
    {
        let row = rect(row_x, below_input + slot as f32 * row_h, row_w, row_h);
        let rcy = row.y + row_h / 2.0;
        ui::list_row(c, row, selected == Some(i));
        let hint_left = if item.hint.is_empty() {
            x + box_w - pad
        } else {
            c.text_right(x + box_w - pad, rcy, &item.hint, text::DATA.color(SILVER))
        };
        let label_room = (hint_left - c.px(space::L) - (x + pad)).max(0.0);
        c.text(x + pad, rcy, &item.label, text::BODY, Some(label_room));
        c.hit(row, Hit::PaletteItem(i));
    }
}

/// Registers the four strips around `area` that close the palette when clicked. The app picks the
/// last registered hit under the pointer, so the dismiss regions are strips around the card and
/// not the whole window: a click inside the card but between items must not close it.
pub(super) fn dismiss_outside(c: &mut Canvas<'_>, area: Rect, width: f32, height: f32) {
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
}

/// The input band of a card at `(x, y)`, `w` by `h`: the prompt in CYAN capitals, then the query
/// or the placeholder, and the caret.
#[allow(
    clippy::too_many_arguments,
    reason = "the position, the size and the three texts of one band"
)]
pub(super) fn input_line(
    c: &mut Canvas<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    prompt: &str,
    query: &str,
    placeholder: &str,
) {
    let pad = c.px(space::XL);
    let cy = y + h / 2.0;
    let inner = (w - 2.0 * pad).max(0.0);
    let mut tx = x + pad;
    let prompt = prompt.to_uppercase();
    tx += c.text(tx, cy, &prompt, text::PROMPT.color(CYAN), Some(inner)) + c.px(space::L);
    let room = (x + w - pad - tx).max(0.0);
    let caret_x = if query.is_empty() {
        c.text(tx, cy, placeholder, text::META, Some(room));
        tx
    } else {
        tx + c.text(tx, cy, query, text::DATA, Some(room))
    };
    let (cw, ch) = (c.px(size::FOCUS_RING), c.px(space::XL));
    let caret_x = caret_x.min(x + w - pad);
    c.fill(rect(caret_x, cy - ch / 2.0, cw, ch), CYAN, 0.0);
}
