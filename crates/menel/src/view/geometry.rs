//! Pure geometry shared by [`super::pane_rects`] and [`super::build`].

use menel_render::Rect;

use super::theme::{size, space};
use super::vm::ViewConfig;
use crate::layout;

/// Chrome size in physical pixels: logical px × scale, rounded.
pub(crate) fn px(v: f32, scale: f32) -> f32 {
    (v * scale).round()
}

/// Regions of the window.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Regions {
    /// The integrated title bar, across the window.
    pub title: Option<Rect>,
    /// Where the brand goes in the integrated title bar: over the sidebar, after the inset.
    pub brand: Option<Rect>,
    pub sidebar: Rect,
    pub right: Option<Rect>,
    /// The project tab bar: the top of the centre column, or its part of the title bar.
    pub tabs: Rect,
    /// Where the panes go, below the tab bar and a gap (below the title bar when integrated).
    pub centre: Rect,
    /// The button that shows or hides the right panel, at the right end of the top row.
    pub panel_toggle: Rect,
}

/// Width of the sidebar: the full one or the compact rail.
pub(crate) fn sidebar_w(cfg: &ViewConfig) -> f32 {
    px(
        if cfg.sidebar_compact {
            size::SIDEBAR_COMPACT_W
        } else {
            size::SIDEBAR_W
        },
        cfg.scale,
    )
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        w: w.max(0.0),
        h: h.max(0.0),
    }
}

/// The caption buttons, flush in the top-right corner: minimise, maximise, close.
pub(crate) fn caption_rects(width: f32, cfg: &ViewConfig) -> [Rect; 3] {
    let (w, h) = (
        px(size::CAPTION_BUTTON_W, cfg.scale),
        px(size::TITLE_BAR_H, cfg.scale),
    );
    [2.0, 1.0, 0.0].map(|n| rect(width - (n + 1.0) * w, 0.0, w, h))
}

/// Splits the window into the body: sidebar card, centre and optional right card, `size::GAP`
/// apart and from the window edge.
/// With an integrated title bar the body starts under the bar and the tab bar sits in it.
pub(crate) fn regions(width: f32, height: f32, show_right: bool, cfg: &ViewConfig) -> Regions {
    let s = cfg.scale;
    let tb = cfg.title_bar;
    let gap = px(size::GAP, s);
    let bar_h = px(size::TITLE_BAR_H, s);
    let (sw, rw) = (
        sidebar_w(cfg),
        if show_right {
            px(size::RIGHT_W, s)
        } else {
            0.0
        },
    );
    let top = if tb.integrated { bar_h + gap } else { gap };
    let body_h = height - top - gap;
    let right = show_right.then(|| rect(width - gap - rw, top, rw, body_h));
    let centre_x = gap + sw + gap;
    let centre_right = right.map_or(width - gap, |r| r.x - gap);
    let tabs_h = px(size::TAB_BAR_H, s);
    let toggle = px(size::SYMBOL, s);
    let toggle_room = toggle + 2.0 * px(space::XS, s);
    let (title, brand, tabs, centre, panel_toggle);
    if tb.integrated {
        // The tabs give way before the free drag space and the caption buttons do.
        let buttons = if tb.buttons && !tb.fullscreen {
            3.0 * px(size::CAPTION_BUTTON_W, s)
        } else {
            0.0
        };
        let drag = if tb.fullscreen {
            0.0
        } else {
            px(size::TITLE_DRAG_MIN, s)
        };
        let tabs_right = centre_right.min(width - buttons - drag);
        let brand_x = gap.max(px(tb.leading_inset, s));
        title = Some(rect(0.0, 0.0, width, bar_h));
        brand = Some(rect(brand_x, 0.0, gap + sw - brand_x, bar_h));
        tabs = rect(centre_x, 0.0, tabs_right - centre_x - toggle_room, bar_h);
        panel_toggle = rect(
            tabs_right - px(space::XS, s) - toggle,
            (bar_h - toggle) / 2.0,
            toggle,
            toggle,
        );
        centre = rect(centre_x, top, centre_right - centre_x, body_h);
    } else {
        let centre_w = centre_right - centre_x;
        title = None;
        brand = None;
        tabs = rect(centre_x, top, centre_w - toggle_room, tabs_h);
        panel_toggle = rect(
            centre_x + centre_w - px(space::XS, s) - toggle,
            top + (tabs_h - toggle) / 2.0,
            toggle,
            toggle,
        );
        centre = rect(
            centre_x,
            top + tabs_h + gap,
            centre_w,
            body_h - tabs_h - gap,
        );
    }
    Regions {
        title,
        brand,
        sidebar: rect(gap, top, sw, body_h),
        right,
        tabs,
        centre,
        panel_toggle,
    }
}

/// Outer rectangle of a pane and its terminal content rectangle.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PaneGeom {
    pub outer: Rect,
    pub content: Rect,
}

/// The area the split tree divides, in whole physical pixels.
pub(crate) fn layout_area(width: f32, height: f32, show_right: bool, cfg: &ViewConfig) -> Rect {
    let centre = regions(width, height, show_right, cfg).centre;
    rect(centre.x, centre.y, centre.w.floor(), centre.h.floor())
}

/// Smallest outer pane whose content holds 20 columns by 5 rows, rounded up.
pub(crate) fn min_pane(cfg: &ViewConfig) -> (f32, f32) {
    let s = cfg.scale;
    let (header, inset) = (px(size::PANE_HEADER_H, s), px(size::PANE_INSET, s));
    let (cw, ch) = (cfg.cell.0.max(1.0), cfg.cell.1.max(1.0));
    (
        (cw * 20.0 + 2.0 * inset).ceil(),
        (ch * 5.0 + header + 2.0 * inset).ceil(),
    )
}

/// What a drop on `outer` at `zone` previews: the half of the pane on an edge's side, or for the
/// centre the whole pane inside its border.
pub(crate) fn drop_preview_rect(outer: Rect, zone: layout::DropZone, cfg: &ViewConfig) -> Rect {
    let Rect { x, y, w, h } = outer;
    match zone {
        layout::DropZone::Edge(layout::Side::Left) => rect(x, y, w / 2.0, h),
        layout::DropZone::Edge(layout::Side::Right) => rect(x + w / 2.0, y, w / 2.0, h),
        layout::DropZone::Edge(layout::Side::Up) => rect(x, y, w, h / 2.0),
        layout::DropZone::Edge(layout::Side::Down) => rect(x, y + h / 2.0, w, h / 2.0),
        layout::DropZone::Centre => {
            let b = px(size::BORDER, cfg.scale);
            rect(x + b, y + b, w - 2.0 * b, h - 2.0 * b)
        }
    }
}

/// Pane geometry for the leaves of `tree`, in `layout::leaves` order.
pub(crate) fn pane_geoms(
    width: f32,
    height: f32,
    tree: Option<&layout::Node>,
    show_right: bool,
    cfg: &ViewConfig,
) -> Vec<PaneGeom> {
    let Some(tree) = tree else {
        return Vec::new();
    };
    let s = cfg.scale;
    let area = layout_area(width, height, show_right, cfg);
    let gap = px(size::GAP, s);
    let (header, inset) = (px(size::PANE_HEADER_H, s), px(size::PANE_INSET, s));
    let (cw, ch) = (cfg.cell.0.max(1.0), cfg.cell.1.max(1.0));
    layout::rects(tree, area, gap)
        .into_iter()
        .map(|(_, o)| {
            let aw = (o.w - 2.0 * inset).max(0.0);
            let ah = (o.h - header - 2.0 * inset).max(0.0);
            // Epsilon guards against `x / cell` landing just under an integer.
            let cols = (aw / cw + 1e-4).floor();
            let rows = (ah / ch + 1e-4).floor();
            let (w, h) = (cols * cw, rows * ch);
            // The leftover of less than one cell is split around the grid so the padding on
            // opposite sides differs by at most one pixel; floor keeps the origin on whole pixels.
            let dx = ((aw - w) / 2.0).floor().max(0.0);
            let dy = ((ah - h) / 2.0).floor().max(0.0);
            PaneGeom {
                outer: o,
                content: rect(o.x + inset + dx, o.y + header + inset + dy, w, h),
            }
        })
        .collect()
}
