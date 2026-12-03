//! Tests of the view functions with a fake text measure.

use std::sync::Arc;

use menel_ipc::msg::{AttentionId, AttentionKind, SessionId};
use menel_render::{FontRole, FontWeight, GridSnapshot, Rect, Rgb};

use super::theme::{self, CYAN, format_cpu, format_mem};
use super::vm::*;
use super::{Panel, build, pane_rects, panel_at};

const W: f32 = 1600.0;
const H: f32 = 900.0;

fn cfg(scale: f32) -> ViewConfig {
    ViewConfig {
        scale,
        term_font_px: 16.0,
        cell: (9.0, 19.0),
    }
}

fn measure(t: &str, s: f32, _: FontRole, _: FontWeight, _: f32) -> f32 {
    t.chars().count() as f32 * s * 0.6
}

fn grid() -> Arc<GridSnapshot> {
    Arc::new(GridSnapshot {
        cols: 1,
        rows: 1,
        cells: Vec::new(),
        cursor: None,
        display_offset: 0,
        history: 0,
        background: Rgb::hex(0),
    })
}

fn session(id: u64, group: &str, focused: bool) -> SessionRow {
    SessionRow {
        id: SessionId(id),
        group: group.into(),
        name: format!("s{id}"),
        kind_label: "native".into(),
        dot: Dot::Working,
        agent: (id == 1).then(|| "claude · working".to_string()),
        cpu_pct: Some(12.3),
        rss_bytes: Some(145 << 20),
        focused,
        visible: true,
        attention: id as u32 - 1,
        bell: false,
    }
}

fn pane(id: u64, focused: bool) -> PaneView {
    PaneView {
        session: SessionId(id),
        title: format!("s{id}"),
        dot: Dot::Shell,
        status: "running".into(),
        grid: (id != 3).then(grid),
        note: "Attaching…".into(),
        focused,
        flash: false,
    }
}

fn sample() -> ViewModel {
    let item = |id: u64, kind| AttentionRow {
        id: AttentionId(id),
        session: SessionId(id),
        kind,
        title: format!("s{id}"),
        text: "needs approval to run a command".into(),
        age: "12s".into(),
    };
    ViewModel {
        title: "MENEL".into(),
        host: HostStatus::Connected,
        layout: LayoutMode::Grid,
        sessions: vec![
            session(1, "web", true),
            session(2, "web", false),
            session(3, "", false),
        ],
        panes: vec![pane(1, true), pane(2, false), pane(3, false)],
        attention: vec![
            item(10, AttentionKind::WaitingForInput),
            item(11, AttentionKind::Done),
        ],
        resources: vec![ResourceRow {
            label: "s1".into(),
            cpu_pct: 40.0,
            rss_bytes: 1 << 30,
        }],
        total: ResourceRow {
            label: "Total".into(),
            cpu_pct: 52.3,
            rss_bytes: 2 << 30,
        },
        banner: None,
        show_right_panel: true,
        sidebar_scroll: 0,
        attention_scroll: 0,
        palette: None,
        search: None,
    }
}

fn inside(a: &Rect, b: &Rect) -> bool {
    a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[test]
fn pane_rects_are_disjoint_aligned_and_inside_centre() {
    for scale in [1.0, 1.5] {
        let cfg = cfg(scale);
        for right in [true, false] {
            let left = (248.0_f32 * scale).round();
            let rw = if right {
                (300.0_f32 * scale).round()
            } else {
                0.0
            };
            let centre = Rect {
                x: left,
                y: (40.0_f32 * scale).round(),
                w: W - left - rw,
                h: H - (40.0_f32 * scale).round() - (24.0_f32 * scale).round(),
            };
            for (layout, count, expect) in [
                (LayoutMode::Focus, 0, 0),
                (LayoutMode::Focus, 3, 1),
                (LayoutMode::Grid, 1, 1),
                (LayoutMode::Grid, 2, 2),
                (LayoutMode::Grid, 3, 3),
                (LayoutMode::Grid, 4, 4),
                (LayoutMode::Grid, 5, 4),
            ] {
                let rs = pane_rects(W, H, layout, count, right, &cfg);
                assert_eq!(rs.len(), expect);
                for (i, r) in rs.iter().enumerate() {
                    assert!(inside(r, &centre), "{r:?} not in {centre:?}");
                    assert!(r.w > 0.0 && r.h > 0.0);
                    let (cols, rows) = (r.w / cfg.cell.0, r.h / cfg.cell.1);
                    assert!((cols - cols.round()).abs() < 1e-3, "cols {cols}");
                    assert!((rows - rows.round()).abs() < 1e-3, "rows {rows}");
                    for o in &rs[i + 1..] {
                        assert!(!overlaps(r, o));
                    }
                }
            }
        }
    }
}

#[test]
fn third_pane_is_bottom_left() {
    let rs = pane_rects(W, H, LayoutMode::Grid, 3, true, &cfg(1.0));
    assert_eq!(rs[2].x, rs[0].x);
    assert!(rs[2].y > rs[0].y);
    assert!(rs[1].x > rs[0].x);
}

#[test]
fn grid_layers_match_pane_rects() {
    let cfg = cfg(1.25);
    for right in [true, false] {
        let mut vm = sample();
        vm.show_right_panel = right;
        let (frame, _) = build(&vm, W, H, &cfg, &mut measure);
        let rs = pane_rects(W, H, vm.layout, vm.panes.len(), right, &cfg);
        // Pane 3 has no grid yet.
        assert_eq!(frame.grids.len(), 2);
        for (layer, idx) in frame.grids.iter().zip([0, 1]) {
            assert_eq!(layer.clip, rs[idx]);
            assert_eq!(layer.origin, (rs[idx].x, rs[idx].y));
        }
        assert_eq!(frame.grids[0].cursor_color, CYAN);
        assert!(frame.grids[0].focused);
    }
}

#[test]
fn hits_cover_sessions_attention_and_buttons() {
    let vm = sample();
    let (_, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let has = |h: Hit| hits.iter().any(|r| r.hit == h);
    for s in &vm.sessions {
        assert!(has(Hit::Session(s.id)));
    }
    for a in &vm.attention {
        assert!(has(Hit::AttentionOpen(a.id)));
        assert!(has(Hit::AttentionDismiss(a.id)));
    }
    assert!(has(Hit::NewSession));
    assert!(has(Hit::ToggleLayout));
    assert!(has(Hit::ToggleRightPanel));
    for p in &vm.panes {
        assert!(has(Hit::Pane(p.session)));
    }
}

#[test]
fn hidden_right_panel_has_no_attention_hits() {
    let mut vm = sample();
    vm.show_right_panel = false;
    let (_, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(
        !hits
            .iter()
            .any(|r| matches!(r.hit, Hit::AttentionOpen(_) | Hit::AttentionDismiss(_)))
    );
}

#[test]
fn empty_state_messages() {
    let mut vm = sample();
    vm.panes.clear();
    vm.attention.clear();
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let has = |s: &str| frame.texts.iter().any(|t| t.text.starts_with(s));
    assert!(has("No sessions yet"));
    assert!(has("Nothing needs you right now"));
}

#[test]
fn focused_pane_has_cyan_border_and_labels() {
    let vm = sample();
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(frame.overlay.iter().any(|r| r.color == CYAN));
    assert!(frame.overlay.iter().any(|r| r.color == theme::NEBULA_2));
    assert!(frame.texts.iter().any(|t| t.text == "Local"));
    assert!(frame.texts.iter().any(|t| t.text == "Attaching…"));
    assert!(frame.texts.iter().any(|t| t.text == "claude · working"));
    assert!(frame.texts.iter().any(|t| t.text == "Focus"));
}

#[test]
fn banner_replaces_shortcuts() {
    let mut vm = sample();
    vm.banner = Some("oops".into());
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(frame.texts.iter().any(|t| t.text == "oops"));
    assert!(
        !frame
            .texts
            .iter()
            .any(|t| t.text.starts_with("Ctrl+Shift+P"))
    );
}

#[test]
fn tiny_window_does_not_panic() {
    let vm = sample();
    let _ = build(&vm, 100.0, 50.0, &cfg(2.0), &mut measure);
    assert!(
        pane_rects(100.0, 50.0, LayoutMode::Grid, 4, true, &cfg(2.0))
            .iter()
            .all(|r| r.w >= 0.0 && r.h >= 0.0)
    );
}

#[test]
fn memory_and_cpu_formats() {
    assert_eq!(format_mem(145 << 20), "145 MB");
    assert_eq!(format_mem(1288490189), "1.2 GB");
    assert_eq!(format_mem(0), "0 KB");
    assert_eq!(format_cpu(12.34), "12.3%");
    assert_eq!(format_cpu(0.0), "0.0%");
}

#[test]
fn dot_colours() {
    use theme::*;
    for (d, c) in [
        (Dot::Starting, CYAN),
        (Dot::Working, WORKING),
        (Dot::Waiting, WAITING),
        (Dot::Idle, IDLE),
        (Dot::Done, DONE),
        (Dot::Failed, FAILED),
        (Dot::Shell, CYAN),
        (Dot::Ended, DIM),
    ] {
        assert_eq!(status_color(d), c);
    }
}

fn many_sessions(n: u64) -> ViewModel {
    let mut vm = sample();
    vm.sessions = (1..=n).map(|i| session(i, "", i == 1)).collect();
    vm
}

fn many_attention(n: u64) -> ViewModel {
    let mut vm = sample();
    vm.attention = (1..=n)
        .map(|id| AttentionRow {
            id: AttentionId(id),
            session: SessionId(id),
            kind: AttentionKind::Done,
            title: format!("s{id}"),
            text: "done".into(),
            age: "1s".into(),
        })
        .collect();
    vm
}

fn text_with(frame: &menel_render::Frame, prefix: &str) -> Option<String> {
    frame
        .texts
        .iter()
        .find(|t| t.text.starts_with(prefix))
        .map(|t| t.text.clone())
}

fn session_hits(hits: &[HitRegion]) -> Vec<u64> {
    hits.iter()
        .filter_map(|r| match r.hit {
            Hit::Session(id) => Some(id.0),
            _ => None,
        })
        .collect()
}

#[test]
fn sidebar_at_top_shows_only_the_down_marker() {
    let vm = many_sessions(40);
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(text_with(&frame, "▲").is_none());
    let down = text_with(&frame, "▼").expect("down marker");
    let shown = session_hits(&hits);
    assert_eq!(shown[0], 1);
    assert_eq!(down, format!("▼ {} more", 40 - shown.len()));
}

#[test]
fn sidebar_scrolled_shows_both_markers_and_starts_at_offset() {
    let mut vm = many_sessions(40);
    vm.sidebar_scroll = 10;
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert_eq!(text_with(&frame, "▲").as_deref(), Some("▲ 10 more"));
    let shown = session_hits(&hits);
    assert_eq!(shown[0], 11);
    assert_eq!(
        text_with(&frame, "▼"),
        Some(format!("▼ {} more", 40 - 10 - shown.len()))
    );
    assert!(frame.texts.iter().any(|t| t.text == "Local"));
}

#[test]
fn sidebar_offset_past_the_end_shows_the_last_session() {
    let mut vm = many_sessions(40);
    vm.sidebar_scroll = 999;
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert_eq!(session_hits(&hits), vec![40]);
    assert!(text_with(&frame, "▼").is_none());
    assert_eq!(text_with(&frame, "▲").as_deref(), Some("▲ 39 more"));
}

#[test]
fn attention_offsets_show_markers_and_clamp() {
    let attention_ids = |hits: &[HitRegion]| -> Vec<u64> {
        hits.iter()
            .filter_map(|r| match r.hit {
                Hit::AttentionOpen(id) => Some(id.0),
                _ => None,
            })
            .collect()
    };
    let mut vm = many_attention(10);
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(text_with(&frame, "▲").is_none());
    let shown = attention_ids(&hits);
    assert_eq!(shown[0], 1);
    assert_eq!(
        text_with(&frame, "▼"),
        Some(format!("▼ {} more", 10 - shown.len()))
    );

    vm.attention_scroll = 3;
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert_eq!(text_with(&frame, "▲").as_deref(), Some("▲ 3 more"));
    let shown = attention_ids(&hits);
    assert_eq!(shown[0], 4);
    assert!(text_with(&frame, "▼").is_some());

    vm.attention_scroll = 999;
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert_eq!(attention_ids(&hits), vec![10]);
    assert!(text_with(&frame, "▼").is_none());
}

#[test]
fn panel_at_routes_points_to_panels() {
    let c = cfg(1.0);
    let at = |x, y, right| panel_at(x, y, W, H, right, &c);
    assert_eq!(at(100.0, 300.0, true), Some(Panel::Sidebar));
    assert_eq!(at(W - 100.0, 100.0, true), Some(Panel::Attention));
    assert_eq!(at(W - 100.0, 800.0, true), None);
    assert_eq!(at(W / 2.0, 300.0, true), None);
    assert_eq!(at(W - 100.0, 100.0, false), None);
    assert_eq!(at(100.0, 10.0, true), None);
}

#[test]
fn pane_without_a_grid_draws_its_note() {
    let drawn = |note: &str| {
        let mut vm = sample();
        let mut p = pane(3, true);
        p.note = note.into();
        vm.panes = vec![p];
        let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
        frame.texts.into_iter().map(|t| t.text).collect::<Vec<_>>()
    };
    let has = |v: &[String], s: &str| v.iter().any(|t| t == s);
    assert!(has(&drawn("Attaching…"), "Attaching…"));
    // A note with a hint goes on two lines, so a narrow pane cannot ellipsize the hint away.
    let v = drawn("Lost when the host restarted; its screen is gone · Ctrl+Shift+W removes it");
    assert!(has(&v, "Lost when the host restarted; its screen is gone"));
    assert!(has(&v, "Ctrl+Shift+W removes it"));
}

fn palette(n: usize, query: &str, selected: Option<usize>) -> PaletteView {
    PaletteView {
        prompt: "Commands".into(),
        query: query.into(),
        placeholder: "Type a command".into(),
        items: (0..n)
            .map(|i| PaletteItem {
                label: format!("Command {i}"),
                hint: "Ctrl+Shift+T".into(),
            })
            .collect(),
        selected,
    }
}

fn palette_hits(vm: &ViewModel) -> (Vec<(usize, Rect)>, Vec<Rect>) {
    let (_, hits) = build(vm, W, H, &cfg(1.0), &mut measure);
    let mut items = Vec::new();
    let mut dismiss = Vec::new();
    for h in hits {
        match h.hit {
            Hit::PaletteItem(i) => items.push((i, h.rect)),
            Hit::PaletteDismiss => dismiss.push(h.rect),
            _ => {}
        }
    }
    (items, dismiss)
}

#[test]
fn palette_items_are_hit_regions_clear_of_dismiss_strips() {
    let mut vm = sample();
    vm.palette = Some(palette(3, "", Some(0)));
    let (items, dismiss) = palette_hits(&vm);
    assert_eq!(items.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0, 1, 2]);
    let win = Rect {
        x: 0.0,
        y: 0.0,
        w: W,
        h: H,
    };
    for (n, (_, r)) in items.iter().enumerate() {
        assert!(inside(r, &win));
        for (_, o) in &items[n + 1..] {
            assert!(!overlaps(r, o));
        }
        assert!(dismiss.iter().all(|d| !overlaps(r, d)));
    }
    // The box spans the items; its centre must belong to no dismiss strip.
    let first = items[0].1;
    let centre = Rect {
        x: first.x + first.w / 2.0,
        y: first.y,
        w: 1.0,
        h: 1.0,
    };
    assert_eq!(dismiss.len(), 4);
    assert!(dismiss.iter().all(|d| !overlaps(&centre, d)));
}

#[test]
fn palette_scrolls_to_keep_the_selection_visible() {
    let mut vm = sample();
    vm.palette = Some(palette(40, "", Some(30)));
    let (items, _) = palette_hits(&vm);
    assert!(items.iter().any(|(i, _)| *i == 30));
    assert!(items.len() <= 12);
}

#[test]
fn palette_without_matches_has_no_rows() {
    let mut vm = sample();
    vm.palette = Some(palette(0, "zzz", None));
    let (items, _) = palette_hits(&vm);
    assert!(items.is_empty());
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(frame.texts.iter().any(|t| t.text == "No matching command"));
}

#[test]
fn no_palette_means_no_palette_hits() {
    let vm = sample();
    let (items, dismiss) = palette_hits(&vm);
    assert!(items.is_empty() && dismiss.is_empty());
}

fn search_view(session: u64) -> SearchView {
    SearchView {
        session: SessionId(session),
        query: "needle".into(),
        counter: "3/17".into(),
    }
}

#[test]
fn search_bar_shows_query_and_counter_without_hits() {
    let (base_frame, base_hits) = build(&sample(), W, H, &cfg(1.0), &mut measure);
    let mut vm = sample();
    vm.search = Some(search_view(2));
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(frame.texts.iter().any(|t| t.text == "needle"));
    assert!(frame.texts.iter().any(|t| t.text == "3/17"));
    assert_eq!(hits.len(), base_hits.len());
    assert!(frame.texts.len() > base_frame.texts.len());
}

#[test]
fn empty_search_shows_the_placeholder() {
    let mut vm = sample();
    vm.search = Some(SearchView {
        query: String::new(),
        counter: String::new(),
        ..search_view(1)
    });
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(
        frame
            .texts
            .iter()
            .any(|t| t.text == "Search the scrollback")
    );
}

#[test]
fn search_for_a_session_without_a_pane_draws_nothing() {
    let (base_frame, _) = build(&sample(), W, H, &cfg(1.0), &mut measure);
    let mut vm = sample();
    vm.search = Some(search_view(99));
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert_eq!(frame.texts.len(), base_frame.texts.len());
    assert!(!frame.texts.iter().any(|t| t.text == "needle"));
}

fn has_bell_marker(vm: &ViewModel) -> bool {
    let (frame, _) = build(vm, W, H, &cfg(1.0), &mut measure);
    frame.texts.iter().any(|t| t.text == "\u{2022}")
}

#[test]
fn bell_marker_is_drawn_only_for_a_row_with_the_bell() {
    let mut vm = sample();
    assert!(!has_bell_marker(&vm));
    vm.sessions[1].bell = true;
    assert!(has_bell_marker(&vm));
}

#[test]
fn flash_draws_the_pane_border_in_the_waiting_colour() {
    let waiting = |vm: &ViewModel| {
        let (frame, _) = build(vm, W, H, &cfg(1.0), &mut measure);
        frame.overlay.iter().any(|r| r.color == theme::WAITING)
    };
    let mut vm = sample();
    assert!(!waiting(&vm));
    vm.panes[1].flash = true;
    assert!(waiting(&vm));
}
