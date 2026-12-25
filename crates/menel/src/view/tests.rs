//! Tests of the view functions with a fake text measure.

use std::sync::Arc;

use menel_ipc::msg::{AttentionId, AttentionKind, SessionId};
use menel_render::{FontRole, FontWeight, Frame, GridSnapshot, Icon, Rect, Rgb};

use super::geometry::{self, regions};
use super::theme::{self, CYAN, format_cpu, format_mem};
use super::ui::ChipKind;
use super::vm::*;
use super::{Panel, build, pane_rects, panel_at, update};
use crate::layout::{self, Node, Preset};

const W: f32 = 1600.0;
const H: f32 = 900.0;

fn cfg(scale: f32) -> ViewConfig {
    ViewConfig {
        scale,
        term_font_px: 16.0,
        cell: (9.0, 19.0),
        title_bar: TitleBarView::NATIVE,
        sidebar_compact: false,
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
        status: String::new(),
        cpu_history: Vec::new(),
        id: SessionId(id),
        group: group.into(),
        depth: 0,
        parent: None,
        name: format!("s{id}"),
        kind_label: "native".into(),
        dot: Dot::Working,
        agent: (id == 1).then(|| "claude".to_string()),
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
        project: None,
        kind_label: String::new(),
        agent: None,
        folder: None,
        cpu_pct: None,
        rss_bytes: None,
        session: SessionId(id),
        title: format!("s{id}"),
        program_title: None,
        dot: Dot::Shell,
        status: "running".into(),
        grid: (id != 3).then(grid),
        note: "Attaching…".into(),
        focused,
        flash: false,
        git: None,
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
        projects: Vec::new(),
        overhead: None,
        title: "MENEL".into(),
        host: HostStatus::Connected,
        layout: layout::build(
            Preset::Grid,
            &[SessionId(1), SessionId(2), SessionId(3)],
            None,
            3,
        ),
        tab_bar: None,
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
            cpu_share: 0.0,
            label: "s1".into(),
            cpu_pct: 40.0,
            rss_bytes: 1 << 30,
        }],
        total: ResourceRow {
            cpu_share: 0.0,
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
        update: UpdateView {
            current: "0.1.0".into(),
            ..Default::default()
        },
        drop_preview: None,
        tab_insert: None,
        picker: None,
        shell_menu: None,
        settings: None,
    }
}

fn inside(a: &Rect, b: &Rect) -> bool {
    a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h
}

fn ids(n: u64) -> Vec<SessionId> {
    (1..=n).map(SessionId).collect()
}

fn tree(preset: Preset, n: u64) -> Option<Node> {
    layout::build(preset, &ids(n), None, 4)
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[test]
fn pane_rects_are_disjoint_aligned_and_inside_centre() {
    for scale in [1.0, 1.5] {
        let cfg = cfg(scale);
        for right in [true, false] {
            let centre = regions(W, H, right, &cfg).centre;
            for (tree, expect) in [
                (tree(Preset::Focus, 0), 0),
                (tree(Preset::Focus, 3), 1),
                (tree(Preset::Grid, 1), 1),
                (tree(Preset::Grid, 2), 2),
                (tree(Preset::Grid, 3), 3),
                (tree(Preset::Grid, 4), 4),
                (tree(Preset::MainStack, 4), 4),
            ] {
                let rs = pane_rects(W, H, tree.as_ref(), right, &cfg);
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
fn regions_add_up_with_the_gaps() {
    for scale in [1.0, 1.5] {
        let cfg = cfg(scale);
        let gap = geometry::px(theme::size::GAP, scale);
        for show_right in [true, false] {
            let r = regions(W, H, show_right, &cfg);
            assert_eq!(r.sidebar.y, gap, "the body starts at the top of the window");
            assert_eq!(r.sidebar.y + r.sidebar.h + gap, H, "no row under the body");
            assert_eq!(r.sidebar.x, gap);
            assert_eq!(r.sidebar.x + r.sidebar.w + gap, r.centre.x);
            let right_edge = match r.right {
                Some(rr) => {
                    assert_eq!(r.centre.x + r.centre.w + gap, rr.x);
                    assert_eq!(rr.w, geometry::px(theme::size::RIGHT_W, scale));
                    rr.x + rr.w
                }
                None => r.centre.x + r.centre.w,
            };
            assert_eq!(right_edge + gap, W);
            assert_eq!(r.right.is_some(), show_right);
        }
    }
}

#[test]
fn pane_contents_sit_below_the_pane_header_in_whole_cells() {
    for scale in [1.0, 1.5] {
        let cfg = cfg(scale);
        let (header, inset) = (
            geometry::px(theme::size::PANE_HEADER_H, scale),
            geometry::px(theme::size::PANE_INSET, scale),
        );
        for count in 1..=4 {
            for g in geometry::pane_geoms(W, H, tree(Preset::Grid, count).as_ref(), true, &cfg) {
                assert!(g.content.x >= g.outer.x + inset);
                assert!(g.content.y >= g.outer.y + header + inset);
                assert!(inside(&g.content, &g.outer));
                assert_eq!(g.content.w % cfg.cell.0, 0.0);
                assert_eq!(g.content.h % cfg.cell.1, 0.0);
            }
        }
    }
}

#[test]
fn pane_contents_are_centred_in_the_pane_body() {
    // 15/14: a zoom step on top of 100 % gives a scale that is not a round number.
    for scale in [1.0, 15.0 / 14.0, 1.25, 1.5] {
        let cfg = cfg(scale);
        let (header, inset) = (
            geometry::px(theme::size::PANE_HEADER_H, scale),
            geometry::px(theme::size::PANE_INSET, scale),
        );
        for count in 1..=4 {
            for g in geometry::pane_geoms(W, H, tree(Preset::Grid, count).as_ref(), true, &cfg) {
                let (o, c) = (g.outer, g.content);
                let left = c.x - (o.x + inset);
                let right = (o.x + o.w - inset) - (c.x + c.w);
                let top = c.y - (o.y + header + inset);
                let bottom = (o.y + o.h - inset) - (c.y + c.h);
                assert!((right - left).abs() <= 1.0, "left {left} right {right}");
                assert!((bottom - top).abs() <= 1.0, "top {top} bottom {bottom}");
                assert_eq!(c.x.fract(), 0.0);
                assert_eq!(c.y.fract(), 0.0);
            }
        }
    }
}

#[test]
fn third_pane_of_a_grid_spans_the_bottom_row() {
    let gs = geometry::pane_geoms(W, H, tree(Preset::Grid, 3).as_ref(), true, &cfg(1.0));
    assert_eq!(gs[2].outer.x, gs[0].outer.x);
    assert_eq!(gs[2].outer.w, gs[0].outer.w + gs[1].outer.w + 8.0);
    assert!(gs[2].outer.y > gs[0].outer.y);
    assert!(gs[1].outer.x > gs[0].outer.x);
}

#[test]
fn trees_split_the_layout_area_like_the_old_modes() {
    let cfg = cfg(1.0);
    let gap = geometry::px(theme::size::GAP, 1.0);
    let area = geometry::layout_area(W, H, true, &cfg);
    let outers = |t: Option<Node>| -> Vec<Rect> {
        geometry::pane_geoms(W, H, t.as_ref(), true, &cfg)
            .iter()
            .map(|g| g.outer)
            .collect()
    };
    let one = outers(tree(Preset::Focus, 3));
    assert_eq!(
        (one.len(), one[0].x, one[0].y, one[0].w, one[0].h),
        (1, area.x, area.y, area.w, area.h)
    );
    let (half_w, half_h) = (
        ((area.w - gap) / 2.0).floor(),
        ((area.h - gap) / 2.0).floor(),
    );
    let two = outers(tree(Preset::Columns, 2));
    assert_eq!(
        (two[0].w, two[0].h, two[1].x),
        (half_w, area.h, area.x + half_w + gap)
    );
    let four = outers(tree(Preset::Grid, 4));
    assert_eq!(
        (four[3].x, four[3].y),
        (area.x + half_w + gap, area.y + half_h + gap)
    );
    assert_eq!((four[0].w, four[0].h), (half_w, half_h));
}

#[test]
fn the_tab_bar_sits_above_the_panes() {
    for scale in [1.0, 1.5] {
        let cfg = cfg(scale);
        let r = regions(W, H, true, &cfg);
        let gap = geometry::px(theme::size::GAP, scale);
        assert_eq!(r.tabs.h, geometry::px(theme::size::TAB_BAR_H, scale));
        assert_eq!(r.tabs.x, r.centre.x);
        assert!(
            r.tabs.x + r.tabs.w < r.panel_toggle.x,
            "the toggle is after the tabs"
        );
        assert_eq!(
            r.panel_toggle.x + r.panel_toggle.w + geometry::px(theme::space::XS, scale),
            r.centre.x + r.centre.w
        );
        assert_eq!(r.tabs.y + r.tabs.h + gap, r.centre.y);
        assert_eq!(r.centre.y + r.centre.h + gap, H);
    }
}

#[test]
fn min_pane_holds_twenty_columns_by_five_rows() {
    let cfg = cfg(1.0);
    let (w, h) = geometry::min_pane(&cfg);
    assert_eq!((w, h), (9.0 * 20.0 + 12.0, 19.0 * 5.0 + 30.0 + 12.0));
}

#[test]
fn grid_layers_match_pane_rects() {
    let cfg = cfg(1.25);
    for right in [true, false] {
        let mut vm = sample();
        vm.show_right_panel = right;
        let (frame, _) = build(&vm, W, H, &cfg, &mut measure);
        let rs = pane_rects(W, H, vm.layout.as_ref(), right, &cfg);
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
    assert!(has(Hit::ToggleRightPanel));
    assert!(has(Hit::OpenPalette));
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
    vm.layout = None;
    vm.attention.clear();
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let has = |s: &str| frame.texts.iter().any(|t| t.text.starts_with(s));
    assert!(has("No sessions yet"));
    assert!(has("Nothing needs you right now"));
}

#[test]
fn focused_pane_has_the_soft_focus_line_and_labels() {
    let vm = sample();
    assert!(vm.panes.len() > 1);
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let ring = |c| {
        frame
            .overlay
            .iter()
            .any(|r| r.border.map(|b| b.color) == Some(c))
    };
    assert!(ring(theme::FOCUS_SOFT));
    assert!(frame.texts.iter().any(|t| t.text == "Projects"));
    assert!(frame.texts.iter().any(|t| t.text == "Attaching…"));
    assert!(frame.texts.iter().any(|t| t.text == "claude"));
}

#[test]
fn banner_is_a_toast_at_the_bottom_of_the_centre() {
    let mut vm = sample();
    vm.banner = Some("oops".into());
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let centre = regions(W, H, true, &cfg(1.0)).centre;
    let toast = frame
        .popup
        .texts
        .iter()
        .find(|t| t.text == "oops")
        .expect("toast text in the popup layer");
    assert!(toast.x >= centre.x && toast.x < centre.x + centre.w);
    assert!(toast.y > centre.y + centre.h / 2.0 && toast.y < centre.y + centre.h);
    assert!(!frame.texts.iter().any(|t| t.text == "oops"));
}

#[test]
fn command_line_lists_no_shortcuts() {
    for banner in [None, Some("oops".to_string())] {
        let mut vm = sample();
        vm.banner = banner;
        let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
        assert!(!frame.texts.iter().any(|t| t.text.contains("Ctrl+Shift+T")));
    }
}

#[test]
fn command_button_opens_the_palette_from_the_foot_of_the_sidebar() {
    let (frame, hits) = build(&sample(), W, H, &cfg(1.0), &mut measure);
    let sidebar = regions(W, H, true, &cfg(1.0)).sidebar;
    let open: Vec<_> = hits.iter().filter(|r| r.hit == Hit::OpenPalette).collect();
    assert_eq!(open.len(), 1);
    assert!(inside(&open[0].rect, &sidebar));
    assert!(open[0].rect.y > sidebar.y + sidebar.h / 2.0, "at the foot");
    assert!(frame.texts.iter().any(|t| t.text == "Run a command…"));
    assert!(frame.texts.iter().any(|t| t.text == "Ctrl+Shift+P"));
    assert!(frame.texts.iter().any(|t| t.text == "host connected"));
}

#[test]
fn panel_button_sits_in_the_top_row() {
    let (_, hits) = build(&sample(), W, H, &cfg(1.0), &mut measure);
    let toggle = regions(W, H, true, &cfg(1.0)).panel_toggle;
    let r = hits
        .iter()
        .find(|r| r.hit == Hit::ToggleRightPanel)
        .expect("button")
        .rect;
    assert_eq!(r, toggle);
}

#[test]
fn presets_are_icons_without_labels() {
    let (frame, hits) = build(&tb_vm(true), W, H, &cfg(1.0), &mut measure);
    for label in ["Focus", "Main + stack", "Columns", "Grid"] {
        assert!(!frame.texts.iter().any(|t| t.text == label), "{label}");
    }
    let presets = hits
        .iter()
        .filter(|r| matches!(r.hit, Hit::Preset(_)))
        .count();
    assert_eq!(presets, crate::layout::Preset::ALL.len());
}

#[test]
fn compact_sidebar_is_a_rail_with_monograms_and_the_command_button() {
    let compact = ViewConfig {
        sidebar_compact: true,
        ..cfg(1.0)
    };
    let reg = regions(W, H, true, &compact);
    assert_eq!(
        reg.sidebar.w,
        geometry::px(theme::size::SIDEBAR_COMPACT_W, 1.0)
    );
    assert!(reg.centre.w > regions(W, H, true, &cfg(1.0)).centre.w);

    let (frame, hits) = build(&sample(), W, H, &compact, &mut measure);
    assert!(has_hit(&hits, Hit::ToggleSidebar));
    let open: Vec<_> = hits.iter().filter(|r| r.hit == Hit::OpenPalette).collect();
    assert_eq!(open.len(), 1);
    assert!(inside(&open[0].rect, &reg.sidebar));
    assert!(
        hits.iter()
            .any(|r| matches!(r.hit, Hit::Session(_)) && inside(&r.rect, &reg.sidebar))
    );
    for gone in ["Projects", "Run a command…", "host connected"] {
        assert!(!frame.texts.iter().any(|t| t.text == gone), "{gone}");
    }
}

#[test]
fn the_full_sidebar_has_the_toggle_in_the_projects_heading() {
    let (_, hits) = build(&sample(), W, H, &cfg(1.0), &mut measure);
    let sidebar = regions(W, H, true, &cfg(1.0)).sidebar;
    let toggle = hits
        .iter()
        .find(|r| r.hit == Hit::ToggleSidebar)
        .expect("toggle");
    assert!(inside(&toggle.rect, &sidebar));
}

/// The brand band at the top of the sidebar.
fn brand_band() -> Rect {
    let sidebar = regions(W, H, true, &cfg(1.0)).sidebar;
    Rect {
        h: geometry::px(theme::size::BRAND_H, 1.0),
        ..sidebar
    }
}

#[test]
fn sidebar_draws_the_lockup_and_the_title_only_when_set() {
    let band = brand_band();
    let drawn = |title: &str| {
        let mut vm = sample();
        vm.title = title.into();
        let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
        let symbol = frame
            .icons
            .iter()
            .any(|i| i.icon == Icon::Symbol && inside(&i.rect, &band));
        let in_band = |s: &str| {
            frame.texts.iter().any(|t| {
                t.text == s && t.x >= band.x && t.x < band.x + band.w && t.y < band.y + band.h
            })
        };
        (symbol, in_band("MENEL"), in_band("web"))
    };
    assert_eq!(drawn(""), (true, true, false));
    assert_eq!(drawn("web"), (true, true, true));
}

#[test]
fn nothing_is_drawn_above_the_cards() {
    let (frame, _) = build(&sample(), W, H, &cfg(1.0), &mut measure);
    let top = regions(W, H, true, &cfg(1.0)).sidebar.y;
    assert!(frame.texts.iter().all(|t| t.y >= top));
    assert!(frame.icons.iter().all(|i| i.rect.y >= top));
}

#[test]
fn pane_header_shows_the_folder_in_place_of_the_kind() {
    let shown = |folder: Option<&str>| {
        let mut vm = sample();
        for p in &mut vm.panes {
            p.kind_label = "wsl".into();
            p.folder = folder.map(str::to_owned);
        }
        let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
        (
            text_with(&frame, "~/src/api").is_some(),
            text_with(&frame, "wsl").is_some(),
        )
    };
    assert_eq!(shown(Some("~/src/api")), (true, false));
    assert_eq!(shown(None), (false, true));
}

#[test]
fn long_host_message_is_cut_before_the_buttons() {
    let mut vm = sample();
    vm.host = HostStatus::Disconnected("x".repeat(400));
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let layout = hits
        .iter()
        .find(|r| r.hit == Hit::ToggleRightPanel)
        .unwrap()
        .rect;
    let msg = frame
        .texts
        .iter()
        .find(|t| t.text.starts_with("host offline"))
        .unwrap();
    let max = msg.max_width.expect("message is bounded");
    assert!(msg.x + max <= layout.x);
}

#[test]
fn tiny_window_does_not_panic() {
    let vm = sample();
    let _ = build(&vm, 100.0, 50.0, &cfg(2.0), &mut measure);
    assert!(
        pane_rects(100.0, 50.0, tree(Preset::Grid, 4).as_ref(), true, &cfg(2.0))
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
    assert!(frame.texts.iter().any(|t| t.text == "Projects"));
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
    // The gap above the cards.
    assert_eq!(at(100.0, 4.0, true), None);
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
        switcher: None,
        folder: None,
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
fn palette_card_is_centred_and_clamped_to_narrow_windows() {
    let mut vm = sample();
    vm.palette = Some(palette(3, "", Some(0)));
    let card_in = |w: f32| {
        let (frame, _) = build(&vm, w, H, &cfg(1.0), &mut measure);
        let scrim = frame.popup.rects.iter().any(|r| r.color == theme::SCRIM);
        let card = frame
            .popup
            .rects
            .iter()
            .find(|r| {
                r.color == theme::ELEVATED
                    && r.border.is_some_and(|b| b.color == theme::NEBULA)
                    && r.rect.y == theme::size::PALETTE_TOP
            })
            .expect("palette card")
            .rect;
        (card, scrim)
    };
    let (wide, scrim) = card_in(W);
    assert!(scrim);
    assert_eq!(wide.w, theme::size::PALETTE_W);
    assert_eq!(wide.x, (W - wide.w) / 2.0);
    let narrow_w = 400.0;
    let (narrow, _) = card_in(narrow_w);
    assert!(narrow.w < theme::size::PALETTE_W);
    assert!(narrow.x > 0.0);
    assert_eq!(narrow.x, narrow_w - narrow.x - narrow.w);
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
    assert!(
        frame
            .popup
            .texts
            .iter()
            .any(|t| t.text == "No matching command")
    );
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
    assert!(frame.popup.texts.iter().any(|t| t.text == "needle"));
    assert!(frame.popup.texts.iter().any(|t| t.text == "3/17"));
    assert_eq!(hits.len(), base_hits.len());
    assert!(base_frame.popup.texts.is_empty());
    assert_eq!(frame.texts.len(), base_frame.texts.len());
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
    assert!(frame.popup.texts.iter().any(|t| t.text == "Find"));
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

fn bell_marks(vm: &ViewModel) -> usize {
    let (frame, _) = build(vm, W, H, &cfg(1.0), &mut measure);
    frame
        .icons
        .iter()
        .filter(|i| i.icon == Icon::Square && i.color == theme::WAITING)
        .count()
}

#[test]
fn bell_marker_is_drawn_only_for_a_row_with_the_bell() {
    let mut vm = sample();
    let base = bell_marks(&vm);
    vm.sessions[1].bell = true;
    assert_eq!(bell_marks(&vm), base + 1);
}

#[test]
fn flash_draws_the_pane_border_in_the_waiting_colour() {
    let waiting = |vm: &ViewModel| {
        let (frame, _) = build(vm, W, H, &cfg(1.0), &mut measure);
        frame
            .overlay
            .iter()
            .any(|r| r.border.map(|b| b.color) == Some(theme::WAITING))
    };
    let mut vm = sample();
    assert!(!waiting(&vm));
    vm.panes[1].flash = true;
    assert!(waiting(&vm));
}

fn update_vm(state: UpdateState, popover: bool) -> ViewModel {
    let mut vm = sample();
    vm.update = UpdateView {
        current: "0.1.0".into(),
        state,
        popover,
        release: Some(ReleaseInfo {
            summary: vec!["Settings is now a tab.".into(), "Fewer redraws.".into()],
            size: 18 * 1024 * 1024,
        }),
        on_close: false,
        sessions: vec!["main".into(), "api".into(), "web".into()],
        installed: None,
    };
    vm
}

fn available(restarts_host: bool) -> UpdateState {
    UpdateState::Available {
        version: "0.2.0".into(),
        restarts_host,
    }
}

fn failed() -> UpdateState {
    UpdateState::Failed {
        version: "0.2.0".into(),
        message: "Download failed".into(),
    }
}

fn update_frame(vm: &ViewModel) -> (Vec<String>, Vec<String>, Vec<HitRegion>) {
    let (frame, hits) = build(vm, W, H, &cfg(1.0), &mut measure);
    let texts = frame.texts.iter().map(|t| t.text.clone()).collect();
    let popup = frame.popup.texts.iter().map(|t| t.text.clone()).collect();
    (texts, popup, hits)
}

fn has_hit(hits: &[HitRegion], h: Hit) -> bool {
    hits.iter().any(|r| r.hit == h)
}

#[test]
fn the_chip_follows_the_state() {
    let kind = |s: UpdateState| update::chip_of(&update_vm(s, false).update);
    assert_eq!(kind(UpdateState::Idle), None);
    assert_eq!(
        kind(available(false)),
        Some((ChipKind::Accent, "v0.2.0 ready".into()))
    );
    assert_eq!(
        kind(available(true)),
        Some((ChipKind::Warning, "v0.2.0 · restarts".into()))
    );
    let down = UpdateState::Downloading {
        version: "0.2.0".into(),
        fraction: 0.61,
    };
    assert_eq!(kind(down), Some((ChipKind::Progress, "↓ 61%".into())));
    let inst = UpdateState::Installing {
        version: "0.2.0".into(),
    };
    assert_eq!(kind(inst), Some((ChipKind::Progress, "Installing…".into())));
    assert_eq!(
        kind(failed()),
        Some((ChipKind::Failed, "Update failed".into()))
    );
    let mut done = update_vm(UpdateState::Idle, false);
    done.update.installed = Some("0.2.0".into());
    assert_eq!(
        update::chip_of(&done.update),
        Some((ChipKind::Done, "✓ v0.2.0".into()))
    );
}

#[test]
fn the_version_mark_is_plain_dim_text_that_opens_updates() {
    for state in [
        UpdateState::Idle,
        available(false),
        available(true),
        failed(),
        UpdateState::Downloading {
            version: "0.2.0".into(),
            fraction: 0.5,
        },
    ] {
        let (frame, hits) = build(&update_vm(state, false), W, H, &cfg(1.0), &mut measure);
        let mark = frame
            .texts
            .iter()
            .find(|t| t.text == "v0.1.0")
            .expect("mark");
        assert_eq!(mark.color, theme::DIM);
        let band = brand_band();
        for t in frame
            .texts
            .iter()
            .filter(|t| t.x < band.x + band.w && t.y < band.y + band.h)
        {
            assert!(!t.text.contains(['→', '↓', '%']), "{}", t.text);
        }
        assert!(has_hit(&hits, Hit::VersionMark));
    }
}

#[test]
fn empty_current_version_draws_no_mark() {
    let mut vm = update_vm(available(false), false);
    vm.update.current = String::new();
    let (texts, _, hits) = update_frame(&vm);
    assert!(!texts.iter().any(|t| t.starts_with("v0.1")));
    assert!(!has_hit(&hits, Hit::VersionMark));
}

#[test]
fn version_mark_clears_the_title_and_stays_in_the_brand_band() {
    let band = brand_band();
    let vm = update_vm(available(true), false);
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let r = hits
        .iter()
        .find(|r| r.hit == Hit::VersionMark)
        .unwrap()
        .rect;
    let title = frame
        .texts
        .iter()
        .find(|t| t.text == "MENEL" && t.role == FontRole::Mono)
        .map_or(f32::MAX, |t| t.x);
    assert!(title >= r.x + r.w);
    assert!(r.x + r.w <= band.x + band.w);
}

#[test]
fn the_chip_sits_in_the_sidebar_foot_and_opens_nothing_by_itself() {
    let vm = update_vm(available(false), false);
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let chip = hits
        .iter()
        .find(|r| r.hit == Hit::UpdateChip)
        .expect("chip");
    let sidebar = geometry::regions(W, H, vm.show_right_panel, &cfg(1.0)).sidebar;
    assert!(inside(&chip.rect, &sidebar));
    let host = frame
        .texts
        .iter()
        .find(|t| t.text == "host connected")
        .unwrap();
    assert!(host.x + host.max_width.expect("bounded") <= chip.rect.x);
    assert!(frame.texts.iter().any(|t| t.text == "v0.2.0 ready"));
    assert!(frame.popup.texts.is_empty());
    assert!(!has_hit(&hits, Hit::UpdateConfirm));
}

#[test]
fn no_chip_when_idle() {
    let (_, hits) = build(
        &update_vm(UpdateState::Idle, false),
        W,
        H,
        &cfg(1.0),
        &mut measure,
    );
    assert!(!has_hit(&hits, Hit::UpdateChip));
}

#[test]
fn available_popover_has_the_summary_the_sessions_and_three_buttons() {
    let (_, popup, hits) = update_frame(&update_vm(available(false), true));
    for want in [
        "Update to v0.2.0",
        "Settings is now a tab.",
        "Your 3 sessions keep running.",
        "Update",
        "Later",
        "Details",
    ] {
        assert!(popup.iter().any(|t| t == want), "{want}");
    }
    for h in [Hit::UpdateConfirm, Hit::UpdateLater, Hit::UpdateDetails] {
        assert!(has_hit(&hits, h.clone()), "{h:?}");
    }
    assert!(!has_hit(&hits, Hit::UpdateOnClose));
}

#[test]
fn an_empty_summary_offers_the_release_notes() {
    let mut vm = update_vm(available(false), true);
    vm.update.release = Some(ReleaseInfo::default());
    let (_, popup, hits) = update_frame(&vm);
    assert!(popup.iter().any(|t| t == "See release notes"));
    assert!(has_hit(&hits, Hit::UpdateNotes));
}

#[test]
fn restart_popover_lists_four_names_then_how_many_more() {
    let mut vm = update_vm(available(true), true);
    vm.update.sessions = (1..=7).map(|i| format!("s{i}")).collect();
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let popup: Vec<&str> = frame.popup.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(popup.contains(&"v0.2.0 restarts the session host"));
    assert!(popup.contains(&"These sessions will end:"));
    for n in 1..=4 {
        assert!(popup.contains(&format!("· s{n}").as_str()));
    }
    assert!(!popup.contains(&"· s5"));
    assert!(popup.contains(&"and 3 more"));
    for want in ["Update now", "On close", "Details"] {
        assert!(popup.contains(&want), "{want}");
    }
    for h in [Hit::UpdateConfirm, Hit::UpdateOnClose, Hit::UpdateDetails] {
        assert!(has_hit(&hits, h.clone()), "{h:?}");
    }
    assert!(
        frame
            .popup
            .rects
            .iter()
            .any(|r| r.border.map(|b| b.color) == Some(theme::WAITING))
    );
}

#[test]
fn failed_popover_shows_the_message_with_retry_and_details() {
    let vm = update_vm(failed(), true);
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let popup: Vec<&str> = frame.popup.texts.iter().map(|t| t.text.as_str()).collect();
    for want in ["Download failed", "Retry", "Details"] {
        assert!(popup.contains(&want), "{want}");
    }
    assert!(
        frame
            .popup
            .rects
            .iter()
            .any(|r| r.border.map(|b| b.color) == Some(theme::FAILED))
    );
    assert!(has_hit(&hits, Hit::UpdateConfirm));
    assert!(!has_hit(&hits, Hit::UpdateNotes));
}

#[test]
fn the_progress_popover_has_a_meter_and_the_size() {
    let state = UpdateState::Downloading {
        version: "0.2.0".into(),
        fraction: 0.5,
    };
    let (_, popup, hits) = update_frame(&update_vm(state, true));
    assert!(popup.iter().any(|t| t == "Downloading v0.2.0"));
    assert!(popup.iter().any(|t| t == "50% of 18 MB"));
    assert!(!has_hit(&hits, Hit::UpdateConfirm));
}

#[test]
fn the_installed_popover_leads_to_the_updates_section() {
    let mut vm = update_vm(UpdateState::Idle, true);
    vm.update.installed = Some("0.2.0".into());
    let (_, popup, hits) = update_frame(&vm);
    assert!(popup.iter().any(|t| t == "What's new"));
    assert!(has_hit(&hits, Hit::UpdateDetails));
}

#[test]
fn a_closed_popover_draws_nothing_on_the_popup_layer() {
    let (_, popup, hits) = update_frame(&update_vm(available(false), false));
    assert!(popup.is_empty());
    assert!(!has_hit(&hits, Hit::UpdatePopover));
}

#[test]
fn the_popover_stays_inside_the_window_and_its_hits_inside_its_card() {
    for (w, state) in [
        (W, available(false)),
        (W, available(true)),
        (W, failed()),
        (360.0, available(true)),
    ] {
        let vm = update_vm(state, true);
        let (frame, hits) = build(&vm, w, H, &cfg(1.0), &mut measure);
        let card = hits
            .iter()
            .find(|r| r.hit == Hit::UpdatePopover)
            .unwrap()
            .rect;
        assert!(card.x >= 0.0 && card.x + card.w <= w + 0.5 && card.y >= 0.0);
        for r in &hits {
            if matches!(
                r.hit,
                Hit::UpdateConfirm | Hit::UpdateLater | Hit::UpdateOnClose | Hit::UpdateDetails
            ) {
                assert!(inside(&r.rect, &card), "{:?}", r.hit);
            }
        }
        for t in &frame.popup.texts {
            assert!(
                t.y >= card.y && t.y + t.size <= card.y + card.h,
                "{}",
                t.text
            );
        }
    }
}

fn tab_view(id: u64, name: &str, depth: u8, hidden: bool, focused: bool) -> TabView {
    TabView {
        id: SessionId(id),
        name: name.into(),
        dot: Dot::Working,
        depth,
        hidden,
        focused,
    }
}

fn bar(tabs: Vec<TabView>) -> TabBarView {
    TabBarView {
        project: "web".into(),
        monogram: "WE".into(),
        color: None,
        tabs,
        preset: Preset::Columns,
        custom: false,
    }
}

fn with_bar(b: TabBarView) -> ViewModel {
    ViewModel {
        tab_bar: Some(b),
        ..sample()
    }
}

#[test]
fn no_tab_bar_without_a_tab_bar_view() {
    let (frame, hits) = build(&sample(), W, H, &cfg(1.0), &mut measure);
    assert!(!frame.texts.iter().any(|t| t.text == "Custom"));
    assert!(
        !hits
            .iter()
            .any(|r| matches!(r.hit, Hit::Tab(_) | Hit::CloseTab(_) | Hit::Preset(_)))
    );
    let band = regions(W, H, true, &cfg(1.0)).tabs;
    assert!(!hits.iter().any(|r| inside(&r.rect, &band)));
}

#[test]
fn tab_bar_registers_tabs_close_plus_and_presets_inside_its_band() {
    let vm = with_bar(bar(vec![
        tab_view(1, "main", 0, false, true),
        tab_view(2, "sub", 1, false, false),
        tab_view(3, "later", 0, true, false),
    ]));
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let band = regions(W, H, true, &cfg(1.0)).tabs;
    let of = |h: Hit| -> Vec<Rect> { hits.iter().filter(|r| r.hit == h).map(|r| r.rect).collect() };
    for id in [1, 2, 3] {
        let r = of(Hit::Tab(SessionId(id)));
        assert_eq!(r.len(), 1, "tab {id}");
        assert!(inside(&r[0], &band));
    }
    assert_eq!(of(Hit::CloseTab(SessionId(1))).len(), 1);
    assert!(of(Hit::CloseTab(SessionId(2))).is_empty());
    assert!(of(Hit::CloseTab(SessionId(3))).is_empty());
    let plus = of(Hit::NewTabIn("web".into()));
    assert_eq!(plus.iter().filter(|r| inside(r, &band)).count(), 1);
    for p in Preset::ALL {
        assert_eq!(of(Hit::Preset(p)).len(), 1, "{p:?}");
    }
    assert_eq!(
        hits.iter()
            .filter(|r| matches!(r.hit, Hit::Preset(_)))
            .count(),
        4
    );
    assert!(frame.texts.iter().any(|t| t.text == "web"));
    assert!(frame.texts.iter().any(|t| t.text == "↳ sub"));
    assert!(!frame.texts.iter().any(|t| t.text == "Custom"));
}

#[test]
fn a_tab_insertion_mark_is_a_cyan_bar_as_high_as_a_tab() {
    let mut vm = with_bar(bar(vec![
        tab_view(1, "main", 0, false, true),
        tab_view(2, "other", 0, false, false),
    ]));
    let ring = theme::size::FOCUS_RING;
    let marks = |vm: &ViewModel| {
        let (frame, hits) = build(vm, W, H, &cfg(1.0), &mut measure);
        let tab = hits
            .iter()
            .find(|r| r.hit == Hit::Tab(SessionId(2)))
            .unwrap()
            .rect;
        let bars: Vec<Rect> = frame
            .rects
            .iter()
            .filter(|p| p.color == CYAN && p.rect.w == ring && p.rect.h > ring)
            .map(|p| p.rect)
            .collect();
        (tab, bars)
    };
    let before = marks(&vm).1;
    vm.tab_insert = Some(400.0);
    let (tab, bars) = marks(&vm);
    let mark: Vec<&Rect> = bars.iter().filter(|r| !before.contains(r)).collect();
    assert_eq!(mark.len(), 1);
    assert_eq!(mark[0].x + ring / 2.0, 400.0);
    assert_eq!(mark[0].h, tab.h);
}

#[test]
fn current_preset_is_selected_unless_the_layout_is_custom() {
    let selected = |custom: bool| {
        let mut b = bar(vec![tab_view(1, "main", 0, false, true)]);
        b.custom = custom;
        let (frame, _) = build(&with_bar(b), W, H, &cfg(1.0), &mut measure);
        let n = frame
            .rects
            .iter()
            .filter(|r| r.color == theme::NEBULA_2 && r.rect.h == theme::size::SEGMENT_H)
            .count();
        (n, frame.texts.iter().any(|t| t.text == "Custom"))
    };
    // Other NEBULA_2 fills of that height may show; the selected preset adds exactly one.
    let (on, off) = (selected(false), selected(true));
    assert_eq!((on.0, on.1, off.1), (off.0 + 1, false, true));
}

#[test]
fn hidden_tab_is_drawn_dimmed_and_keeps_its_shape() {
    let vm = with_bar(bar(vec![
        tab_view(1, "main", 0, false, true),
        tab_view(3, "later", 0, true, false),
    ]));
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let later = frame.texts.iter().find(|t| t.text == "later").unwrap();
    assert_eq!(later.color, theme::DIM);
    let main = frame.texts.iter().find(|t| t.text == "main").unwrap();
    assert_eq!(main.color, theme::STAR);
    assert!(
        frame
            .icons
            .iter()
            .any(|i| i.icon == theme::status_icon(Dot::Working) && i.color == theme::DIM)
    );
}

#[test]
fn overflowing_tabs_keep_the_focused_one_and_count_the_rest() {
    let tabs: Vec<TabView> = (1..=30)
        .map(|i| tab_view(i, &format!("tab-{i}"), 0, false, i == 20))
        .collect();
    let (frame, hits) = build(&with_bar(bar(tabs)), W, H, &cfg(1.0), &mut measure);
    let shown = hits.iter().filter(|r| matches!(r.hit, Hit::Tab(_))).count();
    assert!(shown > 0 && shown < 30, "{shown} tabs");
    assert!(hits.iter().any(|r| r.hit == Hit::Tab(SessionId(20))));
    assert!(hits.iter().any(|r| r.hit == Hit::CloseTab(SessionId(20))));
    let more = format!("+{}", 30 - shown);
    assert!(frame.texts.iter().any(|t| t.text == more), "{more}");
    for p in Preset::ALL {
        assert!(hits.iter().any(|r| r.hit == Hit::Preset(p)));
    }
    assert!(hits.iter().any(|r| r.hit == Hit::NewTabIn("web".into())));
}

#[test]
fn tabs_do_not_overlap_the_presets() {
    let tabs: Vec<TabView> = (1..=30)
        .map(|i| tab_view(i, &format!("tab-{i}"), 0, false, i == 1))
        .collect();
    let (_, hits) = build(&with_bar(bar(tabs)), W, H, &cfg(1.0), &mut measure);
    let presets_left = hits
        .iter()
        .filter(|r| matches!(r.hit, Hit::Preset(_)))
        .map(|r| r.rect.x)
        .fold(f32::MAX, f32::min);
    for r in hits
        .iter()
        .filter(|r| matches!(r.hit, Hit::Tab(_) | Hit::CloseTab(_) | Hit::NewTabIn(_)))
    {
        assert!(r.rect.x + r.rect.w <= presets_left, "{:?}", r.hit);
    }
}

#[test]
fn drop_preview_covers_the_half_on_the_edge_or_the_pane_inside_its_border() {
    use crate::layout::{DropZone, Side};
    let outer = Rect {
        x: 100.0,
        y: 50.0,
        w: 400.0,
        h: 200.0,
    };
    let at = |zone| super::drop_preview_rect(outer, zone, &cfg(1.0));
    let half = |x, y, w, h| Rect { x, y, w, h };
    assert_eq!(
        at(DropZone::Edge(Side::Left)),
        half(100.0, 50.0, 200.0, 200.0)
    );
    assert_eq!(
        at(DropZone::Edge(Side::Right)),
        half(300.0, 50.0, 200.0, 200.0)
    );
    assert_eq!(
        at(DropZone::Edge(Side::Up)),
        half(100.0, 50.0, 400.0, 100.0)
    );
    assert_eq!(
        at(DropZone::Edge(Side::Down)),
        half(100.0, 150.0, 400.0, 100.0)
    );
    let b = theme::size::BORDER;
    assert_eq!(
        at(DropZone::Centre),
        half(100.0 + b, 50.0 + b, 400.0 - 2.0 * b, 200.0 - 2.0 * b)
    );
    let scaled = super::drop_preview_rect(outer, DropZone::Centre, &cfg(2.0));
    assert_eq!(scaled.x, 100.0 + 2.0 * b);
}

#[test]
fn a_drop_preview_is_drawn_over_the_panes_in_cyan() {
    let mut vm = sample();
    let r = Rect {
        x: 300.0,
        y: 100.0,
        w: 200.0,
        h: 150.0,
    };
    vm.drop_preview = Some(r);
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let fill = frame.popup.rects.iter().find(|p| p.rect == r).unwrap();
    assert_eq!(fill.color, theme::DROP_FILL);
    assert!(frame.overlay.iter().any(|p| p.rect == r
        && p.border.map(|b| (b.color, b.width)) == Some((CYAN, theme::size::FOCUS_RING))));
    vm.drop_preview = None;
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(!frame.popup.rects.iter().any(|p| p.rect == r));
}

#[test]
fn the_split_picker_registers_four_arrows_inside_its_pane() {
    use crate::layout::Side;
    let mut vm = sample();
    vm.picker = Some(SessionId(1));
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let arrows: Vec<_> = hits
        .iter()
        .filter_map(|r| match r.hit {
            Hit::SplitTo(s) => Some((s, r.rect)),
            _ => None,
        })
        .collect();
    let sides: Vec<Side> = arrows.iter().map(|(s, _)| *s).collect();
    assert_eq!(sides.len(), 4);
    for side in [Side::Up, Side::Left, Side::Right, Side::Down] {
        assert!(sides.contains(&side), "{side:?}");
    }
    let outer = geometry::pane_geoms(W, H, vm.layout.as_ref(), true, &cfg(1.0))[0].outer;
    for (_, r) in &arrows {
        assert!(inside(r, &outer));
    }
    assert!(
        frame
            .popup
            .texts
            .iter()
            .any(|t| t.text.contains("Esc cancels") || t.text.contains("Arrow keys"))
    );
    vm.picker = None;
    let (_, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(!hits.iter().any(|r| matches!(r.hit, Hit::SplitTo(_))));
}

#[test]
fn pane_outers_and_the_header_height_match_the_pane_geometry() {
    let vm = sample();
    let c = cfg(1.0);
    let outers = super::pane_outers(W, H, vm.layout.as_ref(), true, &c);
    let contents = pane_rects(W, H, vm.layout.as_ref(), true, &c);
    assert_eq!(outers.len(), contents.len());
    for (o, r) in outers.iter().zip(&contents) {
        assert!(inside(r, o));
        assert!(r.y >= o.y + super::pane_header_h(&c));
    }
}

fn branch_row(label: &str, open_tab: bool) -> SwitcherRow {
    SwitcherRow::Branch {
        label: label.into(),
        detail: String::new(),
        marked: false,
        open_tab,
    }
}

fn switcher(body: SwitcherBody) -> ViewModel {
    let mut vm = sample();
    vm.palette = Some(PaletteView {
        prompt: String::new(),
        query: String::new(),
        placeholder: String::new(),
        items: Vec::new(),
        selected: None,
        folder: None,
        switcher: Some(SwitcherView {
            repo: "api".into(),
            chip: GitChip {
                label: "develop".into(),
                changed: 0,
                ahead: 0,
                behind: 0,
            },
            query: String::new(),
            body,
        }),
    });
    vm
}

fn popup_texts(vm: &ViewModel) -> Vec<String> {
    let (frame, _) = build(vm, W, H, &cfg(1.0), &mut measure);
    frame.popup.texts.iter().map(|t| t.text.clone()).collect()
}

#[test]
fn switcher_title_has_the_repository_and_the_branch() {
    let vm = switcher(SwitcherBody::Loading);
    let texts = popup_texts(&vm);
    assert!(texts.iter().any(|t| t == "api"));
    assert!(texts.iter().any(|t| t == "develop"));
    assert!(texts.iter().any(|t| t == "Loading branches…"));
}

#[test]
fn switcher_rows_are_hits_and_only_the_selected_row_has_the_tab_button() {
    let rows = vec![
        SwitcherRow::Heading("Local".into()),
        branch_row("main", false),
        branch_row("fix/login", true),
        SwitcherRow::Heading("Remote".into()),
        branch_row("origin/release", true),
    ];
    let vm = switcher(SwitcherBody::List {
        rows,
        selected: Some(2),
    });
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let items: Vec<usize> = hits
        .iter()
        .filter_map(|h| match h.hit {
            Hit::PaletteItem(i) => Some(i),
            _ => None,
        })
        .collect();
    assert_eq!(items, [1, 2, 4], "headings are not hit regions");
    let button = hits
        .iter()
        .position(|h| h.hit == Hit::PaletteAction(2))
        .expect("the selected row has its button");
    let row = hits
        .iter()
        .position(|h| h.hit == Hit::PaletteItem(2))
        .unwrap();
    assert!(
        button > row,
        "the button is registered after its row, so it wins"
    );
    assert!(inside(&hits[button].rect, &hits[row].rect));
    assert_eq!(
        hits.iter()
            .filter(|h| matches!(h.hit, Hit::PaletteAction(_)))
            .count(),
        1
    );
    let texts: Vec<&str> = frame.popup.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(texts.contains(&"Local") && texts.contains(&"Remote"));
    assert!(texts.contains(&"Open as tab"));
    assert_eq!(
        hits.iter().filter(|h| h.hit == Hit::PaletteDismiss).count(),
        4
    );
}

#[test]
fn a_selected_row_that_cannot_open_a_tab_has_no_button() {
    let vm = switcher(SwitcherBody::List {
        rows: vec![
            SwitcherRow::Heading("Local".into()),
            branch_row("main", false),
        ],
        selected: Some(1),
    });
    let (_, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(!hits.iter().any(|h| matches!(h.hit, Hit::PaletteAction(_))));
}

#[test]
fn switcher_list_scrolls_to_keep_the_selection_visible() {
    let rows: Vec<SwitcherRow> = (0..40)
        .map(|i| branch_row(&format!("b{i}"), true))
        .collect();
    let vm = switcher(SwitcherBody::List {
        rows,
        selected: Some(35),
    });
    let (_, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let shown: Vec<usize> = hits
        .iter()
        .filter_map(|h| match h.hit {
            Hit::PaletteItem(i) => Some(i),
            _ => None,
        })
        .collect();
    assert!(shown.len() <= 12 && shown.contains(&35) && !shown.contains(&0));
}

#[test]
fn an_empty_switcher_list_says_so() {
    let mut vm = switcher(SwitcherBody::List {
        rows: Vec::new(),
        selected: None,
    });
    assert!(popup_texts(&vm).iter().any(|t| t == "No branches"));
    if let Some(sw) = vm.palette.as_mut().and_then(|p| p.switcher.as_mut()) {
        sw.query = "zz".into();
    }
    assert!(popup_texts(&vm).iter().any(|t| t == "No matching branch"));
}

#[test]
fn a_switch_in_flight_shows_its_text_and_no_rows() {
    let vm = switcher(SwitcherBody::Working {
        text: "Switching to fix/login…".into(),
    });
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(
        frame
            .popup
            .texts
            .iter()
            .any(|t| t.text == "Switching to fix/login…")
    );
    assert!(!hits.iter().any(|h| matches!(h.hit, Hit::PaletteItem(_))));
}

#[test]
fn a_refusal_is_an_error_block_with_its_actions_as_hits() {
    let vm = switcher(SwitcherBody::Notice {
        text: "3 uncommitted changes in this folder. MENEL does not stash them.".into(),
        error: true,
        items: vec![PaletteItem {
            label: "Open fix/login as worktree tab".into(),
            hint: "Enter".into(),
        }],
        selected: 0,
    });
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let block = frame
        .popup
        .rects
        .iter()
        .find(|r| r.border.is_some_and(|b| b.color == theme::FAILED))
        .expect("error block");
    assert_eq!(block.color, theme::VOID);
    let text = frame
        .popup
        .texts
        .iter()
        .find(|t| t.text.contains("MENEL does not stash"))
        .expect("message");
    assert_eq!(text.color, theme::FAILED);
    assert!(text.y >= block.rect.y && text.y <= block.rect.y + block.rect.h);
    let item = hits
        .iter()
        .find(|h| h.hit == Hit::PaletteItem(0))
        .expect("the action");
    assert!(
        item.rect.y >= block.rect.y + block.rect.h,
        "below the block"
    );
}

#[test]
fn a_confirmation_wraps_into_the_card_and_offers_its_two_buttons() {
    let vm = switcher(SwitcherBody::Notice {
        text: "claude is working in this folder (api › main). Switching branches changes the files under it.".into(),
        error: false,
        items: vec![
            PaletteItem {
                label: "Switch anyway".into(),
                hint: "Enter".into(),
            },
            PaletteItem {
                label: "Cancel".into(),
                hint: "Esc".into(),
            },
        ],
        selected: 0,
    });
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let lines = frame
        .popup
        .texts
        .iter()
        .filter(|t| t.text.contains("claude") || t.text.contains("under it"))
        .count();
    assert!(lines >= 2, "the message wraps");
    assert!(
        !frame
            .popup
            .rects
            .iter()
            .any(|r| r.border.is_some_and(|b| b.color == theme::FAILED))
    );
    let items: Vec<usize> = hits
        .iter()
        .filter_map(|h| match h.hit {
            Hit::PaletteItem(i) => Some(i),
            _ => None,
        })
        .collect();
    assert_eq!(items, [0, 1]);
}

// ----- the Settings tab (ADR-0017) ------------------------------------------------------------

fn ws_item(name: &str, depth: u8, running: bool) -> SessionItem {
    SessionItem {
        name: name.into(),
        depth,
        running,
        error: false,
        shell: ChoiceView {
            label: "Default".into(),
            other: None,
            error: false,
        },
        folder: String::new(),
        folder_hint: "root".into(),
        opens: OpensIn {
            text: "Opens in /home/dev/echo".into(),
            bad: false,
        },
    }
}

fn settings_form() -> EditorView {
    let choice = |l: &str| ChoiceView {
        label: l.into(),
        other: None,
        error: false,
    };
    EditorView {
        loading: None,
        name: "echo".into(),
        path: "/h/echo.toml".into(),
        kept: String::new(),
        focus: EditorField::SessionName,
        caret: 0,
        project: ProjectForm {
            name: "echo".into(),
            name_error: false,
            colour: None,
            root: String::new(),
            shell: choice("Default"),
            mixed: None,
        },
        sessions: vec![
            ws_item("tyt", 0, true),
            ws_item("api", 1, true),
            ws_item("worker", 1, false),
        ],
        header: false,
        can_delete: false,
        selected: Some(1),
        detail: Some(SessionForm {
            name: "api".into(),
            name_error: false,
            parent: choice("tyt"),
            shell: choice("Default"),
            folder: String::new(),
            folder_hint: "Inherit from tyt".into(),
            runs: "Shell".into(),
            agent: None,
            command: None,
            command_error: false,
            env: Vec::new(),
            can_move_up: true,
            can_move_down: true,
        }),
        status: StatusLine {
            text: "Saved".into(),
            kind: StatusKind::Saved,
        },
        note: String::new(),
        restart_selected: false,
        restart_changed: 0,
        conflict: false,
        saving: false,
        toml: "[workspace]\nname = \"echo\"\n".into(),
        toml_error_line: None,
        toml_stale: false,
        problem: None,
        dropdown: None,
    }
}

fn settings_view(section: SettingsSection, focused: bool) -> SettingsView {
    SettingsView {
        focused,
        section,
        update_available: false,
        discard: false,
        delete: None,
        workspaces: WorkspacesView {
            rows: vec![
                WorkspaceRow {
                    name: "echo".into(),
                    color: menel_ipc::msg::ProjectColor::Lilac,
                    running: 2,
                },
                WorkspaceRow {
                    name: "web".into(),
                    color: menel_ipc::msg::ProjectColor::Orchid,
                    running: 0,
                },
            ],
            open: Some(0),
            scroll: 0,
            editor: Some(settings_form()),
            toml: TomlPanel {
                file: "echo.toml".into(),
                text: "[workspace]\nname = \"echo\"\n".into(),
                scroll: 0,
                mark: None,
                error_line: None,
                stale: false,
            },
        },
        updates: UpdatesView::default(),
        general: GeneralState::Failed("Loading…".into()),
        centre_toml: false,
        drag: None,
    }
}

fn with_settings(s: SettingsView) -> ViewModel {
    ViewModel {
        tab_bar: Some(bar(vec![tab_view(1, "s1", 0, false, true)])),
        settings: Some(s),
        ..sample()
    }
}

fn texts_of(frame: &menel_render::Frame) -> Vec<&str> {
    frame.texts.iter().map(|t| t.text.as_str()).collect()
}

#[test]
fn the_settings_tab_is_drawn_after_the_tabs_with_a_close_mark_only_when_focused() {
    let cfg = cfg(1.0);
    for focused in [false, true] {
        let vm = with_settings(settings_view(SettingsSection::Workspaces, focused));
        let (frame, hits) = build(&vm, W, H, &cfg, &mut measure);
        assert!(texts_of(&frame).contains(&"⚙ Settings"));
        let tab_rect = hits
            .iter()
            .find(|h| h.hit == Hit::SettingsTab)
            .expect("the tab is clickable")
            .rect;
        let plus = hits
            .iter()
            .find(|h| matches!(h.hit, Hit::NewTabIn(_)) && h.rect.y < tab_rect.y + tab_rect.h)
            .expect("the plus button of the tab bar")
            .rect;
        let session = hits
            .iter()
            .find(|h| matches!(h.hit, Hit::Tab(_)) && h.rect.y < tab_rect.y + tab_rect.h)
            .expect("a session tab")
            .rect;
        assert!(
            tab_rect.x >= session.x + session.w,
            "after the session tabs"
        );
        assert!(tab_rect.x + tab_rect.w <= plus.x, "before the plus");
        assert_eq!(has_hit(&hits, Hit::CloseSettings), focused);
    }
}

#[test]
fn no_settings_tab_without_the_view() {
    let vm = with_bar(bar(vec![tab_view(1, "s1", 0, false, true)]));
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    assert!(!texts_of(&frame).contains(&"⚙ Settings"));
    assert!(!has_hit(&hits, Hit::SettingsTab));
}

#[test]
fn a_focused_settings_tab_replaces_the_panes_and_an_unfocused_one_does_not() {
    let cfg = cfg(1.0);
    let pane_hits = |hits: &[HitRegion]| hits.iter().any(|h| matches!(h.hit, Hit::Pane(_)));
    let (_, shown) = build(
        &with_settings(settings_view(SettingsSection::Workspaces, false)),
        W,
        H,
        &cfg,
        &mut measure,
    );
    assert!(
        pane_hits(&shown),
        "the panes are there while Settings is behind them"
    );
    assert!(!has_hit(&shown, Hit::Settings(SettingsHit::NewWorkspace)));

    let (frame, hits) = build(
        &with_settings(settings_view(SettingsSection::Workspaces, true)),
        W,
        H,
        &cfg,
        &mut measure,
    );
    assert!(!pane_hits(&hits), "no pane is drawn or clickable");
    assert!(has_hit(&hits, Hit::Settings(SettingsHit::NewWorkspace)));
    assert!(frame.grids.is_empty(), "no terminal grid is drawn");
    assert!(
        has_hit(&hits, Hit::Session(SessionId(1))),
        "the sidebar stays clickable"
    );
}

#[test]
fn the_left_column_lists_workspaces_and_the_form_has_the_session_cards() {
    let cfg = cfg(1.0);
    let (frame, hits) = build(
        &with_settings(settings_view(SettingsSection::Workspaces, true)),
        1800.0,
        1400.0,
        &cfg,
        &mut measure,
    );
    let texts = texts_of(&frame);
    for t in [
        "2 running",
        "stopped",
        "tyt",
        "api",
        "worker",
        "+ Add session",
    ] {
        assert!(texts.contains(&t), "{t}");
    }
    for hit in [
        Hit::Editor(EditorHit::Header),
        Hit::Settings(SettingsHit::Workspace(1)),
        Hit::Editor(EditorHit::Session(0)),
        Hit::Editor(EditorHit::Session(2)),
        Hit::Editor(EditorHit::Field(EditorField::AddSession)),
        Hit::Settings(SettingsHit::NewWorkspace),
        Hit::Settings(SettingsHit::SaveOpenTabs),
        Hit::Editor(EditorHit::Save),
        Hit::Editor(EditorHit::SaveAndStart),
    ] {
        assert!(has_hit(&hits, hit.clone()), "{hit:?}");
    }
    assert!(
        !has_hit(&hits, Hit::Settings(SettingsHit::Workspace(0))),
        "the open workspace selects its own row instead"
    );
    let area = super::settings_form_area(1800.0, 1400.0, true, false, &cfg).unwrap();
    for h in &hits {
        if matches!(h.hit, Hit::Editor(EditorHit::Session(_))) {
            assert!(h.rect.x >= area.x, "no session in the left column");
        }
    }
}

/// The Settings tab on a real form over a file with `n` sessions, each with a variable.
fn settings_over(dir: &std::path::Path, n: usize) -> crate::settings::Settings {
    let path = dir.join("menel.toml");
    let mut text = "[workspace]\nname = \"big\"\n".to_owned();
    for i in 0..n {
        text += &format!("\n[[session]]\nname = \"s{i}\"\nenv = {{ A = \"1\" }}\n");
    }
    std::fs::write(&path, text).unwrap();
    let (doc, draft, _) = menel_workspace::Document::open(&path).unwrap();
    let mut editor = crate::editor::Editor::loading(path);
    editor.opened(doc, draft, true);
    let mut settings = crate::settings::Settings::new(SettingsSection::Workspaces);
    settings.set_editor(Some(editor));
    settings
}

/// One frame as the app draws it: the form settles its scroll first.
fn settled_frame(s: &mut crate::settings::Settings, cfg: &ViewConfig) -> Vec<HitRegion> {
    let mut view = s.view(true, &[], false, &|_| menel_ipc::msg::ProjectColor::Lilac);
    let layout = super::settings_form_layout(&view, 1500.0, H, true, cfg, &mut measure).unwrap();
    view.workspaces.scroll = s.settle_form(&layout);
    build(&with_settings(view), 1500.0, H, cfg, &mut measure).1
}

#[test]
fn the_focused_field_is_visible_after_every_tab_through_many_sessions() {
    use crate::input::{Key, Mods};
    use EditorField::*;
    let dir = std::env::temp_dir().join(format!("menel-cards-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = settings_over(&dir, 12);
    let cfg = cfg(1.0);
    s.editor_mut().unwrap().click(&EditorHit::Session(9));
    let mut seen = 0;
    for step in 0..40 {
        let editor = s.editor_mut().unwrap();
        editor.key(&Key::Tab, Mods::default());
        s.follow_selection();
        let hits = settled_frame(&mut s, &cfg);
        let focus = s.editor().unwrap().view(&[]).focus;
        let wanted = match focus {
            Colour => EditorHit::Colour(None),
            SessionList => EditorHit::Session(9),
            SessionShell | SessionFolder => EditorHit::SessionField(9, focus),
            f => EditorHit::Field(f),
        };
        assert!(has_hit(&hits, Hit::Editor(wanted)), "{step}: {focus:?}");
        seen += usize::from(matches!(focus, AddSession));
    }
    assert!(seen > 0, "the order wrapped");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_wheel_scrolls_the_form_and_the_next_change_brings_the_focus_back() {
    let dir = std::env::temp_dir().join(format!("menel-wheel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = settings_over(&dir, 12);
    let cfg = cfg(1.0);
    let name = Hit::Editor(EditorHit::Field(EditorField::Name));
    assert!(has_hit(&settled_frame(&mut s, &cfg), name.clone()));
    s.scroll_form(100);
    let hits = settled_frame(&mut s, &cfg);
    assert!(!has_hit(&hits, name.clone()));
    assert!(has_hit(&hits, Hit::Editor(EditorHit::Session(11))));
    s.follow_selection();
    assert!(has_hit(&settled_frame(&mut s, &cfg), name));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_card_dragged_onto_another_moves_the_session() {
    let dir = std::env::temp_dir().join(format!("menel-drag-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = settings_over(&dir, 3);
    let cfg = cfg(1.0);
    s.begin_drag(2);
    s.drag_over(Some((2, 0.5)));
    let hits = settled_frame(&mut s, &cfg);
    let card = hits
        .iter()
        .find(|h| h.hit == Hit::Editor(EditorHit::Session(0)))
        .unwrap()
        .rect;
    assert!(
        card.h > geometry::px(theme::size::FIELD_H, 1.0),
        "the whole card"
    );
    s.drag_over(Some((0, 0.5)));
    assert_eq!(s.finish_drag(), crate::settings::Dragged::Dropped);
    let view = s.editor().unwrap().view(&[]);
    let moved = view.sessions.iter().find(|i| i.name == "s2").unwrap();
    assert_eq!(moved.depth, 1, "a child of the card it was dropped into");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_section_control_has_one_hit_per_section_and_a_dot_on_updates() {
    let cfg = cfg(1.0);
    let mut s = settings_view(SettingsSection::Workspaces, true);
    let (plain, hits) = build(&with_settings(s.clone()), W, H, &cfg, &mut measure);
    for section in SettingsSection::ALL {
        assert!(has_hit(&hits, Hit::Settings(SettingsHit::Section(section))));
    }
    s.update_available = true;
    let (dotted, _) = build(&with_settings(s), W, H, &cfg, &mut measure);
    let cyan_dots = |f: &menel_render::Frame| {
        f.rects
            .iter()
            .filter(|r| r.color == CYAN && r.radius > 0.0 && (r.rect.w - r.rect.h).abs() < 0.5)
            .count()
    };
    assert_eq!(cyan_dots(&dotted), cyan_dots(&plain) + 1);
}

#[test]
fn a_general_form_that_cannot_open_says_why_and_offers_the_file() {
    let mut view = settings_view(SettingsSection::General, true);
    view.general = GeneralState::Failed("config.toml: expected `=`".into());
    let (frame, hits) = build(&with_settings(view), W, H, &cfg(1.0), &mut measure);
    assert!(texts_of(&frame).iter().any(|t| t.contains("expected")));
    assert!(has_hit(&hits, Hit::Settings(SettingsHit::OpenInPane)));
    assert!(has_hit(
        &hits,
        Hit::Settings(SettingsHit::Section(SettingsSection::General))
    ));
    assert!(!has_hit(&hits, Hit::Settings(SettingsHit::NewWorkspace)));
}

#[test]
fn the_general_form_and_its_toml_draw_side_by_side() {
    let mut view = settings_view(SettingsSection::General, true);
    let mut general = GeneralView {
        path: "/h/config.toml".into(),
        focus: GeneralField::FontFamily,
        caret: 0,
        font_family: String::new(),
        font_size: "14".into(),
        size_error: false,
        shell: ChoiceView {
            label: "Default".into(),
            other: None,
            error: false,
        },
        warn_multiline: true,
        copy_on_select: true,
        check_updates: true,
        editor_command: String::new(),
        editor_hint: "nano".into(),
        title_bar: ChoiceView {
            label: "Integrated".into(),
            other: None,
            error: false,
        },
        restart: RestartFields::default(),
        status: StatusLine {
            text: "Saved".into(),
            kind: StatusKind::Saved,
        },
        conflict: false,
        toml: TomlPanel {
            file: "config.toml".into(),
            text: "[font]\nsize = 14\n".into(),
            scroll: 0,
            mark: None,
            error_line: None,
            stale: false,
        },
        dropdown: None,
    };
    general.toml.text = "[font]\nsize = 14\n".into();
    view.general = GeneralState::Ready(Box::new(general));
    let (frame, hits) = build(&with_settings(view), 1800.0, H, &cfg(1.0), &mut measure);
    let texts = texts_of(&frame);
    assert!(texts.contains(&"config.toml") && texts.contains(&"live"));
    assert!(
        texts.contains(&"Interface") || texts.iter().any(|t| t.eq_ignore_ascii_case("interface"))
    );
    assert!(has_hit(&hits, Hit::Settings(SettingsHit::GeneralSave)));
    assert!(has_hit(&hits, Hit::Settings(SettingsHit::OpenInPane)));
    assert!(has_hit(
        &hits,
        Hit::Settings(SettingsHit::General(GeneralField::CheckUpdates))
    ));
}

#[test]
fn a_narrow_window_switches_the_centre_between_the_form_and_the_toml() {
    let cfg = cfg(1.0);
    let mut view = settings_view(SettingsSection::Workspaces, true);
    let (frame, hits) = build(&with_settings(view.clone()), 1100.0, H, &cfg, &mut measure);
    assert!(texts_of(&frame).contains(&"Form") && texts_of(&frame).contains(&"TOML"));
    assert!(has_hit(&hits, Hit::Settings(SettingsHit::ShowToml(true))));
    assert!(has_hit(&hits, Hit::Settings(SettingsHit::ShowToml(false))));
    assert!(has_hit(&hits, Hit::Editor(EditorHit::Save)), "the form");
    assert!(!has_hit(&hits, Hit::Settings(SettingsHit::OpenInPane)));

    view.centre_toml = true;
    let (frame, hits) = build(&with_settings(view), 1100.0, H, &cfg, &mut measure);
    assert!(texts_of(&frame).contains(&"echo.toml"));
    assert!(has_hit(&hits, Hit::Settings(SettingsHit::OpenInPane)));
    assert!(!has_hit(&hits, Hit::Editor(EditorHit::Save)), "the TOML");

    let wide = with_settings(settings_view(SettingsSection::Workspaces, true));
    let (_, hits) = build(&wide, 1800.0, H, &cfg, &mut measure);
    assert!(!has_hit(&hits, Hit::Settings(SettingsHit::ShowToml(true))));
}

#[test]
fn the_session_cards_have_a_handle_and_the_drop_target_is_drawn() {
    let cfg = cfg(1.0);
    let mut view = settings_view(SettingsSection::Workspaces, true);
    let (_, hits) = build(
        &with_settings(view.clone()),
        1800.0,
        1400.0,
        &cfg,
        &mut measure,
    );
    for n in 0..3 {
        assert!(has_hit(&hits, Hit::Settings(SettingsHit::TreeHandle(n))));
        assert!(has_hit(&hits, Hit::Editor(EditorHit::Session(n))));
    }
    let has_preview = |f: &menel_render::Frame| {
        f.rects
            .iter()
            .chain(&f.overlay)
            .any(|p| p.color == super::theme::DROP_FILL)
    };
    let plain = build(
        &with_settings(view.clone()),
        1800.0,
        1400.0,
        &cfg,
        &mut measure,
    )
    .0;
    assert!(!has_preview(&plain));
    view.drag = Some(TreeDrag {
        session: 2,
        target: Some((0, TreeZone::Into)),
    });
    let dragging = build(&with_settings(view), 1800.0, 1400.0, &cfg, &mut measure).0;
    assert!(
        has_preview(&dragging),
        "the Into target shows the drop preview"
    );
}

#[test]
fn a_stale_toml_column_says_it_shows_the_last_valid_version() {
    let cfg = cfg(1.0);
    let mut view = settings_view(SettingsSection::Workspaces, true);
    view.workspaces.toml.stale = true;
    let (frame, _) = build(&with_settings(view), 1800.0, H, &cfg, &mut measure);
    let texts = texts_of(&frame);
    assert!(texts.contains(&"last valid version"));
    assert!(!texts.contains(&"live"));
}

#[test]
fn the_toml_column_shows_the_file_and_hides_in_a_narrow_window() {
    let cfg = cfg(1.0);
    let vm = with_settings(settings_view(SettingsSection::Workspaces, true));
    let (wide, _) = build(&vm, 1800.0, H, &cfg, &mut measure);
    let texts = texts_of(&wide);
    assert!(texts.contains(&"echo.toml") && texts.contains(&"live"));
    assert!(texts.contains(&"Open in pane ↗"));
    assert!(super::settings_toml(1800.0, H, true, &cfg).is_some());

    let (narrow, hits) = build(&vm, 1100.0, H, &cfg, &mut measure);
    let texts = texts_of(&narrow);
    assert!(!texts.contains(&"echo.toml") && !texts.contains(&"live"));
    assert!(super::settings_toml(1100.0, H, true, &cfg).is_none());
    assert!(
        has_hit(&hits, Hit::Editor(EditorHit::Save)),
        "the form stays"
    );
}

#[test]
fn the_columns_keep_the_form_at_least_its_minimum_and_never_overlap() {
    for scale in [1.0_f32, 1.5] {
        for w in [700.0_f32, 900.0, 1000.0, 1300.0, 2000.0] {
            let area = Rect {
                x: 10.0,
                y: 10.0,
                w: w * scale,
                h: 600.0,
            };
            let c = super::settings::columns(area, scale);
            assert!(c.tree.x + c.tree.w <= c.form.x);
            if let Some(t) = c.toml {
                assert!(c.form.x + c.form.w <= t.x);
                assert!(t.x + t.w <= area.x + area.w + 0.5);
                assert!(
                    c.form.w >= geometry::px(theme::size::SETTINGS_FORM_MIN_W, scale) - 0.5,
                    "{w}"
                );
            }
        }
    }
}

#[test]
fn the_discard_question_has_its_buttons_over_the_tab() {
    let mut s = settings_view(SettingsSection::Workspaces, true);
    s.discard = true;
    let (frame, hits) = build(&with_settings(s), W, H, &cfg(1.0), &mut measure);
    assert!(has_hit(&hits, Hit::Settings(SettingsHit::Discard)));
    assert!(has_hit(&hits, Hit::Settings(SettingsHit::KeepEditing)));
    assert!(
        frame
            .popup
            .texts
            .iter()
            .any(|t| t.text == "Discard changes?")
    );
}

#[test]
fn the_delete_question_has_its_title_lines_and_switches() {
    let mut s = settings_view(SettingsSection::Workspaces, true);
    s.delete = Some(DeleteView {
        name: "echo".into(),
        file_note: "The file goes to the trash.".into(),
        unsaved: true,
        delete_file: Some(false),
        stop_sessions: Some((1, true)),
    });
    let (frame, hits) = build(&with_settings(s), W, H, &cfg(1.0), &mut measure);
    for hit in [
        SettingsHit::ConfirmDelete,
        SettingsHit::CancelDelete,
        SettingsHit::DeleteToggle(DeleteSwitch::File),
        SettingsHit::DeleteToggle(DeleteSwitch::Sessions),
    ] {
        assert!(has_hit(&hits, Hit::Settings(hit)), "{hit:?}");
    }
    for text in [
        "Delete workspace \"echo\"?",
        "The file goes to the trash.",
        "Unsaved changes are lost.",
        "Also delete menel.toml",
        "Stop its 1 running session",
    ] {
        assert!(frame.popup.texts.iter().any(|t| t.text == text), "{text}");
    }
}

#[test]
fn the_workspace_form_offers_to_delete_only_a_workspace_with_a_file() {
    let button = Hit::Settings(SettingsHit::DeleteWorkspace);
    let mut s = settings_view(SettingsSection::Workspaces, true);
    if let Some(e) = s.workspaces.editor.as_mut() {
        e.header = true;
        e.detail = None;
        e.can_delete = false;
    }
    let (_, hits) = build(&with_settings(s.clone()), W, H, &cfg(1.0), &mut measure);
    assert!(!has_hit(&hits, button.clone()));
    if let Some(e) = s.workspaces.editor.as_mut() {
        e.can_delete = true;
    }
    let (_, hits) = build(&with_settings(s), W, H, &cfg(1.0), &mut measure);
    assert!(has_hit(&hits, button));
}

#[test]
fn the_toml_error_line_and_the_marked_block_are_drawn_in_their_colours() {
    let cfg = cfg(1.0);
    let mut s = settings_view(SettingsSection::Workspaces, true);
    s.workspaces.toml.mark = Some((0, 1));
    let (marked, _) = build(&with_settings(s.clone()), 1800.0, H, &cfg, &mut measure);
    assert!(marked.rects.iter().any(|r| r.color == CYAN));
    s.workspaces.toml.error_line = Some(1);
    let (failed, _) = build(&with_settings(s), 1800.0, H, &cfg, &mut measure);
    assert!(failed.rects.iter().any(|r| r.color == theme::FAILED));
}

fn updates_section(update: UpdateView, focus: Option<UpdatesFocus>) -> ViewModel {
    let mut s = settings_view(SettingsSection::Updates, true);
    s.updates = UpdatesView {
        update,
        checked_minutes: Some(3),
        check_enabled: true,
        focus,
        error: None,
    };
    with_settings(s)
}

#[test]
fn the_updates_section_draws_its_controls_and_their_hits() {
    let update = update_vm(available(false), false).update;
    let vm = updates_section(update, None);
    let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let texts = texts_of(&frame);
    for want in [
        "v0.1.0",
        "checked 3 min ago",
        "Check now",
        "Check for updates",
        "v0.2.0",
        "3 sessions keep running",
        "Settings is now a tab.",
        "Download size 18 MB",
        "Update",
        "Installed v0.1.0",
        "All release notes ↗",
    ] {
        assert!(texts.contains(&want), "{want}");
    }
    for h in [
        Hit::Settings(SettingsHit::CheckNow),
        Hit::Settings(SettingsHit::ToggleCheck),
        Hit::Settings(SettingsHit::AllNotes),
        Hit::UpdateConfirm,
    ] {
        assert!(has_hit(&hits, h.clone()), "{h:?}");
    }
}

#[test]
fn the_updates_section_warns_when_the_host_restarts_and_shows_progress() {
    let vm = updates_section(update_vm(available(true), false).update, None);
    let (frame, _) = build(&vm, W, H, &cfg(1.0), &mut measure);
    let texts = texts_of(&frame);
    assert!(texts.contains(&"restarts the host"));
    assert!(texts.contains(&"Update now"));

    let down = UpdateState::Downloading {
        version: "0.2.0".into(),
        fraction: 0.4,
    };
    let (frame, hits) = build(
        &updates_section(update_vm(down, false).update, None),
        W,
        H,
        &cfg(1.0),
        &mut measure,
    );
    assert!(texts_of(&frame).contains(&"Downloading… 40%"));
    assert!(!has_hit(&hits, Hit::UpdateConfirm));
}

#[test]
fn the_updates_section_without_a_release_says_so() {
    let update = update_vm(UpdateState::Idle, false).update;
    let (frame, hits) = build(
        &updates_section(update, None),
        W,
        H,
        &cfg(1.0),
        &mut measure,
    );
    assert!(texts_of(&frame).contains(&"MENEL v0.1.0 is up to date."));
    assert!(!has_hit(&hits, Hit::UpdateConfirm));
}

#[test]
fn the_updates_switch_follows_the_setting_and_the_focus_draws_a_ring() {
    let update = update_vm(available(false), false).update;
    let knob_x = |on: bool, focus: Option<UpdatesFocus>| {
        let mut vm = updates_section(update.clone(), focus);
        vm.settings.as_mut().unwrap().updates.check_enabled = on;
        let (frame, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
        let toggle = hits
            .iter()
            .find(|r| r.hit == Hit::Settings(SettingsHit::ToggleCheck))
            .unwrap()
            .rect;
        let on_track = frame
            .rects
            .iter()
            .any(|r| r.color == CYAN && inside(&r.rect, &toggle) && r.rect.w < 40.0);
        (on_track, frame.overlay.len() + frame.rects.len())
    };
    assert!(knob_x(true, None).0);
    assert!(!knob_x(false, None).0);
    assert!(knob_x(true, Some(UpdatesFocus::Switch)).1 > knob_x(true, None).1);
}

#[test]
fn an_open_select_list_is_on_top_and_its_rows_take_the_click() {
    let mut s = settings_view(SettingsSection::Workspaces, true);
    if let Some(e) = s.workspaces.editor.as_mut() {
        e.focus = EditorField::SessionShell;
        e.dropdown = Some(DropdownView {
            options: (0..8).map(|i| format!("shell-{i}")).collect(),
            highlighted: 1,
            current: 0,
        });
    }
    let (frame, hits) = build(&with_settings(s), W, 1400.0, &cfg(1.0), &mut measure);
    assert!(frame.popup.texts.iter().any(|t| t.text == "shell-7"));
    let option = |i: usize| Hit::Editor(EditorHit::Option(i));
    for i in 0..8 {
        assert!(has_hit(&hits, option(i)), "row {i}");
    }
    // The last region that contains a point wins, as `App::hit_at` reads them.
    let top_at = |x: f32, y: f32| {
        hits.iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.hit.clone())
    };
    for i in 0..8 {
        let r = hits.iter().find(|h| h.hit == option(i)).unwrap().rect;
        assert_eq!(top_at(r.x + r.w / 2.0, r.y + r.h / 2.0), Some(option(i)));
    }
}

#[test]
fn a_closed_select_has_no_list() {
    let (frame, hits) = build(
        &with_settings(settings_view(SettingsSection::Workspaces, true)),
        W,
        H,
        &cfg(1.0),
        &mut measure,
    );
    assert!(
        !hits
            .iter()
            .any(|h| matches!(h.hit, Hit::Editor(EditorHit::Option(_))))
    );
    assert!(
        !frame
            .popup
            .texts
            .iter()
            .any(|t| t.text.starts_with("shell-"))
    );
}

// --- Integrated title bar (ADR-0020) ---

fn integrated() -> TitleBarView {
    TitleBarView {
        integrated: true,
        buttons: true,
        ..TitleBarView::NATIVE
    }
}

fn cfg_tb(scale: f32, title_bar: TitleBarView) -> ViewConfig {
    ViewConfig {
        title_bar,
        ..cfg(scale)
    }
}

fn tb_vm(right: bool) -> ViewModel {
    let tab = |id: u64, focused| TabView {
        id: SessionId(id),
        name: format!("tab-{id}"),
        dot: Dot::Working,
        depth: 0,
        hidden: false,
        focused,
    };
    ViewModel {
        show_right_panel: right,
        ..with_bar(bar(vec![tab(1, true), tab(2, false), tab(3, false)]))
    }
}

fn hit_rect(hits: &[HitRegion], hit: Hit) -> Rect {
    hits.iter()
        .find(|h| h.hit == hit)
        .unwrap_or_else(|| panic!("no {hit:?}"))
        .rect
}

#[test]
fn integrated_bar_spans_the_window_and_the_columns_start_under_it() {
    for scale in [1.0, 1.5] {
        let c = cfg_tb(scale, integrated());
        for right in [true, false] {
            let reg = regions(W, H, right, &c);
            let (bar_h, gap) = (
                geometry::px(theme::size::TITLE_BAR_H, scale),
                geometry::px(theme::size::GAP, scale),
            );
            let title = reg.title.expect("title bar");
            assert_eq!((title.x, title.y, title.w, title.h), (0.0, 0.0, W, bar_h));
            assert_eq!(reg.sidebar.y, bar_h + gap);
            assert_eq!(reg.centre.y, bar_h + gap);
            if let Some(r) = reg.right {
                assert_eq!(r.y, bar_h + gap);
            }
            assert_eq!((reg.tabs.y, reg.tabs.h), (0.0, bar_h));
            assert_eq!(reg.tabs.x, reg.centre.x);
            let native = regions(W, H, right, &cfg(scale));
            assert!(reg.centre.h > native.centre.h, "the panes gain the tab row");
            assert_eq!(reg.centre.w, native.centre.w);
            assert_eq!(
                reg.sidebar.y + reg.sidebar.h,
                native.sidebar.y + native.sidebar.h
            );
        }
    }
}

#[test]
fn native_regions_and_hits_are_untouched() {
    let reg = regions(W, H, true, &cfg(1.0));
    assert!(reg.title.is_none() && reg.brand.is_none());
    let (_, hits) = build(&tb_vm(true), W, H, &cfg(1.0), &mut measure);
    assert!(
        !hits
            .iter()
            .any(|h| matches!(h.hit, Hit::TitleDrag | Hit::Caption(_)))
    );
}

#[test]
fn caption_buttons_sit_flush_in_the_top_right_corner_in_order() {
    for scale in [1.0, 1.5] {
        let c = cfg_tb(scale, integrated());
        let (_, hits) = build(&tb_vm(true), W, H, &c, &mut measure);
        let w = theme::size::CAPTION_BUTTON_W * scale;
        let bar_h = geometry::px(theme::size::TITLE_BAR_H, scale);
        let rects = [
            CaptionKind::Minimize,
            CaptionKind::Maximize,
            CaptionKind::Close,
        ]
        .map(|k| hit_rect(&hits, Hit::Caption(k)));
        for (i, r) in rects.iter().enumerate() {
            assert_eq!(r.w, geometry::px(theme::size::CAPTION_BUTTON_W, scale));
            assert!((r.w - w).abs() <= 0.5);
            assert_eq!((r.y, r.h), (0.0, bar_h));
            assert_eq!(r.x, W - (3 - i) as f32 * r.w);
        }
        assert_eq!(rects[2].x + rects[2].w, W);
    }
}

#[test]
fn caption_layout_keeps_drag_space_clear_of_every_control() {
    for (width, right) in [
        (1600.0, true),
        (1600.0, false),
        (900.0, true),
        (900.0, false),
    ] {
        let c = cfg_tb(1.0, integrated());
        let (_, hits) = build(&tb_vm(right), width, H, &c, &mut measure);
        let layout = super::caption_layout(&hits);
        assert!(!layout.drag.is_empty());
        let controls = hits.iter().filter(|h| {
            matches!(
                h.hit,
                Hit::Tab(_)
                    | Hit::Preset(_)
                    | Hit::VersionMark
                    | Hit::NewTabIn(_)
                    | Hit::CloseTab(_)
                    | Hit::Caption(_)
            )
        });
        for h in controls {
            for d in &layout.drag {
                assert!(!overlaps(d, &h.rect), "{:?} under drag {d:?}", h.hit);
            }
        }
        let min = hit_rect(&hits, Hit::Caption(CaptionKind::Minimize));
        assert_eq!(
            layout.maximize,
            Some(hit_rect(&hits, Hit::Caption(CaptionKind::Maximize)))
        );
        let presets_right = hits
            .iter()
            .filter(|h| matches!(h.hit, Hit::Preset(_)))
            .map(|h| h.rect.x + h.rect.w)
            .fold(0.0, f32::max);
        let free = layout
            .drag
            .iter()
            .filter(|d| d.x >= presets_right && d.x + d.w <= min.x + 0.5)
            .map(|d| d.w)
            .sum::<f32>();
        assert!(
            free >= theme::size::TITLE_DRAG_MIN,
            "{width} {right}: {free}"
        );
    }
}

#[test]
fn caption_layout_in_a_scaled_narrow_window_keeps_the_minimum() {
    let scale = 1.5;
    let c = cfg_tb(scale, integrated());
    let (_, hits) = build(&tb_vm(false), 900.0 * scale, H * scale, &c, &mut measure);
    let layout = super::caption_layout(&hits);
    let min = hit_rect(&hits, Hit::Caption(CaptionKind::Minimize));
    let last = layout.drag.last().expect("drag");
    assert!(last.x + last.w >= min.x - 0.5);
    assert!(last.w >= geometry::px(theme::size::TITLE_DRAG_MIN, scale) - 0.5);
}

#[test]
fn hovered_caption_buttons_fill_close_red_and_nebula() {
    let fills = |hover| {
        let tb = TitleBarView {
            hover: Some(hover),
            ..integrated()
        };
        let (frame, hits) = build(&tb_vm(true), W, H, &cfg_tb(1.0, tb), &mut measure);
        let r = hit_rect(&hits, Hit::Caption(hover));
        frame
            .rects
            .iter()
            .filter(|p| p.rect == r)
            .map(|p| p.color)
            .collect::<Vec<_>>()
    };
    assert_eq!(fills(CaptionKind::Close), [theme::CAPTION_CLOSE]);
    assert_eq!(fills(CaptionKind::Maximize), [theme::NEBULA]);
    assert_eq!(fills(CaptionKind::Minimize), [theme::NEBULA]);
    let (frame, hits) = build(&tb_vm(true), W, H, &cfg_tb(1.0, integrated()), &mut measure);
    let close = hit_rect(&hits, Hit::Caption(CaptionKind::Close));
    assert!(!frame.rects.iter().any(|p| p.rect == close));
}

#[test]
fn maximised_window_draws_the_restore_glyph() {
    let outlines = |maximized| {
        let tb = TitleBarView {
            maximized,
            ..integrated()
        };
        let (frame, hits) = build(&tb_vm(true), W, H, &cfg_tb(1.0, tb), &mut measure);
        let r = hit_rect(&hits, Hit::Caption(CaptionKind::Maximize));
        frame
            .rects
            .iter()
            .filter(|p| p.border.is_some() && inside(&p.rect, &r))
            .count()
    };
    assert_eq!(outlines(false), 1);
    assert_eq!(outlines(true), 2);
}

#[test]
fn fullscreen_keeps_the_row_but_drops_buttons_and_drag() {
    let tb = TitleBarView {
        fullscreen: true,
        ..integrated()
    };
    let c = cfg_tb(1.0, tb);
    let (_, hits) = build(&tb_vm(true), W, H, &c, &mut measure);
    assert!(
        !hits
            .iter()
            .any(|h| matches!(h.hit, Hit::TitleDrag | Hit::Caption(_)))
    );
    assert!(hits.iter().any(|h| matches!(h.hit, Hit::Tab(_))));
    assert!(super::caption_layout(&hits).drag.is_empty());
    assert_eq!(
        regions(W, H, true, &c).centre.y,
        regions(W, H, true, &cfg_tb(1.0, integrated())).centre.y
    );
}

#[test]
fn macos_like_bar_has_no_buttons_and_the_brand_clears_the_traffic_lights() {
    let tb = TitleBarView {
        buttons: false,
        leading_inset: 78.0,
        ..integrated()
    };
    for scale in [1.0, 2.0] {
        let c = cfg_tb(scale, tb);
        let (frame, hits) = build(&tb_vm(true), W, H, &c, &mut measure);
        assert!(!hits.iter().any(|h| matches!(h.hit, Hit::Caption(_))));
        assert!(hits.iter().any(|h| h.hit == Hit::TitleDrag));
        let lockup = frame
            .icons
            .iter()
            .find(|i| i.icon == Icon::Symbol)
            .expect("lockup symbol");
        assert!(lockup.rect.x >= 78.0 * scale, "{}", lockup.rect.x);
    }
}

#[test]
fn the_brand_moves_into_the_bar_and_the_sidebar_loses_its_band() {
    let c = cfg_tb(1.0, integrated());
    let (frame, hits) = build(&tb_vm(true), W, H, &c, &mut measure);
    let reg = regions(W, H, true, &c);
    let symbol = frame
        .icons
        .iter()
        .find(|i| i.icon == Icon::Symbol)
        .expect("symbol");
    assert!(inside(&symbol.rect, &reg.title.unwrap()));
    let mark = hit_rect(&hits, Hit::VersionMark);
    assert!(mark.y + mark.h <= reg.title.unwrap().h);
    assert!(
        !frame
            .texts
            .iter()
            .any(|t| t.text == "Projects" && t.y < reg.sidebar.y)
    );
}

fn drag_hit(x: f32, w: f32) -> HitRegion {
    HitRegion {
        rect: Rect {
            x,
            y: 0.0,
            w,
            h: 36.0,
        },
        hit: Hit::TitleDrag,
    }
}

fn other(x: f32, w: f32, y: f32, h: f32) -> HitRegion {
    HitRegion {
        rect: Rect { x, y, w, h },
        hit: Hit::OpenPalette,
    }
}

fn spans(l: &super::CaptionLayout) -> Vec<(f32, f32)> {
    l.drag.iter().map(|r| (r.x, r.x + r.w)).collect()
}

#[test]
fn caption_layout_without_overlap_returns_the_whole_bar() {
    let l = super::caption_layout(&[drag_hit(0.0, 100.0), other(0.0, 50.0, 40.0, 10.0)]);
    assert_eq!(spans(&l), [(0.0, 100.0)]);
    assert_eq!((l.drag[0].y, l.drag[0].h), (0.0, 36.0));
}

#[test]
fn caption_layout_splits_around_a_hit_in_the_middle() {
    let l = super::caption_layout(&[drag_hit(0.0, 100.0), other(40.0, 20.0, 5.0, 10.0)]);
    assert_eq!(spans(&l), [(0.0, 40.0), (60.0, 100.0)]);
}

#[test]
fn caption_layout_merges_overlapping_hits_and_drops_slivers() {
    let hits = [
        drag_hit(0.0, 100.0),
        other(30.0, 30.0, 0.0, 36.0),
        other(50.0, 30.0, 0.0, 36.0),
        other(80.5, 30.0, 10.0, 5.0),
        other(0.0, 10.0, 0.0, 36.0),
    ];
    assert_eq!(spans(&super::caption_layout(&hits)), [(10.0, 30.0)]);
}

#[test]
fn caption_layout_ignores_hits_registered_before_the_drag() {
    let l = super::caption_layout(&[other(40.0, 20.0, 0.0, 36.0), drag_hit(0.0, 100.0)]);
    assert_eq!(spans(&l), [(0.0, 100.0)]);
}

#[test]
fn caption_layout_is_empty_without_a_title_bar() {
    let (_, hits) = build(&tb_vm(true), W, H, &cfg(1.0), &mut measure);
    let l = super::caption_layout(&hits);
    assert!(l.drag.is_empty() && l.maximize.is_none());
}

#[test]
fn the_open_shell_menu_registers_a_row_per_shell() {
    let mut vm = sample();
    vm.shell_menu = Some(DropdownView {
        options: vec!["WSL Ubuntu (default)".into(), "PowerShell".into()],
        highlighted: 0,
        current: 0,
    });
    let (_, hits) = build(&vm, W, H, &cfg(1.0), &mut measure);
    for i in 0..2 {
        let row = hits
            .iter()
            .find(|h| h.hit == Hit::NewSessionShell(i))
            .unwrap();
        let (x, y) = (row.rect.x + row.rect.w / 2.0, row.rect.y + row.rect.h / 2.0);
        let top = hits.iter().rev().find(|h| h.rect.contains(x, y)).unwrap();
        assert_eq!(top.hit, Hit::NewSessionShell(i));
    }
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

fn folder_row(label: &str, kind: FolderRowKind) -> FolderRow {
    FolderRow {
        label: label.into(),
        detail: String::new(),
        kind,
    }
}

fn folder_view() -> FolderView {
    FolderView {
        query: String::new(),
        systems: strings(&["PowerShell", "WSL Ubuntu"]),
        system: 1,
        fixed: None,
        crumbs: strings(&["/", "home", "dev", "src"]),
        places: strings(&["Home", "menel", "C:"]),
        rows: vec![
            folder_row("..", FolderRowKind::Up),
            folder_row("kaelence", FolderRowKind::Folder),
            folder_row("web-shop", FolderRowKind::Folder),
        ],
        selected: Some(1),
        note: None,
        target: "/home/dev/src".into(),
        hint: "Enter opens".into(),
        action: "Open session here".into(),
        can_use: true,
    }
}

fn folder_vm(f: FolderView) -> ViewModel {
    let mut vm = sample();
    vm.palette = Some(PaletteView {
        prompt: "Folder".into(),
        query: String::new(),
        placeholder: String::new(),
        items: Vec::new(),
        selected: None,
        switcher: None,
        folder: Some(f),
    });
    vm
}

fn folder_hits(f: FolderView, w: f32, h: f32, scale: f32) -> (Frame, Vec<HitRegion>) {
    build(&folder_vm(f), w, h, &cfg(scale), &mut measure)
}

fn card_of(frame: &Frame) -> Rect {
    frame
        .popup
        .rects
        .iter()
        .find(|r| r.color == theme::ELEVATED && r.border.is_some())
        .expect("the card")
        .rect
}

fn folder_controls(hits: &[HitRegion]) -> Vec<Hit> {
    hits.iter()
        .skip_while(|h| h.hit != Hit::PaletteDismiss)
        .filter(|h| h.hit != Hit::PaletteDismiss)
        .map(|h| h.hit.clone())
        .collect()
}

#[test]
fn folder_picker_registers_each_control_once_in_order() {
    let (_, hits) = folder_hits(folder_view(), W, H, 1.0);
    let got = folder_controls(&hits);
    let system = |i| Hit::Folder(FolderHit::System(i));
    let crumb = |i| Hit::Folder(FolderHit::Crumb(i));
    let place = |i| Hit::Folder(FolderHit::Place(i));
    let mut want = vec![system(0), system(1)];
    want.extend((0..4).map(crumb));
    want.extend((0..3).map(place));
    want.extend((0..3).map(Hit::PaletteItem));
    want.push(Hit::Folder(FolderHit::Use));
    assert_eq!(got, want);
    let first = hits
        .iter()
        .position(|h| h.hit == Hit::PaletteDismiss)
        .unwrap();
    let hits = &hits[first..];
    assert_eq!(
        hits.iter().filter(|h| h.hit == Hit::PaletteDismiss).count(),
        4
    );
    for (i, a) in hits.iter().enumerate() {
        for b in &hits[i + 1..] {
            if a.hit != Hit::PaletteDismiss && b.hit != Hit::PaletteDismiss {
                assert!(!overlaps(&a.rect, &b.rect), "{:?} / {:?}", a.hit, b.hit);
            }
        }
    }
}

#[test]
fn folder_picker_hits_are_inside_the_card() {
    let (frame, hits) = folder_hits(folder_view(), W, H, 1.0);
    let card = card_of(&frame);
    let first = hits
        .iter()
        .position(|h| h.hit == Hit::PaletteDismiss)
        .unwrap();
    for h in hits[first..]
        .iter()
        .filter(|h| h.hit != Hit::PaletteDismiss)
    {
        assert!(inside(&h.rect, &card), "{:?}", h.hit);
    }
}

#[test]
fn a_disabled_primary_button_has_no_hit() {
    let mut f = folder_view();
    f.can_use = false;
    let (frame, hits) = folder_hits(f, W, H, 1.0);
    assert!(!hits.iter().any(|h| h.hit == Hit::Folder(FolderHit::Use)));
    assert!(
        frame
            .popup
            .texts
            .iter()
            .any(|t| t.text == "Open session here")
    );
    assert!(
        !frame
            .popup
            .rects
            .iter()
            .any(|r| r.color == theme::CYAN && r.rect.h > 20.0 && r.rect.w > 60.0)
    );
}

#[test]
fn a_fixed_system_is_a_chip_without_hits() {
    let mut f = folder_view();
    f.fixed = Some("WSL Ubuntu".into());
    let (frame, hits) = folder_hits(f, W, H, 1.0);
    assert!(
        !hits
            .iter()
            .any(|h| matches!(h.hit, Hit::Folder(FolderHit::System(_))))
    );
    assert!(frame.popup.texts.iter().any(|t| t.text == "WSL Ubuntu"));
}

#[test]
fn an_error_note_is_above_the_first_row_and_an_info_note_below() {
    let mut f = folder_view();
    f.note = Some(FolderNote {
        text: "Windows cannot open this folder: it is in WSL.".into(),
        error: true,
    });
    let (frame, hits) = folder_hits(f.clone(), W, H, 1.0);
    let note = frame
        .popup
        .texts
        .iter()
        .find(|t| t.text.contains("Windows cannot"))
        .expect("note");
    let row = hits
        .iter()
        .find(|h| h.hit == Hit::PaletteItem(0))
        .expect("row");
    assert!(note.y < row.rect.y);

    f.note = Some(FolderNote {
        text: "Reading…".into(),
        error: false,
    });
    let (frame, hits) = folder_hits(f, W, H, 1.0);
    let note = frame
        .popup
        .texts
        .iter()
        .find(|t| t.text == "Reading…")
        .expect("note");
    let last = hits
        .iter()
        .find(|h| h.hit == Hit::PaletteItem(2))
        .expect("row");
    assert!(note.y > last.rect.y + last.rect.h - 1.0);
}

#[test]
fn a_long_folder_list_shows_a_window_with_the_selection() {
    let mut f = folder_view();
    f.rows = (0..100)
        .map(|i| folder_row(&format!("dir{i}"), FolderRowKind::Folder))
        .collect();
    f.selected = Some(77);
    let (_, hits) = folder_hits(f, W, H, 1.0);
    let shown: Vec<usize> = hits
        .iter()
        .filter_map(|h| match h.hit {
            Hit::PaletteItem(i) => Some(i),
            _ => None,
        })
        .collect();
    assert!(shown.len() <= 10 && shown.contains(&77), "{shown:?}");
}

#[test]
fn narrow_and_short_windows_keep_the_footer_inside() {
    for (w, h, scale) in [
        (640.0, 700.0, 1.0),
        (640.0, 300.0, 1.0),
        (900.0, 260.0, 1.0),
        (1600.0, 900.0, 1.5),
        (640.0, 450.0, 1.5),
    ] {
        let mut f = folder_view();
        f.rows = (0..30)
            .map(|i| folder_row(&format!("dir{i}"), FolderRowKind::Folder))
            .collect();
        let (frame, hits) = folder_hits(f, w, h, scale);
        let card = card_of(&frame);
        assert!(
            card.y + card.h <= h,
            "{w}x{h} at {scale}: card ends at {}",
            card.y + card.h
        );
        let button = hits
            .iter()
            .find(|h| h.hit == Hit::Folder(FolderHit::Use))
            .expect("the button is always there");
        assert!(inside(&button.rect, &card), "{w}x{h} at {scale}");
        assert!(card.x >= 0.0 && card.x + card.w <= w);
    }
}

#[test]
fn long_crumbs_keep_the_last_one() {
    let mut f = folder_view();
    f.crumbs = strings(&[
        "/",
        "home",
        "dev",
        "a-very-long-folder-name",
        "another-long-folder-name",
        "projects",
        "web-shop",
    ]);
    f.systems = strings(&["PowerShell", "WSL Ubuntu", "WSL Debian"]);
    let (frame, hits) = folder_hits(f, 640.0, H, 1.0);
    let texts: Vec<&str> = frame.popup.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(texts.contains(&"web-shop") && texts.contains(&"…"));
    assert!(
        hits.iter()
            .any(|h| h.hit == Hit::Folder(FolderHit::Crumb(6)))
    );
    assert!(
        !hits
            .iter()
            .any(|h| h.hit == Hit::Folder(FolderHit::Crumb(0)))
    );
}

#[test]
fn a_windows_path_separates_its_crumbs_with_backslashes() {
    let mut f = folder_view();
    f.crumbs = strings(&["This PC", "C:", "src"]);
    let (frame, _) = folder_hits(f, W, H, 1.0);
    let seps = frame.popup.texts.iter().filter(|t| t.text == "\\").count();
    assert_eq!(seps, 2);
}

#[test]
fn the_target_keeps_the_end_of_a_long_path() {
    let mut f = folder_view();
    f.target = format!("/home/dev/{}/web-shop", "deeply/nested/folder/".repeat(8));
    let (frame, _) = folder_hits(f, 640.0, H, 1.0);
    let target = frame
        .popup
        .texts
        .iter()
        .find(|t| t.text.ends_with("/web-shop"))
        .expect("the end of the path");
    assert!(target.text.starts_with('…'));
}

#[test]
fn long_labels_do_not_run_into_their_detail() {
    let mut f = folder_view();
    f.rows = vec![FolderRow {
        label: "a-folder-with-a-very-long-name-that-cannot-fit-in-the-row".into(),
        detail: "menel.toml".into(),
        kind: FolderRowKind::Folder,
    }];
    let (frame, _) = folder_hits(f, 640.0, H, 1.0);
    let label = frame
        .popup
        .texts
        .iter()
        .find(|t| t.text.starts_with("a-folder"))
        .expect("label");
    let detail = frame
        .popup
        .texts
        .iter()
        .find(|t| t.text == "menel.toml")
        .expect("detail");
    let label_end = label.x + measure(&label.text, label.size, label.role, label.weight, 0.0);
    assert!(label_end <= detail.x, "{label_end} > {}", detail.x);
}
