//! The folder picker (ADR-0025): a palette-sized card with a filter, the system switch and the
//! path as crumbs, shortcuts to known folders, the subfolders, and the folder that would be
//! chosen next to the button that chooses it.

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::palette::{dismiss_outside, input_line};
use super::theme::{DIM, ELEVATED, NEBULA, SCRIM, SILVER, STAR, radius, size, space, text};
use super::ui::{self, ButtonKind, Glyph};
use super::vm::{FolderHit, FolderRow, FolderRowKind, FolderView, Hit};

const MAX_ROWS: usize = 10;
const MAX_PLACE_LINES: usize = 2;
const PLACEHOLDER: &str = "Filter, or type or paste a path";
const ELLIPSIS: &str = "…";

/// One item of the crumb line: a crumb, or the `…` that stands for the ones dropped.
struct Piece {
    text: String,
    /// Index into `FolderView::crumbs`; `None` for the ellipsis.
    index: Option<usize>,
    /// Width reserved for the text, physical px.
    w: f32,
    separator: bool,
}

/// What the layout decided before anything is drawn.
struct Plan {
    rows: usize,
    places: Vec<Vec<(usize, f32, f32)>>,
    two_line_bar: bool,
}

/// The card's measures that do not depend on the content, physical px.
struct Metrics {
    input_h: f32,
    row_h: f32,
    line_h: f32,
    seg_h: f32,
    bar_line_h: f32,
    footer_h: f32,
    sep: f32,
    list_pad: f32,
    pad: f32,
    gap: f32,
    tight: f32,
    inner: f32,
}

pub(super) fn draw(c: &mut Canvas<'_>, f: &FolderView, width: f32, height: f32) {
    c.fill(rect(0.0, 0.0, width, height), SCRIM, 0.0);

    let margin = c.px(space::XXL);
    let box_w = c.px(size::PALETTE_W).min(width - 2.0 * margin).max(0.0);
    let x = (width - box_w) / 2.0;
    let pad = c.px(space::XL);
    let m = Metrics {
        input_h: c.px(size::ROW_H),
        row_h: c.px(size::SECTION_H),
        line_h: c.px(space::XL),
        seg_h: c.px(size::SEGMENT_H),
        bar_line_h: c.px(size::SEGMENT_H) + 2.0 * c.px(size::SEGMENT_INSET),
        footer_h: 2.0 * c.px(space::M) + 2.0 * c.px(space::XL),
        sep: c.px(size::BORDER),
        list_pad: c.px(space::XS),
        pad,
        gap: c.px(space::XL),
        tight: c.px(space::M),
        inner: (box_w - 2.0 * pad).max(0.0),
    };

    let labels: Vec<&str> = f.systems.iter().map(String::as_str).collect();
    let switch_w = switch_width(c, f, &labels);
    let error_h = match &f.note {
        Some(n) if n.error => 2.0 * m.tight + ui::error_block_height(c, m.inner, &n.text),
        _ => 0.0,
    };

    let mut with_places = true;
    let mut plan = make_plan(c, f, &m, switch_w, true);
    let top = c.px(size::PALETTE_TOP);
    let limit = height - margin;
    let wanted = f.rows.len().min(MAX_ROWS);
    loop {
        plan.rows = (0..=wanted)
            .rev()
            .find(|&n| top + card_height(f, &m, &plan, n, error_h) <= limit)
            .unwrap_or(0);
        if top + card_height(f, &m, &plan, plan.rows, error_h) <= limit || !with_places {
            break;
        }
        with_places = false;
        plan = make_plan(c, f, &m, switch_w, false);
    }
    let h = card_height(f, &m, &plan, plan.rows, error_h);
    let y = top.min(limit - h).max(margin.min(top));
    let area = rect(x, y, box_w, h);
    dismiss_outside(c, area, width, height);
    c.fill_bordered(area, ELEVATED, radius::CARD, NEBULA);

    input_line(c, x, y, box_w, m.input_h, "Folder", &f.query, PLACEHOLDER);
    let mut yy = y + m.input_h;

    if has_bar(f) {
        yy = hairline(c, x, yy, box_w, &m);
        yy = bar(c, f, &labels, switch_w, &plan, (x, yy), &m);
    }
    if !plan.places.is_empty() {
        yy = hairline(c, x, yy, box_w, &m);
        yy = places(c, f, &plan, (x, yy), &m);
    }
    if has_list(f, &plan) {
        yy = hairline(c, x, yy, box_w, &m);
        yy = list(c, f, &plan, (x, yy, box_w), &m);
    }
    hairline(c, x, yy, box_w, &m);
    footer(c, f, rect(x, yy + m.sep, box_w, m.footer_h), &m);
}

fn hairline(c: &mut Canvas<'_>, x: f32, y: f32, w: f32, m: &Metrics) -> f32 {
    c.fill(rect(x, y, w, m.sep), NEBULA, 0.0);
    y + m.sep
}

fn switch_width(c: &mut Canvas<'_>, f: &FolderView, labels: &[&str]) -> f32 {
    match &f.fixed {
        Some(name) => ui::text_button_width(c, name),
        None if labels.is_empty() => 0.0,
        None => ui::segmented_width(c, labels),
    }
}

fn has_bar(f: &FolderView) -> bool {
    f.fixed.is_some() || !f.systems.is_empty() || !f.crumbs.is_empty()
}

fn has_list(f: &FolderView, plan: &Plan) -> bool {
    plan.rows > 0 || f.note.is_some()
}

fn make_plan(
    c: &mut Canvas<'_>,
    f: &FolderView,
    m: &Metrics,
    switch_w: f32,
    with_places: bool,
) -> Plan {
    let first_room = if switch_w > 0.0 {
        m.inner - switch_w - m.gap
    } else {
        m.inner
    };
    let last = f.crumbs.last().map_or(0.0, |l| c.width(l, text::DATA));
    let two_line_bar = switch_w > 0.0 && !f.crumbs.is_empty() && last > first_room;

    let mut lines: Vec<Vec<(usize, f32, f32)>> = Vec::new();
    if with_places {
        let gap = c.px(space::S);
        let mut line: Vec<(usize, f32, f32)> = Vec::new();
        let mut cursor = 0.0;
        for (i, label) in f.places.iter().enumerate() {
            let w = ui::text_button_width(c, label);
            if w > m.inner {
                continue;
            }
            if !line.is_empty() && cursor + gap + w > m.inner {
                lines.push(std::mem::take(&mut line));
                cursor = 0.0;
                if lines.len() == MAX_PLACE_LINES {
                    break;
                }
            }
            let at = if line.is_empty() { 0.0 } else { cursor + gap };
            line.push((i, at, w));
            cursor = at + w;
        }
        if !line.is_empty() && lines.len() < MAX_PLACE_LINES {
            lines.push(line);
        }
    }
    Plan {
        rows: 0,
        places: lines,
        two_line_bar,
    }
}

/// Height of the card showing `rows` rows.
fn card_height(f: &FolderView, m: &Metrics, plan: &Plan, rows: usize, error_h: f32) -> f32 {
    let mut h = m.input_h;
    if has_bar(f) {
        h += m.sep + bar_height(m, plan);
    }
    if !plan.places.is_empty() {
        h += m.sep + places_height(m, plan);
    }
    let note = f.note.is_some();
    if rows > 0 || note {
        h += m.sep + error_h;
        if rows > 0 {
            h += 2.0 * m.list_pad + rows as f32 * m.row_h;
        }
        if matches!(&f.note, Some(n) if !n.error) {
            let lead = if rows == 0 { m.tight } else { 0.0 };
            h += lead + m.line_h + m.tight;
        }
    }
    h + m.sep + m.footer_h
}

fn bar_height(m: &Metrics, plan: &Plan) -> f32 {
    let lines = if plan.two_line_bar { 2.0 } else { 1.0 };
    let between = if plan.two_line_bar { m.tight } else { 0.0 };
    2.0 * m.tight + lines * m.bar_line_h + between
}

fn places_height(m: &Metrics, plan: &Plan) -> f32 {
    let n = plan.places.len() as f32;
    2.0 * m.tight + n * m.seg_h + (n - 1.0) * m.tight
}

fn bar(
    c: &mut Canvas<'_>,
    f: &FolderView,
    labels: &[&str],
    switch_w: f32,
    plan: &Plan,
    (x, y): (f32, f32),
    m: &Metrics,
) -> f32 {
    let cy = y + m.tight + m.bar_line_h / 2.0;
    let left = x + m.pad;
    let mut crumbs_x = left;
    let mut room = m.inner;
    if switch_w > 0.0 {
        if let Some(name) = &f.fixed {
            ui::text_button(c, left, cy, name, true, false);
        } else {
            let rects = ui::segmented(c, left + switch_w, cy, labels, Some(f.system));
            for (i, r) in rects.into_iter().enumerate() {
                c.hit(r, Hit::Folder(FolderHit::System(i)));
            }
        }
        if !plan.two_line_bar {
            crumbs_x = left + switch_w + m.gap;
            room = (m.inner - switch_w - m.gap).max(0.0);
        }
    }
    let crumbs_cy = if plan.two_line_bar {
        cy + m.bar_line_h + m.tight
    } else {
        cy
    };
    let pieces = crumb_pieces(c, &f.crumbs, room);
    draw_crumbs(c, &pieces, separator(&f.crumbs), crumbs_x, crumbs_cy, m);
    y + bar_height(m, plan)
}

/// The crumbs that fit in `room`: the tail of the path behind a `…` when the head does not fit,
/// and the last crumb alone, elided, when even that does not.
fn crumb_pieces(c: &mut Canvas<'_>, crumbs: &[String], room: f32) -> Vec<Piece> {
    let n = crumbs.len();
    if n == 0 {
        return Vec::new();
    }
    let separator_gap = c.px(space::S);
    let sep_w = c.width(separator(crumbs), text::DATA) + 2.0 * separator_gap;
    let widths: Vec<f32> = crumbs.iter().map(|k| c.width(k, text::DATA)).collect();
    let after = |i: usize| i + 1 < n && crumbs[i] != "/";
    let ellipsis_w = c.width(ELLIPSIS, text::DATA) + sep_w;

    for start in 0..n {
        let lead = if start > 0 { ellipsis_w } else { 0.0 };
        let total: f32 = lead
            + (start..n)
                .map(|i| widths[i] + if after(i) { sep_w } else { 0.0 })
                .sum::<f32>();
        if total > room && start + 1 < n {
            continue;
        }
        let mut pieces = Vec::new();
        if start > 0 {
            pieces.push(Piece {
                text: ELLIPSIS.to_owned(),
                index: None,
                w: ellipsis_w - sep_w,
                separator: true,
            });
        }
        for i in start..n {
            let w = if i + 1 == n {
                widths[i].min((room - lead).max(0.0))
            } else {
                widths[i]
            };
            pieces.push(Piece {
                text: crumbs[i].clone(),
                index: Some(i),
                w,
                separator: after(i),
            });
        }
        return pieces;
    }
    Vec::new()
}

fn separator(crumbs: &[String]) -> &'static str {
    if crumbs.first().is_some_and(|k| k == "This PC") {
        "\\"
    } else {
        "/"
    }
}

fn draw_crumbs(c: &mut Canvas<'_>, pieces: &[Piece], sep_text: &str, x: f32, cy: f32, m: &Metrics) {
    let gap = c.px(space::S);
    let mut at = x;
    let last = pieces.len().saturating_sub(1);
    for (k, p) in pieces.iter().enumerate() {
        let ink = if k == last { STAR } else { SILVER };
        c.text(at, cy, &p.text, text::DATA.color(ink), Some(p.w));
        if let Some(i) = p.index {
            let r = rect(at, cy - m.seg_h / 2.0, p.w, m.seg_h);
            c.hit(r, Hit::Folder(FolderHit::Crumb(i)));
        }
        at += p.w;
        if p.separator {
            at += gap;
            at += c.text(at, cy, sep_text, text::DATA.color(DIM), None) + gap;
        }
    }
}

fn places(c: &mut Canvas<'_>, f: &FolderView, plan: &Plan, (x, y): (f32, f32), m: &Metrics) -> f32 {
    for (line, items) in plan.places.iter().enumerate() {
        let cy = y + m.tight + m.seg_h / 2.0 + line as f32 * (m.seg_h + m.tight);
        for &(i, at, w) in items {
            let r = ui::text_button(c, x + m.pad + at, cy, &f.places[i], true, false);
            debug_assert!((r.w - w).abs() < 0.5);
            c.hit(r, Hit::Folder(FolderHit::Place(i)));
        }
    }
    y + places_height(m, plan)
}

fn list(
    c: &mut Canvas<'_>,
    f: &FolderView,
    plan: &Plan,
    (x, y, w): (f32, f32, f32),
    m: &Metrics,
) -> f32 {
    let mut yy = y;
    if let Some(n) = f.note.as_ref().filter(|n| n.error) {
        let block = ui::error_block(c, x + m.pad, yy + m.tight, m.inner, &n.text);
        yy = block.y + block.h + m.tight;
    }
    if plan.rows > 0 {
        yy += m.list_pad;
        let selected = f.selected.map(|s| s.min(f.rows.len().saturating_sub(1)));
        let first = match selected {
            Some(s) if s >= plan.rows => s + 1 - plan.rows,
            _ => 0,
        };
        let row_x = x + m.list_pad;
        let row_w = (w - 2.0 * m.list_pad).max(0.0);
        for (slot, (i, row)) in f
            .rows
            .iter()
            .enumerate()
            .skip(first)
            .take(plan.rows)
            .enumerate()
        {
            let r = rect(row_x, yy + slot as f32 * m.row_h, row_w, m.row_h);
            ui::list_row(c, r, selected == Some(i));
            row_content(c, row, r, m.pad - m.list_pad);
            c.hit(r, Hit::PaletteItem(i));
        }
        yy += plan.rows as f32 * m.row_h + m.list_pad;
    }
    if let Some(n) = f.note.as_ref().filter(|n| !n.error) {
        if plan.rows == 0 {
            yy += m.tight;
        }
        c.text(
            x + m.pad,
            yy + m.line_h / 2.0,
            &n.text,
            text::META,
            Some(m.inner),
        );
        yy += m.line_h + m.tight;
    }
    yy
}

fn row_content(c: &mut Canvas<'_>, row: &FolderRow, r: Rect, inset: f32) {
    let cy = r.y + r.h / 2.0;
    let icon = c.px(size::ICON_BOX);
    let right = r.x + r.w - inset;
    let hint = match row.kind {
        FolderRowKind::Up => Some("Backspace"),
        FolderRowKind::Switch => Some("Enter"),
        FolderRowKind::Folder => None,
    };
    let limit = match hint {
        Some(h) => c.text_right(right, cy, h, text::DATA.color(SILVER)) - c.px(space::L),
        None => right,
    };
    let mut tx = r.x + inset;
    match row.kind {
        FolderRowKind::Up => {
            c.text_centred(tx, icon, cy, "↑", text::BODY.color(SILVER));
            tx += icon + c.px(space::M);
        }
        FolderRowKind::Folder => {
            ui::glyph(c, tx + icon / 2.0, cy, Glyph::Folder, SILVER);
            tx += icon + c.px(space::M);
        }
        FolderRowKind::Switch => {}
    }
    let room = (limit - tx).max(0.0);
    let detail_w = if row.detail.is_empty() {
        0.0
    } else {
        c.width(&row.detail, text::DATA).min(room * 0.4) + c.px(space::L)
    };
    let label_w = c
        .width(&row.label, text::BODY)
        .min((room - detail_w).max(0.0));
    c.text(tx, cy, &row.label, text::BODY, Some(label_w));
    if detail_w > 0.0 {
        let dx = tx + label_w + c.px(space::L);
        c.text(
            dx,
            cy,
            &row.detail,
            text::DATA.color(SILVER),
            Some((limit - dx).max(0.0)),
        );
    }
}

fn footer(c: &mut Canvas<'_>, f: &FolderView, band: Rect, m: &Metrics) {
    let kind = if f.can_use {
        ButtonKind::Primary
    } else {
        ButtonKind::Disabled
    };
    let top = band.y + (band.h - c.px(size::CONTROL_H)) / 2.0;
    let button = ui::button(c, band.x + band.w - m.pad, top, &f.action, kind);
    if f.can_use {
        c.hit(button, Hit::Folder(FolderHit::Use));
    }
    let room = (button.x - c.px(space::L) - (band.x + m.pad)).max(0.0);
    let lines = usize::from(!f.target.is_empty()) + usize::from(!f.hint.is_empty());
    let mut cy = band.y + (band.h - lines as f32 * m.line_h) / 2.0 + m.line_h / 2.0;
    if !f.target.is_empty() {
        let shown = ui::clip_value(c, &f.target, text::DATA, room, true);
        c.text(band.x + m.pad, cy, &shown, text::DATA, Some(room));
        cy += m.line_h;
    }
    if !f.hint.is_empty() {
        c.text(band.x + m.pad, cy, &f.hint, text::META, Some(room));
    }
}
