//! Components of the MENEL design system (ADR-0009, `docs/product/ui.md`). Screens compose these
//! instead of drawing raw rectangles and text; every colour and size comes from `super::theme`.
//!
//! Conventions: positions and sizes are physical pixels (as `Canvas` uses them) except where a
//! parameter says logical; text is vertically centred on `cy`; a component returns the rectangle
//! it covered, so callers can place the next one and register hit regions.

use menel_ipc::msg::ProjectColor;
use menel_render::{Icon, Rect, Rgba};

use super::canvas::{Canvas, Style, rect};
use super::theme::{
    CAPTION_CLOSE, CYAN, DIM, DONE, DONE_FILL, DROP_FILL, ELEVATED, FAILED, FAILED_FILL, NEBULA,
    NEBULA_2, OBSIDIAN, SCRIM, SILVER, STAR, VOID, WAITING, WAITING_FILL, WORKING, project_color,
    project_tint, radius, size, space, status_color, status_icon, text,
};
use super::vm::{CaptionKind, Dot, DropdownView, GitChip};
use crate::layout::Side;

mod catalogue;
#[cfg(test)]
mod tests;
mod toml;

#[cfg(test)]
pub(crate) use toml::TomlTok;
pub(crate) use toml::{TomlLine, highlight_toml, toml_view};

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

/// A card: an OBSIDIAN surface with `radius::CARD` and no border; the change of surface
/// separates it from the window (ADR-0019 §3).
pub(crate) fn card(c: &mut Canvas<'_>, r: Rect) {
    c.fill(r, OBSIDIAN, radius::CARD);
}

/// A `size::SECTION_H` band at the top of a card: `title` as given with `text::SECTION`, with no
/// divider: the space under it separates it. Returns the band; the caller may put an action
/// at its right.
pub(crate) fn section_heading(c: &mut Canvas<'_>, card: Rect, title: &str) -> Rect {
    let band = rect(card.x, card.y, card.w, c.px(size::SECTION_H));
    let pad = c.px(space::L);
    let cy = band.y + band.h / 2.0;
    c.text(
        band.x + pad,
        cy,
        title,
        text::SECTION,
        Some((band.w - 2.0 * pad).max(0.0)),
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

/// A status from its left edge `x`, `size::CHIP_H` high: the status mark in its colour and
/// `label` in `text::LABEL` at 11 px, SILVER. No border or fill: the mark's colour and shape and
/// the word tell the status (ADR-0019 §3).
pub(crate) fn status_chip(c: &mut Canvas<'_>, x: f32, cy: f32, dot: Dot, label: &str) -> Rect {
    let st = chip_label_style().color(SILVER);
    let (gap, mark) = (c.px(space::XS), c.px(size::STATUS_MARK));
    let h = c.px(size::CHIP_H);
    let w = status_chip_width(c, label);
    let r = rect(x, cy - h / 2.0, w, h);
    status_mark(c, r.x + mark / 2.0, cy, dot);
    c.text(r.x + mark + gap, cy, label, st, None);
    r
}

/// The width [`status_chip`] takes for `label`, to lay out a row before drawing it.
pub(crate) fn status_chip_width(c: &mut Canvas<'_>, label: &str) -> f32 {
    let (gap, mark) = (c.px(space::XS), c.px(size::STATUS_MARK));
    mark + gap + c.width(label, chip_label_style())
}

fn chip_label_style() -> Style {
    Style {
        size: text::META.size,
        ..text::LABEL
    }
}

/// A pane's or project's Git state from its left edge `x`, `size::CHIP_H` high and centred on `cy`,
/// with no border: `⎇` and the branch in SILVER (the branch in `text::DATA`, ellipsized past
/// `size::GIT_LABEL_MAX_W`), then `●N` in WAITING when files changed, `↑A` and `↓B` in SILVER when
/// non-zero. The glyph uses the UI font because the mono font has no `⎇`.
pub(crate) fn git_chip(c: &mut Canvas<'_>, x: f32, cy: f32, chip: &GitChip) -> Rect {
    let (parts, w) = git_parts(c, chip);
    for p in parts {
        c.text(x + p.dx, cy, &p.label, p.style, p.max_w);
    }
    let h = c.px(size::CHIP_H);
    rect(x, cy - h / 2.0, w, h)
}

/// The width [`git_chip`] takes, to lay out a row before drawing it.
pub(crate) fn git_chip_width(c: &mut Canvas<'_>, chip: &GitChip) -> f32 {
    git_parts(c, chip).1
}

/// One text run of a Git chip, `dx` from its left edge.
struct GitPart {
    dx: f32,
    label: String,
    style: Style,
    max_w: Option<f32>,
}

/// The text runs of a Git chip and its total width.
fn git_parts(c: &mut Canvas<'_>, chip: &GitChip) -> (Vec<GitPart>, f32) {
    let glyph = text::META.color(SILVER);
    let data = text::DATA.color(SILVER);
    let (tight, gap) = (c.px(space::XS), c.px(space::S));
    let mut parts = Vec::new();
    let mut x = 0.0;
    x += c.width(GIT_GLYPH, glyph);
    parts.push(GitPart {
        dx: 0.0,
        label: GIT_GLYPH.to_owned(),
        style: glyph,
        max_w: None,
    });
    x += tight;
    let label_w = c.width(&chip.label, data).min(c.px(size::GIT_LABEL_MAX_W));
    parts.push(GitPart {
        dx: x,
        label: chip.label.clone(),
        style: data,
        max_w: Some(label_w),
    });
    x += label_w;
    let counters = [
        (chip.changed, '●', WAITING),
        (chip.ahead, '↑', SILVER),
        (chip.behind, '↓', SILVER),
    ];
    for (n, mark, color) in counters {
        if n == 0 {
            continue;
        }
        let label = format!("{mark}{n}");
        let st = data.color(color);
        x += gap;
        let w = c.width(&label, st);
        parts.push(GitPart {
            dx: x,
            label,
            style: st,
            max_w: None,
        });
        x += w;
    }
    (parts, x)
}

const GIT_GLYPH: &str = "⎇";

/// A button whose right edge is `right` and top is `top`, `size::CONTROL_H` high, label in
/// `text::LABEL`. Primary: CYAN fill, VOID label. Secondary: NEBULA fill, no border, STAR label.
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
            c.fill(r, NEBULA, radius::CONTROL);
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
/// `text::LABEL`: the Secondary button's fill.
pub(crate) fn icon_button(c: &mut Canvas<'_>, right: f32, cy: f32, glyph: &str) -> Rect {
    let s = c.px(size::SYMBOL);
    let r = rect(right - s, cy - s / 2.0, s, s);
    c.fill(r, NEBULA, radius::CONTROL);
    c.text_centred(r.x, r.w, cy, glyph, text::LABEL);
    r
}

/// A caption button of the integrated title bar filling `r` (ADR-0020): no border, no radius, the
/// glyph from rects like the spike's. `hovered` fills NEBULA, or `CAPTION_CLOSE` for Close, and
/// turns the glyph STAR; `maximized` makes Maximize the restore glyph.
pub(crate) fn caption_button(
    c: &mut Canvas<'_>,
    r: Rect,
    kind: CaptionKind,
    maximized: bool,
    hovered: bool,
) {
    let fill = match (hovered, kind) {
        (false, _) => VOID,
        (true, CaptionKind::Close) => CAPTION_CLOSE,
        (true, _) => NEBULA,
    };
    if hovered {
        c.fill(r, fill, 0.0);
    }
    let ink = if hovered { STAR } else { SILVER };
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (g, line) = (c.px(size::CAPTION_GLYPH), c.px(size::BORDER));
    let square = |c: &mut Canvas<'_>, x: f32, y: f32, side: f32| {
        c.fill_bordered(rect(x, y, side, side), fill, 0.0, ink);
    };
    match kind {
        CaptionKind::Minimize => {
            c.fill(rect((cx - g / 2.0).round(), cy.round(), g, line), ink, 0.0);
        }
        CaptionKind::Maximize if maximized => {
            let o = c.px(size::CAPTION_RESTORE_OFFSET);
            let side = g - o;
            let (x, y) = ((cx - g / 2.0).round(), (cy - g / 2.0).round());
            square(c, x + o, y, side);
            square(c, x, y + o, side);
        }
        CaptionKind::Maximize => {
            square(c, (cx - g / 2.0).round(), (cy - g / 2.0).round(), g);
        }
        CaptionKind::Close => {
            c.text_centred(r.x, r.w, cy, "×", text::LABEL.color(ink));
        }
    }
}

/// A keyboard shortcut from its left edge `x`: `keys` in `text::DATA` SILVER on NEBULA,
/// `radius::CONTROL`.
pub(crate) fn kbd(c: &mut Canvas<'_>, x: f32, cy: f32, keys: &str) -> Rect {
    let st = text::DATA.color(SILVER);
    let pad = c.px(space::S);
    let h = c.px(size::CHIP_H);
    let r = rect(x, cy - h / 2.0, c.width(keys, st) + 2.0 * pad, h);
    c.fill(r, NEBULA, radius::CONTROL);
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

/// A list row background: NEBULA with `radius::CONTROL` when `selected`, nothing otherwise. The
/// change of tone is the selection; no CYAN edge (ADR-0019 §4).
pub(crate) fn list_row(c: &mut Canvas<'_>, r: Rect, selected: bool) {
    if selected {
        c.fill(r, NEBULA, radius::CONTROL);
    }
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

/// A segmented control, `labels` left to right, ending at `right` and centred on `cy`: one
/// OBSIDIAN track behind the segments, the `selected` one on NEBULA_2 with STAR text, the others
/// SILVER on the track. Returns one rectangle per label.
pub(crate) fn segmented(
    c: &mut Canvas<'_>,
    right: f32,
    cy: f32,
    labels: &[&str],
    selected: Option<usize>,
) -> Vec<Rect> {
    let st = chip_label_style();
    let (pad, inset, h) = (
        c.px(space::M),
        c.px(size::SEGMENT_INSET),
        c.px(size::SEGMENT_H),
    );
    let widths: Vec<f32> = labels.iter().map(|l| c.width(l, st) + 2.0 * pad).collect();
    let total: f32 = widths.iter().sum();
    let track = rect(
        right - total - 2.0 * inset,
        cy - h / 2.0 - inset,
        total + 2.0 * inset,
        h + 2.0 * inset,
    );
    if !labels.is_empty() {
        c.fill(track, OBSIDIAN, radius::CONTROL);
    }
    let mut x = track.x + inset;
    let mut rects = Vec::with_capacity(labels.len());
    for (i, (label, w)) in labels.iter().zip(widths).enumerate() {
        let r = rect(x, cy - h / 2.0, w, h);
        let ink = if selected == Some(i) {
            c.fill(r, NEBULA_2, radius::CONTROL);
            STAR
        } else {
            SILVER
        };
        c.text_centred(r.x, r.w, cy, label, st.color(ink));
        x += w;
        rects.push(r);
    }
    rects
}

/// A drawn icon (ADR-0021): rectangles only, so no icon font is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Glyph {
    /// One block: the Focus preset.
    Focus,
    /// A large block and two small ones: Main + stack.
    MainStack,
    /// Three columns.
    Columns,
    /// Two by two.
    Grid,
    /// A window with its right side filled: the side panel.
    PanelRight,
    /// A window with its left side filled: the sidebar.
    SidebarLeft,
}

impl Glyph {
    /// The preset an icon stands for, in `Preset::ALL` order.
    pub(crate) const PRESETS: [Glyph; 4] =
        [Glyph::Focus, Glyph::MainStack, Glyph::Columns, Glyph::Grid];
}

/// Draws `g` in `ink`, centred on `(cx, cy)`, inside a `size::ICON_BOX` square.
pub(crate) fn glyph(c: &mut Canvas<'_>, cx: f32, cy: f32, g: Glyph, ink: Rgba) {
    let b = c.px(size::ICON_BOX);
    let gap = (c.px(space::XS) / 2.0).max(1.0);
    let (x, y) = ((cx - b / 2.0).round(), (cy - b / 2.0).round());
    let r = 1.0;
    let block = |c: &mut Canvas<'_>, bx: f32, by: f32, w: f32, h: f32| {
        c.fill(rect(x + bx, y + by, w, h), ink, r);
    };
    match g {
        Glyph::Focus => block(c, 0.0, 0.0, b, b),
        Glyph::MainStack => {
            let (big, small) = ((b - gap) * 0.6, (b - gap) * 0.4);
            let half = (b - gap) / 2.0;
            block(c, 0.0, 0.0, big, b);
            block(c, big + gap, 0.0, small, half);
            block(c, big + gap, half + gap, small, half);
        }
        Glyph::Columns => {
            let w = (b - 2.0 * gap) / 3.0;
            for i in 0..3 {
                block(c, i as f32 * (w + gap), 0.0, w, b);
            }
        }
        Glyph::Grid => {
            let w = (b - gap) / 2.0;
            for (i, j) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                block(c, i * (w + gap), j * (w + gap), w, w);
            }
        }
        Glyph::PanelRight | Glyph::SidebarLeft => {
            let line = c.px(size::BORDER).max(1.0);
            let h = (b * 0.86).round();
            let top = ((b - h) / 2.0).round();
            let side = (b * 0.36).round();
            block(c, 0.0, top, b, line);
            block(c, 0.0, top + h - line, b, line);
            block(c, 0.0, top, line, h);
            block(c, b - line, top, line, h);
            let fx = if g == Glyph::PanelRight {
                b - side
            } else {
                0.0
            };
            block(c, fx, top, side, h);
        }
    }
}

/// A square `size::SYMBOL` button with a drawn icon, right edge `right`, centred on `cy`: the
/// Secondary fill. `active` draws the icon in STAR, otherwise in SILVER.
pub(crate) fn glyph_button(
    c: &mut Canvas<'_>,
    right: f32,
    cy: f32,
    g: Glyph,
    active: bool,
) -> Rect {
    let s = c.px(size::SYMBOL);
    let r = rect(right - s, cy - s / 2.0, s, s);
    c.fill(r, NEBULA, radius::CONTROL);
    glyph(
        c,
        r.x + r.w / 2.0,
        cy,
        g,
        if active { STAR } else { SILVER },
    );
    r
}

/// Like [`segmented`] with a drawn icon per segment instead of a label: `size::ICON_SEGMENT_W`
/// wide each. Returns one rectangle per icon.
pub(crate) fn segmented_icons(
    c: &mut Canvas<'_>,
    right: f32,
    cy: f32,
    icons: &[Glyph],
    selected: Option<usize>,
) -> Vec<Rect> {
    let (inset, h, w) = (
        c.px(size::SEGMENT_INSET),
        c.px(size::SEGMENT_H),
        c.px(size::ICON_SEGMENT_W),
    );
    let total = w * icons.len() as f32;
    let track = rect(
        right - total - 2.0 * inset,
        cy - h / 2.0 - inset,
        total + 2.0 * inset,
        h + 2.0 * inset,
    );
    if !icons.is_empty() {
        c.fill(track, OBSIDIAN, radius::CONTROL);
    }
    let mut x = track.x + inset;
    let mut rects = Vec::with_capacity(icons.len());
    for (i, icon) in icons.iter().enumerate() {
        let r = rect(x, cy - h / 2.0, w, h);
        let ink = if selected == Some(i) {
            c.fill(r, NEBULA_2, radius::CONTROL);
            STAR
        } else {
            SILVER
        };
        glyph(c, r.x + r.w / 2.0, cy, *icon, ink);
        x += w;
        rects.push(r);
    }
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
        c.fill(r, NEBULA, radius::CONTROL);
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

/// `text` broken into lines no wider than `max_w` (physical px) in style `st`, at spaces, and at
/// newlines. A word wider than `max_w` stays on its own line, where the caller ellipsizes it.
pub(crate) fn wrap_lines(c: &mut Canvas<'_>, text: &str, st: Style, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let joined = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if line.is_empty() || c.width(&joined, st) <= max_w {
                line = joined;
            } else {
                lines.push(std::mem::replace(&mut line, word.to_owned()));
            }
        }
        lines.push(line);
    }
    lines
}

/// Most lines an error block shows; the last one ends in `…` when the message is longer.
const ERROR_MAX_LINES: usize = 4;

/// The wrapped lines of an error block of width `w`, and the room they leave inside it.
fn error_lines(c: &mut Canvas<'_>, w: f32, message: &str) -> (Vec<String>, f32) {
    let st = text::BODY.color(FAILED);
    let (pad, gap, mark) = (c.px(space::M), c.px(space::S), c.px(size::STATUS_MARK));
    let room = (w - 2.0 * pad - mark - gap).max(0.0);
    let mut lines = wrap_lines(c, message, st, room);
    if lines.len() > ERROR_MAX_LINES {
        lines.truncate(ERROR_MAX_LINES);
        if let Some(last) = lines.last_mut() {
            last.push('…');
        }
    }
    (lines, room)
}

/// The height [`error_block`] takes for `message` in a block `w` wide.
pub(crate) fn error_block_height(c: &mut Canvas<'_>, w: f32, message: &str) -> f32 {
    let (lines, _) = error_lines(c, w, message);
    2.0 * c.px(space::M) + lines.len() as f32 * c.px(space::XL)
}

/// An error message at `(x, y)`, `w` wide: FAILED on VOID, a FAILED border, `radius::CONTROL`, the
/// Failed triangle and the message in `text::BODY` wrapped to the width, at most four lines. It
/// says what failed and why; the action that follows is drawn under it by the caller. Returns the
/// block, as tall as [`error_block_height`].
pub(crate) fn error_block(c: &mut Canvas<'_>, x: f32, y: f32, w: f32, message: &str) -> Rect {
    let (lines, room) = error_lines(c, w, message);
    let (pad, gap, mark) = (c.px(space::M), c.px(space::S), c.px(size::STATUS_MARK));
    let line_h = c.px(space::XL);
    let r = rect(x, y, w, error_block_height(c, w, message));
    c.fill_bordered(r, VOID, radius::CONTROL, FAILED);
    let first = r.y + pad + line_h / 2.0;
    status_mark(c, r.x + pad + mark / 2.0, first, Dot::Failed);
    for (i, line) in lines.iter().enumerate() {
        let cy = first + i as f32 * line_h;
        c.text(
            r.x + pad + mark + gap,
            cy,
            line,
            text::BODY.color(FAILED),
            Some(room),
        );
    }
    r
}

/// The value of a field clipped to `room` physical px. When `tail` the end is kept, so the caret
/// stays visible while typing; otherwise the start is kept and the cut shows `…`.
fn clip_value(c: &mut Canvas<'_>, value: &str, st: Style, room: f32, tail: bool) -> String {
    if !tail || c.width(value, st) <= room {
        return value.to_owned();
    }
    let chars: Vec<char> = value.chars().collect();
    for skip in 1..chars.len() {
        let shown: String = std::iter::once('…')
            .chain(chars[skip..].iter().copied())
            .collect();
        if c.width(&shown, st) <= room {
            return shown;
        }
    }
    "…".to_owned()
}

/// The box of a field: VOID fill and `radius::CONTROL`, with a NEBULA border, CYAN when `focused`
/// and FAILED when `error`, which wins over focus.
fn field_box(c: &mut Canvas<'_>, r: Rect, focused: bool, error: bool) {
    let border = if error {
        FAILED
    } else if focused {
        CYAN
    } else {
        NEBULA
    };
    c.fill_bordered(r, VOID, radius::CONTROL, border);
}

/// A text input in `r`: the value in `text::BODY`, or `placeholder` in `text::META` when the value
/// is empty, inside the box of [`field_box`]. A focused field has a CYAN caret after the value
/// and, when the value is wider than the box, shows its end behind a `…`; an unfocused one shows
/// its start and ends in `…`. Returns `r`.
pub(crate) fn text_field(
    c: &mut Canvas<'_>,
    r: Rect,
    value: &str,
    placeholder: &str,
    focused: bool,
    error: bool,
) -> Rect {
    text_field_at(c, r, value, placeholder, focused, error, None)
}

/// [`text_field`] with the caret of a focused field after `caret` characters of the value
/// (`None`: after all of it). The text before the caret keeps its end in view, the rest follows
/// it and ends in `…` when it does not fit.
pub(crate) fn text_field_at(
    c: &mut Canvas<'_>,
    r: Rect,
    value: &str,
    placeholder: &str,
    focused: bool,
    error: bool,
    caret: Option<usize>,
) -> Rect {
    field_box(c, r, focused, error);
    let pad = c.px(space::M);
    let cy = r.y + r.h / 2.0;
    let caret_w = c.px(size::FOCUS_RING);
    let room = (r.w - 2.0 * pad - if focused { caret_w } else { 0.0 }).max(0.0);
    let mut end = r.x + pad;
    if value.is_empty() {
        c.text(end, cy, placeholder, text::META, Some(room));
    } else if focused {
        let at = caret.map_or(value.len(), |k| {
            value.char_indices().nth(k).map_or(value.len(), |(b, _)| b)
        });
        let (head, tail) = value.split_at(at);
        let shown = clip_value(c, head, text::BODY, room, true);
        end += c.text(end, cy, &shown, text::BODY, Some(room));
        if !tail.is_empty() {
            let left = (r.x + pad + room - end).max(0.0);
            c.text(end, cy, tail, text::BODY, Some(left));
        }
    } else {
        let shown = clip_value(c, value, text::BODY, room, false);
        c.text(end, cy, &shown, text::BODY, Some(room));
    }
    if focused {
        let ch = c.px(space::XL);
        let x = end.min(r.x + r.w - pad);
        c.fill(rect(x, cy - ch / 2.0, caret_w, ch), CYAN, 0.0);
    }
    r
}

/// A label above a field, `text::LABEL`, with its top at `y`. Returns the line.
pub(crate) fn field_label(c: &mut Canvas<'_>, x: f32, y: f32, label: &str) -> Rect {
    let h = c.px(size::FORM_LINE_H);
    let w = c.text(x, y + h / 2.0, label, text::LABEL, None);
    rect(x, y, w, h)
}

/// Text under a field with its top at `y`, `w` wide: `text::META`, wrapped to the width with
/// [`wrap_lines`], one `size::FORM_LINE_H` per line. Returns the block.
pub(crate) fn field_hint(c: &mut Canvas<'_>, x: f32, y: f32, w: f32, hint: &str) -> Rect {
    form_lines(c, x, y, w, hint, text::META)
}

/// [`field_hint`] for the message of a field in error: FAILED instead of SILVER.
pub(crate) fn field_error(c: &mut Canvas<'_>, x: f32, y: f32, w: f32, message: &str) -> Rect {
    form_lines(c, x, y, w, message, text::META.color(FAILED))
}

fn form_lines(c: &mut Canvas<'_>, x: f32, y: f32, w: f32, body: &str, st: Style) -> Rect {
    let line = c.px(size::FORM_LINE_H);
    let lines = wrap_lines(c, body, st, w);
    for (i, l) in lines.iter().enumerate() {
        c.text(x, y + (i as f32 + 0.5) * line, l, st, Some(w));
    }
    rect(x, y, w, lines.len() as f32 * line)
}

/// A drop-down in `r`: a field box (FAILED border when `error`, as [`text_field`]) with the value
/// in `text::BODY` and a `▾` in SILVER at the right. It only draws the closed state; the options
/// are the caller's. Returns `r`.
pub(crate) fn select(c: &mut Canvas<'_>, r: Rect, value: &str, focused: bool, error: bool) -> Rect {
    field_box(c, r, focused, error);
    let pad = c.px(space::M);
    let cy = r.y + r.h / 2.0;
    let arrow = text::META.color(SILVER);
    let arrow_x = c.text_right(r.x + r.w - pad, cy, SELECT_ARROW, arrow);
    let room = (arrow_x - c.px(space::M) - (r.x + pad)).max(0.0);
    c.text(r.x + pad, cy, value, text::BODY, Some(room));
    r
}

const SELECT_ARROW: &str = "▾";

/// The open list of a [`select`] at `anchor`, on the popup layer: an ELEVATED card with a
/// NEBULA border, as wide as `anchor` and `space::XS` under it, or above it when more rows fit
/// there, kept inside `bounds`. One `size::FIELD_H` row per option in `text::BODY`: the
/// `highlighted` one on a [`list_row`], the `current` one in CYAN. When not every row fits, the
/// rows shown follow `highlighted`. Returns each shown option's index and row, for hit regions.
pub(crate) fn dropdown(
    c: &mut Canvas<'_>,
    anchor: Rect,
    d: &DropdownView,
    bounds: Rect,
) -> Vec<(usize, Rect)> {
    let n = d.options.len();
    let (row, pad, gap) = (c.px(size::FIELD_H), c.px(space::XS), c.px(space::XS));
    let fit = |room: f32| (((room - 2.0 * pad) / row).floor().max(0.0) as usize).min(n);
    let below = fit(bounds.y + bounds.h - (anchor.y + anchor.h + gap));
    let above = fit(anchor.y - gap - bounds.y);
    let down = below == n || below >= above;
    let rows = if down { below } else { above };
    if rows == 0 {
        return Vec::new();
    }
    let h = rows as f32 * row + 2.0 * pad;
    let y = if down {
        anchor.y + anchor.h + gap
    } else {
        anchor.y - gap - h
    };
    let card = rect(anchor.x, y, anchor.w, h);
    let first = d.highlighted.saturating_sub(rows - 1).min(n - rows);
    let inset = c.px(space::M);
    c.set_popup(true);
    c.fill_bordered(card, ELEVATED, radius::CARD, NEBULA);
    let mut shown = Vec::with_capacity(rows);
    for (k, i) in (first..first + rows).enumerate() {
        let r = rect(
            card.x + pad,
            card.y + pad + k as f32 * row,
            (card.w - 2.0 * pad).max(0.0),
            row,
        );
        list_row(c, r, i == d.highlighted);
        let st = if i == d.current {
            text::BODY.color(CYAN)
        } else {
            text::BODY
        };
        let room = (r.w - 2.0 * inset).max(0.0);
        c.text(r.x + inset, r.y + row / 2.0, &d.options[i], st, Some(room));
        shown.push((i, r));
    }
    c.set_popup(false);
    shown
}

/// The "Auto" choice and one swatch per project colour, from `x`, `size::SWATCH` high and centred
/// on `cy`, `space::M` apart. "Auto" is a bordered chip with its label; a colour is a square in
/// its project colour. The `selected` one (`None` is "Auto") is ringed in CYAN, outside its
/// rectangle by `size::FOCUS_RING`; "Auto" has a NEBULA_2 border when not selected. Returns each
/// choice with its rectangle, for hit regions.
pub(crate) fn swatches(
    c: &mut Canvas<'_>,
    x: f32,
    cy: f32,
    selected: Option<ProjectColor>,
) -> Vec<(Option<ProjectColor>, Rect)> {
    let (side, gap, ring) = (c.px(size::SWATCH), c.px(space::M), c.px(size::FOCUS_RING));
    let top = cy - side / 2.0;
    let mut out = Vec::with_capacity(ProjectColor::ALL.len() + 1);

    let label = text::META;
    let auto_w = c.width("Auto", label) + 2.0 * c.px(space::M);
    let auto = rect(x, top, auto_w, side);
    let (ink, border) = if selected.is_none() {
        (STAR, CYAN)
    } else {
        (SILVER, NEBULA)
    };
    c.fill_bordered(auto, NEBULA, radius::CONTROL, border);
    c.text_centred(auto.x, auto.w, cy, "Auto", label.color(ink));
    out.push((None, auto));

    let mut sx = auto.x + auto.w + gap;
    for color in ProjectColor::ALL {
        let r = rect(sx, top, side, side);
        c.fill(r, project_color(color), radius::CONTROL);
        if selected == Some(color) {
            let outer = rect(r.x - ring, r.y - ring, r.w + 2.0 * ring, r.h + 2.0 * ring);
            c.fill_bordered(outer, transparent(), radius::CONTROL, CYAN);
        }
        out.push((Some(color), r));
        sx += side + gap;
    }
    out
}

/// An environment-variable row in `r`: two [`text_field`]s, key then value, `space::M` apart,
/// and an `×` [`icon_button`] at the right to remove it, centred on the row. `focused_cell` is 0
/// for the key, 1 for the value and 2 for the button, which gets a CYAN ring. Returns `(key,
/// value, remove)`.
pub(crate) fn key_value_row(
    c: &mut Canvas<'_>,
    r: Rect,
    key: &str,
    value: &str,
    focused_cell: Option<u8>,
) -> (Rect, Rect, Rect) {
    key_value_row_at(c, r, key, value, focused_cell, None)
}

/// [`key_value_row`] with the caret of the focused field after `caret` characters, as
/// [`text_field_at`] places it.
pub(crate) fn key_value_row_at(
    c: &mut Canvas<'_>,
    r: Rect,
    key: &str,
    value: &str,
    focused_cell: Option<u8>,
    caret: Option<usize>,
) -> (Rect, Rect, Rect) {
    let (gap, btn) = (c.px(space::M), c.px(size::SYMBOL));
    let cy = r.y + r.h / 2.0;
    let remove = icon_button(c, r.x + r.w, cy, "×");
    let fields_w = (r.w - btn - 2.0 * gap).max(0.0);
    let field_w = ((fields_w - gap) / 2.0).max(0.0);
    let key_r = rect(r.x, r.y, field_w, r.h);
    let value_r = rect(r.x + field_w + gap, r.y, field_w, r.h);
    text_field_at(c, key_r, key, "NAME", focused_cell == Some(0), false, caret);
    text_field_at(
        c,
        value_r,
        value,
        "value",
        focused_cell == Some(1),
        false,
        caret,
    );
    if focused_cell == Some(2) {
        c.ring(remove, CYAN, radius::CONTROL, size::FOCUS_RING);
    }
    (key_r, value_r, remove)
}

/// A small button from its left edge `x`, `size::SEGMENT_H` high and centred on `cy`, for actions
/// that sit next to a list or a form row: NEBULA fill, `text::LABEL`, a CYAN border only when
/// `focused`; a disabled one has DIM text. Returns the button.
pub(crate) fn text_button(
    c: &mut Canvas<'_>,
    x: f32,
    cy: f32,
    label: &str,
    enabled: bool,
    focused: bool,
) -> Rect {
    let st = chip_label_style();
    let (pad, h) = (c.px(space::M), c.px(size::SEGMENT_H));
    let r = rect(x, cy - h / 2.0, c.width(label, st) + 2.0 * pad, h);
    if focused {
        c.fill_bordered(r, NEBULA, radius::CONTROL, CYAN);
    } else {
        c.fill(r, NEBULA, radius::CONTROL);
    }
    let ink = if enabled { STAR } else { DIM };
    c.text_centred(r.x, r.w, cy, label, st.color(ink));
    r
}

/// The title of a group of fields, from `(x, y)`, `w` wide: `title` as given with
/// `text::SECTION`, no line under it. Returns the band, `size::FORM_LINE_H` plus `size::BORDER`
/// high, the space the line it no longer draws used to take, so forms keep their rhythm.
pub(crate) fn group_title(c: &mut Canvas<'_>, x: f32, y: f32, w: f32, title: &str) -> Rect {
    let h = c.px(size::FORM_LINE_H);
    let line = c.px(size::BORDER);
    c.text(x, y + h / 2.0, title, text::SECTION, Some(w));
    rect(x, y, w, h + line)
}

/// A sheet over `area`: a SCRIM over all of it so what is under keeps showing dimmed, and an
/// ELEVATED card inset by `space::XXL`. Returns the card's content rectangle, `space::XL` inside it.
/// Draw it in the popup layer when `area` covers terminals.
#[allow(dead_code, reason = "kept for modal dialogs (ADR-0017 §6)")]
pub(crate) fn sheet(c: &mut Canvas<'_>, area: Rect) -> Rect {
    c.fill(area, SCRIM, 0.0);
    let (inset, pad) = (c.px(space::XXL), c.px(space::XL));
    let frame = rect(
        area.x + inset,
        area.y + inset,
        (area.w - 2.0 * inset).max(0.0),
        (area.h - 2.0 * inset).max(0.0),
    );
    c.fill_bordered(frame, ELEVATED, radius::CARD, NEBULA);
    rect(
        frame.x + pad,
        frame.y + pad,
        (frame.w - 2.0 * pad).max(0.0),
        (frame.h - 2.0 * pad).max(0.0),
    )
}

/// How a dragged row would land on a tree row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreeDrop {
    None,
    /// As a child of the row.
    Into,
    /// Between this row and the one above, at this row's level.
    Before,
    /// Between this row and the one below, at this row's level.
    After,
}

/// Where a [`tree_row`] drew its parts, for hit regions.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TreeRowRects {
    pub row: Rect,
    pub handle: Rect,
}

/// A row of a session tree in `r`: [`list_row`], a six-dot drag handle in DIM at the left, then the
/// content indented `depth` times `size::TREE_INDENT`: the status mark of `dot` when there is one,
/// and `label` in `text::BODY`, after `↳` below the root. A `focused` selected row is ringed in
/// CYAN. `drop` previews a drag: `Into` as [`drop_preview`], `Before` and `After` as a CYAN line
/// on the top or bottom edge that starts at the row's indent.
#[allow(
    clippy::too_many_arguments,
    reason = "one argument per visual state of a tree row"
)]
pub(crate) fn tree_row(
    c: &mut Canvas<'_>,
    r: Rect,
    label: &str,
    depth: u8,
    dot: Option<Dot>,
    selected: bool,
    focused: bool,
    drop: TreeDrop,
) -> TreeRowRects {
    list_row(c, r, selected);
    if selected && focused {
        c.ring(r, CYAN, radius::CONTROL, size::BORDER);
    }
    let cy = r.y + r.h / 2.0;
    let handle = rect(r.x, r.y, c.px(size::TREE_HANDLE_W), r.h);
    grip(c, handle, DIM);

    let (gap, mark) = (c.px(space::S), c.px(size::STATUS_MARK));
    let indent = handle.x + handle.w + f32::from(depth) * c.px(size::TREE_INDENT);
    let mut x = indent;
    if let Some(dot) = dot {
        status_mark(c, x + mark / 2.0, cy, dot);
        x += mark + gap;
    }
    let shown = tab_label(label, depth);
    let room = (r.x + r.w - c.px(space::L) - x).max(0.0);
    c.text(x, cy, &shown, text::BODY, Some(room));

    let line = c.px(size::FOCUS_RING);
    let edge = |y| rect(indent, y, (r.x + r.w - indent).max(0.0), line);
    match drop {
        TreeDrop::None => {}
        TreeDrop::Into => drop_preview(c, r),
        TreeDrop::Before => c.fill(edge(r.y), CYAN, 0.0),
        TreeDrop::After => c.fill(edge(r.y + r.h - line), CYAN, 0.0),
    }
    TreeRowRects { row: r, handle }
}

/// Two columns of three dots, centred in `r`. Drawn as fills: the UI font has no `⋮`.
fn grip(c: &mut Canvas<'_>, r: Rect, color: Rgba) {
    let (dot, pitch) = (c.px(size::FOCUS_RING), c.px(space::XS));
    let (w, h) = (pitch + dot, 2.0 * pitch + dot);
    let (x0, y0) = (r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0);
    for col in 0..2 {
        for row in 0..3 {
            let at = rect(x0 + col as f32 * pitch, y0 + row as f32 * pitch, dot, dot);
            c.fill(at, color, 0.0);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChipKind {
    /// CYAN fill: something to act on.
    Accent,
    Warning,
    /// A transfer under way: CYAN on NEBULA.
    Progress,
    Done,
    Failed,
}

fn chip_colors(kind: ChipKind) -> (Rgba, Rgba) {
    match kind {
        ChipKind::Accent => (CYAN, VOID),
        ChipKind::Warning => (WAITING_FILL, WAITING),
        ChipKind::Progress => (NEBULA, CYAN),
        ChipKind::Done => (DONE_FILL, DONE),
        ChipKind::Failed => (FAILED_FILL, FAILED),
    }
}

/// The width [`chip_button`] takes for `label`, to lay out the command line before drawing it.
pub(crate) fn chip_button_width(c: &mut Canvas<'_>, label: &str) -> f32 {
    c.width(label, chip_label_style()) + 2.0 * c.px(space::M)
}

/// A pill whose right edge is `right`, `size::CHIP_H` high and centred on `cy`, `label` in
/// `text::LABEL` at 11 px. The fill and text colours follow `kind`. Returns the pill.
pub(crate) fn chip_button(
    c: &mut Canvas<'_>,
    right: f32,
    cy: f32,
    label: &str,
    kind: ChipKind,
) -> Rect {
    let (fill, ink) = chip_colors(kind);
    let h = c.px(size::CHIP_H);
    let w = chip_button_width(c, label);
    let r = rect(right - w, cy - h / 2.0, w, h);
    c.fill(r, fill, size::CHIP_H / 2.0);
    c.text_centred(r.x, r.w, cy, label, chip_label_style().color(ink));
    r
}

/// A card on the popup layer above `anchor`, `space::M` clear of it and right-aligned to it, kept
/// inside `bounds`; `w` and `h` are shrunk to fit. ELEVATED fill, NEBULA border. Returns the content area,
/// `space::XL` inside the card.
pub(crate) fn popover(c: &mut Canvas<'_>, anchor: Rect, w: f32, h: f32, bounds: Rect) -> Rect {
    popover_bordered(c, anchor, w, h, bounds, NEBULA)
}

/// [`popover`] with another border, WAITING or FAILED when the popover warns.
pub(crate) fn popover_bordered(
    c: &mut Canvas<'_>,
    anchor: Rect,
    w: f32,
    h: f32,
    bounds: Rect,
    border: Rgba,
) -> Rect {
    let (w, h) = (w.min(bounds.w).max(0.0), h.min(bounds.h).max(0.0));
    let x = (anchor.x + anchor.w - w).clamp(bounds.x, (bounds.x + bounds.w - w).max(bounds.x));
    let y =
        (anchor.y - c.px(space::M) - h).clamp(bounds.y, (bounds.y + bounds.h - h).max(bounds.y));
    let card = rect(x, y, w, h);
    c.set_popup(true);
    c.fill_bordered(card, ELEVATED, radius::CARD, border);
    c.set_popup(false);
    let pad = c.px(space::XL);
    rect(
        card.x + pad,
        card.y + pad,
        (card.w - 2.0 * pad).max(0.0),
        (card.h - 2.0 * pad).max(0.0),
    )
}

/// A toggle from its left edge `x`, centred on `cy`, `size::SWITCH_W` by `size::SWITCH_H`: a CYAN
/// track with a VOID knob at the right when `on`, a NEBULA_2 track with a STAR knob at the left
/// when off. A `focused` one has a CYAN ring `size::FOCUS_RING` outside the track, with a gap so
/// it shows against the CYAN track. Returns the track.
pub(crate) fn switch(c: &mut Canvas<'_>, x: f32, cy: f32, on: bool, focused: bool) -> Rect {
    let (w, h, knob) = (
        c.px(size::SWITCH_W),
        c.px(size::SWITCH_H),
        c.px(size::SWITCH_KNOB),
    );
    let r = rect(x, cy - h / 2.0, w, h);
    let (track, ink) = if on { (CYAN, VOID) } else { (NEBULA_2, STAR) };
    c.fill(r, track, size::SWITCH_H / 2.0);
    let inset = (h - knob) / 2.0;
    let kx = if on {
        r.x + r.w - inset - knob
    } else {
        r.x + inset
    };
    c.fill(
        rect(kx, r.y + inset, knob, knob),
        ink,
        size::SWITCH_KNOB / 2.0,
    );
    if focused {
        let ring = c.px(size::FOCUS_RING);
        let outer = rect(
            r.x - 2.0 * ring,
            r.y - 2.0 * ring,
            r.w + 4.0 * ring,
            r.h + 4.0 * ring,
        );
        c.ring(
            outer,
            CYAN,
            size::SWITCH_H / 2.0 + 2.0 * size::FOCUS_RING,
            size::FOCUS_RING,
        );
    }
    r
}

pub(crate) use catalogue::catalogue;
