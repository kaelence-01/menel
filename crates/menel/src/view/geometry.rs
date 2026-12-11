//! Pure geometry shared by [`super::pane_rects`] and [`super::build`].

use menel_render::Rect;

use super::theme::size;
use super::vm::ViewConfig;
use crate::layout;

/// Chrome size in physical pixels: logical px × scale, rounded.
pub(crate) fn px(v: f32, scale: f32) -> f32 {
    (v * scale).round()
}

/// Regions of the window.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Regions {
    pub sidebar: Rect,
    pub right: Option<Rect>,
    /// The project tab bar: the top of the centre column.
    pub tabs: Rect,
    /// Where the panes go, below the tab bar and a gap.
    pub centre: Rect,
    pub status: Rect,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        w: w.max(0.0),
        h: h.max(0.0),
    }
}

/// Splits the window into the full-width command line at the bottom and above it the body:
/// sidebar card, centre and optional right card, `size::GAP` apart and from the window edge.
pub(crate) fn regions(width: f32, height: f32, show_right: bool, cfg: &ViewConfig) -> Regions {
    let s = cfg.scale;
    let gap = px(size::GAP, s);
    let st = px(size::STATUS_H, s);
    let (sw, rw) = (
        px(size::SIDEBAR_W, s),
        if show_right {
            px(size::RIGHT_W, s)
        } else {
            0.0
        },
    );
    let (top, body_h) = (gap, height - st - 2.0 * gap);
    let right = show_right.then(|| rect(width - gap - rw, top, rw, body_h));
    let centre_x = gap + sw + gap;
    let centre_right = right.map_or(width - gap, |r| r.x - gap);
    let centre_w = centre_right - centre_x;
    let tabs_h = px(size::TAB_BAR_H, s);
    Regions {
        sidebar: rect(gap, top, sw, body_h),
        right,
        tabs: rect(centre_x, top, centre_w, tabs_h),
        centre: rect(
            centre_x,
            top + tabs_h + gap,
            centre_w,
            body_h - tabs_h - gap,
        ),
        status: rect(0.0, height - st, width, st),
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
