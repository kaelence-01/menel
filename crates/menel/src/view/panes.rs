//! Centre area: terminal panes.

use std::sync::Arc;

use menel_render::{GridLayer, Rect};

use super::canvas::{Canvas, Style, rect};
use super::geometry::PaneGeom;
use super::theme::{CYAN, NEBULA, NEBULA_2, OBSIDIAN, SILVER, STAR, WAITING, dot_color};
use super::vm::{Hit, PaneView};

/// Draws one pane at `g`.
pub(crate) fn draw(c: &mut Canvas<'_>, p: &PaneView, g: &PaneGeom, font_px: f32) {
    let o = g.outer;
    c.fill(o, OBSIDIAN, 8.0);
    let hh = c.px(28.0);
    // Rounded header with a square lower half so only the top corners are rounded.
    c.fill(rect(o.x, o.y, o.w, hh), NEBULA, 8.0);
    c.fill(rect(o.x, o.y + hh / 2.0, o.w, hh - hh / 2.0), NEBULA, 0.0);
    let cy = o.y + hh / 2.0;
    let dot = c.px(8.0);
    c.fill(
        rect(o.x + c.px(10.0), cy - dot / 2.0, dot, dot),
        dot_color(p.dot),
        4.0,
    );
    let right = o.x + o.w - c.px(10.0);
    let status_left = c.text_right(right, cy, &p.status, Style::ui(SILVER, 11.0));
    let tx = o.x + c.px(26.0);
    c.text(
        tx,
        cy,
        &p.title,
        Style::ui(STAR, 12.0),
        Some(status_left - c.px(8.0) - tx),
    );

    match &p.grid {
        Some(grid) => c.frame.grids.push(GridLayer {
            id: p.session.0,
            origin: (g.content.x, g.content.y),
            grid: Arc::clone(grid),
            font_size: font_px,
            focused: p.focused,
            cursor_color: CYAN,
            clip: g.content,
        }),
        None => {
            let body = Rect {
                y: o.y + hh,
                h: o.h - hh,
                ..o
            };
            // A note is either one line, or what happened plus a hint, joined by " · ". On its
            // own line the hint survives a narrow grid pane, where one long line is ellipsized
            // exactly where it stops being useful.
            let (head, hint) = match p.note.split_once(" · ") {
                Some((a, b)) => (a, Some(b)),
                None => (p.note.as_str(), None),
            };
            let step = c.px(16.0);
            let cy = body.y + body.h / 2.0 - if hint.is_some() { step / 2.0 } else { 0.0 };
            c.text_centred(body.x, body.w, cy, head, Style::ui(SILVER, 12.0));
            if let Some(h) = hint {
                c.text_centred(body.x, body.w, cy + step, h, Style::ui(SILVER, 11.0));
            }
        }
    }
    let border = if p.flash {
        WAITING
    } else if p.focused {
        CYAN
    } else {
        NEBULA_2
    };
    c.outline(o, border);
    c.hit(o, Hit::Pane(p.session));
}
