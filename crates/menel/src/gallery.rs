//! `menel --gallery <dir>`: renders fixed scenes off-screen to PNG files, so the look of the UI
//! can be reviewed (and compared between changes) without a window or a host.
//!
//! The scenes are plain [`ViewModel`]s built by pure functions; only [`run`] touches the GPU.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use menel_core::{AlacrittyEngine, TerminalEngine, Theme};
use menel_ipc::msg::{AttentionId, AttentionKind, ProjectColor, SessionId, SessionState};
use menel_render::{FontRole, FontWeight, GridSnapshot, OffscreenRenderer, RenderError, icons};

use crate::layout::{self, Node, Preset};
use crate::palette::Palette;
use crate::settings::session_block_lines;
use crate::state;
use crate::view::vm::{
    AttentionRow, CPU_HISTORY, CaptionKind, ChoiceView, DeleteView, Dot, DropdownView, EditorField,
    EditorView, FieldProblem, FolderNote, FolderRow, FolderRowKind, FolderView, GeneralField,
    GeneralState, GeneralView, GitChip, HostStatus, OpensIn, PaletteItem, PaletteView, PaneView,
    ProjectForm, ProjectView, ReleaseInfo, ResourceRow, RestartFields, SessionForm, SessionItem,
    SessionRow, SettingsSection, SettingsView, StatusKind, StatusLine, TabBarView, TabView,
    TitleBarView, TomlPanel, TreeDrag, TreeZone, UpdateState, UpdateView, UpdatesFocus,
    UpdatesView, ViewConfig, ViewModel, WorkspaceRow, WorkspacesView, monogram, session_label,
};
use crate::view::{self, pane_rects};

const WIDTH: f32 = 1440.0;
const HEIGHT: f32 = 900.0;
const NARROW_WIDTH: f32 = 900.0;
const CATALOGUE_HEIGHT: f32 = 1420.0;
const FONT_PX: f32 = crate::config::DEFAULT_FONT_SIZE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Prompt,
    CargoTest,
    Approval,
    Colours,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SceneKind {
    Grid,
    /// The grid with the compact sidebar (ADR-0021).
    Compact,
    /// The grid with the list of shells open under the `+` of the sidebar.
    ShellMenu,
    FocusPalette,
    Switcher,
    SwitcherError,
    Folder,
    FolderError,
    Empty,
    Catalogue,
    Update(UpdateScene),
    Workspace,
    WorkspaceCards,
    WorkspaceError,
    Settings,
    SettingsNarrow,
    SettingsDrag,
    SettingsGeneral,
    SettingsUpdates,
    /// Settings › Updates while a check runs, so *Check now* is disabled.
    SettingsDisabled,
    /// The workspace editor with the keyboard on a text field.
    SettingsFocus,
    /// The grid with its focused session finished.
    Ended,
    /// Main + stack on the second tree of a project (ADR-0022).
    MainStack,
    /// The Settings form with the session's Shell list open.
    SettingsSelect,
    /// The confirmation before a workspace is deleted, with both switches.
    SettingsDelete,
    TitleBar(TitleScene),
}

/// The integrated title bar as each platform and state draws it (ADR-0020).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TitleScene {
    Windows,
    Narrow,
    Macos,
    Hover,
}

impl TitleScene {
    fn width(self) -> f32 {
        match self {
            Self::Narrow => NARROW_WIDTH,
            _ => WIDTH,
        }
    }

    fn right_panel(self) -> bool {
        self != Self::Narrow
    }

    fn title_bar(self) -> TitleBarView {
        let windows = TitleBarView {
            integrated: true,
            buttons: true,
            ..TitleBarView::NATIVE
        };
        match self {
            Self::Windows | Self::Narrow => windows,
            Self::Macos => TitleBarView {
                buttons: false,
                leading_inset: 78.0,
                ..windows
            },
            Self::Hover => TitleBarView {
                maximized: true,
                hover: Some(CaptionKind::Close),
                ..windows
            },
        }
    }
}

/// The state of the update chip a scene shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdateScene {
    Available,
    Restarts,
    Downloading,
    Failed,
}

/// Renders every scene into `dir` and returns the exit code.
pub fn run(dir: &Path) -> ExitCode {
    match render_all(dir) {
        Ok(()) => ExitCode::SUCCESS,
        Err(m) => {
            println!("gallery: failed: {m}");
            ExitCode::FAILURE
        }
    }
}

/// Every scene by base name; each is rendered at [`SCALES`].
const SCENES: &[(&str, SceneKind)] = &[
    ("window-grid", SceneKind::Grid),
    ("window-shell-menu", SceneKind::ShellMenu),
    ("window-focus-palette", SceneKind::FocusPalette),
    ("window-switcher", SceneKind::Switcher),
    ("window-switcher-error", SceneKind::SwitcherError),
    ("window-folder", SceneKind::Folder),
    ("window-folder-error", SceneKind::FolderError),
    ("window-empty", SceneKind::Empty),
    ("catalogue", SceneKind::Catalogue),
    ("window-compact", SceneKind::Compact),
    (
        "window-update-available",
        SceneKind::Update(UpdateScene::Available),
    ),
    (
        "window-update-restarts",
        SceneKind::Update(UpdateScene::Restarts),
    ),
    (
        "window-update-downloading",
        SceneKind::Update(UpdateScene::Downloading),
    ),
    (
        "window-update-failed",
        SceneKind::Update(UpdateScene::Failed),
    ),
    ("window-titlebar", SceneKind::TitleBar(TitleScene::Windows)),
    (
        "window-titlebar-narrow",
        SceneKind::TitleBar(TitleScene::Narrow),
    ),
    (
        "window-titlebar-macos",
        SceneKind::TitleBar(TitleScene::Macos),
    ),
    (
        "window-titlebar-hover",
        SceneKind::TitleBar(TitleScene::Hover),
    ),
    ("window-settings-updates", SceneKind::SettingsUpdates),
    ("window-workspace", SceneKind::Workspace),
    ("window-workspace-cards", SceneKind::WorkspaceCards),
    ("window-workspace-error", SceneKind::WorkspaceError),
    ("window-settings", SceneKind::Settings),
    ("window-settings-narrow", SceneKind::SettingsNarrow),
    ("window-settings-drag", SceneKind::SettingsDrag),
    ("window-settings-select", SceneKind::SettingsSelect),
    ("window-settings-general", SceneKind::SettingsGeneral),
    ("window-ended", SceneKind::Ended),
    ("window-main-stack", SceneKind::MainStack),
    ("window-settings-disabled", SceneKind::SettingsDisabled),
    ("window-settings-focus", SceneKind::SettingsFocus),
    (
        "window-settings-delete-workspace",
        SceneKind::SettingsDelete,
    ),
];

/// Scale and file-name suffix of each rendering of a scene.
const SCALES: [(f32, &str); 2] = [(1.0, ""), (1.5, "@1.5")];

fn render_all(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let theme = Theme::menel();

    for &(name, kind) in SCENES {
        for (scale, suffix) in SCALES {
            let height = if kind == SceneKind::Catalogue {
                CATALOGUE_HEIGHT
            } else {
                HEIGHT
            };
            let width = match kind {
                SceneKind::TitleBar(t) => t.width(),
                _ => WIDTH,
            };
            let (w_px, h_px) = ((width * scale) as u32, (height * scale) as u32);
            let (w, h) = (w_px as f32, h_px as f32);
            let mut r = OffscreenRenderer::new(w_px, h_px).map_err(|e| match e {
                RenderError::NoAdapter(m) => format!("no GPU adapter ({m})"),
                e => e.to_string(),
            })?;
            // The cell size comes from the renderer, so the scene is built after it exists.
            let cfg = ViewConfig {
                scale,
                term_font_px: FONT_PX * scale,
                cell: r.cell_size(FONT_PX * scale),
                title_bar: match kind {
                    SceneKind::TitleBar(t) => t.title_bar(),
                    _ => TitleBarView::NATIVE,
                },
                sidebar_compact: matches!(kind, SceneKind::Compact),
            };
            let vm = match kind {
                SceneKind::Grid => Some(grid_scene(&cfg, w, h, &theme)),
                SceneKind::Compact => {
                    let mut vm = grid_scene(&cfg, w, h, &theme);
                    vm.banner = Some("Session lost (WSL stopped or the host restarted)".into());
                    Some(vm)
                }
                SceneKind::ShellMenu => {
                    let mut vm = grid_scene(&cfg, w, h, &theme);
                    vm.shell_menu = Some(shell_menu());
                    Some(vm)
                }
                SceneKind::FocusPalette => Some(focus_palette_scene(&cfg, w, h, &theme)),
                SceneKind::Switcher => Some(switcher_scene(&cfg, w, h, &theme, false)),
                SceneKind::SwitcherError => Some(switcher_scene(&cfg, w, h, &theme, true)),
                SceneKind::Folder => Some(folder_scene(&cfg, w, h, &theme, false)),
                SceneKind::FolderError => Some(folder_scene(&cfg, w, h, &theme, true)),
                SceneKind::Empty => Some(empty_scene()),
                SceneKind::Update(which) => Some(update_scene(&cfg, w, h, &theme, which)),
                SceneKind::SettingsUpdates => Some(settings_updates_scene(&cfg, w, h, &theme)),
                SceneKind::Ended => Some(ended_scene(&cfg, w, h, &theme)),
                SceneKind::MainStack => Some(main_stack_scene(&cfg, w, h, &theme)),
                SceneKind::SettingsDisabled => Some(settings_checking_scene(&cfg, w, h, &theme)),
                SceneKind::SettingsFocus => Some(settings_focus_scene(&cfg, w, h, &theme)),
                SceneKind::SettingsDelete => Some(settings_delete_scene(&cfg, w, h, &theme)),
                SceneKind::Workspace => {
                    Some(workspace_scene(&cfg, w, h, &theme, Workspace::Session))
                }
                SceneKind::WorkspaceCards => {
                    Some(workspace_scene(&cfg, w, h, &theme, Workspace::Cards))
                }
                SceneKind::WorkspaceError => {
                    Some(workspace_scene(&cfg, w, h, &theme, Workspace::Error))
                }
                SceneKind::Settings => {
                    Some(settings_workspaces_scene(&cfg, w, h, &theme, true, None))
                }
                SceneKind::SettingsNarrow => {
                    Some(settings_workspaces_scene(&cfg, w, h, &theme, false, None))
                }
                SceneKind::SettingsSelect => Some(settings_select_scene(&cfg, w, h, &theme)),
                SceneKind::SettingsDrag => {
                    let drag = TreeDrag {
                        session: 2,
                        target: Some((0, TreeZone::Into)),
                    };
                    Some(settings_workspaces_scene(
                        &cfg,
                        w,
                        h,
                        &theme,
                        true,
                        Some(drag),
                    ))
                }
                SceneKind::SettingsGeneral => Some(settings_general_scene(&cfg, w, h, &theme)),
                SceneKind::TitleBar(t) => {
                    Some(title_bar_scene(&cfg, w, h, &theme, t.right_panel()))
                }
                SceneKind::Catalogue => None,
            };
            let mut measure = |t: &str, s, role, wt, tr| r.measure(t, s, role, wt, tr);
            let mut vm = vm;
            if let Some(vm) = vm.as_mut() {
                settle_form(vm, w, h, &cfg, &mut measure);
            }
            let frame = match &vm {
                Some(vm) => view::build(vm, w, h, &cfg, &mut measure).0,
                None => view::build_catalogue(w, h, scale, &mut measure),
            };
            let rgba = r.render_to_rgba(&frame).map_err(|e| e.to_string())?;
            let png = icons::encode_png(&rgba, w_px, h_px)?;
            let path: PathBuf = dir.join(format!("{name}{suffix}.png"));
            std::fs::write(&path, png)
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            println!("{}", path.display());
        }
    }
    Ok(())
}

fn sample_output(screen: Screen) -> &'static str {
    match screen {
        Screen::Prompt => concat!(
            "\x1b[32mdev@box\x1b[0m:\x1b[34m~/src/app\x1b[0m$ git status -sb\r\n",
            "## feature/login...origin/feature/login\r\n",
            " \x1b[31mM\x1b[0m src/auth.rs\r\n",
            "\x1b[31m??\x1b[0m notes.txt\r\n",
            "\x1b[32mdev@box\x1b[0m:\x1b[34m~/src/app\x1b[0m$ ls --color\r\n",
            "\x1b[34mdocs\x1b[0m  \x1b[34msrc\x1b[0m  Cargo.toml  \x1b[32mrun.sh\x1b[0m  README.md\r\n",
            "\x1b[32mdev@box\x1b[0m:\x1b[34m~/src/app\x1b[0m$ ",
        ),
        Screen::CargoTest => concat!(
            "\x1b[32mdev@box\x1b[0m:\x1b[34m~/src/app\x1b[0m$ cargo test\r\n",
            "\x1b[1m\x1b[32m   Compiling\x1b[0m app v0.3.1 (~/src/app)\r\n",
            "\x1b[1m\x1b[32m    Finished\x1b[0m `test` profile in 4.21s\r\n",
            "\x1b[1m\x1b[32m     Running\x1b[0m unittests src/lib.rs\r\n",
            "\r\n",
            "running 5 tests\r\n",
            "test auth::tests::login_ok ... \x1b[32mok\x1b[0m\r\n",
            "test auth::tests::token_expired ... \x1b[32mok\x1b[0m\r\n",
            "test cache::tests::evicts_oldest ... \x1b[32mok\x1b[0m\r\n",
            "test cache::tests::miss_returns_none ... \x1b[32mok\x1b[0m\r\n",
            "test parser::tests::rejects_empty ... \x1b[31mFAILED\x1b[0m\r\n",
            "\r\n",
            "test result: \x1b[31mFAILED\x1b[0m. 4 passed; 1 failed; 0 ignored\r\n",
        ),
        Screen::Approval => concat!(
            "\x1b[1m> Add input validation to the parser\x1b[0m\r\n",
            "\r\n",
            "\x1b[2mReading src/parser.rs, src/lib.rs\x1b[0m\r\n",
            "\x1b[33m*\x1b[0m I will run the test suite to confirm the fix.\r\n",
            "\r\n",
            "\x1b[33mDo you want to run this command?\x1b[0m\r\n",
            "  cargo test --lib parser\r\n",
            "\r\n",
            "  \x1b[36m> 1. Yes\x1b[0m\r\n",
            "    2. Yes, and do not ask again for cargo test\r\n",
            "    3. No, tell the agent what to do differently\r\n",
        ),
        Screen::Colours => concat!(
            "\x1b[1mbold\x1b[0m \x1b[2mdim\x1b[0m \x1b[3mitalic\x1b[0m \x1b[4munderline\x1b[0m \x1b[7mreverse\x1b[0m\r\n",
            "\x1b[30;40m 0 \x1b[31;41m 1 \x1b[32;42m 2 \x1b[33;43m 3 \x1b[34;44m 4 \x1b[35;45m 5 \x1b[36;46m 6 \x1b[37;47m 7 \x1b[0m\r\n",
            "\x1b[90;100m 8 \x1b[91;101m 9 \x1b[92;102m A \x1b[93;103m B \x1b[94;104m C \x1b[95;105m D \x1b[96;106m E \x1b[97;107m F \x1b[0m\r\n",
            "\x1b[38;2;227;181;91mtruecolor amber\x1b[0m \x1b[38;5;141m256-colour violet\x1b[0m\r\n",
        ),
    }
}

fn pane_grid(screen: Screen, size: (u16, u16), theme: &Theme) -> Arc<GridSnapshot> {
    let mut engine = AlacrittyEngine::new(size.0, size.1);
    engine.feed(sample_output(screen).as_bytes());
    Arc::new(engine.grid(theme))
}

/// Cell counts of each pane's content rect, from the real layout.
fn pane_sizes(
    cfg: &ViewConfig,
    (width, height): (f32, f32),
    tree: &Node,
    right_panel: bool,
) -> Vec<(u16, u16)> {
    pane_rects(width, height, Some(tree), right_panel, cfg)
        .iter()
        .map(|r| {
            (
                (r.w / cfg.cell.0).floor().max(1.0) as u16,
                (r.h / cfg.cell.1).floor().max(1.0) as u16,
            )
        })
        .collect()
}

fn session(id: u64, group: &str, name: &str, kind: &str, dot: Dot, status: &str) -> SessionRow {
    SessionRow {
        status: status.into(),
        cpu_history: Vec::new(),
        id: SessionId(id),
        group: group.into(),
        depth: 0,
        parent: None,
        name: name.into(),
        kind_label: kind.into(),
        dot,
        agent: None,
        cpu_pct: None,
        rss_bytes: None,
        focused: false,
        visible: false,
        attention: 0,
        bell: false,
    }
}

fn with_agent(mut s: SessionRow, kind: &str) -> SessionRow {
    s.agent = Some(kind.into());
    s
}

/// Fills the usage and a deterministic, uneven history that ends on `cpu`.
fn with_usage(mut s: SessionRow, cpu: f32, mib: u64) -> SessionRow {
    let seed = s.id.0 as usize;
    let mut history: Vec<f32> = (0..CPU_HISTORY)
        .map(|i| cpu * (0.3 + 0.7 * ((i * 5 + seed * 3) % 9) as f32 / 8.0))
        .collect();
    history[CPU_HISTORY - 1] = cpu;
    s.cpu_history = history;
    s.cpu_pct = Some(cpu);
    s.rss_bytes = Some(mib << 20);
    s
}

fn attention(
    id: u64,
    session: u64,
    kind: AttentionKind,
    title: &str,
    text: &str,
    age: &str,
) -> AttentionRow {
    AttentionRow {
        id: AttentionId(id),
        session: SessionId(session),
        kind,
        title: title.into(),
        text: text.into(),
        age: age.into(),
    }
}

/// Cores of the machine the scenes pretend to run on.
const CORES: f32 = 16.0;

fn resource(label: &str, cpu_pct: f32, mib: u64) -> ResourceRow {
    ResourceRow {
        cpu_share: cpu_pct / (100.0 * CORES),
        label: label.into(),
        cpu_pct,
        rss_bytes: mib << 20,
    }
}

fn base_vm() -> ViewModel {
    ViewModel {
        overhead: None,
        title: String::new(),
        host: HostStatus::Connected,
        layout: None,
        tab_bar: None,
        sessions: Vec::new(),
        projects: Vec::new(),
        panes: Vec::new(),
        attention: Vec::new(),
        resources: Vec::new(),
        total: resource("Total", 0.0, 0),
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

/// Sample projects and their colours, in sidebar order; `web-shop` is shown collapsed.
const PROJECTS: [(&str, ProjectColor, bool); 3] = [
    ("acl-financiero", ProjectColor::Periwinkle, false),
    ("menel", ProjectColor::Lime, false),
    ("web-shop", ProjectColor::Orchid, true),
];

/// Sessions in sidebar order: projects by name, the ungrouped one last, sub-agents under their
/// parent tab.
fn sessions() -> Vec<SessionRow> {
    let child = |mut s: SessionRow, parent: u64| {
        s.depth = 1;
        s.parent = Some(SessionId(parent));
        s
    };
    let mut s = vec![
        with_usage(
            with_agent(
                session(
                    1,
                    "acl-financiero",
                    "main",
                    "native",
                    Dot::Working,
                    "Working",
                ),
                "claude",
            ),
            38.5,
            612,
        ),
        child(
            with_usage(
                with_agent(
                    session(
                        2,
                        "acl-financiero",
                        "sub-api",
                        "wsl:Ubuntu",
                        Dot::Waiting,
                        "Waiting",
                    ),
                    "claude",
                ),
                4.2,
                340,
            ),
            1,
        ),
        child(
            with_usage(
                session(
                    3,
                    "acl-financiero",
                    "sub-tests",
                    "native",
                    Dot::Failed,
                    "Exited 1",
                ),
                0.0,
                48,
            ),
            1,
        ),
        session(10, "acl-financiero", "docs", "native", Dot::Shell, "Shell"),
        session(11, "acl-financiero", "release", "native", Dot::Done, "Done"),
        with_usage(
            session(4, "menel", "notes", "native", Dot::Shell, "Shell"),
            0.3,
            22,
        ),
        with_usage(
            with_agent(
                session(5, "menel", "deploy", "wsl:Ubuntu", Dot::Idle, "Idle"),
                "codex",
            ),
            1.1,
            180,
        ),
        session(6, "web-shop", "storefront", "native", Dot::Done, "Done"),
        session(7, "web-shop", "checkout", "native", Dot::Working, "Working"),
        session(8, "web-shop", "cart", "native", Dot::Waiting, "Waiting"),
        session(9, "", "old-shell", "native", Dot::Ended, "Exited"),
    ];
    s[0].focused = true;
    s[1].attention = 2;
    s[2].bell = true;
    s
}

/// The sidebar blocks of `rows`, like `State` builds them.
fn projects(rows: &[SessionRow]) -> Vec<ProjectView> {
    let mut names: Vec<&str> = rows.iter().map(|s| s.group.as_str()).collect();
    names.dedup();
    names
        .into_iter()
        .map(|name| {
            let tabs: Vec<&SessionRow> = rows.iter().filter(|s| s.group == name).collect();
            let sample = PROJECTS.iter().find(|(n, ..)| *n == name);
            let summary = [
                Dot::Working,
                Dot::Waiting,
                Dot::Failed,
                Dot::Done,
                Dot::Idle,
                Dot::Starting,
            ]
            .into_iter()
            .filter_map(|d| {
                let n = tabs.iter().filter(|s| s.dot == d).count();
                (n > 0).then_some((d, n))
            })
            .collect();
            ProjectView {
                name: name.into(),
                monogram: monogram(name),
                color: sample.map(|(_, c, _)| *c),
                collapsed: sample.is_some_and(|(_, _, collapsed)| *collapsed),
                tabs: tabs.len(),
                summary,
                active: tabs.iter().any(|s| s.focused),
                branch: tabs
                    .first()
                    .filter(|_| !name.is_empty())
                    .and_then(|s| gallery_git(s.id.0)),
                branch_session: tabs.first().map(|s| s.id),
                declared: name == "acl-financiero",
            }
        })
        .collect()
}

/// The tab bar of project `name`: the tabs of its sessions, those without a pane hidden.
fn tab_bar(name: &str, rows: &[SessionRow]) -> TabBarView {
    let sample = PROJECTS.iter().find(|(n, ..)| *n == name);
    TabBarView {
        project: name.into(),
        monogram: monogram(name),
        color: sample.map(|(_, c, _)| *c),
        tabs: rows
            .iter()
            .filter(|s| s.group == name)
            .map(|s| TabView {
                id: s.id,
                name: s.name.clone(),
                dot: s.dot,
                depth: s.depth,
                hidden: !s.visible,
                focused: s.focused,
            })
            .collect(),
        preset: Preset::Grid,
        custom: false,
    }
}

/// Window title of the first sample session, as Claude Code sets one.
fn gallery_program_title(id: u64) -> Option<String> {
    (id == 1).then(|| "✳ Review the PTY fix".into())
}

/// Folders for the sample sessions; the others show the kind label.
fn gallery_folder(id: u64) -> Option<String> {
    match id {
        1 => Some("~/menel".into()),
        2 => Some("~/api".into()),
        3 => Some(r"…\shop\web\dist".into()),
        10 => Some("~/menel/docs".into()),
        _ => None,
    }
}

/// Git state of the sample sessions: a dirty branch ahead of its upstream, a clean feature
/// branch, a detached HEAD, and one folder outside any repository (no chip).
fn gallery_git(id: u64) -> Option<GitChip> {
    let chip = |label: &str, changed, ahead| GitChip {
        label: label.into(),
        changed,
        ahead,
        behind: 0,
    };
    match id {
        1 => Some(chip("develop", 3, 1)),
        2 => Some(chip("feature/api", 0, 0)),
        10 => Some(chip("a1b2c3d", 0, 0)),
        _ => None,
    }
}

fn pane(row: &SessionRow, grid: Arc<GridSnapshot>, focused: bool) -> PaneView {
    let project = PROJECTS
        .iter()
        .find(|(n, ..)| *n == row.group)
        .map(|(n, c, _)| ((*n).to_owned(), *c));
    PaneView {
        project,
        session: row.id,
        title: session_label(&row.group, &row.name),
        program_title: gallery_program_title(row.id.0),
        dot: row.dot,
        status: row.status.clone(),
        kind_label: row.kind_label.clone(),
        agent: row.agent.clone(),
        folder: gallery_folder(row.id.0),
        cpu_pct: row.cpu_pct,
        rss_bytes: row.rss_bytes,
        grid: Some(grid),
        note: String::new(),
        focused,
        flash: false,
        git: gallery_git(row.id.0),
    }
}

fn grid_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    grid_scene_with(cfg, width, height, theme, true)
}

/// The grid scene with the right panel shown or hidden; the pane grids follow the layout.
fn grid_scene_with(
    cfg: &ViewConfig,
    width: f32,
    height: f32,
    theme: &Theme,
    right_panel: bool,
) -> ViewModel {
    let mut sessions = sessions();
    // The four visible tabs of `acl-financiero`; its fifth tab, `release`, is hidden.
    let shown = [
        (0, Screen::Approval),
        (1, Screen::CargoTest),
        (2, Screen::Prompt),
        (3, Screen::Colours),
    ];
    let ids: Vec<SessionId> = shown.iter().map(|&(i, _)| sessions[i].id).collect();
    let tree = layout::build(Preset::Grid, &ids, None, ids.len());
    let sizes = pane_sizes(
        cfg,
        (width, height),
        tree.as_ref().expect("four panes"),
        right_panel,
    );
    let panes = shown
        .iter()
        .zip(sizes)
        .map(|(&(i, screen), size)| {
            sessions[i].visible = true;
            pane(&sessions[i], pane_grid(screen, size, theme), i == 0)
        })
        .collect();
    let wait = AttentionKind::WaitingForInput;
    ViewModel {
        overhead: Some(resource("MENEL", 0.6, 71)),
        title: "web-shop".into(),
        layout: tree,
        tab_bar: Some(tab_bar("acl-financiero", &sessions)),
        projects: projects(&sessions),
        sessions,
        panes,
        attention: vec![
            attention(
                1,
                2,
                wait,
                "sub-api",
                "Waiting for approval to run a command",
                "42s",
            ),
            attention(
                2,
                3,
                AttentionKind::Failed,
                "sub-tests",
                "Exited with code 1",
                "3m",
            ),
        ],
        resources: vec![
            resource("main", 38.5, 612),
            resource("sub-api", 4.2, 340),
            resource("deploy", 1.1, 180),
        ],
        total: resource("Total", 44.1, 1202),
        show_right_panel: right_panel,
        ..base_vm()
    }
}

/// Main + stack with the focus on `docs`, which has `release` under it: the second tree of
/// `acl-financiero` fills the area and the `main` tree is hidden (ADR-0022).
fn main_stack_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    let mut sessions = sessions();
    let at = |rows: &[SessionRow], id: u64| {
        rows.iter()
            .position(|s| s.id == SessionId(id))
            .expect("sample session")
    };
    let (docs, release) = (at(&sessions, 10), at(&sessions, 11));
    sessions[release].parent = Some(SessionId(10));
    sessions[release].depth = 1;
    for s in &mut sessions {
        s.focused = s.id == SessionId(10);
    }
    let shown = [(docs, Screen::Colours), (release, Screen::Prompt)];
    let ids: Vec<SessionId> = shown.iter().map(|&(i, _)| sessions[i].id).collect();
    let tree = layout::build(Preset::MainStack, &ids, Some(SessionId(10)), ids.len());
    let sizes = pane_sizes(
        cfg,
        (width, height),
        tree.as_ref().expect("two panes"),
        true,
    );
    let panes = shown
        .iter()
        .zip(sizes)
        .map(|(&(i, screen), size)| {
            sessions[i].visible = true;
            pane(&sessions[i], pane_grid(screen, size, theme), i == docs)
        })
        .collect();
    let mut bar = tab_bar("acl-financiero", &sessions);
    bar.preset = Preset::MainStack;
    ViewModel {
        layout: tree,
        tab_bar: Some(bar),
        projects: projects(&sessions),
        sessions,
        panes,
        ..grid_scene(cfg, width, height, theme)
    }
}

/// The grid scene for the integrated title bar scenes.
fn title_bar_scene(
    cfg: &ViewConfig,
    width: f32,
    height: f32,
    theme: &Theme,
    right_panel: bool,
) -> ViewModel {
    grid_scene_with(cfg, width, height, theme, right_panel)
}

/// Names of the sessions the update popover lists.
const SESSION_NAMES: [&str; 6] = ["main", "sub-api", "deploy", "web-shop", "worker", "docs"];

fn update_view_of(which: UpdateScene) -> UpdateView {
    let (version, restarts_host) = match which {
        UpdateScene::Restarts => ("0.3.0", true),
        _ => ("0.2.3", false),
    };
    let state = match which {
        UpdateScene::Available | UpdateScene::Restarts => UpdateState::Available {
            version: version.into(),
            restarts_host,
        },
        UpdateScene::Downloading => UpdateState::Downloading {
            version: version.into(),
            fraction: 0.61,
        },
        UpdateScene::Failed => UpdateState::Failed {
            version: version.into(),
            message: "The download was interrupted: cannot reach GitHub".into(),
        },
    };
    let sessions = match which {
        UpdateScene::Restarts => SESSION_NAMES.iter().map(|s| (*s).to_owned()).collect(),
        _ => SESSION_NAMES[..3].iter().map(|s| (*s).to_owned()).collect(),
    };
    UpdateView {
        current: "0.2.2".into(),
        state,
        popover: !matches!(which, UpdateScene::Downloading),
        release: Some(ReleaseInfo {
            summary: vec![
                "Settings is now a tab, with Workspaces, Updates and General.".into(),
                "Updates show as a chip in the command line.".into(),
                "Fewer redraws while agents stream output.".into(),
            ],
            size: 18 * 1024 * 1024,
        }),
        on_close: false,
        sessions,
        installed: None,
    }
}

fn update_scene(
    cfg: &ViewConfig,
    width: f32,
    height: f32,
    theme: &Theme,
    which: UpdateScene,
) -> ViewModel {
    ViewModel {
        update: update_view_of(which),
        ..grid_scene(cfg, width, height, theme)
    }
}

/// Settings › Updates with a release that keeps the sessions running.
fn settings_updates_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    updates_scene(cfg, width, height, theme, true)
}

/// Settings › Updates while a check runs: *Check now* is disabled.
fn settings_checking_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    updates_scene(cfg, width, height, theme, false)
}

fn updates_scene(
    cfg: &ViewConfig,
    width: f32,
    height: f32,
    theme: &Theme,
    check_enabled: bool,
) -> ViewModel {
    let mut update = update_view_of(UpdateScene::Available);
    update.popover = false;
    let mut settings = settings_of(
        SettingsSection::Updates,
        WorkspacesView {
            rows: Vec::new(),
            open: None,
            scroll: 0,
            editor: None,
            toml: TomlPanel {
                file: String::new(),
                text: String::new(),
                scroll: 0,
                mark: None,
                error_line: None,
                stale: false,
            },
        },
    );
    settings.updates = UpdatesView {
        update: update.clone(),
        checked_minutes: Some(3),
        check_enabled,
        focus: Some(UpdatesFocus::UpdateNow),
        error: None,
    };
    let mut vm = settings_scene(cfg, width, height, theme, false, settings);
    vm.update = update;
    vm
}

fn choice(label: &str) -> ChoiceView {
    ChoiceView {
        label: label.into(),
        other: None,
        error: false,
    }
}

const ACL_TOML: &str = r#"[workspace]
name = "acl-financiero"
color = "violet"
root = 'C:\kaelence\acl-financiero'

[defaults]
shell = "powershell"

[[session]]
name = "main"
shell = "wsl:Ubuntu"
agent = "claude"

[[session]]
name = "sub-api"
parent = "main"
shell = "wsl:Ubuntu"
cwd = "src/api"
command = ["cargo", "watch", "-x", "test"]
env = { RUST_LOG = "info" }

[[session]]
name = "shell"
"#;

const ECHO_TOML: &str = r#"# echo: the agents of the claudia project
[workspace]
name = "echo"
color = "lilac"
root = "~/work/echo"

[defaults]
shell = "wsl:Ubuntu"

[[session]]
name = "tyt"
agent = "claude"

[[session]]
name = "api-financiero"
parent = "tyt"
cwd = "services/api-financiero"
command = ["cargo", "watch", "-x", "test"]
env = { RUST_LOG = "info" }

[[session]]
name = "worker-claudia"
parent = "tyt"
command = ["npm", "run", "worker"]
"#;

fn item(name: &str, depth: u8, running: bool) -> SessionItem {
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

fn ws_row(name: &str, color: ProjectColor, running: usize) -> WorkspaceRow {
    WorkspaceRow {
        name: name.into(),
        color,
        running,
    }
}

/// The grid with the Settings tab focused over it; the right panel is hidden when `wide`, which
/// leaves the three columns their full width.
fn settings_scene(
    cfg: &ViewConfig,
    width: f32,
    height: f32,
    theme: &Theme,
    wide: bool,
    settings: SettingsView,
) -> ViewModel {
    let mut vm = ViewModel {
        settings: Some(settings),
        ..grid_scene(cfg, width, height, theme)
    };
    vm.show_right_panel = !wide;
    if let Some(bar) = vm.tab_bar.as_mut() {
        for tab in &mut bar.tabs {
            tab.focused = false;
        }
    }
    vm
}

fn settings_of(section: SettingsSection, workspaces: WorkspacesView) -> SettingsView {
    SettingsView {
        focused: true,
        section,
        update_available: true,
        discard: false,
        delete: None,
        workspaces,
        updates: UpdatesView::default(),
        general: GeneralState::Failed("Loading…".into()),
        centre_toml: false,
        drag: None,
    }
}

/// A session card of the gallery's mixed workspace.
fn card(name: &str, depth: u8, running: bool, shell: &str, folder: &str, dir: &str) -> SessionItem {
    SessionItem {
        shell: choice(shell),
        folder: folder.into(),
        opens: OpensIn {
            text: format!("Opens in {dir}"),
            bad: false,
        },
        ..item(name, depth, running)
    }
}

/// What a `window-workspace*` scene shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Workspace {
    /// The second session expanded.
    Session,
    /// The expanded session took the name of another, as the editor's check reports it.
    Error,
    /// The workspace's own row selected, and a shell that cannot start where the root is.
    Cards,
}

/// The Workspaces section on `acl-financiero`, a Windows root with WSL and PowerShell sessions.
fn workspace_scene(
    cfg: &ViewConfig,
    width: f32,
    height: f32,
    theme: &Theme,
    which: Workspace,
) -> ViewModel {
    const WSL_ROOT: &str = "/mnt/c/kaelence/acl-financiero";
    let mut sessions = vec![
        card("main", 0, true, "wsl:Ubuntu", "", WSL_ROOT),
        card(
            "sub-api",
            1,
            true,
            "wsl:Ubuntu",
            "src/api",
            "/mnt/c/kaelence/acl-financiero/src/api",
        ),
        card(
            "shell",
            0,
            false,
            "Default",
            "",
            "C:\\kaelence\\acl-financiero",
        ),
    ];
    let mut detail = SessionForm {
        name: "sub-api".into(),
        name_error: false,
        parent: choice("main"),
        shell: choice("wsl:Ubuntu"),
        folder_hint: "Inherit from main".into(),
        folder: "src/api".into(),
        runs: "Command".into(),
        agent: None,
        command: Some("cargo watch -x test".into()),
        command_error: false,
        env: vec![("RUST_LOG".into(), "info".into())],
        can_move_up: true,
        can_move_down: true,
    };
    let mut root = "C:\\kaelence\\acl-financiero".to_owned();
    let mut mixed = "This workspace mixes systems. A Windows root works for both: WSL sees it \
                     under /mnt.";
    let unsaved = StatusLine {
        text: "Not saved".into(),
        kind: StatusKind::Unsaved,
    };
    let (focus, caret, status, note) = match which {
        Workspace::Error => {
            detail.name = "main".into();
            detail.name_error = true;
            sessions[0].error = true;
            sessions[1].error = true;
            sessions[1].name = "main".into();
            let status = StatusLine {
                text: "Fix the field in red to save.".into(),
                kind: StatusKind::Error,
            };
            (EditorField::SessionName, 4, status, "")
        }
        Workspace::Session => (
            EditorField::SessionFolder,
            7,
            unsaved,
            "Changes apply when the session restarts.",
        ),
        Workspace::Cards => {
            root = "\\\\wsl.localhost\\Ubuntu\\home\\dev\\acl-financiero".into();
            mixed = "This workspace mixes systems. The root is in WSL Ubuntu, so it is saved as \
                     \\\\wsl.localhost for the other shells to reach it.";
            for (s, dir) in sessions.iter_mut().zip([
                "/home/dev/acl-financiero",
                "/home/dev/acl-financiero/src/api",
            ]) {
                s.opens.text = format!("Opens in {dir}");
            }
            sessions[2].shell = choice("Command Prompt");
            sessions[2].opens = OpensIn {
                text: "Command Prompt cannot start in a WSL folder. Use PowerShell or a Windows \
                       folder."
                    .into(),
                bad: true,
            };
            (EditorField::SessionList, 0, unsaved, "")
        }
    };
    let header = which == Workspace::Cards;
    let error = which == Workspace::Error;
    let editor = EditorView {
        loading: None,
        name: "acl-financiero".into(),
        path: "C:\\kaelence\\acl-financiero\\menel.toml".into(),
        kept: "Kept, not editable here: worktree, budget".into(),
        focus,
        caret,
        project: ProjectForm {
            name: "acl-financiero".into(),
            name_error: false,
            colour: Some(ProjectColor::Violet),
            root,
            shell: choice("PowerShell"),
            mixed: Some(mixed.into()),
        },
        sessions,
        header,
        can_delete: true,
        selected: (!header).then_some(1),
        detail: (!header).then_some(detail),
        status,
        note: note.into(),
        restart_selected: false,
        restart_changed: 0,
        conflict: false,
        saving: false,
        toml: ACL_TOML.into(),
        toml_error_line: error.then_some(15),
        toml_stale: error,
        problem: error.then(|| FieldProblem {
            field: EditorField::SessionName,
            text: "Another session already has this name.".into(),
        }),
        dropdown: None,
    };
    let toml = TomlPanel {
        file: "menel.toml".into(),
        text: ACL_TOML.into(),
        scroll: 0,
        mark: (!header)
            .then(|| session_block_lines(ACL_TOML, "sub-api"))
            .flatten(),
        error_line: editor.toml_error_line,
        stale: editor.toml_stale,
    };
    let rows = vec![
        ws_row("acl-financiero", ProjectColor::Violet, 2),
        ws_row("menel", ProjectColor::Lime, 1),
        ws_row("web-shop", ProjectColor::Orchid, 0),
    ];
    let workspaces = WorkspacesView {
        rows,
        open: Some(0),
        scroll: 0,
        editor: Some(editor),
        toml,
    };
    settings_scene(
        cfg,
        width,
        height,
        theme,
        false,
        settings_of(SettingsSection::Workspaces, workspaces),
    )
}

/// Scrolls the form to what has the focus, as the app does before a frame.
fn settle_form(
    vm: &mut ViewModel,
    width: f32,
    height: f32,
    cfg: &ViewConfig,
    measure: &mut dyn FnMut(&str, f32, FontRole, FontWeight, f32) -> f32,
) {
    let show_right_panel = vm.show_right_panel;
    let Some(s) = vm.settings.as_mut() else {
        return;
    };
    if let Some(layout) =
        view::settings_form_layout(s, width, height, show_right_panel, cfg, measure)
    {
        s.workspaces.scroll = layout.reveal(s.workspaces.scroll);
    }
}

/// The workspace editor with the caret in the selected session's name, not on a button.
fn settings_focus_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    let mut vm = workspace_scene(cfg, width, height, theme, Workspace::Session);
    if let Some(e) = vm
        .settings
        .as_mut()
        .and_then(|s| s.workspaces.editor.as_mut())
    {
        e.focus = EditorField::SessionName;
        e.caret = 3;
    }
    vm
}

/// The grid with the focused session finished, as the app shows it: the pane note, and the
/// status line a key press into it raises.
fn ended_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    let mut vm = grid_scene(cfg, width, height, theme);
    let exited = SessionState::Exited(Some(1));
    for (id, state) in [(1, exited), (9, SessionState::Lost)] {
        let status = state::session_status(state);
        for s in vm.sessions.iter_mut().filter(|s| s.id == SessionId(id)) {
            s.dot = Dot::Ended;
            s.status = status.clone();
            s.cpu_pct = None;
            s.cpu_history.clear();
            s.agent = None;
        }
        for p in vm.panes.iter_mut().filter(|p| p.session == SessionId(id)) {
            p.dot = Dot::Ended;
            p.status = status.clone();
            p.agent = None;
            p.cpu_pct = None;
            p.grid = None;
            p.note = state::pane_note(state, true);
        }
    }
    vm.banner = state::ended_note(exited, true);
    vm
}

/// The Workspaces section on `echo`: a root session with two children, one of them selected, and
/// its block marked in the TOML.
fn settings_workspaces_scene(
    cfg: &ViewConfig,
    width: f32,
    height: f32,
    theme: &Theme,
    wide: bool,
    drag: Option<TreeDrag>,
) -> ViewModel {
    let settings = settings_workspaces(drag, None);
    settings_scene(cfg, width, height, theme, wide, settings)
}

/// The Workspaces section with the selected session's Shell list open on its value.
fn settings_select_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    let options = [
        "Inherit from tyt",
        "WSL (default: Ubuntu)",
        "wsl:Ubuntu",
        "wsl:Debian",
        "PowerShell 7 (pwsh)",
        "PowerShell",
        "Command Prompt",
        "Other…",
    ];
    let dropdown = DropdownView {
        options: options.iter().map(|o| (*o).to_owned()).collect(),
        highlighted: 2,
        current: 0,
    };
    let settings = settings_workspaces(None, Some(dropdown));
    settings_scene(cfg, width, height, theme, true, settings)
}

/// The workspace's own form with the confirmation of its deletion over it.
fn settings_delete_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    let mut settings = settings_workspaces(None, None);
    if let Some(e) = settings.workspaces.editor.as_mut() {
        e.header = true;
        e.selected = None;
        e.detail = None;
    }
    settings.delete = Some(DeleteView {
        name: "echo".into(),
        file_note: "MENEL forgets it. C:\\work\\echo\\menel.toml stays on disk.".into(),
        unsaved: true,
        delete_file: Some(false),
        stop_sessions: Some((2, true)),
    });
    settings_scene(cfg, width, height, theme, true, settings)
}

/// The Workspaces section on `echo`; `dropdown` opens the Shell list of the selected session.
fn settings_workspaces(drag: Option<TreeDrag>, dropdown: Option<DropdownView>) -> SettingsView {
    let detail = SessionForm {
        name: "api-financiero".into(),
        name_error: false,
        parent: choice("tyt"),
        shell: choice("Inherit from tyt"),
        folder_hint: "Inherit from tyt".into(),
        folder: "services/api-financiero".into(),
        runs: "Command".into(),
        agent: None,
        command: Some("cargo watch -x test".into()),
        command_error: false,
        env: vec![("RUST_LOG".into(), "info".into())],
        can_move_up: true,
        can_move_down: true,
    };
    let editor = EditorView {
        loading: None,
        name: "echo".into(),
        path: "C:\\Users\\claudia\\.menel\\workspaces\\echo.toml".into(),
        kept: String::new(),
        focus: if dropdown.is_some() {
            EditorField::SessionShell
        } else {
            EditorField::SessionFolder
        },
        caret: "services/api-financiero".len(),
        project: ProjectForm {
            name: "echo".into(),
            name_error: false,
            colour: Some(ProjectColor::Lilac),
            root: "~/work/echo".into(),
            shell: choice("wsl:Ubuntu"),
            mixed: None,
        },
        sessions: vec![
            item("tyt", 0, true),
            SessionItem {
                folder: "services/api-financiero".into(),
                opens: OpensIn {
                    text: "Opens in /home/dev/echo/services/api-financiero".into(),
                    bad: false,
                },
                ..item("api-financiero", 1, true)
            },
            item("worker-claudia", 1, false),
        ],
        header: false,
        can_delete: true,
        selected: Some(1),
        detail: Some(detail),
        status: StatusLine {
            text: "Saved".into(),
            kind: StatusKind::Saved,
        },
        note: "1 running session keeps its old settings until restarted.".into(),
        restart_selected: true,
        restart_changed: 1,
        conflict: false,
        saving: false,
        toml: ECHO_TOML.into(),
        toml_error_line: None,
        toml_stale: false,
        problem: None,
        dropdown,
    };
    let workspaces = WorkspacesView {
        rows: vec![
            ws_row("echo", ProjectColor::Lilac, 2),
            ws_row("acl-financiero", ProjectColor::Violet, 0),
            ws_row("menel", ProjectColor::Lime, 1),
            ws_row("web-shop", ProjectColor::Orchid, 0),
        ],
        open: Some(0),
        scroll: 0,
        toml: TomlPanel {
            file: "echo.toml".into(),
            text: ECHO_TOML.into(),
            scroll: 0,
            mark: session_block_lines(ECHO_TOML, "api-financiero"),
            error_line: None,
            stale: false,
        },
        editor: Some(editor),
    };
    let mut settings = settings_of(SettingsSection::Workspaces, workspaces);
    settings.drag = drag;
    settings
}

/// The General section with a font that waits for a restart and an unsaved change.
fn settings_general_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    let text = "# my settings\n[font]\nfamily = \"Cascadia Mono\"\nsize = 15\n\n[paste]\nwarn_multiline = true\n\n[selection]\ncopy_on_select = false\n";
    let general = GeneralView {
        path: "C:\\Users\\claudia\\AppData\\Roaming\\menel\\config.toml".into(),
        focus: GeneralField::CopyOnSelect,
        caret: 0,
        font_family: "Cascadia Mono".into(),
        font_size: "15".into(),
        size_error: false,
        shell: choice("Default"),
        warn_multiline: true,
        copy_on_select: false,
        check_updates: true,
        editor_command: String::new(),
        editor_hint: "edit".into(),
        title_bar: ChoiceView {
            label: "Integrated".into(),
            other: None,
            error: false,
        },
        restart: RestartFields {
            font_family: true,
            font_size: true,
            shell: false,
            title_bar: false,
        },
        status: StatusLine {
            text: "Not saved".into(),
            kind: StatusKind::Unsaved,
        },
        conflict: false,
        toml: TomlPanel {
            file: "config.toml".into(),
            text: text.into(),
            scroll: 0,
            mark: None,
            error_line: None,
            stale: false,
        },
        dropdown: None,
    };
    let mut settings = settings_of(
        SettingsSection::General,
        WorkspacesView {
            rows: Vec::new(),
            open: None,
            scroll: 0,
            editor: None,
            toml: TomlPanel {
                file: String::new(),
                text: String::new(),
                scroll: 0,
                mark: None,
                error_line: None,
                stale: false,
            },
        },
    );
    settings.general = GeneralState::Ready(Box::new(general));
    settings_scene(cfg, width, height, theme, true, settings)
}

fn shell_menu() -> DropdownView {
    let options = [
        "WSL Ubuntu (default)",
        "WSL Ubuntu-26.04",
        "PowerShell",
        "PowerShell 7",
    ];
    DropdownView {
        options: options.map(str::to_owned).to_vec(),
        highlighted: 0,
        current: 0,
    }
}

fn focus_palette_scene(cfg: &ViewConfig, width: f32, height: f32, theme: &Theme) -> ViewModel {
    let mut sessions = sessions();
    sessions[0].visible = true;
    let row = sessions[0].clone();
    let tree = Node::Leaf(row.id);
    let size = pane_sizes(cfg, (width, height), &tree, false)[0];
    let item = |label: &str, hint: &str| PaletteItem {
        label: label.into(),
        hint: hint.into(),
    };
    ViewModel {
        overhead: Some(resource("MENEL", 0.6, 71)),
        title: "web-shop".into(),
        layout: Some(tree),
        projects: projects(&sessions),
        sessions,
        panes: vec![pane(&row, pane_grid(Screen::CargoTest, size, theme), true)],
        show_right_panel: false,
        banner: Some("Font \"Fira Code\" is not installed; using the built-in font".into()),
        palette: Some(PaletteView {
            prompt: "Commands".into(),
            query: "new".into(),
            placeholder: "Type a command".into(),
            items: vec![
                item("New session", ""),
                item("New tab here", "Ctrl+Shift+T"),
                item("New session in folder…", ""),
                item("New WSL session", "Ctrl+Shift+W"),
            ],
            selected: Some(0),
            switcher: None,
            folder: None,
        }),
        ..base_vm()
    }
}

/// The branch switcher of the first session, built by the switcher's own logic: the list of a
/// repository with a worktree and a remote branch, or, with `refused`, the refusal of a switch
/// over uncommitted changes.
fn switcher_scene(
    cfg: &ViewConfig,
    width: f32,
    height: f32,
    theme: &Theme,
    refused: bool,
) -> ViewModel {
    use crate::input::{Key, Mods};
    use crate::switcher::{Branches, Seed};
    use menel_ipc::msg::{GitBranch, GitError, GitErrorKind, GitWorktree, SessionKind};

    let mut sessions = sessions();
    sessions[0].visible = true;
    let row = sessions[0].clone();
    let tree = Node::Leaf(row.id);
    let size = pane_sizes(cfg, (width, height), &tree, false)[0];
    let branch = |name: &str, current, worktree: Option<&str>| GitBranch {
        name: name.into(),
        current,
        worktree: worktree.map(str::to_owned),
    };
    let worktree = |path: &str, branch: &str, main| GitWorktree {
        path: path.into(),
        branch: Some(branch.into()),
        head: "a1b2c3d".into(),
        main,
    };
    let seed = Seed {
        session: row.id,
        root: "/home/dev/src/web-shop".into(),
        chip: GitChip {
            label: "develop".into(),
            changed: 3,
            ahead: 1,
            behind: 0,
        },
        kind: SessionKind::Native,
        home: Some("/home/dev".into()),
    };
    let mut palette = Palette::switcher(seed);
    palette.set_branches(
        row.id,
        Branches {
            local: vec![
                branch("develop", true, Some("/home/dev/src/web-shop")),
                branch(
                    "feature/api",
                    false,
                    Some("/home/dev/src/web-shop.worktrees/feature-api"),
                ),
                branch("fix/login", false, None),
            ],
            remote: vec!["origin/develop".into(), "origin/release".into()],
            worktrees: vec![
                worktree("/home/dev/src/web-shop", "develop", true),
                worktree(
                    "/home/dev/src/web-shop.worktrees/feature-api",
                    "feature/api",
                    false,
                ),
            ],
        },
    );
    if refused {
        let none = Mods::default();
        palette.key(&Key::Down, none);
        palette.key(&Key::Enter, none);
        palette.git_done(
            row.id,
            &Err(GitError {
                kind: GitErrorKind::Uncommitted { changed: 3 },
                message: String::new(),
            }),
        );
    }
    ViewModel {
        overhead: Some(resource("MENEL", 0.6, 71)),
        title: "web-shop".into(),
        layout: Some(tree),
        projects: projects(&sessions),
        sessions,
        panes: vec![pane(&row, pane_grid(Screen::CargoTest, size, theme), true)],
        show_right_panel: false,
        palette: Some(palette.view()),
        ..base_vm()
    }
}

/// The folder picker over the same window as the switcher, from literal views: the browsing
/// state of a WSL system, or, with `refused`, a path the shell cannot open.
fn folder_scene(
    cfg: &ViewConfig,
    width: f32,
    height: f32,
    theme: &Theme,
    refused: bool,
) -> ViewModel {
    let mut sessions = sessions();
    sessions[0].visible = true;
    let row = sessions[0].clone();
    let tree = Node::Leaf(row.id);
    let size = pane_sizes(cfg, (width, height), &tree, false)[0];
    let strings = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let folder_row = |label: &str, detail: &str, kind| FolderRow {
        label: label.into(),
        detail: detail.into(),
        kind,
    };
    let places = strings(&["Home", "acl-financiero", "menel", "web-shop", "/", "C:"]);
    let folder = if refused {
        FolderView {
            query: "/home/dev/src".into(),
            systems: strings(&["PowerShell", "WSL Ubuntu", "WSL Debian"]),
            system: 0,
            fixed: None,
            crumbs: Vec::new(),
            places,
            rows: vec![folder_row(
                "Switch to WSL Ubuntu",
                "",
                FolderRowKind::Switch,
            )],
            selected: Some(0),
            note: Some(FolderNote {
                text: "Windows cannot open this folder: it is in WSL.".into(),
                error: true,
            }),
            target: String::new(),
            hint: String::new(),
            action: "Open session here".into(),
            can_use: false,
        }
    } else {
        FolderView {
            query: String::new(),
            systems: strings(&["PowerShell", "WSL Ubuntu", "WSL Debian"]),
            system: 1,
            fixed: None,
            crumbs: strings(&["/", "home", "dev", "src"]),
            places,
            rows: vec![
                folder_row("..", "", FolderRowKind::Up),
                folder_row("kaelence", "", FolderRowKind::Folder),
                folder_row("web-shop", "menel.toml", FolderRowKind::Folder),
            ],
            selected: Some(1),
            note: None,
            target: "/home/dev/src".into(),
            hint: "Enter opens · Ctrl+Enter chooses · Esc goes back".into(),
            action: "Open session here".into(),
            can_use: true,
        }
    };
    ViewModel {
        overhead: Some(resource("MENEL", 0.6, 71)),
        title: "web-shop".into(),
        layout: Some(tree),
        projects: projects(&sessions),
        sessions,
        panes: vec![pane(&row, pane_grid(Screen::CargoTest, size, theme), true)],
        show_right_panel: false,
        palette: Some(PaletteView {
            prompt: "Folder".into(),
            query: String::new(),
            placeholder: String::new(),
            items: Vec::new(),
            selected: None,
            switcher: None,
            folder: Some(folder),
        }),
        ..base_vm()
    }
}

fn empty_scene() -> ViewModel {
    ViewModel {
        title: String::new(),
        host: HostStatus::Connecting,
        ..base_vm()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(scale: f32) -> ViewConfig {
        ViewConfig {
            scale,
            term_font_px: FONT_PX * scale,
            cell: (8.0 * scale, 17.0 * scale),
            title_bar: TitleBarView::NATIVE,
            sidebar_compact: false,
        }
    }

    #[test]
    fn update_scenes_show_their_chip_state() {
        for (which, open) in [
            (UpdateScene::Available, true),
            (UpdateScene::Restarts, true),
            (UpdateScene::Downloading, false),
            (UpdateScene::Failed, true),
        ] {
            let vm = update_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel(), which);
            assert_eq!(vm.update.popover, open);
            assert_ne!(vm.update.state, UpdateState::Idle);
            assert_eq!(vm.panes.len(), 4);
        }
    }

    #[test]
    fn the_updates_scene_focuses_the_settings_tab_on_its_section() {
        let vm = settings_updates_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel());
        let st = vm.settings.expect("open");
        assert!(st.focused && st.section == SettingsSection::Updates);
        assert!(matches!(
            st.updates.update.state,
            UpdateState::Available { .. }
        ));
    }

    #[test]
    fn scene_names_are_unique_bare_base_names() {
        let mut seen = std::collections::HashSet::new();
        for (name, _) in SCENES {
            assert!(seen.insert(*name), "duplicate scene {name}");
            assert!(!name.ends_with(".png") && !name.contains('@'), "{name}");
        }
    }

    #[test]
    fn main_stack_scene_shows_only_the_focused_tree() {
        let vm = main_stack_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel());
        let shown: Vec<_> = vm.layout.as_ref().map(layout::leaves).unwrap_or_default();
        assert_eq!(shown, [SessionId(10), SessionId(11)]);
        let bar = vm.tab_bar.expect("tab bar");
        assert!(bar.tabs.iter().filter(|t| t.id.0 <= 3).all(|t| t.hidden));
    }

    #[test]
    fn ended_scene_finishes_the_focused_session() {
        let vm = ended_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel());
        let p = vm.panes.iter().find(|p| p.focused).expect("focused pane");
        assert!(p.grid.is_none() && p.note.starts_with("Session ended (exit code 1)"));
        assert!(vm.banner.is_some());
        assert_eq!(
            vm.sessions.iter().filter(|s| s.dot == Dot::Ended).count(),
            2
        );
    }

    #[test]
    fn grid_scene_has_four_panes_with_grids() {
        let vm = grid_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel());
        assert_eq!(vm.panes.len(), 4);
        assert!(vm.panes.iter().all(|p| p.grid.is_some()));
        assert_eq!(vm.sessions.len(), 11);
        let grouped = vm.sessions.iter().filter(|s| !s.group.is_empty());
        assert_eq!(grouped.count(), 10);
        assert_eq!(vm.sessions.iter().filter(|s| s.visible).count(), 4);
        assert_eq!(vm.attention.len(), 2);
        assert!(vm.show_right_panel && vm.banner.is_none());
        assert!(vm.sessions.iter().any(|s| s.bell));
        for dot in [Dot::Waiting, Dot::Failed, Dot::Ended, Dot::Shell] {
            assert!(vm.sessions.iter().any(|s| s.dot == dot), "{dot:?}");
        }
        assert_eq!(vm.title, "web-shop");
    }

    #[test]
    fn grid_scene_draws_coloured_projects_a_collapsed_one_and_sub_agents() {
        let vm = grid_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel());
        let names: Vec<&str> = vm.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["acl-financiero", "menel", "web-shop", ""]);
        assert!(vm.projects[..3].iter().all(|p| p.color.is_some()));
        assert!(vm.projects[3].color.is_none());
        let collapsed: Vec<&str> = vm
            .projects
            .iter()
            .filter(|p| p.collapsed)
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(collapsed, ["web-shop"]);
        assert_eq!(vm.projects[0].tabs, 5);
        assert_eq!(vm.projects[2].tabs, 3);
        assert!(vm.projects[0].active);
        let mut children = vm.sessions.iter().filter(|s| s.depth == 1);
        assert_eq!(children.clone().count(), 2);
        assert!(children.all(|s| s.parent == Some(SessionId(1))));
        let coloured = vm.panes.iter().filter(|p| p.project.is_some()).count();
        assert_eq!(coloured, 4);
    }

    #[test]
    fn grid_scene_has_the_tab_bar_of_the_shown_project() {
        let vm = grid_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel());
        let bar = vm.tab_bar.expect("tab bar");
        assert_eq!(bar.project, "acl-financiero");
        assert_eq!((bar.preset, bar.custom), (Preset::Grid, false));
        assert_eq!(bar.tabs.len(), 5);
        assert_eq!(bar.tabs.iter().filter(|t| t.hidden).count(), 1);
        assert_eq!(bar.tabs.iter().filter(|t| t.depth > 0).count(), 2);
        assert_eq!(bar.tabs.iter().filter(|t| t.focused).count(), 1);
        for t in bar.tabs.iter().filter(|t| !t.hidden) {
            assert!(vm.panes.iter().any(|p| p.session == t.id));
        }
    }

    #[test]
    fn scenes_carry_status_agents_history_and_overhead() {
        let vm = grid_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel());
        let row = |name: &str| vm.sessions.iter().find(|s| s.name == name).unwrap();
        assert_eq!(row("main").status, "Working");
        assert_eq!(row("sub-tests").status, "Exited 1");
        assert_eq!(row("main").agent.as_deref(), Some("claude"));
        assert_eq!(row("deploy").agent.as_deref(), Some("codex"));
        assert!(row("notes").agent.is_none());
        for s in vm.sessions.iter().filter(|s| s.cpu_pct.is_some()) {
            assert_eq!(s.cpu_history.len(), CPU_HISTORY, "{}", s.name);
            assert_eq!(s.cpu_history.last().copied(), s.cpu_pct);
        }
        let api = &row("main").cpu_history;
        assert!(api.iter().any(|v| (*v - api[0]).abs() > 0.1), "varied");
        for p in &vm.panes {
            let r = vm.sessions.iter().find(|s| s.id == p.session).unwrap();
            assert_eq!((&p.status, &p.agent), (&r.status, &r.agent));
            assert!(!p.kind_label.is_empty());
        }
        let o = vm.overhead.as_ref().unwrap();
        assert_eq!(o.label, "MENEL");
        assert!((o.cpu_share - 0.6 / 1600.0).abs() < 1e-6);
        assert!((vm.resources[0].cpu_share - 38.5 / 1600.0).abs() < 1e-6);
    }

    #[test]
    fn pane_grids_match_the_pane_size() {
        let c = cfg(1.5);
        let (w, h) = (WIDTH * 1.5, HEIGHT * 1.5);
        let vm = grid_scene(&c, w, h, &Theme::menel());
        let rects = pane_rects(w, h, vm.layout.as_ref(), true, &c);
        for (p, r) in vm.panes.iter().zip(rects) {
            let g = p.grid.as_ref().unwrap();
            assert_eq!(f32::from(g.cols), (r.w / c.cell.0).floor());
            assert_eq!(f32::from(g.rows), (r.h / c.cell.1).floor());
        }
    }

    #[test]
    fn workspace_scenes_show_the_settings_tab_and_its_error() {
        let scene = |which| workspace_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel(), which);
        let ok = scene(Workspace::Session);
        let st = ok.settings.expect("the Settings tab is open");
        assert!(st.focused && st.section == SettingsSection::Workspaces);
        let e = st.workspaces.editor.expect("a workspace is open");
        assert_eq!(e.name, "acl-financiero");
        assert_eq!(e.project.colour, Some(ProjectColor::Violet));
        assert_eq!(e.project.shell.label, "PowerShell");
        assert!(e.project.mixed.is_some());
        let names: Vec<_> = e.sessions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["main", "sub-api", "shell"]);
        assert!(e.sessions[0].running && !e.sessions[2].running);
        assert!(e.kept.starts_with("Kept, not editable here"));
        assert!(
            !ok.panes.is_empty(),
            "the terminals keep their panes under it"
        );
        let cards = scene(Workspace::Cards);
        let e = cards.settings.and_then(|s| s.workspaces.editor).unwrap();
        assert!(e.header && e.detail.is_none() && e.sessions[2].opens.bad);
        let bad = scene(Workspace::Error);
        let e = bad.settings.and_then(|s| s.workspaces.editor).unwrap();
        assert_eq!(e.status.kind, StatusKind::Error);
        assert!(e.detail.is_some_and(|d| d.name_error));
    }

    #[test]
    fn the_settings_scene_marks_the_selected_session_in_the_toml() {
        let vm = settings_workspaces_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel(), true, None);
        let w = vm.settings.expect("open").workspaces;
        let (a, b) = w.toml.mark.expect("the block is marked");
        let lines: Vec<&str> = w.toml.text.lines().collect();
        assert_eq!(lines[a], "[[session]]");
        assert_eq!(lines[a + 1], "name = \"api-financiero\"");
        assert!(b > a);
        let depths: Vec<u8> = w.editor.unwrap().sessions.iter().map(|s| s.depth).collect();
        assert_eq!(depths, [0, 1, 1]);
    }

    #[test]
    fn focus_scene_has_palette_banner_and_no_right_panel() {
        let vm = focus_palette_scene(&cfg(1.0), WIDTH, HEIGHT, &Theme::menel());
        assert_eq!(vm.panes.len(), 1);
        assert!(vm.panes[0].grid.is_some());
        assert!(vm.palette.as_ref().is_some_and(|p| !p.items.is_empty()));
        assert!(vm.banner.is_some());
        assert!(!vm.show_right_panel);
    }

    #[test]
    fn empty_scene_has_no_sessions_and_a_connecting_host() {
        let vm = empty_scene();
        assert!(vm.sessions.is_empty() && vm.panes.is_empty());
        assert_eq!(vm.host, HostStatus::Connecting);
        assert!(vm.title.is_empty() && vm.overhead.is_none());
    }

    #[test]
    fn every_screen_puts_text_in_the_grid() {
        let screens = [
            Screen::Prompt,
            Screen::CargoTest,
            Screen::Approval,
            Screen::Colours,
        ];
        for s in screens {
            let g = pane_grid(s, (60, 14), &Theme::menel());
            assert!(g.cells.iter().any(|c| c.ch != ' '), "{s:?}");
        }
    }
}
