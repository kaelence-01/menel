//! Pure geometry shared by [`super::pane_rects`] and [`super::build`].

use menel_render::Rect;

use super::vm::{LayoutMode, ViewConfig};

/// Chrome size in physical pixels: logical px × scale, rounded.
pub(crate) fn px(v: f32, scale: f32) -> f32 {
    (v * scale).round()
}

/// Regions of the window.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Regions {
    pub header: Rect,
    pub sidebar: Rect,
    pub right: Option<Rect>,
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

/// Splits the window into header, sidebar, optional right panel, centre and status line.
pub(crate) fn regions(width: f32, height: f32, show_right: bool, cfg: &ViewConfig) -> Regions {
    let s = cfg.scale;
    let (hh, sw, st) = (px(40.0, s), px(248.0, s), px(24.0, s));
    let rw = if show_right { px(300.0, s) } else { 0.0 };
    let body_h = height - hh - st;
    let right = show_right.then(|| rect(width - rw, hh, rw, body_h));
    Regions {
        header: rect(0.0, 0.0, width, hh),
        sidebar: rect(0.0, hh, sw, body_h),
        right,
        centre: rect(sw, hh, width - sw - rw, body_h),
        status: rect(0.0, height - st, width, st),
    }
}

/// Outer rectangle of a pane and its terminal content rectangle.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PaneGeom {
    pub outer: Rect,
    pub content: Rect,
}

/// Pane geometry for `count` panes (already clamped by layout) in the centre area.
pub(crate) fn pane_geoms(
    width: f32,
    height: f32,
    layout: LayoutMode,
    count: usize,
    show_right: bool,
    cfg: &ViewConfig,
) -> Vec<PaneGeom> {
    let s = cfg.scale;
    let n = match layout {
        LayoutMode::Focus => count.min(1),
        LayoutMode::Grid => count.min(4),
    };
    if n == 0 {
        return Vec::new();
    }
    let centre = regions(width, height, show_right, cfg).centre;
    let (pad, gap) = (px(8.0, s), px(8.0, s));
    let area = rect(
        centre.x + pad,
        centre.y + pad,
        (centre.w - 2.0 * pad).floor(),
        (centre.h - 2.0 * pad).floor(),
    );
    let half_w = ((area.w - gap) / 2.0).floor().max(0.0);
    let half_h = ((area.h - gap) / 2.0).floor().max(0.0);
    let col2 = area.x + half_w + gap;
    let row2 = area.y + half_h + gap;
    let outers: Vec<Rect> = match n {
        1 => vec![area],
        2 => vec![
            rect(area.x, area.y, half_w, area.h),
            rect(col2, area.y, half_w, area.h),
        ],
        _ => {
            let mut v = vec![
                rect(area.x, area.y, half_w, half_h),
                rect(col2, area.y, half_w, half_h),
                rect(area.x, row2, half_w, half_h),
            ];
            if n == 4 {
                v.push(rect(col2, row2, half_w, half_h));
            }
            v
        }
    };
    let (header, inset) = (px(28.0, s), px(6.0, s));
    let (cw, ch) = (cfg.cell.0.max(1.0), cfg.cell.1.max(1.0));
    outers
        .into_iter()
        .map(|o| {
            let aw = (o.w - 2.0 * inset).max(0.0);
            let ah = (o.h - header - 2.0 * inset).max(0.0);
            // Epsilon guards against `x / cell` landing just under an integer.
            let cols = (aw / cw + 1e-4).floor();
            let rows = (ah / ch + 1e-4).floor();
            PaneGeom {
                outer: o,
                content: rect(o.x + inset, o.y + header + inset, cols * cw, rows * ch),
            }
        })
        .collect()
}
