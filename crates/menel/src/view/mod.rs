//! Chrome and pane layout: turns a [`vm::ViewModel`] into a `menel_render::Frame`.
//!
//! Everything here is pure: no window, no GPU, no I/O. Sizes of the chrome are logical pixels
//! multiplied by [`vm::ViewConfig::scale`]; the output is in physical pixels.

mod canvas;
mod geometry;
mod palette;
mod panes;
mod right;
mod search;
mod sidebar;
pub mod theme;
mod ui;
pub mod vm;

#[cfg(test)]
mod lint;
#[cfg(test)]
mod tests;

use menel_render::{FontRole, FontWeight, Frame, Rect};

use canvas::{Canvas, Style, rect};
use theme::{CYAN, DONE, FAILED, NEBULA, NEBULA_2, SILVER, STAR, VOID, WAITING};
use vm::{HitRegion, HostStatus, LayoutMode, ViewConfig, ViewModel};

/// Terminal content rects (inside each pane's header and padding) for `count` panes, in the order
/// panes are drawn. Focus: at most 1. Grid: at most 4. Each rect is a whole number of cells.
pub fn pane_rects(
    width: f32,
    height: f32,
    layout: LayoutMode,
    count: usize,
    show_right_panel: bool,
    cfg: &ViewConfig,
) -> Vec<Rect> {
    geometry::pane_geoms(width, height, layout, count, show_right_panel, cfg)
        .into_iter()
        .map(|g| g.content)
        .collect()
}

/// Side panel under the pointer, for wheel routing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    /// The session list on the left.
    Sidebar,
    /// The attention list: the right panel above its resources section.
    Attention,
}

/// Which side panel contains `(x, y)`, if any. `Attention` is the top 60 % of the right panel,
/// the same limit `right.rs` gives the attention cards; the resources section below is `None`.
pub fn panel_at(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    show_right_panel: bool,
    cfg: &ViewConfig,
) -> Option<Panel> {
    let reg = geometry::regions(width, height, show_right_panel, cfg);
    let has = |r: &Rect| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
    if has(&reg.sidebar) {
        return Some(Panel::Sidebar);
    }
    let right = reg.right?;
    let attention = Rect {
        h: right.h * 0.6,
        ..right
    };
    has(&attention).then_some(Panel::Attention)
}

/// Builds the frame and the clickable regions for one redraw.
pub fn build(
    vm: &ViewModel,
    width: f32,
    height: f32,
    cfg: &ViewConfig,
    measure: &mut dyn FnMut(&str, f32, FontRole, FontWeight, f32) -> f32,
) -> (Frame, Vec<HitRegion>) {
    let reg = geometry::regions(width, height, vm.show_right_panel, cfg);
    let mut c = Canvas::new(cfg.scale, VOID, measure);

    sidebar::draw(&mut c, vm, reg.sidebar);
    if let Some(r) = reg.right {
        right::draw(&mut c, vm, r);
    }

    let geoms = geometry::pane_geoms(
        width,
        height,
        vm.layout,
        vm.panes.len(),
        vm.show_right_panel,
        cfg,
    );
    if geoms.is_empty() {
        let msg = "No sessions yet — press Ctrl+Shift+T, or Ctrl+Shift+P for commands";
        let ctr = reg.centre;
        c.text_centred(
            ctr.x,
            ctr.w,
            ctr.y + ctr.h / 2.0,
            msg,
            Style::ui(SILVER, 13.0),
        );
    }
    for (pane, geom) in vm.panes.iter().zip(&geoms) {
        panes::draw(&mut c, pane, geom, cfg.term_font_px);
    }

    header(&mut c, vm, reg.header);
    status_line(&mut c, vm, reg.status);
    if let Some(s) = &vm.search
        && let Some((_, geom)) = vm
            .panes
            .iter()
            .zip(&geoms)
            .find(|(p, _)| p.session == s.session)
    {
        search::draw(&mut c, s, geom.outer);
    }
    if let Some(p) = &vm.palette {
        palette::draw(&mut c, p, width, height);
    }
    (c.frame, c.hits)
}

/// The component catalogue of the design system on a VOID background, for the UI gallery.
pub fn build_catalogue(
    width: f32,
    height: f32,
    scale: f32,
    measure: &mut dyn FnMut(&str, f32, FontRole, FontWeight, f32) -> f32,
) -> Frame {
    let mut c = Canvas::new(scale, VOID, measure);
    ui::catalogue(&mut c, rect(0.0, 0.0, width, height));
    c.frame
}

fn header(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect) {
    c.fill(area, NEBULA, 0.0);
    let border = c.px(1.0);
    c.fill(
        rect(area.x, area.y + area.h - border, area.w, border),
        NEBULA_2,
        0.0,
    );
    let cy = area.y + (area.h - border) / 2.0;

    let mut x = area.x + c.px(16.0);
    let w = c.text(x, cy, "MENEL", Style::ui(CYAN, 15.0).bold(), None);
    x += w + c.px(12.0);
    let sep = c.px(16.0);
    c.fill(rect(x, cy - sep / 2.0, c.px(1.0), sep), NEBULA_2, 0.0);
    x += c.px(12.0);

    // Right side, from the edge inwards.
    let mut right = area.x + area.w - c.px(12.0);
    let top = cy - c.px(13.0);
    let panel = c.button(right, top, "Panel", NEBULA_2, STAR);
    c.hit(panel, vm::Hit::ToggleRightPanel);
    right = panel.x - c.px(8.0);
    let label = match vm.layout {
        LayoutMode::Focus => "Grid",
        LayoutMode::Grid => "Focus",
    };
    let layout = c.button(right, top, label, NEBULA_2, STAR);
    c.hit(layout, vm::Hit::ToggleLayout);
    right = layout.x - c.px(16.0);

    let (color, text) = match &vm.host {
        HostStatus::Connected => (DONE, "host connected".to_string()),
        HostStatus::Connecting => (WAITING, "connecting…".to_string()),
        HostStatus::Disconnected(why) => (FAILED, format!("host offline: {why}")),
    };
    let st = Style::ui(SILVER, 12.0);
    let max_text = (right - x - c.px(40.0) - c.px(120.0)).max(0.0);
    let tw = c.width(&text, st).min(max_text);
    let tx = right - tw;
    c.text(tx, cy, &text, st, Some(max_text));
    let dot = c.px(8.0);
    c.fill(
        rect(tx - c.px(8.0) - dot, cy - dot / 2.0, dot, dot),
        color,
        4.0,
    );
    right = tx - c.px(24.0);

    c.text(x, cy, &vm.title, Style::ui(STAR, 13.0), Some(right - x));
}

fn status_line(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect) {
    c.fill(area, NEBULA, 0.0);
    let (text, color) = match &vm.banner {
        Some(b) => (b.as_str(), WAITING),
        None => (
            "Ctrl+Shift+P commands · Ctrl+Shift+T new · Ctrl+Tab next · Ctrl+= zoom",
            SILVER,
        ),
    };
    let pad = c.px(12.0);
    c.text(
        area.x + pad,
        area.y + area.h / 2.0,
        text,
        Style::ui(color, 11.0),
        Some(area.w - 2.0 * pad),
    );
}
