//! Chrome and pane layout: turns a [`vm::ViewModel`] into a `menel_render::Frame`.
//!
//! Everything here is pure: no window, no GPU, no I/O. Sizes of the chrome are logical pixels
//! multiplied by [`vm::ViewConfig::scale`]; the output is in physical pixels.

mod canvas;
mod editor;
mod general;
mod geometry;
mod palette;
mod panes;
mod right;
mod search;
mod settings;
mod sidebar;
mod switcher;
mod tabbar;
pub mod theme;
mod ui;
mod update;
pub mod vm;

#[cfg(test)]
mod lint;
#[cfg(test)]
mod tests;

use crate::layout::{DropZone, Node};
use menel_render::{FontRole, FontWeight, Frame, Rect};

use canvas::{Canvas, rect};
use theme::{
    CYAN, DIM, OBSIDIAN, VOID, WAITING, format_cpu, format_mem, radius, size, space, text,
};
use ui::ButtonKind;
use vm::{CaptionKind, Dot, Hit, HitRegion, HostStatus, UpdateView, ViewConfig, ViewModel};

const COMMAND_HINT: &str = "Ctrl+Shift+P";

/// Terminal content rects (inside each pane's header and padding) for the leaves of `tree`, in
/// `layout::leaves` order. Each rect is a whole number of cells.
pub fn pane_rects(
    width: f32,
    height: f32,
    tree: Option<&Node>,
    show_right_panel: bool,
    cfg: &ViewConfig,
) -> Vec<Rect> {
    geometry::pane_geoms(width, height, tree, show_right_panel, cfg)
        .into_iter()
        .map(|g| g.content)
        .collect()
}

/// Outer rectangles (card including header) of the panes of `tree`, in `layout::leaves` order.
pub fn pane_outers(
    width: f32,
    height: f32,
    tree: Option<&Node>,
    show_right_panel: bool,
    cfg: &ViewConfig,
) -> Vec<Rect> {
    geometry::pane_geoms(width, height, tree, show_right_panel, cfg)
        .into_iter()
        .map(|g| g.outer)
        .collect()
}

/// The tab bar band above the panes, in physical pixels.
pub fn tab_bar_rect(width: f32, height: f32, show_right_panel: bool, cfg: &ViewConfig) -> Rect {
    geometry::regions(width, height, show_right_panel, cfg).tabs
}

/// Height of a pane's header band, in physical pixels.
pub fn pane_header_h(cfg: &ViewConfig) -> f32 {
    geometry::px(size::PANE_HEADER_H, cfg.scale)
}

/// The rectangle shown while a drag is over `outer` at `zone` (`vm::ViewModel::drop_preview`).
pub fn drop_preview_rect(outer: Rect, zone: DropZone, cfg: &ViewConfig) -> Rect {
    geometry::drop_preview_rect(outer, zone, cfg)
}

/// The area the panes' split tree divides, in physical pixels.
pub fn layout_area(width: f32, height: f32, show_right_panel: bool, cfg: &ViewConfig) -> Rect {
    geometry::layout_area(width, height, show_right_panel, cfg)
}

/// Outer size of the smallest pane the layout allows.
pub fn min_pane(cfg: &ViewConfig) -> (f32, f32) {
    geometry::min_pane(cfg)
}

/// Layout gap between panes, in physical pixels.
pub fn layout_gap(cfg: &ViewConfig) -> f32 {
    geometry::px(size::GAP, cfg.scale)
}

/// The code area of the Settings tab's TOML column and how many lines it shows, in physical
/// pixels; `None` when the window is too narrow for the column.
pub fn settings_toml(
    width: f32,
    height: f32,
    show_right_panel: bool,
    cfg: &ViewConfig,
) -> Option<(Rect, usize)> {
    let centre = geometry::regions(width, height, show_right_panel, cfg).centre;
    let column = settings::columns(centre, cfg.scale).toml?;
    Some(settings::toml_body(column, cfg.scale))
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
/// the most `right.rs` gives the attention list; the resources section below is `None`.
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

/// The drag areas and the maximise button of the integrated title bar, physical px.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CaptionLayout {
    pub drag: Vec<Rect>,
    pub maximize: Option<Rect>,
}

/// What the app tells Windows after each frame: each `Hit::TitleDrag` region minus the x-ranges
/// of the hits registered after it that overlap it (a later hit wins over the drag area).
pub fn caption_layout(hits: &[HitRegion]) -> CaptionLayout {
    let overlaps = |a: &Rect, b: &Rect| {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    };
    let mut drag = Vec::new();
    for (i, h) in hits.iter().enumerate() {
        if h.hit != Hit::TitleDrag {
            continue;
        }
        let bar = h.rect;
        let mut cuts: Vec<(f32, f32)> = hits[i + 1..]
            .iter()
            .filter(|o| overlaps(&bar, &o.rect))
            .map(|o| (o.rect.x, o.rect.x + o.rect.w))
            .collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut from = bar.x;
        for (start, end) in cuts.into_iter().chain([(bar.x + bar.w, bar.x + bar.w)]) {
            if start - from >= 1.0 {
                drag.push(rect(from, bar.y, start - from, bar.h));
            }
            from = from.max(end);
        }
    }
    let maximize = hits
        .iter()
        .find(|h| h.hit == Hit::Caption(CaptionKind::Maximize))
        .map(|h| h.rect);
    CaptionLayout { drag, maximize }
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

    let tb = cfg.title_bar;
    // The drag area is registered first: every later hit wins over it (and the app subtracts them).
    if let Some(bar) = reg.title {
        c.fill(bar, VOID, 0.0);
        if !tb.fullscreen {
            c.hit(bar, Hit::TitleDrag);
        }
    }
    if let Some(band) = reg.brand {
        sidebar::brand_band(&mut c, vm, band);
    }
    sidebar::draw(&mut c, vm, reg.sidebar, reg.title.is_none());
    if let Some(r) = reg.right {
        right::draw(&mut c, vm, r);
    }

    tabbar::draw(&mut c, vm, reg.tabs);
    if tb.integrated && tb.buttons && !tb.fullscreen {
        let kinds = [
            CaptionKind::Minimize,
            CaptionKind::Maximize,
            CaptionKind::Close,
        ];
        for (r, kind) in geometry::caption_rects(width, cfg).into_iter().zip(kinds) {
            ui::caption_button(&mut c, r, kind, tb.maximized, tb.hover == Some(kind));
            c.hit(r, Hit::Caption(kind));
        }
    }

    let in_settings = vm.settings.as_ref().filter(|s| s.focused);
    let geoms = if in_settings.is_some() {
        Vec::new()
    } else {
        geometry::pane_geoms(width, height, vm.layout.as_ref(), vm.show_right_panel, cfg)
    };
    if let Some(s) = in_settings {
        settings::draw(&mut c, s, reg.centre);
    } else if geoms.is_empty() {
        let msg = "No sessions yet — press Ctrl+Shift+T, or Ctrl+Shift+P for commands";
        let ctr = reg.centre;
        c.text_centred(ctr.x, ctr.w, ctr.y + ctr.h / 2.0, msg, text::META);
    }
    let several = geoms.len() > 1;
    for (pane, geom) in vm.panes.iter().zip(&geoms) {
        panes::draw(&mut c, pane, geom, cfg.term_font_px, several);
    }

    let chip = command_line(&mut c, vm, reg.status);
    if let Some(s) = &vm.search
        && let Some((_, geom)) = vm
            .panes
            .iter()
            .zip(&geoms)
            .find(|(p, _)| p.session == s.session)
    {
        c.set_popup(true);
        search::draw(&mut c, s, geom.outer);
    }
    if let Some(id) = vm.picker
        && let Some((_, geom)) = vm.panes.iter().zip(&geoms).find(|(p, _)| p.session == id)
    {
        c.set_popup(true);
        for (side, r) in ui::direction_picker(&mut c, geom.outer) {
            c.hit(r, Hit::SplitTo(side));
        }
    }
    if let Some(r) = vm.drop_preview {
        c.set_popup(true);
        ui::drop_preview(&mut c, r);
    }
    // The palette and the search bar sit on top of terminal grids, which the chrome layer is
    // drawn under.
    if let Some(p) = &vm.palette {
        c.set_popup(true);
        palette::draw(&mut c, p, width, height);
    }
    if let Some(anchor) = chip {
        update::popover(&mut c, &vm.update, anchor, rect(0.0, 0.0, width, height));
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

/// Draws the version mark with its left edge at `x`, ellipsized before `right`; returns its
/// right edge. A click on it opens Settings › Updates.
fn version_mark(c: &mut Canvas<'_>, u: &UpdateView, x: f32, cy: f32, right: f32) -> f32 {
    let current = format!("v{}", u.current);
    let w = c.text(
        x,
        cy,
        &current,
        text::META.color(DIM),
        Some((right - x).max(0.0)),
    );
    let h = c.px(size::CONTROL_H);
    c.hit(rect(x, cy - h / 2.0, w, h), Hit::VersionMark);
    x + w
}

/// Draws the command line; returns the update chip, which the popover is anchored to.
fn command_line(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect) -> Option<Rect> {
    c.fill(area, VOID, 0.0);
    let cy = area.y + area.h / 2.0;

    let (pad, h) = (c.px(space::M), c.px(size::CONTROL_H));
    let button = rect(area.x + pad, cy - h / 2.0, c.px(size::COMMAND_W), h);
    c.fill(button, OBSIDIAN, radius::CONTROL);
    let prompt = c.text(
        button.x + pad,
        cy,
        "›",
        text::DATA.color(CYAN),
        Some(button.w),
    );
    let label_x = button.x + pad + prompt + c.px(space::S);
    c.text(label_x, cy, "Run a command…", text::META, Some(button.w));
    let keys_w = c.width(COMMAND_HINT, text::DATA) + 2.0 * c.px(space::S);
    ui::kbd(c, button.x + button.w - pad - keys_w, cy, COMMAND_HINT);
    c.hit(button, Hit::OpenPalette);

    // Right side, from the edge inwards.
    let mut right = area.x + area.w - pad;
    let top = cy - h / 2.0;
    let panel = ui::button(c, right, top, "Panel", ButtonKind::Secondary);
    c.hit(panel, Hit::ToggleRightPanel);
    right = panel.x - c.px(space::XL);

    if let Some(o) = &vm.overhead {
        let usage = format!(
            "{} CPU · {}",
            format_cpu(o.cpu_pct),
            format_mem(o.rss_bytes)
        );
        let left = c.text_right(right, cy, &usage, text::DATA);
        let left = c.text_right(left - c.px(space::S), cy, "MENEL", text::META);
        right = left - c.px(space::XL);
    }

    let x = button.x + button.w + c.px(space::XL);
    let (dot, message) = match &vm.host {
        HostStatus::Connected => (Dot::Done, "host connected".to_string()),
        HostStatus::Connecting => (Dot::Waiting, "connecting…".to_string()),
        HostStatus::Disconnected(why) => (Dot::Failed, format!("host offline: {why}")),
    };
    let (mark, gap) = (c.px(size::STATUS_MARK), c.px(space::S));
    // The host message takes at most half of what is left, so a banner always keeps a share.
    let max_text = ((right - x) / 2.0 - mark - gap).max(0.0);
    let tw = c.width(&message, text::META).min(max_text);
    let tx = right - tw;
    c.text(tx, cy, &message, text::META, Some(max_text));
    ui::status_mark(c, tx - gap - mark / 2.0, cy, dot);

    let mut left = tx - gap - mark - c.px(space::XL);
    let chip = update::chip(c, &vm.update, left, cy);
    if let Some(r) = chip {
        left = r.x - c.px(space::XL);
    }
    if let Some(b) = &vm.banner {
        c.text(
            x,
            cy,
            b,
            text::META.color(WAITING),
            Some((left - x).max(0.0)),
        );
    }
    chip
}
