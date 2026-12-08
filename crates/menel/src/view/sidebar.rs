//! Left sidebar: sessions grouped by workspace.

use menel_render::Rect;

use super::canvas::{Canvas, rect};
use super::theme::{
    NEBULA, NEBULA_2, SILVER, WAITING, format_mem, size, space, status_color, text,
};
use super::ui::{self, ButtonKind};
use super::vm::{Dot, Hit, SessionRow, ViewModel};

/// Draws the sidebar card into `area` (physical px).
pub(crate) fn draw(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect) {
    ui::card(c, area);
    let brand = brand_band(c, vm, area);
    let below = rect(
        area.x,
        brand.y + brand.h,
        area.w,
        (area.h - brand.h).max(0.0),
    );
    let band = ui::section_heading(c, below, "Sessions");
    let new = ui::button(
        c,
        band.x + band.w - c.px(space::L),
        band.y + (band.h - c.px(size::CONTROL_H)) / 2.0,
        "+ New",
        ButtonKind::Secondary,
    );
    c.hit(new, Hit::NewSession);

    let inset = c.px(space::XS);
    let pad = c.px(space::L);
    let (group_h, row_h) = (c.px(space::XXL), c.px(size::ROW_H));
    let more_h = c.px(space::XL);
    let list_x = area.x + inset;
    let list_w = area.w - 2.0 * inset;
    let bottom = area.y + area.h - inset;
    let mut y = band.y + band.h + inset;

    let start = vm.sidebar_scroll.min(vm.sessions.len().saturating_sub(1));
    if start > 0 {
        let t = format!("▲ {start} more");
        c.text(
            area.x + pad,
            y + more_h / 2.0,
            &t,
            text::META,
            Some(area.w - 2.0 * pad),
        );
        y += more_h;
    }
    // Number of rows from `start` that fit above `limit`; the first one always gets its label.
    let fit = |limit: f32| {
        let (mut yy, mut cur, mut n) = (y, None, 0);
        for s in &vm.sessions[start..] {
            let new_group = cur != Some(s.group.as_str());
            let need = if new_group { group_h + row_h } else { row_h };
            if yy + need > limit {
                break;
            }
            cur = Some(s.group.as_str());
            yy += need;
            n += 1;
        }
        n
    };
    let mut count = fit(bottom);
    let mut hidden_below = vm.sessions.len() - start - count;
    let mut limit = bottom;
    if hidden_below > 0 {
        // Reserve the space of the "more" line and fit again.
        limit = bottom - more_h;
        count = fit(limit);
        hidden_below = vm.sessions.len() - start - count;
    }
    let mut current: Option<&str> = None;
    for s in &vm.sessions[start..start + count] {
        if current != Some(s.group.as_str()) {
            current = Some(s.group.as_str());
            let label = if s.group.is_empty() {
                "Sessions"
            } else {
                &s.group
            };
            c.text(
                area.x + pad,
                y + group_h / 2.0,
                &label.to_uppercase(),
                text::SECTION,
                Some(area.w - 2.0 * pad),
            );
            y += group_h;
        }
        row(c, s, rect(list_x, y, list_w, row_h));
        y += row_h;
    }
    if hidden_below > 0 {
        let t = format!("▼ {hidden_below} more");
        c.text(
            area.x + pad,
            limit + more_h / 2.0,
            &t,
            text::META,
            Some(area.w - 2.0 * pad),
        );
    }
}

/// The lockup, the version mark and the workspace name across the top of the card. The
/// workspace name is dropped when less than `space::XXL` is left for it.
fn brand_band(c: &mut Canvas<'_>, vm: &ViewModel, area: Rect) -> Rect {
    let band = rect(area.x, area.y, area.w, c.px(size::BRAND_H).min(area.h));
    let line = c.px(size::BORDER);
    c.fill(
        rect(band.x, band.y + band.h - line, band.w, line),
        NEBULA,
        0.0,
    );
    let cy = band.y + (band.h - line) / 2.0;
    let pad = c.px(space::L);
    let right = band.x + band.w - pad;

    let mut x = band.x + pad;
    x += ui::lockup(c, x, cy).w;
    if !vm.update.current.is_empty() {
        x += c.px(space::M);
        x = super::version_mark(c, &vm.update, x, cy, right);
    }
    if !vm.title.is_empty() {
        let gap = c.px(space::M);
        let room = right - x - 2.0 * gap - line;
        if room >= c.px(space::XXL) {
            let sep = c.px(space::XL);
            x += gap;
            c.fill(rect(x, cy - sep / 2.0, line, sep), NEBULA_2, 0.0);
            x += line + gap;
            c.text(x, cy, &vm.title, text::DATA, Some(room));
        }
    }
    band
}

fn row(c: &mut Canvas<'_>, s: &SessionRow, r: Rect) {
    ui::list_row(c, r, s.focused);
    let pad = c.px(space::L);
    let gap = c.px(space::S);
    let left = r.x + pad;
    let right = r.x + r.w - pad;
    let cy1 = r.y + r.h * 0.32;
    let cy2 = r.y + r.h * 0.7;

    let mem_left = match s.rss_bytes {
        Some(b) => c.text_right(right, cy1, &format_mem(b), text::DATA),
        None => right,
    };
    let name_right = if s.attention > 0 {
        let b = ui::badge(c, mem_left - gap, cy1, s.attention, WAITING);
        b.x - gap
    } else {
        mem_left - gap
    };
    let mark = c.px(size::STATUS_MARK);
    let bell_w = if s.bell { gap + mark } else { 0.0 };
    let name_w = c.text(
        left,
        cy1,
        &s.name,
        text::LABEL,
        Some((name_right - left - bell_w).max(0.0)),
    );
    if s.bell {
        ui::status_mark(c, left + name_w + gap + mark / 2.0, cy1, Dot::Waiting);
    }

    let cpu = s
        .cpu_pct
        .map_or_else(|| "—".to_string(), |v| format!("{}%", v.round() as i64));
    let cpu_left = c.text_right(right, cy2, &cpu, text::DATA.color(SILVER));
    let spark_w = c.px(size::SPARK_W);
    let spark_h = c.px(size::SPARK_H);
    let spark = rect(
        cpu_left - gap - spark_w,
        cy2 - spark_h / 2.0,
        spark_w,
        spark_h,
    );
    ui::sparkline(c, spark, &s.cpu_history, status_color(s.dot));

    let free = (spark.x - gap - left).max(0.0);
    if let Some(kind) = &s.agent {
        let chip = ui::status_chip(c, left, cy2, s.dot, &s.status);
        let kx = chip.x + chip.w + gap;
        c.text(kx, cy2, kind, text::META, Some((left + free - kx).max(0.0)));
    } else if s.dot == Dot::Shell {
        c.text(
            left,
            cy2,
            &s.kind_label,
            text::DATA.color(SILVER),
            Some(free),
        );
    } else {
        ui::status_chip(c, left, cy2, s.dot, &s.status);
    }
    c.hit(r, Hit::Session(s.id));
}

#[cfg(test)]
mod tests {
    use menel_ipc::msg::SessionId;
    use menel_render::{FontRole, FontWeight, Icon, IconPrim, RectPrim};

    use super::*;
    use crate::view::theme::{CYAN, WORKING};
    use crate::view::vm::{HostStatus, LayoutMode, ResourceRow};

    fn measure(t: &str, s: f32, _: FontRole, _: FontWeight, _: f32) -> f32 {
        t.chars().count() as f32 * s * 0.6
    }

    fn session(id: u64, dot: Dot) -> SessionRow {
        SessionRow {
            id: SessionId(id),
            group: "web".into(),
            name: format!("s{id}"),
            kind_label: "native".into(),
            dot,
            status: "Working".into(),
            agent: None,
            cpu_pct: Some(12.4),
            cpu_history: Vec::new(),
            rss_bytes: Some(145 << 20),
            focused: false,
            visible: true,
            attention: 0,
            bell: false,
        }
    }

    fn model(sessions: Vec<SessionRow>) -> ViewModel {
        let zero = |label: &str| ResourceRow {
            label: label.into(),
            cpu_pct: 0.0,
            rss_bytes: 0,
            cpu_share: 0.0,
        };
        ViewModel {
            title: "MENEL".into(),
            host: HostStatus::Connected,
            layout: LayoutMode::Focus,
            sessions,
            panes: Vec::new(),
            attention: Vec::new(),
            resources: Vec::new(),
            total: zero("Total"),
            overhead: None,
            banner: None,
            show_right_panel: true,
            sidebar_scroll: 0,
            attention_scroll: 0,
            palette: None,
            search: None,
            update: Default::default(),
        }
    }

    struct Drawn {
        rects: Vec<RectPrim>,
        icons: Vec<IconPrim>,
        texts: Vec<String>,
        hits: Vec<Hit>,
    }

    fn drawn(vm: &ViewModel) -> Drawn {
        let mut m = measure;
        let mut c = Canvas::new(1.0, crate::view::theme::VOID, &mut m);
        draw(&mut c, vm, rect(0.0, 0.0, 240.0, 600.0));
        Drawn {
            rects: c.frame.rects,
            // The brand band's symbol is drawn on every sidebar; the tests look at the rows.
            icons: c
                .frame
                .icons
                .into_iter()
                .filter(|i| i.icon != Icon::Symbol)
                .collect(),
            texts: c.frame.texts.into_iter().map(|t| t.text).collect(),
            hits: c.hits.into_iter().map(|h| h.hit).collect(),
        }
    }

    #[test]
    fn selected_row_has_the_cyan_edge() {
        let mut s = session(1, Dot::Working);
        s.focused = true;
        let d = drawn(&model(vec![s]));
        assert!(d.rects.iter().any(|r| r.color == CYAN && r.rect.w == 2.0));
        let d = drawn(&model(vec![session(1, Dot::Working)]));
        assert!(!d.rects.iter().any(|r| r.color == CYAN && r.rect.w == 2.0));
    }

    #[test]
    fn agent_row_draws_chip_and_kind() {
        let mut s = session(1, Dot::Working);
        s.agent = Some("claude".into());
        let d = drawn(&model(vec![s]));
        assert!(d.texts.iter().any(|t| t == "Working"));
        assert!(d.texts.iter().any(|t| t == "claude"));
        assert!(d.icons.iter().any(|i| {
            i.icon == crate::view::theme::status_icon(Dot::Working) && i.color == WORKING
        }));
    }

    #[test]
    fn shell_row_draws_its_kind_and_no_chip() {
        let mut s = session(1, Dot::Shell);
        s.status = "Shell".into();
        let d = drawn(&model(vec![s]));
        assert!(d.texts.iter().any(|t| t == "native"));
        assert!(!d.texts.iter().any(|t| t == "Shell"));
        assert!(d.icons.is_empty());
    }

    #[test]
    fn bell_row_draws_the_waiting_mark() {
        let mut s = session(1, Dot::Shell);
        s.bell = true;
        let d = drawn(&model(vec![s]));
        assert!(d.icons.iter().any(|i| i.color == WAITING));
        let d = drawn(&model(vec![session(1, Dot::Shell)]));
        assert!(d.icons.is_empty());
    }

    #[test]
    fn attention_draws_a_badge() {
        let mut s = session(1, Dot::Shell);
        s.attention = 3;
        let d = drawn(&model(vec![s]));
        assert!(d.texts.iter().any(|t| t == "3"));
        assert!(d.rects.iter().any(|r| r.color == WAITING));
    }

    #[test]
    fn sparkline_is_drawn_with_history() {
        let mut s = session(1, Dot::Working);
        let bars = |d: &Drawn| d.rects.iter().filter(|r| r.color == WORKING).count();
        let without = bars(&drawn(&model(vec![s.clone()])));
        s.cpu_history = vec![1.0, 5.0, 3.0, 8.0];
        let with = bars(&drawn(&model(vec![s])));
        assert_eq!(with, without + 4);
    }

    #[test]
    fn one_hit_per_visible_row_plus_new_session() {
        let d = drawn(&model(vec![
            session(1, Dot::Working),
            session(2, Dot::Shell),
            session(3, Dot::Ended),
        ]));
        let sessions = d
            .hits
            .iter()
            .filter(|h| matches!(h, Hit::Session(_)))
            .count();
        assert_eq!(sessions, 3);
        assert_eq!(d.hits.iter().filter(|h| **h == Hit::NewSession).count(), 1);
    }
}
