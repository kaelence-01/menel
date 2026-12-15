//! Centre area: terminal panes.

use std::sync::Arc;

use menel_render::{GridLayer, Rect};

use super::canvas::{Canvas, rect};
use super::geometry::PaneGeom;
use super::theme::{
    CYAN, FOCUS_SOFT, NEBULA, OBSIDIAN, SILVER, WAITING, format_mem, project_color, radius, size,
    space, text,
};
use super::ui::{git_chip, git_chip_width, monogram, status_chip, status_chip_width};
use super::vm::{self, Hit, PaneView};

/// Share of the header the title may take before it is ellipsized.
const TITLE_SHARE: f32 = 0.4;
/// Share of the header the program's window title may take before it is ellipsized.
const PROGRAM_TITLE_SHARE: f32 = 0.3;

/// Draws one pane at `g`. `several` says more than one pane is shown: only then is the focused
/// one outlined and the others' titles dimmed, since a lone pane is obviously the focused one.
pub(crate) fn draw(c: &mut Canvas<'_>, p: &PaneView, g: &PaneGeom, font_px: f32, several: bool) {
    let o = g.outer;
    c.fill_bordered(o, OBSIDIAN, radius::CARD, NEBULA);
    let (hh, chip) = header(c, p, o, several && !p.focused);
    if let Some((_, color)) = &p.project {
        // Inset by the corner radius so the edge stays inside the card's rounded top.
        let corner = c.px(radius::CARD);
        let edge = rect(
            o.x + corner,
            o.y,
            (o.w - 2.0 * corner).max(0.0),
            c.px(size::FOCUS_RING),
        );
        c.fill(edge, project_color(*color), 0.0);
    }
    let body = body_rect(c, o, hh);
    draw_body(c, p, g, body, font_px);

    if p.flash {
        c.ring(o, WAITING, radius::CARD, size::FOCUS_RING);
    } else if p.focused && several {
        c.ring(o, FOCUS_SOFT, radius::CARD, size::BORDER);
    }
    c.hit(o, Hit::Pane(p.session));
    // After the pane's own region, which covers the header, so the chip wins under the pointer.
    if let Some(r) = chip {
        c.hit(r, Hit::GitChip(p.session));
    }
}

/// Draws the header band, with no divider under it; returns the band height in physical px and
/// the clickable area of the Git chip, as tall as the band, when it is drawn. A `dimmed` header
/// (another pane has the focus) shows its title in SILVER.
fn header(c: &mut Canvas<'_>, p: &PaneView, o: Rect, dimmed: bool) -> (f32, Option<Rect>) {
    let hh = c.px(size::PANE_HEADER_H).min(o.h);
    let title_style = if dimmed {
        text::TITLE.color(SILVER)
    } else {
        text::TITLE
    };

    let pad = c.px(space::L);
    let gap = c.px(space::M);
    let cy = o.y + hh / 2.0;
    let avail = (o.w - 2.0 * pad).max(0.0);

    let chip_w = status_chip_width(c, &p.status);
    // The project monogram stays with the name and the chip: it is what tells panes apart.
    let tile = p
        .project
        .as_ref()
        .map(|(group, color)| (vm::monogram(group), project_color(*color)));
    let tile_w = tile.as_ref().map_or(0.0, |_| c.px(size::BADGE) + gap);
    let title_w = c
        .width(&p.title, title_style)
        .min(avail * TITLE_SHARE)
        .min((avail - gap - chip_w - tile_w).max(0.0));
    let kind = p
        .folder
        .as_deref()
        .or(Some(p.kind_label.as_str()))
        .filter(|k| !k.is_empty());
    let program = p.program_title.as_deref();
    let agent = p.agent.as_deref();
    let metrics = metrics_text(p);

    // Optional items are kept in priority order and dropped from the end, so a narrow pane
    // loses the metrics first and never shows an item without the ones before it. The program
    // title is drawn right after the session name but ranks below the folder; the Git chip is
    // drawn after the folder and ranks between them, so it drops before the folder does.
    let data = text::DATA.color(SILVER);
    let program_w = program.map(|t| c.width(t, text::META).min(avail * PROGRAM_TITLE_SHARE));
    let widths = [
        kind.map(|k| c.width(k, data)),
        p.git.as_ref().map(|g| git_chip_width(c, g)),
        program_w,
        agent.map(|a| c.width(a, text::META)),
        metrics.as_deref().map(|m| c.width(m, data)),
    ];
    let mut used = tile_w + title_w + gap + chip_w;
    let mut keep = [false; 5];
    for (slot, w) in keep.iter_mut().zip(widths) {
        match w {
            Some(w) if used + gap + w <= avail => {
                used += gap + w;
                *slot = true;
            }
            Some(_) => break,
            None => {}
        }
    }

    let mut x = o.x + pad;
    if let Some((letters, color)) = &tile {
        x += monogram(c, x, cy, size::BADGE, letters, Some(*color)).w + gap;
    }
    if title_w > 0.0 {
        x += c.text(x, cy, &p.title, title_style, Some(title_w)) + gap;
    }
    if let (true, Some(t), Some(w)) = (keep[2], program, program_w) {
        x += c.text(x, cy, t, text::META, Some(w)) + gap;
    }
    if let (true, Some(k)) = (keep[0], kind) {
        x += c.text(x, cy, k, data, None) + gap;
    }
    let mut chip = None;
    if let (true, Some(g)) = (keep[1], p.git.as_ref()) {
        let shown = git_chip(c, x, cy, g);
        chip = Some(rect(shown.x, o.y, shown.w, hh));
        x += shown.w + gap;
    }
    x += status_chip(c, x, cy, p.dot, &p.status).w + gap;
    if let (true, Some(a)) = (keep[3], agent) {
        c.text(x, cy, a, text::META, None);
    }
    if let (true, Some(m)) = (keep[4], metrics.as_deref()) {
        c.text_right(o.x + o.w - pad, cy, m, data);
    }
    (hh, chip)
}

fn metrics_text(p: &PaneView) -> Option<String> {
    let (cpu, rss) = (p.cpu_pct?, p.rss_bytes?);
    Some(format!("CPU {cpu:.0}% · {}", format_mem(rss)))
}

/// The terminal area under the header, inside the card border.
fn body_rect(c: &Canvas<'_>, o: Rect, hh: f32) -> Rect {
    let line = c.px(size::BORDER);
    rect(
        o.x + line,
        o.y + hh,
        (o.w - 2.0 * line).max(0.0),
        (o.h - hh - line).max(0.0),
    )
}

fn draw_body(c: &mut Canvas<'_>, p: &PaneView, g: &PaneGeom, body: Rect, font_px: f32) {
    // The terminal sits on the pane's own OBSIDIAN surface (its theme background matches), so
    // the body needs no fill of its own.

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
            // A note is either one line, or what happened plus a hint, joined by " · ". On its
            // own line the hint survives a narrow grid pane, where one long line is ellipsized
            // exactly where it stops being useful.
            let (head, hint) = match p.note.split_once(" · ") {
                Some((a, b)) => (a, Some(b)),
                None => (p.note.as_str(), None),
            };
            let step = c.px(space::XL);
            let cy = body.y + body.h / 2.0 - if hint.is_some() { step / 2.0 } else { 0.0 };
            c.text_centred(body.x, body.w, cy, head, text::META);
            if let Some(h) = hint {
                c.text_centred(body.x, body.w, cy + step, h, text::META);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use menel_ipc::msg::SessionId;
    use menel_render::{FontRole, FontWeight, GridSnapshot, Rgb};

    use super::*;
    use crate::view::theme::{VOID, status_icon};
    use crate::view::vm::{Dot, GitChip};

    fn measure(t: &str, s: f32, _: FontRole, _: FontWeight, _: f32) -> f32 {
        t.chars().count() as f32 * s * 0.6
    }

    fn pane() -> PaneView {
        PaneView {
            project: None,
            session: SessionId(7),
            title: "build".into(),
            program_title: None,
            dot: Dot::Working,
            status: "working".into(),
            kind_label: "native".into(),
            agent: None,
            folder: None,
            cpu_pct: Some(12.4),
            rss_bytes: Some(145 << 20),
            grid: None,
            note: "Attaching…".into(),
            focused: false,
            flash: false,
            git: None,
        }
    }

    fn geom(w: f32) -> PaneGeom {
        PaneGeom {
            outer: rect(10.0, 20.0, w, 300.0),
            content: rect(16.0, 56.0, (w - 12.0).max(0.0), 200.0),
        }
    }

    fn drawn(p: &PaneView, w: f32) -> menel_render::Frame {
        drawn_among(p, w, false)
    }

    fn drawn_among(p: &PaneView, w: f32, several: bool) -> menel_render::Frame {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        draw(&mut c, p, &geom(w), 16.0, several);
        c.frame.clone()
    }

    fn has_text(f: &menel_render::Frame, s: &str) -> bool {
        f.texts.iter().any(|t| t.text.contains(s))
    }

    #[test]
    fn card_has_a_nebula_border() {
        let f = drawn(&pane(), 600.0);
        let card = &f.rects[0];
        assert_eq!(card.color, OBSIDIAN);
        assert_eq!(card.border.map(|b| b.color), Some(NEBULA));
    }

    #[test]
    fn focus_is_outlined_only_among_several_panes() {
        let mut p = pane();
        assert!(drawn_among(&p, 600.0, true).overlay.is_empty());
        p.focused = true;
        assert!(
            drawn(&p, 600.0).overlay.is_empty(),
            "a lone pane has no ring"
        );
        let ring = drawn_among(&p, 600.0, true).overlay[0].border.unwrap();
        assert_eq!((ring.color, ring.width), (FOCUS_SOFT, size::BORDER));
    }

    #[test]
    fn the_bell_rings_even_a_lone_pane() {
        let mut p = pane();
        p.focused = true;
        p.flash = true;
        let f = drawn(&p, 600.0);
        assert_eq!(f.overlay.len(), 1);
        assert_eq!(f.overlay[0].border.unwrap().color, WAITING);
    }

    #[test]
    fn other_panes_dim_their_title_among_several() {
        let title =
            |f: &menel_render::Frame| f.texts.iter().find(|t| t.text == "build").unwrap().color;
        let p = pane();
        assert_eq!(title(&drawn_among(&p, 600.0, true)), SILVER);
        assert_eq!(title(&drawn(&p, 600.0)), text::TITLE.color);
    }

    #[test]
    fn chip_icon_matches_status() {
        let mut p = pane();
        p.dot = Dot::Waiting;
        let f = drawn(&p, 600.0);
        assert_eq!(f.icons.len(), 1);
        assert_eq!(f.icons[0].icon, status_icon(Dot::Waiting));
    }

    #[test]
    fn metrics_need_both_values() {
        let mut p = pane();
        assert!(has_text(&drawn(&p, 600.0), "CPU 12% · 145 MB"));
        p.rss_bytes = None;
        assert!(!has_text(&drawn(&p, 600.0), "CPU"));
        p.rss_bytes = Some(1 << 20);
        p.cpu_pct = None;
        assert!(!has_text(&drawn(&p, 600.0), "CPU"));
    }

    #[test]
    fn narrow_pane_drops_the_metrics_first() {
        let mut p = pane();
        p.agent = Some("claude".into());
        let wide = drawn(&p, 600.0);
        assert!(has_text(&wide, "CPU") && has_text(&wide, "claude"));
        let f = drawn(&p, 330.0);
        assert!(!has_text(&f, "CPU"));
        assert!(has_text(&f, "working"));
        let tiny = drawn(&p, 20.0);
        assert!(!has_text(&tiny, "CPU"));
    }

    #[test]
    fn program_title_follows_the_session_name() {
        let mut p = pane();
        p.title = "acl-financiero › main".into();
        p.program_title = Some("Saludo y conversación".into());
        let f = drawn(&p, 900.0);
        let x = |s: &str| f.texts.iter().find(|t| t.text.contains(s)).map(|t| t.x);
        let (name, program) = (x("acl-financiero › main"), x("Saludo"));
        assert!(name.is_some() && program.is_some());
        assert!(name < program);
    }

    #[test]
    fn narrow_pane_drops_the_program_title_before_the_name() {
        let mut p = pane();
        p.program_title = Some("Saludo y conversación".into());
        assert!(has_text(&drawn(&p, 600.0), "Saludo"));
        let f = drawn(&p, 200.0);
        assert!(has_text(&f, "build"));
        assert!(has_text(&f, "working"));
        assert!(!has_text(&f, "Saludo"));
    }

    fn on_branch(mut p: PaneView) -> PaneView {
        p.folder = Some("~/src/api".into());
        p.git = Some(GitChip {
            label: "develop".into(),
            changed: 3,
            ahead: 1,
            behind: 0,
        });
        p
    }

    #[test]
    fn git_chip_follows_the_folder() {
        let f = drawn(&on_branch(pane()), 600.0);
        let x = |s: &str| f.texts.iter().find(|t| t.text == s).map(|t| t.x);
        let (folder, branch) = (x("~/src/api"), x("develop"));
        assert!(folder.is_some() && branch.is_some());
        assert!(folder < branch);
        assert!(x("●3").is_some() && x("↑1").is_some() && x("↓0").is_none());
        assert!(!has_text(&drawn(&pane(), 600.0), "⎇"));
    }

    #[test]
    fn git_chip_opens_the_switcher_and_wins_over_the_pane_under_it() {
        let mut m = measure;
        let mut c = Canvas::new(1.0, VOID, &mut m);
        draw(&mut c, &on_branch(pane()), &geom(600.0), 16.0, false);
        let chip = c
            .hits
            .iter()
            .position(|h| h.hit == Hit::GitChip(SessionId(7)));
        let pane_at = c.hits.iter().position(|h| h.hit == Hit::Pane(SessionId(7)));
        let (chip, pane_at) = (chip.expect("chip hit"), pane_at.expect("pane hit"));
        assert!(chip > pane_at, "the last registered hit wins");
        let r = c.hits[chip].rect;
        assert_eq!((r.y, r.h), (20.0, size::PANE_HEADER_H));

        let mut c = Canvas::new(1.0, VOID, &mut m);
        draw(&mut c, &pane(), &geom(600.0), 16.0, false);
        assert!(!c.hits.iter().any(|h| matches!(h.hit, Hit::GitChip(_))));
    }

    #[test]
    fn narrow_pane_drops_the_git_chip_before_the_folder() {
        let p = on_branch(pane());
        let f = drawn(&p, 400.0);
        assert!(has_text(&f, "~/src/api") && has_text(&f, "develop"));
        let f = drawn(&p, 250.0);
        assert!(has_text(&f, "~/src/api"));
        assert!(!has_text(&f, "develop") && !has_text(&f, "⎇"));
        let f = drawn(&p, 150.0);
        assert!(!has_text(&f, "~/src/api") && !has_text(&f, "develop"));
    }

    #[test]
    fn git_chip_ranks_above_the_program_title() {
        let mut p = on_branch(pane());
        p.program_title = Some("Saludo y conversación".into());
        let f = drawn(&p, 330.0);
        assert!(has_text(&f, "develop"));
        assert!(!has_text(&f, "Saludo"));
    }

    #[test]
    fn note_shows_without_a_grid() {
        let f = drawn(&pane(), 600.0);
        assert!(has_text(&f, "Attaching"));
        assert!(f.grids.is_empty());
    }

    #[test]
    fn grid_layer_starts_at_the_content_corner() {
        let mut p = pane();
        p.grid = Some(Arc::new(GridSnapshot {
            cols: 1,
            rows: 1,
            cells: Vec::new(),
            cursor: None,
            display_offset: 0,
            history: 0,
            background: Rgb::hex(0),
        }));
        let g = geom(600.0);
        let f = drawn(&p, 600.0);
        assert_eq!(f.grids[0].origin, (g.content.x, g.content.y));
        assert!(!has_text(&f, "Attaching"));
    }

    fn grouped() -> PaneView {
        PaneView {
            project: Some(("acl-financiero".into(), menel_ipc::msg::ProjectColor::Lime)),
            title: "acl-financiero › build".into(),
            ..pane()
        }
    }

    #[test]
    fn grouped_header_has_the_project_edge_and_monogram() {
        let color = crate::view::theme::PROJECT_LIME;
        let f = drawn(&grouped(), 600.0);
        let edge = f
            .rects
            .iter()
            .find(|r| r.color == color && r.rect.h == size::FOCUS_RING)
            .expect("top edge");
        assert_eq!(edge.rect.y, 20.0);
        assert!(has_text(&f, "AF"));
        let plain = drawn(&pane(), 600.0);
        assert!(!plain.rects.iter().any(|r| r.color == color));
    }

    #[test]
    fn focus_ring_stays_cyan_on_a_grouped_pane() {
        let mut p = grouped();
        p.focused = true;
        let f = drawn_among(&p, 600.0, true);
        assert_eq!(f.overlay[0].border.unwrap().color, FOCUS_SOFT);
    }

    #[test]
    fn monogram_stays_with_the_name_when_the_rest_drops() {
        let mut p = grouped();
        p.program_title = Some("a long program title".into());
        p.folder = Some("~/src".into());
        let wide = drawn(&p, 700.0);
        assert!(has_text(&wide, "AF") && has_text(&wide, "~/src"));
        let f = drawn(&p, 200.0);
        assert!(!has_text(&f, "a long program title") && !has_text(&f, "~/src"));
        assert!(has_text(&f, "AF") && has_text(&f, "working"));
    }
}
