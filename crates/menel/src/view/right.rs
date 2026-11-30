//! Right panel: attention queue and resources.

use menel_render::Rect;

use super::canvas::{Canvas, Style, rect};
use super::theme::{
    CYAN, NEBULA, NEBULA_2, SILVER, STAR, VOID, attention_color, format_cpu, format_mem,
};
use super::vm::{Hit, ResourceRow, ViewModel};

/// Draws the right panel into `area` (physical px).
pub(crate) fn draw(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect) {
    c.fill(area, NEBULA, 0.0);
    let pad = c.px(12.0);
    let inner_w = area.w - 2.0 * pad;
    let bottom = area.y + area.h;
    let mut y = area.y + c.px(8.0);

    c.text(
        area.x + pad + c.px(2.0),
        y + c.px(12.0),
        "ATTENTION",
        Style::ui(SILVER, 12.0).bold(),
        None,
    );
    y += c.px(28.0);

    let (card_h, gap) = (c.px(88.0), c.px(8.0));
    // Attention may use up to 60 % of the panel; resources get the rest.
    let limit = area.y + area.h * 0.6;
    if vm.attention.is_empty() {
        c.text(
            area.x + pad + c.px(2.0),
            y + c.px(10.0),
            "Nothing needs you right now",
            Style::ui(SILVER, 12.0),
            Some(inner_w),
        );
        y += c.px(28.0);
    } else {
        let start = vm.attention_scroll.min(vm.attention.len() - 1);
        if start > 0 {
            let t = format!("▲ {start} more");
            c.text(
                area.x + pad + c.px(2.0),
                y + c.px(8.0),
                &t,
                Style::ui(SILVER, 11.0),
                Some(inner_w),
            );
            y += c.px(20.0);
        }
        let mut shown = 0;
        for item in &vm.attention[start..] {
            if y + card_h > limit && shown > 0 || y + card_h > bottom {
                break;
            }
            card(c, item, rect(area.x + pad, y, inner_w, card_h));
            y += card_h + gap;
            shown += 1;
        }
        let hidden = vm.attention.len() - start - shown;
        if hidden > 0 && y + c.px(16.0) <= bottom {
            let t = format!("▼ {hidden} more");
            c.text(
                area.x + pad + c.px(2.0),
                y + c.px(8.0),
                &t,
                Style::ui(SILVER, 11.0),
                Some(inner_w),
            );
            y += c.px(20.0);
        }
    }

    y += c.px(8.0);
    if y + c.px(24.0) > bottom {
        return;
    }
    c.text(
        area.x + pad + c.px(2.0),
        y + c.px(12.0),
        "RESOURCES",
        Style::ui(SILVER, 12.0).bold(),
        None,
    );
    y += c.px(28.0);
    let row_h = c.px(40.0);
    for r in vm.resources.iter().take(8) {
        if y + row_h > bottom {
            return;
        }
        resource_row(c, r, rect(area.x + pad, y, inner_w, row_h), false);
        y += row_h;
    }
    if y + row_h <= bottom {
        c.fill(rect(area.x + pad, y, inner_w, c.px(1.0)), NEBULA_2, 0.0);
        resource_row(
            c,
            &vm.total,
            rect(area.x + pad, y + c.px(4.0), inner_w, row_h),
            true,
        );
    }
}

fn card(c: &mut Canvas<'_>, item: &super::vm::AttentionRow, r: Rect) {
    c.fill(r, NEBULA_2, 6.0);
    c.fill(
        rect(r.x, r.y + c.px(6.0), c.px(3.0), r.h - c.px(12.0)),
        attention_color(item.kind),
        0.0,
    );
    let tx = r.x + c.px(12.0);
    let right = r.x + r.w - c.px(10.0);
    let title_cy = r.y + c.px(16.0);
    let age_left = c.text_right(right, title_cy, &item.age, Style::ui(SILVER, 11.0));
    c.text(
        tx,
        title_cy,
        &item.title,
        Style::ui(STAR, 13.0).bold(),
        Some(age_left - c.px(8.0) - tx),
    );
    c.text(
        tx,
        r.y + c.px(38.0),
        &item.text,
        Style::ui(SILVER, 12.0),
        Some(right - tx),
    );
    let top = r.y + r.h - c.px(26.0) - c.px(8.0);
    let dismiss = c.button(right, top, "Dismiss", NEBULA, STAR);
    let open = c.button(dismiss.x - c.px(6.0), top, "Open", CYAN, VOID);
    c.hit(open, Hit::AttentionOpen(item.id));
    c.hit(dismiss, Hit::AttentionDismiss(item.id));
}

fn resource_row(c: &mut Canvas<'_>, r: &ResourceRow, area: Rect, bold: bool) {
    let nums = format!("{}  {}", format_cpu(r.cpu_pct), format_mem(r.rss_bytes));
    let cy = area.y + c.px(12.0);
    let left = c.text_right(area.x + area.w, cy, &nums, Style::mono(STAR, 11.0));
    let mut st = Style::ui(STAR, 12.0);
    if bold {
        st = st.bold();
    }
    c.text(area.x, cy, &r.label, st, Some(left - c.px(8.0) - area.x));
    if !bold {
        let h = c.px(6.0);
        let track = rect(area.x, area.y + c.px(26.0), area.w, h);
        c.fill(track, NEBULA_2, 3.0);
        let frac = (r.cpu_pct / 100.0).clamp(0.0, 1.0);
        if frac > 0.0 {
            c.fill(
                rect(track.x, track.y, (track.w * frac).max(h), h),
                CYAN,
                3.0,
            );
        }
    }
}
