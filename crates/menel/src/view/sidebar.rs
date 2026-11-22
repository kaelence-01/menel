//! Left sidebar: sessions grouped by workspace.

use menel_render::Rect;

use super::canvas::{Canvas, Style, rect};
use super::theme::{CYAN, NEBULA, NEBULA_2, SILVER, STAR, VOID, WAITING, dot_color, format_cpu};
use super::vm::{Hit, ViewModel};

/// Draws the sidebar into `area` (physical px).
pub(crate) fn draw(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect) {
    c.fill(area, NEBULA, 0.0);
    let pad = c.px(14.0);
    let head_h = c.px(36.0);
    c.text(
        area.x + pad,
        area.y + head_h / 2.0,
        "SESSIONS",
        Style::ui(SILVER, 12.0).bold(),
        None,
    );
    let new = c.button(
        area.x + area.w - c.px(12.0),
        area.y + (head_h - c.px(26.0)) / 2.0,
        "+ New",
        CYAN,
        VOID,
    );
    c.hit(new, Hit::NewSession);

    let (group_h, row_h) = (c.px(24.0), c.px(44.0));
    let bottom = area.y + area.h;
    let mut y = area.y + head_h;
    let mut current: Option<&str> = None;
    for s in &vm.sessions {
        let new_group = current != Some(s.group.as_str());
        let need = if new_group { group_h + row_h } else { row_h };
        if y + need > bottom {
            break;
        }
        if new_group {
            current = Some(s.group.as_str());
            let label = if s.group.is_empty() {
                "Local"
            } else {
                &s.group
            };
            c.text(
                area.x + pad,
                y + group_h / 2.0,
                label,
                Style::ui(SILVER, 11.0),
                Some(area.w - 2.0 * pad),
            );
            y += group_h;
        }
        row(c, s, rect(area.x, y, area.w, row_h));
        y += row_h;
    }
}

fn row(c: &mut Canvas<'_>, s: &super::vm::SessionRow, r: Rect) {
    if s.focused {
        c.fill(r, NEBULA_2, 0.0);
    }
    if s.focused || s.visible {
        let bar = if s.focused { CYAN } else { NEBULA_2 };
        c.fill(rect(r.x, r.y, c.px(3.0), r.h), bar, 0.0);
    }
    let line1 = r.y + c.px(15.0);
    let line2 = r.y + c.px(31.0);
    let dot = c.px(8.0);
    c.fill(
        rect(r.x + c.px(14.0), line1 - dot / 2.0, dot, dot),
        dot_color(s.dot),
        4.0,
    );
    let tx = r.x + c.px(30.0);
    let right = r.x + r.w - c.px(12.0);
    let reserve = c.px(56.0);
    let max_w = (right - reserve - tx).max(0.0);
    c.text(tx, line1, &s.name, Style::ui(STAR, 13.0), Some(max_w));
    let sub = s.agent.as_deref().unwrap_or(&s.kind_label);
    c.text(tx, line2, sub, Style::ui(SILVER, 11.0), Some(max_w));
    if let Some(cpu) = s.cpu_pct {
        c.text_right(right, line1, &format_cpu(cpu), Style::mono(SILVER, 11.0));
    }
    if s.attention > 0 {
        let d = c.px(16.0);
        let br = rect(right - d, line2 - d / 2.0, d, d);
        c.fill(br, WAITING, 8.0);
        let n = s.attention.to_string();
        c.text_centred(br.x, br.w, line2, &n, Style::mono(VOID, 10.0));
    }
    c.hit(r, Hit::Session(s.id));
}
