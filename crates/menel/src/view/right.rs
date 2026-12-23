//! Right panel: attention queue and resources.

use menel_ipc::msg::AttentionKind;
use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::theme::{
    CYAN, NEBULA, OBSIDIAN, SILVER, attention_color, format_cpu, format_mem, radius, size, space,
    text,
};
use super::ui::{self, ButtonKind};
use super::vm::{AttentionRow, Dot, Hit, ResourceRow, ViewModel};

/// Share of the panel the attention list may take; `panel_at` routes the wheel with the same
/// limit. An empty list takes one line instead, and the wheel over the resources then scrolls
/// that empty list, which does nothing.
const ATTENTION_SHARE: f32 = 0.6;
const MAX_RESOURCE_ROWS: usize = 8;

/// Draws the right column into `area` (physical px), straight on the window background
/// (ADR-0019 §3): the attention list on top, resources below.
pub(crate) fn draw(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect) {
    let gap = c.px(size::GAP);
    let top_h = if vm.attention.is_empty() {
        (c.px(size::SECTION_H) + c.px(space::XL)).min(area.h)
    } else {
        area.h * ATTENTION_SHARE
    };
    let top = rect(area.x, area.y, area.w, top_h);
    let bottom_y = top.y + top.h + gap;
    let bottom = rect(area.x, bottom_y, area.w, area.y + area.h - bottom_y);
    attention(c, vm, top);
    if bottom.h > 0.0 {
        resources(c, vm, bottom);
    }
}

fn attention(c: &mut Canvas<'_>, vm: &ViewModel, card: Rect) {
    let band = ui::section_heading(c, card, "Attention");
    let pad = c.px(space::L);
    let inset = c.px(space::M);
    if !vm.attention.is_empty() {
        ui::badge(
            c,
            band.x + band.w - pad,
            band.y + band.h / 2.0,
            vm.attention.len() as u32,
            SILVER,
        );
    }

    if vm.attention.is_empty() {
        c.text(
            card.x + pad,
            band.y + band.h + c.px(space::XL) / 2.0,
            "Nothing needs you right now.",
            text::META,
            Some(card.w - 2.0 * pad),
        );
        return;
    }
    let inner_w = card.w - 2.0 * inset;
    let limit = card.y + card.h - inset;
    let mut y = band.y + band.h + inset;

    let more_h = c.px(space::XL);
    let item_h = item_height(c);
    let start = vm.attention_scroll.min(vm.attention.len() - 1);
    if start > 0 {
        let t = format!("▲ {start} more");
        c.text(
            card.x + pad,
            y + more_h / 2.0,
            &t,
            text::META,
            Some(card.w - 2.0 * pad),
        );
        y += more_h;
    }
    let mut shown = 0;
    for (i, item) in vm.attention.iter().enumerate().skip(start) {
        let last = i + 1 == vm.attention.len();
        let need = item_h + if last { 0.0 } else { more_h };
        if y + need > limit {
            break;
        }
        item_box(c, item, rect(card.x + inset, y, inner_w, item_h));
        y += item_h + inset;
        shown += 1;
    }
    let hidden = vm.attention.len() - start - shown;
    if hidden > 0 {
        let t = format!("▼ {hidden} more");
        c.text(
            card.x + pad,
            y + more_h / 2.0 - inset / 2.0,
            &t,
            text::META,
            Some(card.w - 2.0 * pad),
        );
    }
}

fn item_height(c: &Canvas<'_>) -> f32 {
    let pad = c.px(space::M);
    let gap = c.px(space::S);
    pad + c.px(size::CHIP_H) + gap + c.px(text::BODY.size) + gap + c.px(size::CONTROL_H) + pad
}

fn chip_for(kind: AttentionKind) -> (Dot, &'static str) {
    match kind {
        AttentionKind::WaitingForInput => (Dot::Waiting, "Waiting"),
        AttentionKind::BudgetNear | AttentionKind::BudgetOver => (Dot::Waiting, "Budget"),
        AttentionKind::Done => (Dot::Done, "Done"),
        AttentionKind::Failed => (Dot::Failed, "Failed"),
        AttentionKind::SessionExited => (Dot::Ended, "Exited"),
    }
}

fn item_box(c: &mut Canvas<'_>, item: &AttentionRow, r: Rect) {
    c.fill(r, OBSIDIAN, radius::CONTROL);
    let corner = c.px(radius::CONTROL);
    c.fill(
        rect(
            r.x,
            r.y + corner,
            c.px(size::ACCENT_BAR),
            r.h - 2.0 * corner,
        ),
        attention_color(item.kind),
        0.0,
    );
    let pad = c.px(space::M);
    let gap = c.px(space::S);
    let left = r.x + c.px(size::ACCENT_BAR) + pad;
    let right = r.x + r.w - pad;

    let cy1 = r.y + pad + c.px(size::CHIP_H) / 2.0;
    let (dot, label) = chip_for(item.kind);
    let chip = ui::status_chip(c, left, cy1, dot, label);
    let age_left = c.text_right(right, cy1, &item.age, text::META);
    let title_x = chip.x + chip.w + gap;
    c.text(
        title_x,
        cy1,
        &item.title,
        text::TITLE,
        Some((age_left - gap - title_x).max(0.0)),
    );

    let cy2 = cy1 + c.px(size::CHIP_H) / 2.0 + gap + c.px(text::BODY.size) / 2.0;
    c.text(
        left,
        cy2,
        &item.text,
        text::BODY,
        Some((right - left).max(0.0)),
    );

    let top = r.y + r.h - pad - c.px(size::CONTROL_H);
    let button_w =
        |c: &mut Canvas<'_>, label: &str| c.width(label, text::LABEL) + 2.0 * c.px(space::XL);
    let open_right = left + button_w(c, "Open");
    let open = ui::button(c, open_right, top, "Open", ButtonKind::Primary);
    let dismiss_right = open.x + open.w + gap + button_w(c, "Dismiss");
    let dismiss = ui::button(c, dismiss_right, top, "Dismiss", ButtonKind::Secondary);
    c.hit(open, Hit::AttentionOpen(item.id));
    c.hit(dismiss, Hit::AttentionDismiss(item.id));
}

fn resources(c: &mut Canvas<'_>, vm: &ViewModel, card: Rect) {
    let band = ui::section_heading(c, card, "Resources");
    let pad = c.px(space::L);
    c.text_right(
        band.x + band.w - pad,
        band.y + band.h / 2.0,
        "CPU · memory",
        text::META,
    );

    let x = card.x + pad;
    let w = card.w - 2.0 * pad;
    let row_h = c.px(size::ROW_H) - c.px(space::M);
    let foot_h = c.px(size::CONTROL_H);
    let divider_gap = c.px(space::S);
    let foot_rows = 1 + usize::from(vm.overhead.is_some());
    let footer = divider_gap + foot_h * foot_rows as f32;
    let bottom = card.y + card.h - c.px(space::M);
    let mut y = band.y + band.h + c.px(space::S);

    let rows_limit = bottom - footer;
    for r in vm.resources.iter().take(MAX_RESOURCE_ROWS) {
        if y + row_h > rows_limit {
            break;
        }
        resource_row(c, r, rect(x, y, w, row_h), Kind::Session);
        y += row_h;
    }
    if y + footer > bottom {
        return;
    }
    c.fill(rect(x, y, w, c.px(size::BORDER)), NEBULA, 0.0);
    y += divider_gap;
    if let Some(o) = &vm.overhead {
        resource_row(c, o, rect(x, y, w, foot_h), Kind::Overhead);
        y += foot_h;
    }
    resource_row(c, &vm.total, rect(x, y, w, foot_h), Kind::Total);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Session,
    Overhead,
    Total,
}

fn resource_row(c: &mut Canvas<'_>, r: &ResourceRow, area: Rect, kind: Kind) {
    let nums = format!("{} · {}", format_cpu(r.cpu_pct), format_mem(r.rss_bytes));
    let (label_style, data_style) = match kind {
        Kind::Session => (text::LABEL, text::DATA),
        Kind::Overhead => (text::LABEL.color(CYAN), text::DATA),
        Kind::Total => (text::META, text::META),
    };
    let cy = if kind == Kind::Session {
        area.y + area.h * 0.32
    } else {
        area.y + area.h / 2.0
    };
    let left = c.text_right(area.x + area.w, cy, &nums, data_style);
    let gap = c.px(space::M);
    c.text(
        area.x,
        cy,
        &r.label,
        label_style,
        Some((left - gap - area.x).max(0.0)),
    );
    if kind == Kind::Session {
        let h = c.px(space::M);
        let track = rect(area.x, area.y + area.h * 0.75 - h / 2.0, area.w, h);
        ui::meter(c, track, r.cpu_share);
    }
}

#[cfg(test)]
mod tests {
    use menel_ipc::msg::{AttentionId, SessionId};
    use menel_render::{FontRole, FontWeight, RectPrim, Rgba};

    use super::*;
    use crate::view::theme::VOID;
    use crate::view::theme::{DONE, WAITING, WORKING};
    use crate::view::vm::HostStatus;

    fn measure(t: &str, s: f32, _: FontRole, _: FontWeight, _: f32) -> f32 {
        t.chars().count() as f32 * s * 0.6
    }

    fn item(id: u64, kind: AttentionKind) -> AttentionRow {
        AttentionRow {
            id: AttentionId(id),
            session: SessionId(id),
            kind,
            title: format!("s{id}"),
            text: "needs approval to run a command".into(),
            age: "12s".into(),
        }
    }

    fn res(label: &str, cpu: f32, share: f32) -> ResourceRow {
        ResourceRow {
            label: label.into(),
            cpu_pct: cpu,
            rss_bytes: 145 << 20,
            cpu_share: share,
        }
    }

    fn model() -> ViewModel {
        ViewModel {
            title: "MENEL".into(),
            host: HostStatus::Connected,
            layout: None,
            tab_bar: None,
            sessions: Vec::new(),
            projects: Vec::new(),
            panes: Vec::new(),
            attention: vec![
                item(10, AttentionKind::WaitingForInput),
                item(11, AttentionKind::Done),
            ],
            resources: vec![res("s1", 40.0, 0.25), res("s2", 10.0, 0.06)],
            total: res("Total", 50.0, 0.31),
            overhead: None,
            banner: None,
            show_right_panel: true,
            sidebar_scroll: 0,
            attention_scroll: 0,
            palette: None,
            search: None,
            update: Default::default(),
            drop_preview: None,
            tab_insert: None,
            picker: None,
            wsl: Default::default(),
            settings: None,
        }
    }

    struct Drawn {
        rects: Vec<RectPrim>,
        texts: Vec<(String, Rgba)>,
        hits: Vec<Hit>,
    }

    fn drawn(vm: &ViewModel) -> Drawn {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        draw(&mut c, vm, rect(0.0, 0.0, 300.0, 800.0));
        Drawn {
            rects: c.frame.rects,
            texts: c
                .frame
                .texts
                .into_iter()
                .map(|t| (t.text, t.color))
                .collect(),
            hits: c.hits.into_iter().map(|h| h.hit).collect(),
        }
    }

    #[test]
    fn every_item_has_both_buttons_and_a_coloured_bar() {
        let d = drawn(&model());
        for id in [10, 11] {
            assert!(d.hits.contains(&Hit::AttentionOpen(AttentionId(id))));
            assert!(d.hits.contains(&Hit::AttentionDismiss(AttentionId(id))));
        }
        let bar = |color| {
            d.rects
                .iter()
                .any(|r| r.color == color && r.rect.w == size::ACCENT_BAR)
        };
        assert!(bar(WAITING));
        assert!(bar(DONE));
    }

    #[test]
    fn empty_state_text_shows_without_items() {
        let mut vm = model();
        let has = |d: &Drawn| {
            d.texts
                .iter()
                .any(|(t, _)| t == "Nothing needs you right now.")
        };
        assert!(!has(&drawn(&vm)));
        vm.attention.clear();
        let d = drawn(&vm);
        assert!(has(&d));
        assert!(!d.hits.iter().any(|h| matches!(h, Hit::AttentionOpen(_))));
    }

    #[test]
    fn session_rows_draw_meters() {
        let d = drawn(&model());
        let fills = d.rects.iter().filter(|r| r.color == WORKING).count();
        assert_eq!(fills, 2);
    }

    #[test]
    fn overhead_row_is_cyan_only_when_present() {
        let cyan = |d: &Drawn| d.texts.iter().filter(|(_, c)| *c == CYAN).count();
        let mut vm = model();
        assert_eq!(cyan(&drawn(&vm)), 0);
        vm.overhead = Some(res("MENEL", 3.0, 0.0));
        let d = drawn(&vm);
        assert!(d.texts.iter().any(|(t, c)| t == "MENEL" && *c == CYAN));
    }
}
