//! The branch and worktree switcher (ADR-0014 §5): a palette-sized card with the repository and
//! branch as its title, a search field, and sections of branches, or the message of a request in
//! flight, a confirmation or a refusal.

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::palette::{dismiss_outside, input_line};
use super::theme::{
    CYAN, NEBULA, NEBULA_2, OBSIDIAN, SCRIM, SILVER, STAR, radius, size, space, text,
};
use super::ui::{self, ButtonKind};
use super::vm::{Hit, PaletteItem, SwitcherBody, SwitcherRow, SwitcherView};

const MAX_ROWS: usize = 12;
const OPEN_AS_TAB: &str = "Open as tab";
const PLACEHOLDER: &str = "Search · Enter switches · Ctrl+Enter opens a tab · Esc closes";

pub(super) fn draw(c: &mut Canvas<'_>, sw: &SwitcherView, width: f32, height: f32) {
    c.fill(rect(0.0, 0.0, width, height), SCRIM, 0.0);

    let (title_h, input_h, row_h) = (
        c.px(size::SECTION_H),
        c.px(size::ROW_H),
        c.px(size::SECTION_H),
    );
    let margin = c.px(space::XXL);
    let box_w = c.px(size::PALETTE_W).min(width - 2.0 * margin).max(0.0);
    let x = (width - box_w) / 2.0;
    let y = c.px(size::PALETTE_TOP);
    let (sep, list_pad, pad) = (c.px(size::BORDER), c.px(space::XS), c.px(space::XL));
    let inner = (box_w - 2.0 * pad).max(0.0);

    let top = y + title_h + sep;
    let room = (height - margin - top - input_h - sep - 2.0 * list_pad).max(0.0);
    let visible = MAX_ROWS.min((room / row_h).floor() as usize);

    let body_h = match &sw.body {
        SwitcherBody::Loading => input_h + row_h,
        SwitcherBody::List { rows, .. } if rows.is_empty() => input_h + row_h,
        SwitcherBody::List { rows, .. } => {
            input_h + sep + 2.0 * list_pad + rows.len().min(visible) as f32 * row_h
        }
        SwitcherBody::Working { .. } => input_h,
        SwitcherBody::Notice {
            text, error, items, ..
        } => {
            let message = if *error {
                ui::error_block_height(c, inner, text)
            } else {
                notice_lines(c, text, inner).len() as f32 * c.px(space::XL)
            };
            pad + message + pad + items.len() as f32 * row_h + list_pad
        }
    };
    let area = rect(x, y, box_w, title_h + sep + body_h);
    dismiss_outside(c, area, width, height);
    c.fill_bordered(area, OBSIDIAN, radius::CARD, NEBULA_2);

    title(c, sw, rect(x, y, box_w, title_h));
    c.fill(rect(x, y + title_h, box_w, sep), NEBULA, 0.0);

    match &sw.body {
        SwitcherBody::Loading => {
            search(c, sw, x, top, box_w, input_h);
            let cy = top + input_h + row_h / 2.0;
            c.text(x + pad, cy, "Loading branches…", text::META, Some(inner));
        }
        SwitcherBody::List { rows, selected } => {
            search(c, sw, x, top, box_w, input_h);
            let below = top + input_h;
            if rows.is_empty() {
                let note = if sw.query.is_empty() {
                    "No branches"
                } else {
                    "No matching branch"
                };
                c.text(x + pad, below + row_h / 2.0, note, text::META, Some(inner));
            } else {
                c.fill(rect(x, below, box_w, sep), NEBULA, 0.0);
                let list = rect(
                    x + list_pad,
                    below + sep + list_pad,
                    box_w - 2.0 * list_pad,
                    row_h,
                );
                list_rows(c, rows, *selected, visible, list, pad - list_pad);
            }
        }
        SwitcherBody::Working { text: what } => {
            let cy = top + input_h / 2.0;
            let hint_left = c.text_right(x + box_w - pad, cy, "Esc closes", text::META);
            let room = (hint_left - c.px(space::L) - (x + pad)).max(0.0);
            c.text(x + pad, cy, what, text::BODY, Some(room));
        }
        SwitcherBody::Notice {
            text: message,
            error,
            items,
            selected,
        } => {
            let mut ty = top + pad;
            if *error {
                ty += ui::error_block(c, x + pad, ty, inner, message).h;
            } else {
                let line_h = c.px(space::XL);
                for line in notice_lines(c, message, inner) {
                    c.text(x + pad, ty + line_h / 2.0, &line, text::BODY, Some(inner));
                    ty += line_h;
                }
            }
            ty += pad;
            let row_x = x + list_pad;
            let row_w = (box_w - 2.0 * list_pad).max(0.0);
            for (i, item) in items.iter().enumerate() {
                let row = rect(row_x, ty + i as f32 * row_h, row_w, row_h);
                ui::list_row(c, row, i == *selected);
                item_text(c, item, row, pad - list_pad);
                c.hit(row, Hit::PaletteItem(i));
            }
        }
    }
}

fn notice_lines(c: &mut Canvas<'_>, message: &str, w: f32) -> Vec<String> {
    ui::wrap_lines(c, message, text::BODY, w)
}

/// The repository, then the current branch as a Git chip.
fn title(c: &mut Canvas<'_>, sw: &SwitcherView, band: Rect) {
    let (pad, gap) = (c.px(space::XL), c.px(space::L));
    let cy = band.y + band.h / 2.0;
    let room = (band.w - 2.0 * pad).max(0.0);
    let name_w = c.width(&sw.repo, text::TITLE).min(room / 2.0);
    let mut x = band.x + pad;
    x += c.text(x, cy, &sw.repo, text::TITLE, Some(name_w)) + gap;
    if ui::git_chip_width(c, &sw.chip) <= band.x + band.w - pad - x {
        ui::git_chip(c, x, cy, &sw.chip);
    }
}

fn search(c: &mut Canvas<'_>, sw: &SwitcherView, x: f32, y: f32, w: f32, h: f32) {
    input_line(c, x, y, w, h, "Branch", &sw.query, PLACEHOLDER);
}

/// The window of `rows` that shows `selected`. `list` is the first row's rectangle, the others
/// follow below it; `inset` is the distance from its left edge to the text.
fn list_rows(
    c: &mut Canvas<'_>,
    rows: &[SwitcherRow],
    selected: Option<usize>,
    visible: usize,
    list: Rect,
    inset: f32,
) {
    let mut first = match selected {
        Some(s) if s >= visible => s + 1 - visible,
        _ => 0,
    };
    if let Some(s) = selected
        && first == s
        && first > 0
        && matches!(rows[first - 1], SwitcherRow::Heading(_))
        && visible > 1
    {
        first -= 1;
    }
    for (slot, (i, row)) in rows
        .iter()
        .enumerate()
        .skip(first)
        .take(visible)
        .enumerate()
    {
        let r = rect(list.x, list.y + slot as f32 * list.h, list.w, list.h);
        let cy = r.y + r.h / 2.0;
        match row {
            SwitcherRow::Heading(title) => {
                let st = text::SECTION;
                c.text(
                    r.x + inset,
                    cy,
                    &title.to_uppercase(),
                    st,
                    Some((r.w - 2.0 * inset).max(0.0)),
                );
            }
            SwitcherRow::Branch {
                label,
                detail,
                marked,
                open_tab,
            } => {
                let is_selected = selected == Some(i);
                ui::list_row(c, r, is_selected);
                c.hit(r, Hit::PaletteItem(i));
                let right = r.x + r.w - inset;
                let mut limit = right;
                if is_selected && *open_tab {
                    let h = c.px(size::CONTROL_H);
                    let button =
                        ui::button(c, right, cy - h / 2.0, OPEN_AS_TAB, ButtonKind::Secondary);
                    c.hit(button, Hit::PaletteAction(i));
                    limit = button.x - c.px(space::L);
                }
                let mark = c.px(size::STATUS_MARK);
                if *marked {
                    c.fill(
                        rect(r.x + inset, cy - mark / 2.0, mark, mark),
                        CYAN,
                        size::STATUS_MARK / 2.0,
                    );
                }
                let mut tx = r.x + inset + mark + c.px(space::S);
                let label_room = (limit - tx).max(0.0);
                let label_w = c.width(label, text::BODY).min(label_room);
                c.text(tx, cy, label, text::BODY.color(STAR), Some(label_w));
                tx += label_w + c.px(space::L);
                if !detail.is_empty() {
                    c.text(
                        tx,
                        cy,
                        detail,
                        text::DATA.color(SILVER),
                        Some((limit - tx).max(0.0)),
                    );
                }
            }
        }
    }
}

fn item_text(c: &mut Canvas<'_>, item: &PaletteItem, row: Rect, inset: f32) {
    let cy = row.y + row.h / 2.0;
    let right = row.x + row.w - inset;
    let hint_left = if item.hint.is_empty() {
        right
    } else {
        c.text_right(right, cy, &item.hint, text::DATA.color(SILVER))
    };
    let room = (hint_left - c.px(space::L) - (row.x + inset)).max(0.0);
    c.text(row.x + inset, cy, &item.label, text::BODY, Some(room));
}
