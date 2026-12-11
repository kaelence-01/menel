//! Components of the MENEL design system (ADR-0009, `docs/product/ui.md`). Screens compose these
//! instead of drawing raw rectangles and text; every colour and size comes from `super::theme`.
//!
//! Conventions: positions and sizes are physical pixels (as `Canvas` uses them) except where a
//! parameter says logical; text is vertically centred on `cy`; a component returns the rectangle
//! it covered, so callers can place the next one and register hit regions.

use menel_render::{Icon, Rect, Rgba};

use super::canvas::{Canvas, Style, rect};
use super::theme::{
    CYAN, DIM, DROP_FILL, FAILED, NEBULA, NEBULA_2, OBSIDIAN, SCRIM, SILVER, STAR, VOID, WAITING,
    WORKING, project_tint, radius, size, space, status_color, status_icon, text,
};
use super::vm::Dot;
use crate::layout::Side;

mod catalogue;
#[cfg(test)]
mod tests;

const BADGE_TEXT: f32 = 10.0;
const MONOGRAM_TEXT: f32 = 9.0;

/// Fill of controls drawn only as an outline.
fn transparent() -> Rgba {
    VOID.with_alpha(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonKind {
    /// CYAN fill: the one main action of a card or dialog.
    Primary,
    Secondary,
}

/// A card: OBSIDIAN fill, NEBULA border, `radius::CARD`.
pub(crate) fn card(c: &mut Canvas<'_>, r: Rect) {
    c.fill_bordered(r, OBSIDIAN, radius::CARD, NEBULA);
}

/// A `size::SECTION_H` band at the top of a card: `title` in capitals with `text::SECTION`, and a
/// NEBULA divider under it. Returns the band; the caller may put an action at its right.
pub(crate) fn section_heading(c: &mut Canvas<'_>, card: Rect, title: &str) -> Rect {
    let band = rect(card.x, card.y, card.w, c.px(size::SECTION_H));
    let pad = c.px(space::L);
    let cy = band.y + band.h / 2.0;
    c.text(
        band.x + pad,
        cy,
        &title.to_uppercase(),
        text::SECTION,
        Some((band.w - 2.0 * pad).max(0.0)),
    );
    let line = c.px(size::BORDER);
    c.fill(
        rect(band.x, band.y + band.h - line, band.w, line),
        NEBULA,
        0.0,
    );
    band
}

/// The status shape alone (`theme::status_icon`, `theme::status_color`), `size::STATUS_MARK`
/// wide, centred on `(cx, cy)`. The shell dot is drawn at 5/7 of that.
pub(crate) fn status_mark(c: &mut Canvas<'_>, cx: f32, cy: f32, dot: Dot) {
    mark_in(c, cx, cy, dot, status_color(dot));
}

/// [`status_mark`] with another colour; the shape still tells the status.
fn mark_in(c: &mut Canvas<'_>, cx: f32, cy: f32, dot: Dot, color: Rgba) {
    let full = c.px(size::STATUS_MARK);
    // The shell dot is a quiet "a shell is running", so it is smaller than an agent's mark.
    let side = if dot == Dot::Shell {
        (full * 5.0 / 7.0).round()
    } else {
        full
    };
    let r = rect(cx - side / 2.0, cy - side / 2.0, side, side);
    c.icon(r, status_icon(dot), color);
}

/// A status chip from its left edge `x`: NEBULA_2 border, `radius::CONTROL`, `size::CHIP_H` high,
/// the status mark and `label` in `text::LABEL` at 11 px, both in the status colour, except Shell
/// and Ended labels in SILVER.
pub(crate) fn status_chip(c: &mut Canvas<'_>, x: f32, cy: f32, dot: Dot, label: &str) -> Rect {
    let color = status_color(dot);
    let label_color = if matches!(dot, Dot::Shell | Dot::Ended) {
        SILVER
    } else {
        color
    };
    let st = chip_label_style().color(label_color);
    let (pad, gap, mark) = (c.px(space::S), c.px(space::XS), c.px(size::STATUS_MARK));
    let h = c.px(size::CHIP_H);
    let w = status_chip_width(c, label);
    let r = rect(x, cy - h / 2.0, w, h);
    c.fill_bordered(r, transparent(), radius::CONTROL, NEBULA_2);
    status_mark(c, r.x + pad + mark / 2.0, cy, dot);
    c.text(r.x + pad + mark + gap, cy, label, st, None);
    r
}

/// The width [`status_chip`] takes for `label`, to lay out a row before drawing it.
pub(crate) fn status_chip_width(c: &mut Canvas<'_>, label: &str) -> f32 {
    let (pad, gap, mark) = (c.px(space::S), c.px(space::XS), c.px(size::STATUS_MARK));
    pad + mark + gap + c.width(label, chip_label_style()) + pad
}

fn chip_label_style() -> Style {
    Style {
        size: text::META.size,
        ..text::LABEL
    }
}

/// A button whose right edge is `right` and top is `top`, `size::CONTROL_H` high, label in
/// `text::LABEL`. Primary: CYAN fill, VOID label. Secondary: NEBULA fill, NEBULA_2 border, STAR
/// label.
pub(crate) fn button(
    c: &mut Canvas<'_>,
    right: f32,
    top: f32,
    label: &str,
    kind: ButtonKind,
) -> Rect {
    let st = text::LABEL;
    let pad = c.px(space::XL);
    let h = c.px(size::CONTROL_H);
    let w = c.width(label, st) + 2.0 * pad;
    let r = rect(right - w, top, w, h);
    let label_color = match kind {
        ButtonKind::Primary => {
            c.fill(r, CYAN, radius::CONTROL);
            VOID
        }
        ButtonKind::Secondary => {
            c.fill_bordered(r, NEBULA, radius::CONTROL, NEBULA_2);
            STAR
        }
    };
    c.text(r.x + pad, top + h / 2.0, label, st.color(label_color), None);
    r
}

/// A count pill whose right edge is `right`: `size::BADGE` high, at least as wide, `count` in
/// `text::DATA` at 10 px, VOID on `fill`.
pub(crate) fn badge(c: &mut Canvas<'_>, right: f32, cy: f32, count: u32, fill: Rgba) -> Rect {
    let st = Style {
        size: BADGE_TEXT,
        ..text::DATA.color(VOID)
    };
    let label = count.to_string();
    let h = c.px(size::BADGE);
    let w = (c.width(&label, st) + 2.0 * c.px(space::S)).max(h);
    let r = rect(right - w, cy - h / 2.0, w, h);
    c.fill(r, fill, size::BADGE / 2.0);
    c.text_centred(r.x, r.w, cy, &label, st);
    r
}

/// A project's monogram tile from its left edge `x`, `side` logical px square and centred on
/// `cy`: `letters` in `text::TITLE` at 9 px. With a project `color` the text is in that colour on
/// a tint of it; without one, STAR on NEBULA_2.
pub(crate) fn monogram(
    c: &mut Canvas<'_>,
    x: f32,
    cy: f32,
    side: f32,
    letters: &str,
    color: Option<Rgba>,
) -> Rect {
    let s = c.px(side);
    let r = rect(x, cy - s / 2.0, s, s);
    let (fill, ink) = match color {
        Some(p) => (project_tint(p), p),
        None => (NEBULA_2, STAR),
    };
    c.fill(r, fill, radius::CONTROL);
    let st = Style {
        size: MONOGRAM_TEXT,
        ..text::TITLE.color(ink)
    };
    c.text_centred(r.x, r.w, cy, letters, st);
    r
}

/// A square `size::SYMBOL` control whose right edge is `right`, centred on `cy`, with `glyph` in
/// `text::LABEL`: the Secondary button's fill and border.
pub(crate) fn icon_button(c: &mut Canvas<'_>, right: f32, cy: f32, glyph: &str) -> Rect {
    let s = c.px(size::SYMBOL);
    let r = rect(right - s, cy - s / 2.0, s, s);
    c.fill_bordered(r, NEBULA, radius::CONTROL, NEBULA_2);
    c.text_centred(r.x, r.w, cy, glyph, text::LABEL);
    r
}

/// A keyboard shortcut from its left edge `x`: `keys` in `text::DATA` SILVER, NEBULA_2 border,
/// `radius::CONTROL`.
pub(crate) fn kbd(c: &mut Canvas<'_>, x: f32, cy: f32, keys: &str) -> Rect {
    let st = text::DATA.color(SILVER);
    let pad = c.px(space::S);
    let h = c.px(size::CHIP_H);
    let r = rect(x, cy - h / 2.0, c.width(keys, st) + 2.0 * pad, h);
    c.fill_bordered(r, transparent(), radius::CONTROL, NEBULA_2);
    c.text(r.x + pad, cy, keys, st, None);
    r
}

/// A horizontal bar `size::METER_H` high, vertically centred in `r`: NEBULA track and a fill of
/// `fraction` (clamped to 0..=1) in WORKING, WAITING from 0.8, FAILED from 1.0 (unclamped value).
pub(crate) fn meter(c: &mut Canvas<'_>, r: Rect, fraction: f32) {
    let h = c.px(size::METER_H);
    let y = r.y + (r.h - h) / 2.0;
    let radius = size::METER_H / 2.0;
    c.fill(rect(r.x, y, r.w, h), NEBULA, radius);
    let value = if fraction.is_finite() { fraction } else { 0.0 };
    let w = r.w * value.clamp(0.0, 1.0);
    if w <= 0.0 {
        return;
    }
    let color = if value >= 1.0 {
        FAILED
    } else if value >= 0.8 {
        WAITING
    } else {
        WORKING
    };
    c.fill(rect(r.x, y, w, h), color, radius);
}

/// The newest samples (oldest first) as thin bars along the bottom of `r`, scaled to the largest
/// sample; one bar per physical column pair at most, the newest at the right. Nothing for an
/// empty slice or all zeros.
pub(crate) fn sparkline(c: &mut Canvas<'_>, r: Rect, samples: &[f32], color: Rgba) {
    let max = samples.iter().copied().fold(0.0_f32, f32::max);
    let fit = (r.w / 2.0).floor() as usize;
    if samples.is_empty() || max <= 0.0 || fit == 0 {
        return;
    }
    let shown = &samples[samples.len().saturating_sub(fit)..];
    let n = shown.len() as f32;
    let pitch = (r.w / n).min(c.px(space::XS));
    let bar_w = (pitch - c.px(size::BORDER)).max(1.0);
    for (i, v) in shown.iter().enumerate() {
        if v.is_nan() || *v <= 0.0 {
            continue;
        }
        let h = (r.h * v / max).max(1.0);
        let x = r.x + r.w - (n - i as f32) * pitch;
        c.fill(rect(x, r.y + r.h - h, bar_w, h), color, 0.0);
    }
}

/// A list row background: NEBULA with a CYAN `size::ROW_EDGE` left edge when `selected`, nothing
/// otherwise. `radius::CONTROL`.
pub(crate) fn list_row(c: &mut Canvas<'_>, r: Rect, selected: bool) {
    if !selected {
        return;
    }
    c.fill(r, NEBULA, radius::CONTROL);
    c.fill(rect(r.x, r.y, c.px(size::ROW_EDGE), r.h), CYAN, 0.0);
}

/// The brand lockup from its left edge `x`: the symbol (`size::SYMBOL`, CYAN) and `MENEL` in
/// `text::BRAND`, `space::M` apart.
pub(crate) fn lockup(c: &mut Canvas<'_>, x: f32, cy: f32) -> Rect {
    let sym = c.px(size::SYMBOL);
    let gap = c.px(space::M);
    let top = cy - sym / 2.0;
    c.icon(rect(x, top, sym, sym), Icon::Symbol, CYAN);
    let w = c.text(x + sym + gap, cy, "MENEL", text::BRAND, None);
    rect(x, top, sym + gap + w, sym)
}

fn tab_label(label: &str, depth: u8) -> String {
    if depth > 0 {
        format!("↳ {label}")
    } else {
        label.to_string()
    }
}

/// The width [`tab`] takes, to lay out a row before drawing it.
pub(crate) fn tab_width(c: &mut Canvas<'_>, label: &str, depth: u8) -> f32 {
    let (pad, gap, mark) = (c.px(space::M), c.px(space::XS), c.px(size::STATUS_MARK));
    let natural = pad + mark + gap + c.width(&tab_label(label, depth), text::LABEL) + pad;
    natural.min(c.px(size::TAB_MAX_W))
}

/// A tab of the project tab bar from its left edge `x`, `size::TAB_BAR_H` high and centred on
/// `cy`: the status mark, `↳` before a sub-agent, and `label` in `text::LABEL`, SILVER, or STAR
/// when `focused`, which also draws a CYAN `size::FOCUS_RING` underline. A `hidden` tab (not in
/// the layout) has DIM text and a DIM mark: it keeps the status shape, so it never reads by
/// colour alone.
#[allow(
    clippy::too_many_arguments,
    reason = "one argument per visual state of a tab"
)]
pub(crate) fn tab(
    c: &mut Canvas<'_>,
    x: f32,
    cy: f32,
    label: &str,
    dot: Dot,
    depth: u8,
    hidden: bool,
    focused: bool,
) -> Rect {
    let (pad, gap, mark) = (c.px(space::M), c.px(space::XS), c.px(size::STATUS_MARK));
    let h = c.px(size::TAB_BAR_H);
    let r = rect(x, cy - h / 2.0, tab_width(c, label, depth), h);
    let (ink, mark_color) = match (hidden, focused) {
        (true, _) => (DIM, DIM),
        (false, true) => (STAR, status_color(dot)),
        (false, false) => (SILVER, status_color(dot)),
    };
    mark_in(c, r.x + pad + mark / 2.0, cy, dot, mark_color);
    let label_x = r.x + pad + mark + gap;
    c.text(
        label_x,
        cy,
        &tab_label(label, depth),
        text::LABEL.color(ink),
        Some((r.x + r.w - pad - label_x).max(0.0)),
    );
    if focused {
        let ring = c.px(size::FOCUS_RING);
        c.fill(rect(r.x, r.y + r.h - ring, r.w, ring), CYAN, 0.0);
    }
    r
}

/// A row of small buttons, `labels` left to right, ending at `right` and centred on `cy`; the
/// `selected` one has a CYAN border and STAR text, the others NEBULA_2 and SILVER. Returns one
/// rectangle per label.
pub(crate) fn segmented(
    c: &mut Canvas<'_>,
    right: f32,
    cy: f32,
    labels: &[&str],
    selected: Option<usize>,
) -> Vec<Rect> {
    let st = chip_label_style();
    let (pad, gap, h) = (c.px(space::M), c.px(space::XS), c.px(size::SEGMENT_H));
    let mut edge = right;
    let mut rects = Vec::with_capacity(labels.len());
    for (i, label) in labels.iter().enumerate().rev() {
        let w = c.width(label, st) + 2.0 * pad;
        let r = rect(edge - w, cy - h / 2.0, w, h);
        let (border, ink) = if selected == Some(i) {
            (CYAN, STAR)
        } else {
            (NEBULA_2, SILVER)
        };
        c.fill_bordered(r, NEBULA, radius::CONTROL, border);
        c.text_centred(r.x, r.w, cy, label, st.color(ink));
        edge = r.x - gap;
        rects.push(r);
    }
    rects.reverse();
    rects
}

/// Where a dragged pane or tab would dock: `r` (physical px) tinted with CYAN at low alpha and
/// outlined by a CYAN `size::FOCUS_RING`. Draw it in the popup layer, so it covers the terminals.
pub(crate) fn drop_preview(c: &mut Canvas<'_>, r: Rect) {
    c.fill(r, DROP_FILL, radius::CARD);
    c.ring(r, CYAN, radius::CARD, size::FOCUS_RING);
}

/// The split picker over `pane`: a SCRIM, a 3x3 pad with an arrow button on each side of an empty
/// centre, and the META hint under it, in two lines when `pane` is too narrow for one. Returns
/// the four buttons for hit regions. Draw it in the popup layer.
pub(crate) fn direction_picker(c: &mut Canvas<'_>, pane: Rect) -> [(Side, Rect); 4] {
    c.fill(pane, SCRIM, radius::CARD);
    let (btn, gap) = (c.px(size::PICKER_BTN), c.px(space::XS));
    let pad = 3.0 * btn + 2.0 * gap;
    let line = c.px(space::XL);
    let room = (pane.w - 2.0 * c.px(space::L)).max(0.0);
    let hint = PICKER_HINT;
    let lines: Vec<&str> = if c.width(hint, text::META) <= room {
        vec![hint]
    } else {
        hint.split(" · ").collect()
    };
    let total = pad + c.px(space::M) + line * lines.len() as f32;
    let x0 = (pane.x + (pane.w - pad) / 2.0).floor();
    let y0 = (pane.y + (pane.h - total) / 2.0).floor().max(pane.y);
    let arrows = [
        (Side::Up, 1.0, 0.0, "↑"),
        (Side::Left, 0.0, 1.0, "←"),
        (Side::Right, 2.0, 1.0, "→"),
        (Side::Down, 1.0, 2.0, "↓"),
    ];
    let buttons = arrows.map(|(side, col, row, glyph)| {
        let r = rect(x0 + col * (btn + gap), y0 + row * (btn + gap), btn, btn);
        c.fill_bordered(r, NEBULA, radius::CONTROL, NEBULA_2);
        c.text_centred(r.x, r.w, r.y + r.h / 2.0, glyph, text::LABEL);
        (side, r)
    });
    let mut cy = y0 + pad + c.px(space::M) + line / 2.0;
    for l in lines {
        c.text_centred(pane.x, pane.w, cy, l, text::META);
        cy += line;
    }
    buttons
}

const PICKER_HINT: &str = "Arrow keys choose where the new pane goes · Esc cancels";

pub(crate) use catalogue::catalogue;
