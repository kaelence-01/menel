//! The project tab bar above the panes (ADR-0013 §5): project pill, tabs, the Settings tab while it
//! is open (ADR-0017), `+`, and the layout preset switcher.

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::theme::{CYAN, NEBULA, SILVER, STAR, project_color, size, space, text};
use super::ui;
use super::vm::{Hit, SettingsView, TabBarView, ViewModel};
use crate::layout::Preset;

pub(crate) fn draw(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect) {
    let Some(bar) = &vm.tab_bar else {
        return;
    };
    let line = c.px(size::BORDER);
    c.fill(
        rect(area.x, area.y + area.h - line, area.w, line),
        NEBULA,
        0.0,
    );
    let cy = area.y + area.h / 2.0;
    let (xs, m, xl) = (c.px(space::XS), c.px(space::M), c.px(space::XL));

    let presets_left = presets(c, bar, area.x + area.w - xs, cy);
    let x = pill(c, bar, area.x + xs, cy, (presets_left - area.x) / 3.0) + m;
    let limit = presets_left - xl;
    let plus_w = c.px(size::SYMBOL);
    let settings_w = vm
        .settings
        .as_ref()
        .map_or(0.0, |s| settings_tab_width(c, s.focused) + xs);
    let mut end = tabs(
        c,
        bar,
        x,
        cy,
        (limit - x - plus_w - xs - settings_w).max(0.0),
        vm.tab_insert,
    );
    if let Some(s) = &vm.settings {
        end = settings_tab(c, s, end + xs, cy);
    }

    let plus = ui::icon_button(c, end + xs + plus_w, cy, "+");
    c.hit(plus, Hit::NewTabIn(bar.project.clone()));
}

const SETTINGS_LABEL: &str = "⚙ Settings";

fn settings_tab_width(c: &mut Canvas<'_>, focused: bool) -> f32 {
    let pad = c.px(space::M);
    let label = c.width(SETTINGS_LABEL, text::LABEL);
    let close = if focused {
        c.px(space::XS) + c.px(size::BADGE)
    } else {
        0.0
    };
    2.0 * pad + label + close
}

/// The Settings tab: it has no status mark, only its label, and `×` while focused. Returns its
/// right edge, `×` included.
fn settings_tab(c: &mut Canvas<'_>, s: &SettingsView, x: f32, cy: f32) -> f32 {
    let (pad, gap) = (c.px(space::M), c.px(space::XS));
    let h = c.px(size::TAB_BAR_H);
    let label_w = c.width(SETTINGS_LABEL, text::LABEL);
    let r = rect(x, cy - h / 2.0, 2.0 * pad + label_w, h);
    let ink = if s.focused { STAR } else { SILVER };
    c.text(r.x + pad, cy, SETTINGS_LABEL, text::LABEL.color(ink), None);
    c.hit(r, Hit::SettingsTab);
    if !s.focused {
        return r.x + r.w;
    }
    let ring = c.px(size::FOCUS_RING);
    c.fill(rect(r.x, r.y + r.h - ring, r.w, ring), CYAN, 0.0);
    let side = c.px(size::BADGE);
    let b = rect(r.x + r.w + gap, cy - side / 2.0, side, side);
    c.text_centred(b.x, b.w, cy, "×", text::LABEL.color(SILVER));
    c.hit(b, Hit::CloseSettings);
    b.x + b.w
}

/// The switcher with the Custom mark before it; returns the left edge of both.
fn presets(c: &mut Canvas<'_>, bar: &TabBarView, right: f32, cy: f32) -> f32 {
    let labels: Vec<&str> = Preset::ALL.iter().map(|p| p.label()).collect();
    let selected = if bar.custom {
        None
    } else {
        Preset::ALL.iter().position(|p| *p == bar.preset)
    };
    let rects = ui::segmented(c, right, cy, &labels, selected);
    for (r, p) in rects.iter().zip(Preset::ALL) {
        c.hit(*r, Hit::Preset(p));
    }
    let left = rects.first().map_or(right, |r| r.x);
    if bar.custom {
        c.text_right(left - c.px(space::M), cy, "Custom", text::META)
    } else {
        left
    }
}

/// Monogram and name; returns the right edge.
fn pill(c: &mut Canvas<'_>, bar: &TabBarView, x: f32, cy: f32, max_w: f32) -> f32 {
    let mut x = x;
    if !bar.monogram.is_empty() {
        let color = bar.color.map(project_color);
        x += ui::monogram(c, x, cy, size::SYMBOL, &bar.monogram, color).w + c.px(space::M);
    }
    let name = if bar.project.is_empty() {
        "Sessions"
    } else {
        bar.project.as_str()
    };
    x + c.text(x, cy, name, text::TITLE, Some(max_w))
}

/// Draws the tabs that fit in `room` from `x` and the `+N` for the others; returns the right edge
/// of what was drawn. The focused tab is always drawn: earlier tabs give way first.
fn tabs(
    c: &mut Canvas<'_>,
    bar: &TabBarView,
    x: f32,
    cy: f32,
    room: f32,
    insert: Option<f32>,
) -> f32 {
    let gap = c.px(space::XS);
    let close = c.px(size::BADGE);
    let widths: Vec<f32> = bar
        .tabs
        .iter()
        .map(|t| {
            let w = ui::tab_width(c, &t.name, t.depth);
            if t.focused { w + gap + close } else { w }
        })
        .collect();
    let focused = bar.tabs.iter().position(|t| t.focused).unwrap_or(0);
    let more_w = c.width(&format!("+{}", bar.tabs.len()), text::META) + gap;
    let span =
        |from: usize, to: usize| -> f32 { widths[from..to].iter().map(|w| w + gap).sum::<f32>() };
    // How many tabs from `from` fit once `reserve` is kept for the `+N`.
    let fit = |from: usize, reserve: f32| {
        let mut end = from;
        while end < widths.len() && span(from, end + 1) + reserve <= room {
            end += 1;
        }
        end
    };

    let (start, end) = if fit(0, 0.0) == widths.len() {
        (0, widths.len())
    } else {
        let start = (0..=focused)
            .find(|&s| fit(s, more_w) > focused)
            .unwrap_or(focused);
        (start, fit(start, more_w).max(start + 1).min(widths.len()))
    };

    let mut x = x;
    let mut tab_h = 0.0;
    for (t, w) in bar.tabs[start..end].iter().zip(&widths[start..end]) {
        let r = ui::tab(c, x, cy, &t.name, t.dot, t.depth, t.hidden, t.focused);
        c.hit(r, Hit::Tab(t.id));
        tab_h = r.h;
        x = r.x + w + gap;
        if t.focused {
            let side = c.px(size::BADGE);
            let cx = r.x + r.w + gap;
            let b = rect(cx, cy - side / 2.0, side, side);
            c.text_centred(b.x, b.w, cy, "×", text::LABEL.color(SILVER));
            c.hit(b, Hit::CloseTab(t.id));
        }
    }
    if let Some(ix) = insert {
        let w = c.px(size::FOCUS_RING);
        c.fill(rect(ix - w / 2.0, cy - tab_h / 2.0, w, tab_h), CYAN, 0.0);
    }
    let hidden = bar.tabs.len() - (end - start);
    if hidden > 0 {
        x += c.text(x, cy, &format!("+{hidden}"), text::META, None) + gap;
    }
    x - gap
}
