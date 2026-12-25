//! Window, host connection and event loop.
//!
//! The winit loop runs on the main thread and never waits for I/O: a connector thread starts or
//! reaches the host and hands the connected [`Client`] over as a [`UserEvent`]; the client's
//! reader thread wakes the loop for every host message. Closing the window leaves the sessions
//! running in the host.
//!
//! Nothing is ever sent to a session except the user's keys, paste, focus reports and clicks or
//! wheel over a program that enabled mouse reporting (ADR-0005 §5). The only automatic actions
//! are the `Spawn` of the missing sessions of `--workspace` and of the editor's "Save and start".
//!
//! The Settings tab (ADR-0017) is a view tab without a session. While it is focused it fills the
//! centre area and takes the keys, paste and wheel there; the terminals keep running underneath.
//! The workspace form it holds (ADR-0015) does its file work on worker threads that answer with
//! [`UserEvent`]s.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use menel_client::{Client, HostLaunch, Recv, ensure_host};
use menel_ipc::msg::{ClientMsg, FEATURE_ADOPT, HostMsg, SessionId, SessionInfo, Size};
use menel_render::{Rect, Renderer};
use menel_update::{Applied, Progress, Release, UpdateError};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowId};

use crate::config::{self, Config, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::config_edit::General;
use crate::delete;
use crate::dropdown::{Dropdown, Step};
use crate::editor::{self, Adoption, Editor, RestartScope, SaveOutcome};
use crate::editor_io::{self, KnownList, Opened, ReloadDone, SaveDone};
use crate::folder_io;
use crate::folder_picker::{self, FolderPicker, ListRequest, PickFor};
use crate::folders::{self, Place, System};
use crate::follow::{self, Follow, Stamp};
use crate::general::{GeneralForm, Outcome as GeneralOutcome, Polled};
use crate::input::{self, Key, Mods, MouseBtn, MouseEvent};
use crate::keys::{self, KillConfirm, Shortcut};
use crate::layout::{self, Axis, DropZone, Node, Side};
use crate::layout_store;
use crate::links;
use crate::open_pane;
use crate::palette::{self, Action, KnownItem, Outcome, Palette};
use crate::restart::Restarts;
use crate::selection::{self, ClickTracker};
use crate::settings::{self, Discard, Route, Section, Settings};
use crate::shells::{self, Distros};
use crate::state::{GitEvent, Here, State};
use crate::switcher;
use crate::update::{FirstStart, Updater, first_start};
use crate::view;
use crate::view::vm::{
    CaptionKind, EditorHit, Hit, HitRegion, SettingsHit, TitleBarView, UpdateState, UpdateView,
    UpdatesFocus, UpdatesView, ViewConfig,
};
use crate::workspace;
use crate::workspace::Seed;
use menel_workspace::{DeclaredSession, DraftSession};

const CLIENT_NAME: &str = "ui:menel";
const HOST_START_TIMEOUT: Duration = Duration::from_secs(8);
const RECONNECT_DELAY: Duration = Duration::from_secs(2);
const WHEEL_LINES: f32 = 3.0;
const MAX_CHROME_ZOOM: f32 = 2.0;
const UPDATE_FIRST_CHECK: Duration = Duration::from_secs(5);
const UPDATE_CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How often the Settings tab looks at the files it shows.
const FOLLOW_EVERY: Duration = Duration::from_secs(1);

/// Events sent to the loop from other threads.
enum UserEvent {
    Host,
    Connected(Client),
    ConnectFailed(String),
    UpdateChecked {
        result: Result<Option<Release>, UpdateError>,
        manual: bool,
    },
    UpdateProgress(Progress),
    UpdateDone(Result<Applied, UpdateError>),
    KnownWorkspaces {
        want: Option<String>,
        list: KnownList,
    },
    EditorOpened {
        ticket: u64,
        result: Result<Box<Opened>, String>,
    },
    EditorDistros {
        ticket: u64,
        distros: Distros,
    },
    Shells {
        distros: Distros,
        pwsh: bool,
    },
    EditorSaved {
        ticket: u64,
        done: Box<SaveDone>,
    },
    EditorReloaded {
        ticket: u64,
        done: Box<ReloadDone>,
    },
    WorkspaceDeleted(Box<delete::Done>),
    /// The workspace file of the form opened as `ticket` was looked at.
    Followed {
        ticket: u64,
        path: PathBuf,
        probe: follow::Probe,
    },
    /// The declarations of the project `group` for the restart of `names`, read from its file.
    RestartPlan {
        group: String,
        names: Vec<String>,
        result: Result<Vec<DeclaredSession>, String>,
    },
    /// A folder of the folder picker was listed; `ticket` is the request's.
    FolderListed {
        ticket: u64,
        result: Result<folder_io::Listing, String>,
    },
    FolderPlaces(Vec<Place>),
    /// Which folders of the workspace form are not on disk.
    FoldersChecked {
        ticket: u64,
        missing: Vec<String>,
    },
}

/// Runs the application; returns the process exit code.
pub fn run(host: String, workspace: Option<PathBuf>) -> ExitCode {
    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("menel: cannot create the event loop: {e}");
            return ExitCode::FAILURE;
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    let loaded = config::load(std::env::consts::OS);
    let mut app = App::new(host, workspace, event_loop.create_proxy(), loaded);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("menel: event loop error: {e}");
        return ExitCode::FAILURE;
    }
    if app.failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Starts (or reaches) the host and delivers a client; retries on request after a loss.
fn spawn_connector(host: String, proxy: EventLoopProxy<UserEvent>, retry: Receiver<()>) {
    thread::spawn(move || {
        loop {
            match connect(&host, &proxy) {
                Ok(client) => {
                    if proxy.send_event(UserEvent::Connected(client)).is_err() {
                        return;
                    }
                    // Connected: wait until the UI reports the connection lost.
                    if retry.recv().is_err() {
                        return;
                    }
                    thread::sleep(RECONNECT_DELAY);
                }
                Err(msg) => {
                    if proxy.send_event(UserEvent::ConnectFailed(msg)).is_err() {
                        return;
                    }
                    thread::sleep(RECONNECT_DELAY);
                }
            }
        }
    });
}

/// Checks for a new release after [`UPDATE_FIRST_CHECK`] and every [`UPDATE_CHECK_EVERY`]. A
/// message on `manual` checks now. Ends when the event loop is gone.
fn spawn_update_checker(proxy: EventLoopProxy<UserEvent>, manual: Receiver<()>) {
    thread::spawn(move || {
        let mut wait = UPDATE_FIRST_CHECK;
        loop {
            let manual_check = match manual.recv_timeout(wait) {
                Ok(()) => true,
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            wait = UPDATE_CHECK_EVERY;
            let result = menel_update::check();
            let event = UserEvent::UpdateChecked {
                result,
                manual: manual_check,
            };
            if proxy.send_event(event).is_err() {
                return;
            }
        }
    });
}

/// One check for the palette when the automatic checker is off.
fn spawn_single_update_check(proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let result = menel_update::check();
        let _ = proxy.send_event(UserEvent::UpdateChecked {
            result,
            manual: true,
        });
    });
}

/// Downloads and installs `release`; reports progress and the result to the loop.
fn spawn_update_worker(release: Release, host: String, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let result = menel_update::bin_dir().and_then(|dir| {
            // The loop only needs a redraw when the bar moves a whole percent.
            let mut last = u64::MAX;
            menel_update::apply(&release, &host, &dir, &mut |p| {
                if let Progress::Downloading { done, total } = p {
                    let pct = done.saturating_mul(100).checked_div(total).unwrap_or(0);
                    if pct == last {
                        return;
                    }
                    last = pct;
                }
                let _ = proxy.send_event(UserEvent::UpdateProgress(p));
            })
        });
        let _ = proxy.send_event(UserEvent::UpdateDone(result));
    });
}

/// Reads the known workspaces, forgetting the files that are gone.
fn spawn_known_workspaces(want: Option<String>, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let list = editor_io::load_known(std::env::consts::OS);
        let _ = proxy.send_event(UserEvent::KnownWorkspaces { want, list });
    });
}

/// Lists a folder for the folder picker. Reading it can wait on a distro that is starting.
fn spawn_folder_list(request: ListRequest, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let result = folder_io::list(
            std::env::consts::OS,
            &request.system,
            request.dir.as_deref(),
        );
        let _ = proxy.send_event(UserEvent::FolderListed {
            ticket: request.ticket,
            result,
        });
    });
}

/// Looks for the folders the sessions of the workspace form would start in.
fn spawn_folder_check(ticket: u64, paths: Vec<String>, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let missing = folder_io::missing(paths);
        let _ = proxy.send_event(UserEvent::FoldersChecked { ticket, missing });
    });
}

/// Reads the folders of the known workspaces for the folder picker.
fn spawn_known_places(proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let places = folder_io::known_places(std::env::consts::OS);
        let _ = proxy.send_event(UserEvent::FolderPlaces(places));
    });
}

/// The file the editor opens.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OpenWhat {
    File(PathBuf),
    /// Like `File`, then asks to confirm its deletion.
    Delete(PathBuf),
    Dir {
        dir: String,
        home: Option<String>,
        shell: String,
    },
    Home {
        file: PathBuf,
        name: String,
        shell: String,
        root: Option<String>,
    },
    SaveAs {
        file: PathBuf,
        seed: Box<Seed>,
    },
    Add {
        path: PathBuf,
        session: Box<DraftSession>,
        source: SessionId,
    },
}

impl OpenWhat {
    /// The path the sheet shows while it loads.
    fn shown(&self) -> PathBuf {
        match self {
            Self::File(path) | Self::Delete(path) => path.clone(),
            Self::Dir { dir, .. } => Path::new(dir).join(menel_workspace::FILE_NAME),
            Self::Home { file, .. } | Self::SaveAs { file, .. } => file.clone(),
            Self::Add { path, .. } => path.clone(),
        }
    }
}

fn installed_distros() -> Distros {
    Distros::new(menel_proc::wsl_distros(), menel_proc::wsl_default_distro())
}

/// `wsl.exe` can take seconds, so the shells are looked up off the UI thread.
fn spawn_shell_list(proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        let _ = proxy.send_event(UserEvent::Shells {
            distros: installed_distros().for_sessions(),
            pwsh: menel_proc::on_path("pwsh.exe"),
        });
    });
}

/// The open list under the `+` of the sidebar.
struct ShellMenu {
    list: Dropdown,
    /// The `shell` value of each option.
    shells: Vec<String>,
}

/// Opens the editor's file, then lists the WSL distros, which can take seconds.
fn spawn_editor_open(ticket: u64, what: OpenWhat, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let os = std::env::consts::OS;
        let remember = |p: &Path| editor_io::remember(os, p);
        let open_known = |path: &Path| {
            editor_io::open_file(&remember, path).map_err(|e| {
                if path.is_file() {
                    return e;
                }
                if let Err(e) = config::forget_workspace(os, path) {
                    eprintln!("menel: cannot forget the workspace: {e}");
                }
                format!("{} no longer exists", path.display())
            })
        };
        let result = match &what {
            OpenWhat::File(path) | OpenWhat::Delete(path) => open_known(path),
            OpenWhat::Add {
                path,
                session,
                source,
            } => open_known(path).map(|mut o| {
                o.added = Some(((**session).clone(), *source));
                o
            }),
            OpenWhat::SaveAs { file, seed } => editor_io::open_seeded(file, seed),
            OpenWhat::Dir { dir, home, shell } => {
                editor_io::open_dir(&remember, dir, home.as_deref(), shell)
            }
            OpenWhat::Home {
                file,
                name,
                shell,
                root,
            } => editor_io::open_home_file(&remember, file, name, shell, root.as_deref()),
        };
        let opened = result.is_ok();
        let event = UserEvent::EditorOpened {
            ticket,
            result: result.map(Box::new),
        };
        if proxy.send_event(event).is_err() || !opened {
            return;
        }
        let distros = installed_distros();
        if !distros.names.is_empty() {
            let _ = proxy.send_event(UserEvent::EditorDistros { ticket, distros });
        }
    });
}

fn spawn_editor_save(ticket: u64, job: editor::SaveJob, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let os = std::env::consts::OS;
        let done = editor_io::run_save(&|p: &Path| editor_io::remember(os, p), job);
        let _ = proxy.send_event(UserEvent::EditorSaved {
            ticket,
            done: Box::new(done),
        });
    });
}

fn spawn_editor_reload(ticket: u64, job: editor::ReloadJob, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let done = editor_io::run_reload(job);
        let _ = proxy.send_event(UserEvent::EditorReloaded {
            ticket,
            done: Box::new(done),
        });
    });
}

fn spawn_workspace_delete(ask: delete::Ask, proxy: EventLoopProxy<UserEvent>) {
    thread::spawn(move || {
        let os = std::env::consts::OS;
        let done = delete::run(os, ask, menel_proc::move_to_trash, &|p| {
            config::forget_workspace(os, p)
        });
        let _ = proxy.send_event(UserEvent::WorkspaceDeleted(Box::new(done)));
    });
}

/// `ensure_host` leaves the host ready; the definitive client then wakes the loop on messages.
fn connect(host: &str, proxy: &EventLoopProxy<UserEvent>) -> Result<Client, String> {
    let launch = HostLaunch::default_for(host).map_err(|e| e.to_string())?;
    let (probe, _started) =
        ensure_host(host, CLIENT_NAME, &launch, HOST_START_TIMEOUT).map_err(|e| e.to_string())?;
    drop(probe);
    let p = proxy.clone();
    Client::connect_notify(
        host,
        CLIENT_NAME,
        Box::new(move || {
            let _ = p.send_event(UserEvent::Host);
        }),
    )
    .map_err(|e| e.to_string())
}

/// What the pressed mouse button is doing.
#[derive(Debug, Clone, PartialEq)]
enum Held {
    Select,
    Report(SessionId, MouseBtn),
    Divider {
        path: Vec<usize>,
        index: usize,
        axis: Axis,
        start: (f32, f32),
        tree: Node,
    },
    Pending {
        source: SessionId,
        start: (f32, f32),
        from_tab: bool,
    },
    Dock {
        source: SessionId,
        from_tab: bool,
    },
}

const DRAG_SLOP: f32 = 4.0;

const KEY_RESIZE_DELAY: Duration = Duration::from_millis(300);

const OVERHEAD_EVERY: Duration = Duration::from_secs(2);

const LAYOUTS_SAVE_EVERY: Duration = Duration::from_secs(1);

struct App {
    host: String,
    pending: workspace::PendingChildren,
    workspace: Option<PathBuf>,
    clicks: ClickTracker,
    /// Double-click detection on the title bar's drag area (macOS).
    title_clicks: ClickTracker,
    /// The frame this window was created with; a config reload does not change it.
    window_bar: menel_window::TitleBar,
    /// The caption button that got the left press; it acts on release over the same button.
    caption_pressed: Option<CaptionKind>,
    /// The close button was released; `window_event` runs the close request, which needs the
    /// event loop.
    close_pending: bool,
    /// The last caption regions given to the window; the outer `None` means none sent yet.
    sent_regions: Option<Option<menel_window::CaptionRegions>>,
    window_title: String,
    held: Option<Held>,
    /// Where the handle of a session card was pressed, until the pointer leaves the slop.
    tree_press: Option<(f32, f32)>,
    picker: Option<SessionId>,
    /// Last known distros; refreshed each time they are about to be offered.
    distros: Distros,
    /// PowerShell 7 is installed.
    pwsh: bool,
    shell_menu: Option<ShellMenu>,
    last_motion: Option<(SessionId, (u16, u16))>,
    hover_probe: Option<(SessionId, (u16, u16))>,
    pointer_cursor: bool,
    cursor_icon: CursorIcon,
    wheel_accum: f32,
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    state: State,
    focused: bool,
    client: Option<Client>,
    retry_tx: Option<Sender<()>>,
    retry_pending: bool,
    adopt_enabled: bool,
    /// The lost sessions of this connection were announced (ADR-0018).
    lost_noticed: bool,
    updater: Updater,
    closing_for_update: bool,
    update_check_tx: Option<Sender<()>>,
    hits: Vec<HitRegion>,
    mods: Mods,
    cursor: (f32, f32),
    clipboard: Option<arboard::Clipboard>,
    kill: KillConfirm,
    cfg: ViewConfig,
    config: Config,
    font_px: f32,
    palette: Option<Palette>,
    settings: Option<Settings>,
    pending_open: Option<OpenWhat>,
    editor_ticket: u64,
    /// The form and the folders last looked for, and whether the answer is still to come.
    folder_check: Option<(u64, Vec<String>)>,
    folder_check_running: bool,
    /// The ticket of the form that opens to confirm its deletion.
    delete_on_open: Option<u64>,
    /// Sessions of deleted workspaces that wait to end before they are forgotten.
    forgets: delete::Forgets,
    /// What the Settings tab last saw of the open workspace file; `None` until the next look.
    follow_seen: Option<(PathBuf, Stamp)>,
    /// A look at the workspace file is on a worker.
    follow_inflight: bool,
    /// When the Settings tab looks at its files next; `None` while it is closed.
    follow_due: Option<Instant>,
    /// Restarts of running sessions that wait for the host.
    restarts: Restarts,
    last_overhead: Option<Instant>,
    size: (u32, u32),
    failed: bool,
    layouts_path: Option<PathBuf>,
    layouts_saved: (u64, Option<Instant>),
    layouts_save_due: Option<Instant>,
    resize_deadline: Option<Instant>,
}

impl App {
    fn new(
        host: String,
        workspace: Option<PathBuf>,
        proxy: EventLoopProxy<UserEvent>,
        (config, _path, messages): (Config, Option<PathBuf>, Vec<String>),
    ) -> Self {
        let zoom = config::load_zoom(std::env::consts::OS).unwrap_or(config.font_size);
        let mut state = State::new();
        state.set_home(user_home());
        let layouts_path = config::layouts_path(std::env::consts::OS, &|k| std::env::var(k).ok());
        if let Some(path) = &layouts_path {
            state.set_saved_layouts(layout_store::load(path));
        }
        let layouts_saved = (state.layouts_changed(), None);
        if !messages.is_empty() {
            state.set_banner(messages.join("; "), Instant::now());
        }
        Self {
            host,
            workspace,
            pending: workspace::PendingChildren::default(),
            clicks: ClickTracker::default(),
            title_clicks: ClickTracker::default(),
            window_bar: config.title_bar,
            caption_pressed: None,
            close_pending: false,
            sent_regions: None,
            window_title: String::new(),
            held: None,
            tree_press: None,
            picker: None,
            distros: Distros::default(),
            pwsh: false,
            shell_menu: None,
            last_motion: None,
            hover_probe: None,
            pointer_cursor: false,
            cursor_icon: CursorIcon::Default,
            wheel_accum: 0.0,
            proxy,
            window: None,
            renderer: None,
            state,
            focused: true,
            client: None,
            retry_tx: None,
            retry_pending: false,
            adopt_enabled: false,
            lost_noticed: false,
            updater: Updater::new(menel_update::CURRENT),
            closing_for_update: false,
            update_check_tx: None,
            hits: Vec::new(),
            mods: Mods::default(),
            cursor: (0.0, 0.0),
            clipboard: None,
            kill: KillConfirm::default(),
            cfg: ViewConfig {
                scale: 1.0,
                term_font_px: zoom,
                cell: (8.0, 16.0),
                title_bar: TitleBarView::NATIVE,
                sidebar_compact: false,
            },
            font_px: zoom,
            config,
            palette: None,
            settings: None,
            pending_open: None,
            editor_ticket: 0,
            folder_check: None,
            folder_check_running: false,
            delete_on_open: None,
            forgets: delete::Forgets::default(),
            follow_seen: None,
            follow_inflight: false,
            follow_due: None,
            restarts: Restarts::default(),
            last_overhead: None,
            size: (1, 1),
            failed: false,
            layouts_path,
            layouts_saved,
            layouts_save_due: None,
            resize_deadline: None,
        }
    }

    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// Writes messages to the host; a lost connection is reported by the reader thread.
    fn send(&mut self, msgs: Vec<ClientMsg>) {
        if let Some(c) = self.client.as_mut() {
            for m in msgs {
                let _ = c.send(m);
            }
        }
    }

    fn banner(&mut self, text: String) {
        self.state.set_banner(text, Instant::now());
    }

    // ----- layout and state changes ----------------------------------------------------------

    /// Recomputes the view configuration and the terminal size of each visible pane.
    fn relayout(&mut self) {
        let (Some(window), Some(renderer)) = (self.window.as_ref(), self.renderer.as_mut()) else {
            return;
        };
        let scale = window.scale_factor() as f32;
        let font = self.font_px * scale;
        let cell = renderer.cell_size(font);
        // Zoom scales the whole window, chrome included, by how far the font moved from the
        // configured size; a configured size alone leaves the chrome at 100 %.
        self.cfg = ViewConfig {
            scale: scale * self.zoom(),
            term_font_px: font,
            cell,
            title_bar: title_bar_view(
                self.window_bar,
                window.is_maximized(),
                window.fullscreen().is_some(),
                self.cfg.title_bar.hover,
            ),
            sidebar_compact: self.state.sidebar_compact,
        };
        self.state.set_layout_area(
            view::layout_area(
                self.size.0 as f32,
                self.size.1 as f32,
                self.state.show_right_panel,
                &self.cfg,
            ),
            view::layout_gap(&self.cfg),
            view::min_pane(&self.cfg),
        );
        let visible = self.state.visible();
        let rects = view::pane_rects(
            self.size.0 as f32,
            self.size.1 as f32,
            self.state.current_tree().as_ref(),
            self.state.show_right_panel,
            &self.cfg,
        );
        let sizes: Vec<(SessionId, Size)> = visible
            .iter()
            .zip(rects)
            .map(|(id, r)| {
                let cols = ((r.w / cell.0).floor() as u16).max(2);
                let rows = ((r.h / cell.1).floor() as u16).max(1);
                (*id, Size { cols, rows })
            })
            .collect();
        let msgs = self.state.resize_visible(&sizes);
        self.send(msgs);
    }

    /// Sends the Git status requests that are due; the state sends none without the host's
    /// `"git"` feature.
    fn poll_git(&mut self) {
        if self.client.is_some() {
            let due = self.state.git_requests(Instant::now(), self.focused);
            self.send(due);
        }
    }

    /// After anything that can change focus, layout or the session list: attach/detach, resize,
    /// release renderer caches, redraw.
    fn after_change(&mut self, mut msgs: Vec<ClientMsg>) {
        self.save_layouts(false);
        msgs.extend(self.state.sync_attachments());
        self.send(msgs);
        self.relayout();
        self.poll_git();
        if let Some(r) = self.renderer.as_mut() {
            for id in self.state.take_forgotten() {
                r.forget_grid(id);
            }
        }
        self.redraw();
    }

    /// Drops the mouse grab. A divider drag ends as on release: the terminals get their size.
    fn cancel_held(&mut self) {
        if matches!(self.held.take(), Some(Held::Divider { .. })) {
            self.state.set_resize_frozen(false);
            self.after_change(Vec::new());
        }
    }

    fn drain_host(&mut self) {
        let mut out = Vec::new();
        let mut closed = false;
        let mut got_list = false;
        if let Some(c) = &self.client {
            while let Some(r) = c.try_recv() {
                match r {
                    Recv::Msg((at, m)) => {
                        if let HostMsg::SessionCreated(info) = &m {
                            out.extend(self.pending.ready(info).into_iter().map(ClientMsg::Spawn));
                        }
                        got_list |= matches!(m, HostMsg::Sessions(_));
                        out.extend(self.state.apply_at(m, at));
                    }
                    Recv::Closed => {
                        closed = true;
                        break;
                    }
                    Recv::Timeout => {}
                }
            }
        }
        if closed {
            self.client = None;
            self.forgets.clear();
            self.lost_noticed = false;
            self.state
                .on_disconnected("connection to the host was lost".into());
            if self.updater.is_busy() {
                self.retry_pending = true;
            } else {
                self.request_reconnect();
            }
        }
        if got_list && !std::mem::replace(&mut self.lost_noticed, true) {
            let lost = self.state.restart_lost().len();
            if lost > 0 {
                self.banner(lost_banner(lost));
            }
        }
        if got_list {
            out.extend(self.start_workspace());
        }
        if !self.restarts.is_empty() {
            out.extend(self.restarts.update(&self.state.infos()));
        }
        if !self.forgets.is_empty() {
            out.extend(self.forgets.update(&self.state.infos()));
        }
        for (id, text) in self.state.take_clipboard() {
            let from = self.state.sessions.get(&id).map(|s| s.info.name.clone());
            self.copy_text(text, Some(from.unwrap_or_default()));
        }
        for event in self.state.take_git_events() {
            self.git_event(event);
        }
        self.sample_overhead();
        self.after_change(out);
    }

    fn request_reconnect(&mut self) {
        self.retry_pending = false;
        if let Some(tx) = &self.retry_tx {
            let _ = tx.send(());
        }
    }

    /// Samples this process and the host at most every [`OVERHEAD_EVERY`]. A failed sample
    /// (process gone, unsupported platform) keeps the previous value.
    fn sample_overhead(&mut self) {
        let now = Instant::now();
        let Some(host_pid) = self.state.host_pid() else {
            return;
        };
        if self
            .last_overhead
            .is_some_and(|t| now.saturating_duration_since(t) < OVERHEAD_EVERY)
        {
            return;
        }
        self.last_overhead = Some(now);
        if let (Ok(ui), Ok(host)) = (
            menel_proc::sample(std::process::id()),
            menel_proc::sample(host_pid),
        ) {
            self.state.set_overhead(
                ui.cpu_ms.saturating_add(host.cpu_ms),
                ui.rss_bytes.saturating_add(host.rss_bytes),
                now,
            );
        }
    }

    /// Loads `--workspace` (once) and returns the `Spawn` of its sessions that are not running.
    fn start_workspace(&mut self) -> Vec<ClientMsg> {
        let Some(path) = self.workspace.take() else {
            return Vec::new();
        };
        let existing: Vec<SessionInfo> = self
            .state
            .sessions
            .values()
            .map(|s| s.info.clone())
            .collect();
        let shell = std::env::var("SHELL").ok();
        match workspace::prepare(&path, &existing, std::env::consts::OS, shell.as_deref()) {
            Ok(l) => {
                self.remember_workspace_file(&path);
                self.state.set_workspace(l.name.clone(), l.first);
                if !l.warnings.is_empty() {
                    self.banner(format!("menel.toml: {}", l.warnings.join("; ")));
                }
                self.pending.replace(&l.name, l.pending);
                l.specs.into_iter().map(ClientMsg::Spawn).collect()
            }
            Err(e) => {
                self.banner(e);
                Vec::new()
            }
        }
    }

    /// Adds the `menel.toml` that `--workspace` named to the known workspaces. `--workspace` takes
    /// a folder or the file, and `std::path::absolute` keeps a Windows path free of the `\\?\`
    /// prefix `canonicalize` adds.
    fn remember_workspace_file(&self, path: &Path) {
        let Ok(file) = menel_workspace::Workspace::find(path) else {
            return;
        };
        let file = std::path::absolute(&file).unwrap_or(file);
        if let Err(e) = config::remember_workspace(std::env::consts::OS, &file) {
            eprintln!("menel: cannot remember the workspace: {e}");
        }
    }

    // ----- input -----------------------------------------------------------------------------

    /// Sends user input to the focused session and returns its view to the live screen. A
    /// finished session gets nothing; the status line says how it ended instead of the host's
    /// bare "session is not running".
    fn send_input(&mut self, bytes: Vec<u8>) {
        let Some(session) = self.state.focused else {
            return;
        };
        if let Some(note) = self.state.focused_ended_note() {
            // Enter in a finished session restarts it (ADR-0018); keypad Enter sends the same.
            match self.state.restart_focused().filter(|_| bytes == b"\r") {
                Some(msg) => {
                    self.banner(restarting_banner(1));
                    self.send(vec![msg]);
                }
                None => self.banner(note),
            }
            self.redraw();
            return;
        }
        self.state.clear_selection();
        self.state.scroll_focused_to_bottom();
        self.send(vec![ClientMsg::Input { session, bytes }]);
        self.redraw();
    }

    fn type_key(&mut self, key: Key) {
        let modes = self.state.focused_modes().unwrap_or_default();
        if let Some(bytes) = input::encode(&key, self.mods, modes) {
            self.send_input(bytes);
        }
    }

    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            match arboard::Clipboard::new() {
                Ok(c) => self.clipboard = Some(c),
                Err(e) => self.banner(format!("clipboard unavailable: {e}")),
            }
        }
        self.clipboard.as_mut()
    }

    /// `from` names the session when a program set the clipboard (OSC 52).
    fn copy_text(&mut self, text: String, from: Option<String>) {
        let lines = text.lines().count();
        if let Some(cb) = self.clipboard() {
            match cb.set_text(text) {
                Ok(()) => self.banner(copied_banner(lines, from.as_deref())),
                Err(e) => self.banner(format!("copy failed: {e}")),
            }
        }
        self.redraw();
    }

    fn paste(&mut self) {
        let text = self.clipboard().map(|cb| cb.get_text());
        match text {
            Some(Ok(t)) if !t.is_empty() => {
                let modes = self.state.focused_modes().unwrap_or_default();
                let lines = input::paste_needs_confirm(&t, modes);
                if let (true, Some(n)) = (self.config.warn_multiline_paste, lines) {
                    self.state.close_search();
                    self.palette = Some(Palette::confirm_paste(t, n));
                    self.cancel_held();
                    self.last_motion = None;
                    self.update_hover();
                    self.redraw();
                } else {
                    self.send_input(input::encode_paste(&t, modes));
                }
            }
            Some(Err(e)) => {
                self.banner(format!("paste failed: {e}"));
                self.redraw();
            }
            _ => {}
        }
    }

    /// Closes the focused session; a running one needs a second press within the kill window.
    fn kill_focused(&mut self) {
        let Some(id) = self.state.focused else {
            return;
        };
        let name = self.state.focused_name().unwrap_or_default();
        if !self.state.focused_is_active() {
            // Nothing can be lost: remove the finished session straight away.
            let msgs: Vec<_> = self.state.close_focused().into_iter().collect();
            self.send(msgs);
            self.banner(format!("Removed {name}"));
        } else if self.kill.press(id, Instant::now()) {
            let msgs: Vec<_> = self.state.close_focused().into_iter().collect();
            self.send(msgs);
            self.banner(format!("Killing {name}"));
        } else {
            self.banner(format!("Press Ctrl+Shift+W again to kill {name}"));
        }
        self.redraw();
    }

    fn run_shortcut(&mut self, sc: Shortcut) {
        match sc {
            Shortcut::OpenSettings => self.open_settings(None),
            Shortcut::NewTabHere => {
                self.leave_settings();
                self.spawn_tab_here();
            }
            Shortcut::Split => self.open_picker(),
            Shortcut::ZoomIn => self.set_font_px(self.font_px + 1.0),
            Shortcut::ZoomOut => self.set_font_px(self.font_px - 1.0),
            Shortcut::ZoomReset => self.set_font_px(self.config.font_size),
            Shortcut::Palette => self.toggle_palette(),
            Shortcut::Find => {
                let was_open = self.state.search_open();
                if !self.state.toggle_search() && !was_open {
                    self.banner("No session to search".into());
                }
                self.redraw();
            }
            Shortcut::Rename => self.start_rename(),
            Shortcut::KillFocused => self.kill_focused(),
            Shortcut::CyclePreset => {
                self.state.cycle_preset();
                self.after_change(Vec::new());
            }
            Shortcut::ToggleRightPanel => {
                self.state.toggle_right_panel();
                self.after_change(Vec::new());
            }
            Shortcut::ToggleSidebar => {
                self.state.toggle_sidebar();
                self.after_change(Vec::new());
            }
            Shortcut::OpenAttention => {
                if let Some(id) = self.state.oldest_attention() {
                    self.leave_settings();
                    let msgs = self.state.open_attention(id);
                    self.after_change(msgs);
                }
            }
            Shortcut::Copy => {
                // The selection if there is one, else the visible screen.
                if let Some(text) = self
                    .state
                    .selected_text()
                    .or_else(|| self.state.focused_text())
                {
                    self.copy_text(text, None);
                }
            }
            Shortcut::Paste => self.paste(),
            Shortcut::ScrollUp | Shortcut::ScrollDown => {
                let half = i32::from(self.state.focused_rows().unwrap_or(24) / 2).max(1);
                self.state.scroll_focused(if sc == Shortcut::ScrollUp {
                    half
                } else {
                    -half
                });
                self.redraw();
            }
            Shortcut::FocusPane(side) => self.focus_pane(side),
            Shortcut::ResizePane(side) => self.resize_pane(side),
            Shortcut::NextSession | Shortcut::PrevSession if self.in_settings() => {
                self.leave_settings();
            }
            Shortcut::NextSession | Shortcut::PrevSession => {
                let d = if sc == Shortcut::NextSession { 1 } else { -1 };
                if self.state.focus_next(d) {
                    self.after_change(Vec::new());
                }
            }
        }
    }

    fn focus_pane(&mut self, side: Side) {
        let Some(from) = self.state.focused else {
            return;
        };
        if let Some(to) = layout::neighbour(&self.pane_outers(), from, side)
            && self.state.focus(to)
        {
            self.after_change(Vec::new());
        }
    }

    /// One keyboard step of the focused pane's divider on `side`. The terminals keep their size
    /// until [`KEY_RESIZE_DELAY`] after the last step, because a key has no release event.
    fn resize_pane(&mut self, side: Side) {
        if matches!(self.held, Some(Held::Divider { .. })) {
            return;
        }
        let (Some(focused), Some(tree)) = (self.state.focused, self.state.current_tree()) else {
            return;
        };
        let Some((_, outer)) = self
            .pane_outers()
            .into_iter()
            .find(|(id, _)| *id == focused)
        else {
            return;
        };
        let area = view::layout_area(
            self.size.0 as f32,
            self.size.1 as f32,
            self.state.show_right_panel,
            &self.cfg,
        );
        let gap = view::layout_gap(&self.cfg);
        let dividers = layout::dividers(&tree, area, gap);
        let Some(d) = layout::divider_beside(&dividers, outer, side) else {
            return;
        };
        let moved = layout::move_divider(
            tree.clone(),
            &d.path,
            d.index,
            layout::key_step(side, self.cfg.cell),
            area,
            gap,
            view::min_pane(&self.cfg),
        );
        if moved == tree {
            return;
        }
        self.state.set_custom_tree(moved);
        self.state.set_resize_frozen(true);
        self.resize_deadline = Some(Instant::now() + KEY_RESIZE_DELAY);
        self.relayout();
        self.redraw();
    }

    /// Runs what came due: the terminal resize after keyboard steps and a held-back layout save.
    fn run_deadlines(&mut self) {
        let now = Instant::now();
        if self.resize_deadline.is_some_and(|d| d <= now) {
            self.resize_deadline = None;
            self.state.set_resize_frozen(false);
            self.after_change(Vec::new());
        }
        if self.layouts_save_due.is_some_and(|d| d <= now) {
            self.layouts_save_due = None;
            self.save_layouts(false);
        }
        if self.follow_due.is_some_and(|d| d <= now) {
            self.follow_tick();
        }
        if !self.restarts.is_empty() {
            self.expire_restarts();
        }
    }

    fn start_rename(&mut self) {
        match self.state.focused_name() {
            None => self.banner("No session to rename".into()),
            Some(name) if name.contains('/') => {
                self.banner("Workspace sessions keep the name from menel.toml".into());
            }
            Some(name) => {
                self.state.close_search();
                self.palette = Some(Palette::rename(&name));
                self.cancel_held();
                self.last_motion = None;
                self.update_hover();
            }
        }
        self.redraw();
    }

    /// Writes `layouts.json` when a layout changed since the last write. Unless `force`, at most
    /// once a second: a change inside that window is written when it ends (`layouts_save_due`).
    fn save_layouts(&mut self, force: bool) {
        let Some(path) = self.layouts_path.as_deref() else {
            return;
        };
        let changed = self.state.layouts_changed();
        if changed == self.layouts_saved.0 {
            self.layouts_save_due = None;
            return;
        }
        let next = self.layouts_saved.1.map(|t| t + LAYOUTS_SAVE_EVERY);
        if !force && let Some(next) = next.filter(|n| *n > Instant::now()) {
            self.layouts_save_due = Some(next);
            return;
        }
        self.layouts_save_due = None;
        self.layouts_saved = (changed, Some(Instant::now()));
        if let Err(e) = layout_store::save(path, &self.state.layouts_snapshot()) {
            eprintln!("menel: cannot save {}: {e}", path.display());
        }
    }

    /// Remembers the zoom for the next start; the file is removed when it equals the config.
    fn save_zoom(&self) {
        let zoom = (self.font_px != self.config.font_size).then_some(self.font_px);
        if let Err(e) = config::save_zoom(std::env::consts::OS, zoom) {
            eprintln!("menel: cannot save the zoom: {e}");
        }
    }

    fn set_font_px(&mut self, px: f32) {
        let px = px.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        if px == self.font_px {
            return;
        }
        self.font_px = px;
        self.relayout();
        let percent = (self.zoom() * 100.0).round();
        self.banner(format!("Zoom {percent} % · font {px} px"));
        self.redraw();
    }

    /// Chrome scale from the zoom, capped at [`MAX_CHROME_ZOOM`]: past it only the font grows,
    /// so the side panels do not crowd out the terminals.
    fn zoom(&self) -> f32 {
        (self.font_px / self.config.font_size).min(MAX_CHROME_ZOOM)
    }

    fn default_shell(&self) -> String {
        self.config.shell.clone().unwrap_or_else(|| {
            let env_shell = std::env::var("SHELL").ok();
            menel_workspace::default_shell_for(std::env::consts::OS, env_shell.as_deref())
        })
    }

    fn spawn_session(&mut self) {
        let shell = self.default_shell();
        self.spawn(&shell, None, None, None);
    }

    fn spawn(&mut self, shell: &str, cwd: Option<&str>, name: Option<&str>, group: Option<&str>) {
        let home = user_home();
        let spec = self.state.new_session_spec(
            std::env::consts::OS,
            shell,
            cwd,
            name,
            group,
            home.as_deref(),
        );
        self.send(vec![ClientMsg::Spawn(spec)]);
    }

    fn spawn_here(&mut self, here: Here) {
        self.spawn(
            &here.shell,
            here.cwd.as_deref(),
            None,
            here.group.as_deref(),
        );
    }

    /// New tab in the focused tab's project and folder; a plain new session with none focused.
    fn spawn_tab_here(&mut self) {
        let env_shell = std::env::var("SHELL").ok();
        let here = self.state.here(
            &self.default_shell(),
            env_shell.as_deref(),
            std::env::consts::OS,
        );
        match here {
            Some(here) => self.spawn_here(here),
            None => self.spawn_session(),
        }
    }

    /// The `+` of the tab bar and of a project block: the default shell when the user set one,
    /// else the kind of shell of the project's tab. An empty `group` is the ungrouped block.
    fn spawn_tab_in(&mut self, group: &str) {
        if group.is_empty() {
            return self.spawn_session();
        }
        let env_shell = std::env::var("SHELL").ok();
        let here = self.state.here_in(
            group,
            &self.default_shell(),
            env_shell.as_deref(),
            std::env::consts::OS,
        );
        let here = match &self.config.shell {
            Some(shell) => here.with_shell(shell, &self.distros, std::env::consts::OS),
            None => here,
        };
        self.spawn_here(here);
    }

    // ----- command palette -------------------------------------------------------------------

    fn toggle_palette(&mut self) {
        self.shell_menu = None;
        if self.palette.take().is_none() {
            let env_shell = std::env::var("SHELL").ok();
            let here = self.state.here(
                &self.default_shell(),
                env_shell.as_deref(),
                std::env::consts::OS,
            );
            let mut entries = palette::entries(
                &self.default_shell(),
                &self.config.profiles,
                std::env::consts::OS,
                here,
                self.state.focused_has_git(),
            );
            palette::name_distros(&mut entries, &self.distros);
            spawn_shell_list(self.proxy.clone());
            let lost = self.state.restart_lost().len();
            if lost > 0 {
                entries.insert(0, palette::restart_lost_entry(lost));
            }
            self.palette = Some(Palette::new(entries));
            self.cancel_held();
            self.last_motion = None;
            self.update_hover();
        }
        self.redraw();
    }

    fn palette_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Stay => {}
            Outcome::Close => self.palette = None,
            Outcome::Request(action) => self.run_action(action),
            Outcome::Run(action) => {
                self.palette = None;
                self.run_action(action);
            }
        }
        self.redraw();
    }

    fn run_action(&mut self, action: Action) {
        match action {
            Action::Shortcut(sc) => self.run_shortcut(sc),
            Action::NewSession {
                shell,
                cwd,
                name,
                group,
            } => {
                self.spawn(&shell, cwd.as_deref(), name.as_deref(), group.as_deref());
            }
            Action::ReloadConfig => self.reload_config(),
            Action::CheckUpdates => self.check_updates(),
            Action::InstallUpdate => {
                if self.updater.is_busy() {
                    self.banner("An update is already being installed".into());
                } else if !self.updater.open() {
                    self.check_updates();
                }
            }
            Action::Rename { name } => match self.state.rename_focused(&name) {
                Ok(Some(msg)) => self.send(vec![msg]),
                Ok(None) => {}
                Err(e) => self.banner(e),
            },
            Action::Paste { text } => {
                let modes = self.state.focused_modes().unwrap_or_default();
                self.send_input(input::encode_paste(&text, modes));
            }
            Action::OpenSwitcher => {
                if let Some(id) = self.state.focused {
                    self.open_switcher(id);
                }
            }
            Action::GitSwitch {
                session,
                branch,
                forced,
            } => self.git_switch(session, branch, forced),
            Action::GitWorktree { session, branch } => {
                self.send(vec![ClientMsg::GitWorktree { session, branch }]);
            }
            Action::OpenWorktreeTab { session, path } => self.open_worktree_tab(session, path),
            Action::Notify(text) => self.banner(text),
            Action::OpenSettings(section) => self.open_settings(Some(section)),
            Action::EditWorkspace => self.edit_workspace(self.state.focused_declared_group()),
            Action::OpenWorkspaceFile { path } => self.route(OpenWhat::File(path)),
            Action::PickWorkspaceToDelete => {
                self.pick_workspace(Palette::workspaces_to_delete(), None);
            }
            Action::DeleteWorkspace { path } => self.delete_from_list(path),
            Action::PickFolder(purpose) => self.pick_folder(purpose),
            Action::ListFolder(request) => spawn_folder_list(request, self.proxy.clone()),
            Action::SetWorkspaceRoot(place) => {
                if let Some(ed) = self.editor_mut() {
                    ed.set_root_folder(place);
                }
                self.settings_changed();
            }
            Action::SetSessionFolder(place) => {
                if let Some(ed) = self.editor_mut() {
                    ed.set_session_folder(place);
                }
                self.settings_changed();
            }
            Action::OpenWorkspaceDir { dir, shell } => {
                let shell = shell.unwrap_or_else(|| self.new_workspace_shell());
                self.route(OpenWhat::Dir {
                    dir,
                    home: user_home(),
                    shell,
                });
            }
            Action::SaveAsWorkspace => self.save_as_workspace(),
            Action::RestartLost => {
                let msgs = self.state.restart_lost();
                self.banner(restarting_banner(msgs.len()));
                self.send(msgs);
            }
            Action::SaveAsNamed { name } => self.save_as_named(name),
            Action::AddToWorkspace => self.add_to_workspace(),
            Action::AddToWorkspaceFile { path } => self.add_to_workspace_file(path),
            Action::NewWorkspace { name } => {
                let os = std::env::consts::OS;
                match menel_workspace::home(os, &|k| std::env::var(k).ok()) {
                    Some(home) => {
                        let shell = self.new_workspace_shell();
                        let root = self.new_workspace_root();
                        self.route(OpenWhat::Home {
                            file: home.join(format!("{name}.toml")),
                            name,
                            shell,
                            root,
                        });
                    }
                    None => self.banner(NO_HOME.to_owned()),
                }
            }
        }
    }

    // ----- folder picker ---------------------------------------------------------------------

    /// The systems a folder can be picked in: Windows and each distro; one on other platforms.
    fn folder_systems(&self) -> Vec<System> {
        if std::env::consts::OS != "windows" {
            return Vec::new();
        }
        std::iter::once(System::Native)
            .chain(self.distros.names.iter().cloned().map(System::Wsl))
            .collect()
    }

    /// The system of a `shell` value, with the default distro named when it is known.
    fn system_of_shell(&self, shell: &str) -> System {
        match System::of_shell(shell, std::env::consts::OS) {
            System::Wsl(d) if d.is_empty() => {
                System::Wsl(self.distros.default.clone().unwrap_or(d))
            }
            s => s,
        }
    }

    /// The folders of the open sessions, those of a project first.
    fn session_places(&self) -> Vec<Place> {
        let os = std::env::consts::OS;
        let mut infos = self.state.infos();
        infos.sort_by_key(|i| i.group.is_none());
        let mut places: Vec<Place> = Vec::new();
        for info in infos {
            let system = match &info.kind {
                menel_ipc::msg::SessionKind::Native => System::Native,
                menel_ipc::msg::SessionKind::Wsl { distro } => System::Wsl(distro.clone()),
            };
            let Some(cwd) = info.cwd.as_deref().filter(|c| !c.is_empty()) else {
                continue;
            };
            let Some(mut place) = folders::parse(cwd, &system, None, os) else {
                continue;
            };
            if let System::Wsl(d) = &place.system
                && d.is_empty()
            {
                place.system = self.system_of_shell("wsl");
            }
            if !places.contains(&place) {
                places.push(place);
            }
        }
        places
    }

    /// The shell of a session started in Windows or Linux itself, from the picker.
    fn native_shell(&self) -> String {
        let default = self.default_shell();
        if System::of_shell(&default, std::env::consts::OS) == System::Native {
            default
        } else if self.pwsh {
            "pwsh".to_owned()
        } else {
            "powershell".to_owned()
        }
    }

    fn pick_folder(&mut self, purpose: PickFor) {
        let os = std::env::consts::OS;
        let (system, dir) = match &purpose {
            PickFor::Session { shell } => (self.system_of_shell(shell), None),
            _ => {
                let env_shell = std::env::var("SHELL").ok();
                let here = self
                    .state
                    .here(&self.default_shell(), env_shell.as_deref(), os);
                match here {
                    Some(h) => {
                        let system = self.system_of_shell(&h.shell);
                        match h.cwd.and_then(|c| folders::parse(&c, &system, None, os)) {
                            Some(p) => (p.system, Some(p.dir)),
                            None => (system, None),
                        }
                    }
                    None => (System::Native, None),
                }
            }
        };
        self.open_folder_picker(folder_picker::Seed {
            purpose,
            systems: self.folder_systems(),
            system,
            dir,
            fixed: false,
            native_shell: self.native_shell(),
            places: self.session_places(),
            os: os.to_owned(),
        });
    }

    /// The Browse… of the Settings form: the picker opens over it and Settings keeps the focus.
    fn browse_folder(&mut self, browse: editor::Browse) {
        let root = browse.purpose == editor::BrowseFor::Root;
        self.open_folder_picker(folder_picker::Seed {
            purpose: if root {
                PickFor::Root
            } else {
                PickFor::SessionFolder
            },
            systems: if root {
                self.folder_systems()
            } else {
                Vec::new()
            },
            system: browse.system,
            dir: browse.dir,
            fixed: !root,
            native_shell: self.native_shell(),
            places: self.session_places(),
            os: std::env::consts::OS.to_owned(),
        });
    }

    fn open_folder_picker(&mut self, seed: folder_picker::Seed) {
        let (picker, request) = FolderPicker::new(seed);
        match self.palette.as_mut() {
            Some(p) => p.open_folder(picker),
            None => {
                self.state.close_search();
                self.picker = None;
                self.shell_menu = None;
                self.palette = Some(Palette::folder(picker));
                self.cancel_held();
                self.last_motion = None;
                self.update_hover();
            }
        }
        spawn_folder_list(request, self.proxy.clone());
        spawn_known_places(self.proxy.clone());
        self.redraw();
    }

    // ----- workspace editor ------------------------------------------------------------------

    /// The default shell of a new workspace: the focused tab's, else the configured one.
    fn new_workspace_shell(&self) -> String {
        let env_shell = std::env::var("SHELL").ok();
        let default = self.default_shell();
        self.state
            .here(&default, env_shell.as_deref(), std::env::consts::OS)
            .map_or(default, |h| h.shell)
    }

    /// The root folder of a new home workspace: the focused tab's folder, reported or launched in.
    fn new_workspace_root(&self) -> Option<String> {
        let env_shell = std::env::var("SHELL").ok();
        self.state
            .here(
                &self.default_shell(),
                env_shell.as_deref(),
                std::env::consts::OS,
            )
            .and_then(|h| h.cwd)
    }

    /// "Save as workspace…": asks for the name, suggesting the project's or the tab's.
    fn save_as_workspace(&mut self) {
        let infos = self.state.infos();
        let Some(focused) = self.state.focused else {
            return self.banner("No session to save as a workspace".to_owned());
        };
        if workspace::save_as_sources(&infos, focused).is_empty() {
            return self.banner("No running sessions to save as a workspace".to_owned());
        }
        let suggested = workspace::suggested_name(&infos, focused);
        self.palette = Some(Palette::save_as_name(&suggested));
    }

    fn save_as_named(&mut self, name: String) {
        let infos = self.state.infos();
        let sources = self
            .state
            .focused
            .map(|f| workspace::save_as_sources(&infos, f))
            .unwrap_or_default();
        if sources.is_empty() {
            return self.banner("No running sessions to save as a workspace".to_owned());
        }
        let Some(home) = menel_workspace::home(std::env::consts::OS, &|k| std::env::var(k).ok())
        else {
            return self.banner(NO_HOME.to_owned());
        };
        let seed = workspace::save_as_seed(&sources, &name);
        self.route(OpenWhat::SaveAs {
            file: home.join(format!("{name}.toml")),
            seed: Box::new(seed),
        });
    }

    /// "Add to workspace…": the focused tab must be running and not in a workspace yet.
    fn add_to_workspace(&mut self) {
        let Some(info) = self.focused_info() else {
            return self.banner("No session to add to a workspace".to_owned());
        };
        if !matches!(
            info.state,
            menel_ipc::msg::SessionState::Booting | menel_ipc::msg::SessionState::Running
        ) {
            return self.banner("Only a running session can be added to a workspace".to_owned());
        }
        if info.declared {
            return self.banner("This session already belongs to a workspace".to_owned());
        }
        self.state.close_search();
        self.picker = None;
        self.shell_menu = None;
        self.palette = Some(Palette::workspaces_to_add());
        self.cancel_held();
        self.last_motion = None;
        self.update_hover();
        spawn_known_workspaces(None, self.proxy.clone());
        self.redraw();
    }

    fn add_to_workspace_file(&mut self, path: PathBuf) {
        let Some(info) = self.focused_info() else {
            return;
        };
        let session = workspace::session_draft(&info, workspace::valid_from(&info.name));
        self.route(OpenWhat::Add {
            path,
            session: Box::new(session),
            source: info.id,
        });
    }

    fn focused_info(&self) -> Option<SessionInfo> {
        let id = self.state.focused?;
        self.state.infos().into_iter().find(|i| i.id == id)
    }

    /// "Edit workspace…" and the `⋯` of a project: the palette lists the known workspaces while
    /// a worker reads them, and the one named `want` opens straight away when it is listed.
    fn edit_workspace(&mut self, want: Option<String>) {
        self.pick_workspace(Palette::workspaces(), want);
    }

    fn pick_workspace(&mut self, palette: Palette, want: Option<String>) {
        self.state.close_search();
        self.picker = None;
        self.shell_menu = None;
        self.palette = Some(palette);
        self.cancel_held();
        self.last_motion = None;
        self.update_hover();
        spawn_known_workspaces(want, self.proxy.clone());
        self.redraw();
    }

    fn known_workspaces(&mut self, want: Option<String>, list: KnownList) {
        if !list.dropped.is_empty() {
            self.banner(dropped_banner(&list.dropped));
        }
        if let Some(s) = self.settings.as_mut() {
            s.set_known(list.items.clone());
            if s.editor().is_none() && self.palette.is_none() {
                let want = want.clone().or_else(|| self.state.focused_declared_group());
                if let Some(path) = pick_known(want.as_deref(), &list) {
                    return self.route(OpenWhat::File(path));
                }
            }
        }
        let Some(p) = self.palette.as_mut().filter(|p| p.waits_for_workspaces()) else {
            return self.redraw();
        };
        match pick_known(want.as_deref(), &list) {
            Some(path) => {
                self.palette = None;
                self.route(OpenWhat::File(path));
            }
            None => p.set_workspaces(
                list.items
                    .into_iter()
                    .map(|k| KnownItem {
                        name: k.name,
                        path: k.path,
                    })
                    .collect(),
            ),
        }
        self.redraw();
    }

    // ----- settings tab ----------------------------------------------------------------------

    fn editor_mut(&mut self) -> Option<&mut Editor> {
        self.settings.as_mut().and_then(Settings::editor_mut)
    }

    /// The Settings tab has the focus.
    fn in_settings(&self) -> bool {
        self.settings.as_ref().is_some_and(Settings::is_focused)
    }

    /// Opens the Settings tab or focuses it, on `section` when given, and reads the known
    /// workspaces for its tree.
    fn open_settings(&mut self, section: Option<Section>) {
        let s = self
            .settings
            .get_or_insert_with(|| Settings::new(Section::Workspaces));
        s.focus();
        if let Some(section) = section {
            s.set_section(section);
        }
        self.state.close_search();
        self.picker = None;
        self.shell_menu = None;
        self.cancel_held();
        self.last_motion = None;
        self.clear_hover();
        self.follow_due
            .get_or_insert_with(|| Instant::now() + FOLLOW_EVERY);
        self.ensure_general();
        spawn_known_workspaces(None, self.proxy.clone());
        self.redraw();
    }

    /// Back to the terminals; the Settings state stays as it is.
    fn leave_settings(&mut self) {
        if self.settings.as_mut().is_some_and(Settings::leave) {
            self.redraw();
        }
    }

    /// Closes the tab, asking first when the draft has unsaved changes.
    fn close_settings(&mut self) {
        let Some(s) = self.settings.as_mut() else {
            return;
        };
        if s.request_close() {
            self.close_settings_now();
        } else {
            self.redraw();
        }
    }

    fn close_settings_now(&mut self) {
        self.settings = None;
        self.follow_due = None;
        self.follow_seen = None;
        self.pending_open = None;
        self.editor_ticket += 1;
        self.redraw();
    }

    /// The answer to the unsaved-changes question.
    fn settings_discard(&mut self, discard: bool) {
        let Some(about) = self.settings.as_mut().and_then(Settings::answer) else {
            return;
        };
        let pending = self.pending_open.take();
        if discard {
            match (about, pending) {
                (Discard::Close, _) => return self.close_settings_now(),
                (Discard::Replace, Some(what)) => self.open_editor(what),
                (Discard::Replace, None) => {}
            }
        }
        self.redraw();
    }

    /// Every route that edits a workspace ends here: Settings › Workspaces opens on `what`,
    /// asking first when it would replace a draft with unsaved changes.
    fn route(&mut self, what: OpenWhat) {
        self.open_settings(Some(Section::Workspaces));
        let Some(s) = self.settings.as_mut() else {
            return;
        };
        match s.request_open() {
            Route::Now => self.open_editor(what),
            Route::Asked => {
                self.pending_open = Some(what);
                self.redraw();
            }
            Route::Busy => {
                let what = if s.is_deleting() { "delete" } else { "save" };
                self.banner(format!("Wait for the {what} to finish"));
            }
        }
    }

    /// Replaces the form with a loading one and reads the file on a worker.
    fn open_editor(&mut self, what: OpenWhat) {
        self.editor_ticket += 1;
        self.follow_seen = None;
        if matches!(what, OpenWhat::Delete(_)) {
            self.delete_on_open = Some(self.editor_ticket);
        }
        let Some(s) = self.settings.as_mut() else {
            return;
        };
        s.set_editor(Some(Editor::loading(what.shown())));
        spawn_editor_open(self.editor_ticket, what, self.proxy.clone());
        self.redraw();
    }

    /// The form, when an answer from a worker is for it.
    fn editor_for(&mut self, ticket: u64) -> Option<&mut Editor> {
        if ticket == self.editor_ticket {
            self.editor_mut()
        } else {
            None
        }
    }

    fn editor_opened(&mut self, ticket: u64, result: Result<Box<Opened>, String>) {
        self.follow_seen = None;
        let Some(ed) = self.editor_for(ticket) else {
            return;
        };
        match result {
            Ok(o) => {
                let Opened {
                    doc,
                    draft,
                    exists,
                    sources,
                    added,
                } = *o;
                ed.opened(doc, draft, exists);
                if !sources.is_empty() {
                    ed.set_sources(sources);
                }
                if let Some((session, source)) = added {
                    ed.add_open_session(session, source);
                }
                if let Some(s) = self.settings.as_mut() {
                    s.follow_selection();
                }
                if self.delete_on_open == Some(ticket) {
                    self.ask_delete();
                }
            }
            Err(e) => {
                if let Some(s) = self.settings.as_mut() {
                    s.set_editor(None);
                }
                self.banner(e);
            }
        }
        self.redraw();
    }

    // ----- deleting a workspace --------------------------------------------------------------

    /// "Delete workspace…" of the palette, once a workspace is picked. The one the form already
    /// shows keeps its draft.
    fn delete_from_list(&mut self, path: PathBuf) {
        let shown = self
            .settings
            .as_ref()
            .and_then(Settings::editor)
            .is_some_and(|e| e.path() == path && e.can_delete());
        if shown {
            self.open_settings(Some(Section::Workspaces));
            self.ask_delete();
        } else {
            self.route(OpenWhat::Delete(path));
        }
    }

    fn ask_delete(&mut self) {
        let os = std::env::consts::OS;
        let home = menel_workspace::home(os, &|k| std::env::var(k).ok());
        if let Some(s) = self.settings.as_mut() {
            s.ask_delete(os, home.as_deref());
        }
        self.redraw();
    }

    fn confirm_delete(&mut self) {
        if let Some(ask) = self.settings.as_mut().and_then(Settings::confirm_delete) {
            spawn_workspace_delete(ask, self.proxy.clone());
        }
        self.redraw();
    }

    fn workspace_deleted(&mut self, done: delete::Done) {
        if let Some(s) = self.settings.as_mut()
            && s.finish_delete(&done)
        {
            self.editor_ticket += 1;
            self.follow_seen = None;
        }
        if done.result.is_ok() {
            let name = &done.ask.name;
            if done.ask.stop_sessions {
                // Whatever would spawn a session of it again goes first.
                self.pending
                    .replace(name, workspace::PendingChildren::default());
                self.forgets.add(self.restarts.cancel(name));
            }
            let infos = self.state.infos();
            self.forgets.add(done.ended_sessions(&infos));
            let mut msgs = self.forgets.stop(done.sessions_to_stop(&infos));
            msgs.extend(self.forgets.update(&infos));
            self.send(msgs);
            // A name no workspace has: the reload fills the tree without opening one.
            spawn_known_workspaces(Some(String::new()), self.proxy.clone());
        }
        self.banner(done.banner());
        self.redraw();
    }

    /// The form takes no input: its delete is being confirmed or is under way.
    fn delete_blocks_form(&self) -> bool {
        self.settings.as_ref().is_some_and(|s| {
            s.asking_delete().is_some() || (s.section() == Section::Workspaces && s.is_deleting())
        })
    }

    fn editor_effect(&mut self, effect: editor::Effect) {
        let proxy = self.proxy.clone();
        match effect {
            editor::Effect::None => {}
            editor::Effect::Restart(scope) => self.restart(scope),
            editor::Effect::Browse(b) => self.browse_folder(b),
            editor::Effect::Save(job) => spawn_editor_save(self.editor_ticket, job, proxy),
            editor::Effect::Reload(job) => spawn_editor_reload(self.editor_ticket, job, proxy),
        }
        self.redraw();
    }

    /// Keys while the Settings tab is focused. Ctrl+V pastes too: no terminal is there to take
    /// it. Only the shortcuts that make sense away from a terminal still run. `Alt+←` and `Alt+→`
    /// belong to the session tree while it has the focus, not to the pane focus shortcut.
    fn settings_key(&mut self, key: Key) {
        let ctrl_v = matches!(&key, Key::Char(c) if c.eq_ignore_ascii_case("v"))
            && self.mods.ctrl
            && !self.mods.alt;
        let tree_arrow = self.mods.alt
            && !self.mods.ctrl
            && !self.mods.shift
            && matches!(key, Key::Left | Key::Right)
            && self.settings.as_ref().is_some_and(|s| {
                s.section() == Section::Workspaces && s.editor().is_some_and(Editor::tree_focused)
            });
        let sc = if tree_arrow {
            None
        } else {
            keys::shortcut(&key, self.mods)
        };
        if ctrl_v || sc == Some(Shortcut::Paste) {
            let text = self.clipboard().and_then(|cb| cb.get_text().ok());
            if let Some(t) = text {
                self.settings_insert(&t);
            }
            return self.redraw();
        }
        if let Some(sc) = sc {
            if settings_shortcut(sc) {
                self.run_shortcut(sc);
            }
            return;
        }
        if matches!(key, Key::Escape) && self.settings.as_mut().is_some_and(Settings::cancel_drag) {
            return self.redraw();
        }
        if self.settings.as_ref().and_then(Settings::asking).is_some() {
            match key {
                Key::Enter => self.settings_discard(true),
                Key::Escape => self.settings_discard(false),
                _ => {}
            }
            return;
        }
        if self
            .settings
            .as_ref()
            .is_some_and(|s| s.asking_delete().is_some())
        {
            match key {
                Key::Enter => self.confirm_delete(),
                Key::Escape => {
                    if let Some(s) = self.settings.as_mut() {
                        s.cancel_delete();
                    }
                    self.redraw();
                }
                _ => {}
            }
            return;
        }
        if self.delete_blocks_form() {
            return;
        }
        let section = self.settings.as_ref().map(Settings::section);
        if section == Some(Section::Updates) {
            return self.updates_key(&key);
        }
        let mods = self.mods;
        if section == Some(Section::General) {
            let outcome = self
                .settings
                .as_mut()
                .and_then(Settings::general_mut)
                .map(|g| g.key(&key, mods));
            if let Some(o) = outcome {
                self.general_outcome(o);
            }
            return self.redraw();
        }
        if let Some(effect) = self.editor_mut().map(|e| e.key(&key, mods)) {
            self.editor_effect(effect);
        }
        self.settings_changed();
    }

    /// Committed text for the form of the section that is shown.
    fn settings_insert(&mut self, text: &str) {
        if self.delete_blocks_form() {
            return;
        }
        if self.settings.as_ref().map(Settings::section) == Some(Section::General) {
            if let Some(g) = self.settings.as_mut().and_then(Settings::general_mut) {
                g.insert_text(text);
            }
        } else if let Some(e) = self.editor_mut() {
            e.insert_text(text);
        }
    }

    /// After the form changed: the TOML panel follows the selected session again.
    fn settings_changed(&mut self) {
        if let Some(s) = self.settings.as_mut() {
            s.follow_selection();
        }
        self.redraw();
    }

    /// A click on a control of the form.
    fn editor_hit(&mut self, hit: EditorHit) {
        if self.settings.as_ref().and_then(Settings::asking).is_some() || self.delete_blocks_form()
        {
            return;
        }
        if let Some(effect) = self.editor_mut().map(|e| e.click(&hit)) {
            self.editor_effect(effect);
        }
        self.settings_changed();
    }

    /// A click on a control of the Settings tab outside the form.
    fn settings_hit(&mut self, hit: SettingsHit) {
        match hit {
            SettingsHit::Discard => return self.settings_discard(true),
            SettingsHit::KeepEditing => return self.settings_discard(false),
            _ if self.settings.as_ref().and_then(Settings::asking).is_some() => return,
            SettingsHit::ConfirmDelete => return self.confirm_delete(),
            SettingsHit::CancelDelete => {
                if let Some(s) = self.settings.as_mut() {
                    s.cancel_delete();
                }
            }
            SettingsHit::DeleteToggle(which) => {
                if let Some(s) = self.settings.as_mut() {
                    s.toggle_delete(which);
                }
            }
            _ if self
                .settings
                .as_ref()
                .is_some_and(|s| s.asking_delete().is_some()) => {}
            SettingsHit::DeleteWorkspace => self.ask_delete(),
            SettingsHit::Section(section) => {
                if let Some(s) = self.settings.as_mut() {
                    s.set_section(section);
                }
                self.ensure_general();
            }
            SettingsHit::OpenInPane => self.open_in_pane(),
            SettingsHit::TreeHandle(_) => {}
            SettingsHit::ShowToml(toml) => {
                if let Some(s) = self.settings.as_mut() {
                    s.set_centre_toml(toml);
                }
            }
            SettingsHit::General(field) => {
                let outcome = self
                    .settings
                    .as_mut()
                    .and_then(Settings::general_mut)
                    .map(|g| g.click(field));
                if let Some(o) = outcome {
                    self.general_outcome(o);
                }
            }
            SettingsHit::GeneralOption(i) => {
                if let Some(g) = self.settings.as_mut().and_then(Settings::general_mut) {
                    g.click_option(i);
                }
            }
            SettingsHit::GeneralSave => {
                let outcome = self
                    .settings
                    .as_mut()
                    .and_then(Settings::general_mut)
                    .map(|g| g.save(false));
                if let Some(o) = outcome {
                    self.general_outcome(o);
                }
            }
            SettingsHit::Workspace(row) => {
                if let Some(path) = self.settings.as_ref().and_then(|s| s.row_path(row)) {
                    self.route(OpenWhat::File(path));
                }
            }
            SettingsHit::NewWorkspace => {
                self.palette = Some(Palette::workspace_name());
                self.cancel_held();
            }
            SettingsHit::SaveOpenTabs => self.run_action(Action::SaveAsWorkspace),
            SettingsHit::CheckNow => self.check_updates(),
            SettingsHit::ToggleCheck => self.toggle_check_updates(),
            SettingsHit::AllNotes => {
                let url = format!("https://github.com/{}/releases", menel_update::REPO);
                self.open_url(Some(url), "the release notes");
            }
        }
        self.redraw();
    }

    /// The wheel over the workspace form: one notch moves one block.
    fn wheel_form(&mut self, delta: MouseScrollDelta) -> bool {
        let (x, y) = self.cursor;
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let Some(s) = self.settings.as_ref() else {
            return false;
        };
        if s.section() != Section::Workspaces || s.editor().is_none() {
            return false;
        }
        let area = view::settings_form_area(
            w,
            h,
            self.state.show_right_panel,
            s.centre_toml(),
            &self.cfg,
        );
        if !area.is_some_and(|a| a.contains(x, y)) {
            return false;
        }
        // An open list stays under its select.
        if self.dropdown_open() {
            return true;
        }
        let n = self.wheel_notches(delta);
        if n != 0
            && let Some(s) = self.settings.as_mut()
        {
            s.scroll_form(-(n as isize));
            self.redraw();
        }
        true
    }

    /// The wheel over the TOML panel.
    fn wheel_toml(&mut self, delta: MouseScrollDelta) -> bool {
        let (x, y) = self.cursor;
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let Some((body, _)) = view::settings_toml(w, h, self.state.show_right_panel, &self.cfg)
        else {
            return false;
        };
        if !body.contains(x, y) {
            return false;
        }
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => -y * WHEEL_LINES,
            MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / self.cfg.cell.1,
        };
        let lines = lines.round() as isize;
        if lines != 0
            && let Some(s) = self.settings.as_mut()
        {
            s.scroll_toml(lines);
            self.redraw();
        }
        true
    }

    fn editor_saved(&mut self, ticket: u64, done: SaveDone) {
        let SaveDone {
            doc,
            result,
            start,
            launch,
        } = done;
        self.follow_seen = None;
        let Some(ed) = self.editor_for(ticket) else {
            return;
        };
        match ed.finish_save(doc, result, start) {
            SaveOutcome::Written { path, start, adopt } => {
                spawn_known_workspaces(None, self.proxy.clone());
                let adopted = self.adopt(&adopt);
                match (start, adopted) {
                    (false, Adopted::Unsupported) => self.banner(CANNOT_ADOPT.to_owned()),
                    (false, _) => self.banner(format!("Saved {}", path.display())),
                    (true, adopted) => self.start_saved(&path, launch, adopted, &adopt),
                }
            }
            SaveOutcome::Conflict | SaveOutcome::Failed => {}
        }
        self.redraw();
    }

    /// "Save and start" after the write: spawns the declared sessions that are not booting or
    /// running, like `--workspace`, and goes back to the terminals. Running sessions are left
    /// alone.
    fn start_saved(
        &mut self,
        path: &Path,
        launch: Option<Result<(menel_workspace::Workspace, Vec<String>), String>>,
        adopted: Adopted,
        adoption: &Adoption,
    ) {
        let ws = match launch {
            Some(Ok(ws)) => ws,
            Some(Err(e)) => return self.banner(format!("Saved, but cannot start: {e}")),
            None => return self.banner(format!("Saved {}", path.display())),
        };
        let env_shell = std::env::var("SHELL").ok();
        let mut infos = self.state.infos();
        if adopted == Adopted::Sent {
            infos = workspace::patched_infos(&infos, adoption);
        }
        let l = editor_launch(ws, &infos, std::env::consts::OS, env_shell.as_deref());
        let text = if adopted == Adopted::Unsupported {
            CANNOT_ADOPT.to_owned()
        } else {
            started_banner(path, l.spawned(), &l.warnings)
        };
        self.state.set_workspace(l.name.clone(), l.first);
        self.pending.replace(&l.name, l.pending);
        self.send(l.specs.into_iter().map(ClientMsg::Spawn).collect());
        self.leave_settings();
        self.banner(text);
    }

    /// Sends the `Adopt` of a saved workspace, parents first, when the host can handle them.
    fn adopt(&mut self, adoption: &Adoption) -> Adopted {
        if adoption.items.is_empty() {
            return Adopted::Nothing;
        }
        if !self.adopt_enabled {
            return Adopted::Unsupported;
        }
        let msgs = adoption
            .items
            .iter()
            .map(|i| ClientMsg::Adopt {
                session: i.session,
                group: adoption.group.clone(),
                name: i.name.clone(),
                parent: i.parent,
                color: adoption.color,
            })
            .collect();
        self.send(msgs);
        Adopted::Sent
    }

    fn editor_reloaded(&mut self, ticket: u64, done: ReloadDone) {
        self.follow_seen = None;
        if let Some(ed) = self.editor_for(ticket) {
            ed.finish_reload(done.doc, done.result);
            self.settings_changed();
        }
    }

    // ----- branch switcher -------------------------------------------------------------------

    /// Opens the switcher of `session` at once, loading until the host answers `GitBranches`.
    fn open_switcher(&mut self, session: SessionId) {
        let Some(seed) = self.state.switcher_seed(session) else {
            return;
        };
        self.state.close_search();
        self.send(vec![ClientMsg::GitBranches { session }]);
        self.palette = Some(Palette::switcher(seed));
        self.cancel_held();
        self.last_motion = None;
        self.update_hover();
        self.redraw();
    }

    /// Sends the switch, unless an agent works in the folder and the user has not confirmed it.
    fn git_switch(&mut self, session: SessionId, branch: String, forced: bool) {
        let busy = if forced {
            Vec::new()
        } else {
            self.state.busy_agents(session)
        };
        if busy.is_empty() {
            self.send(vec![ClientMsg::GitSwitch { session, branch }]);
        } else if let Some(p) = self.palette.as_mut() {
            p.confirm_switch(switcher::busy_message(&busy));
        }
    }

    /// New tab of `session`'s project and shell, in the worktree folder `path`.
    fn open_worktree_tab(&mut self, session: SessionId, path: String) {
        let env_shell = std::env::var("SHELL").ok();
        let here = self.state.here_for(
            session,
            &self.default_shell(),
            env_shell.as_deref(),
            std::env::consts::OS,
        );
        match here {
            Some(here) => self.spawn_here(Here {
                cwd: Some(path),
                ..here
            }),
            None => self.banner("The session of that branch is gone".into()),
        }
    }

    /// Gives a Git answer to the switcher that waits for it; with none, a banner shows it.
    fn git_event(&mut self, event: GitEvent) {
        match event {
            GitEvent::Branches(session) => {
                if let (Some(p), Some(b)) =
                    (self.palette.as_mut(), self.state.git_branches(session))
                {
                    p.set_branches(session, b.clone());
                }
            }
            GitEvent::Done(session, result) => {
                let outcome = self
                    .palette
                    .as_mut()
                    .and_then(|p| p.git_done(session, &result));
                match (outcome, result) {
                    (Some(outcome), _) => self.palette_outcome(outcome),
                    (None, Ok(text)) => self.banner(text),
                    (None, Err(e)) if e.message.is_empty() => {
                        self.banner("Git could not do that".into());
                    }
                    (None, Err(e)) => self.banner(e.message),
                }
            }
        }
    }

    // ----- updates ---------------------------------------------------------------------------

    /// Asks the background checker for a check now; the result arrives as `UpdateChecked`.
    fn check_updates(&mut self) {
        self.banner("Checking for updates…".into());
        let queued = self
            .update_check_tx
            .as_ref()
            .is_some_and(|tx| tx.send(()).is_ok());
        if !queued {
            spawn_single_update_check(self.proxy.clone());
        }
    }

    fn update_hit(&mut self, hit: Hit) {
        match hit {
            Hit::VersionMark => self.open_settings(Some(Section::Updates)),
            Hit::UpdateChip => self.updater.toggle_popover(),
            Hit::UpdateLater => self.updater.close(),
            Hit::UpdateDetails => {
                self.updater.close();
                self.open_settings(Some(Section::Updates));
            }
            Hit::UpdateOnClose => {
                let on = self.updater.toggle_on_close();
                self.updater.close();
                self.banner(if on {
                    "The update installs when you close MENEL".into()
                } else {
                    "The update will wait".into()
                });
            }
            Hit::UpdateNotes => self.open_url(self.updater.notes_url(), "the release notes"),
            Hit::UpdateConfirm => self.start_update(),
            _ => {}
        }
        self.redraw();
    }

    /// Opens `url` in the browser; the failure goes to the banner.
    fn open_url(&mut self, url: Option<String>, what: &str) {
        if let Some(url) = url
            && let Err(e) = menel_proc::open_url(&url)
        {
            self.banner(format!("cannot open {what}: {e}"));
        }
    }

    fn start_update(&mut self) {
        if let Some(release) = self.updater.start() {
            spawn_update_worker(release, self.host.clone(), self.proxy.clone());
        }
    }

    /// A click while the popover is open: its own regions and the chip react, any other click
    /// closes it and goes no further.
    fn update_click(&mut self) {
        let (x, y) = self.cursor;
        match self.hit_at(x, y) {
            Some(Hit::UpdatePopover) => {}
            Some(
                hit @ (Hit::UpdateChip
                | Hit::UpdateConfirm
                | Hit::UpdateLater
                | Hit::UpdateOnClose
                | Hit::UpdateDetails
                | Hit::UpdateNotes),
            ) => self.update_hit(hit),
            _ => {
                self.updater.close();
                self.redraw();
            }
        }
    }

    /// Enter does what the primary button does and Escape closes; every other key is swallowed.
    fn update_key(&mut self, key: &Key) {
        match key {
            Key::Enter => match self.updater.view(Instant::now()).state {
                UpdateState::Available { .. } | UpdateState::Failed { .. } => {
                    self.update_hit(Hit::UpdateConfirm);
                }
                UpdateState::Idle => self.update_hit(Hit::UpdateDetails),
                _ => {}
            },
            Key::Escape => self.update_hit(Hit::UpdateLater),
            _ => {}
        }
    }

    /// The update as the view needs it, with the names of the sessions that would end.
    fn update_view(&self, now: Instant) -> UpdateView {
        let mut u = self.updater.view(now);
        u.sessions = settings::running_names(&self.state.infos());
        u
    }

    /// Tells a first start of a new version from the others (`ui-state.toml` keeps the last
    /// version that ran).
    fn start_installed_chip(&mut self) {
        let os = std::env::consts::OS;
        let current = menel_update::CURRENT;
        match first_start(config::load_last_version(os).as_deref(), current) {
            FirstStart::Nothing => {}
            FirstStart::Remember => self.remember_version(),
            FirstStart::Announce => self.updater.announce(current, Instant::now()),
        }
    }

    fn remember_version(&mut self) {
        if let Err(e) = config::save_last_version(std::env::consts::OS, menel_update::CURRENT) {
            eprintln!("menel: cannot save the running version: {e}");
        }
    }

    /// The Installed chip ran its 10 s: forget it and remember the version.
    fn tick_updates(&mut self) {
        if self.updater.tick(Instant::now()) {
            self.remember_version();
            self.redraw();
        }
    }

    /// Writes `[updates] check` and applies it to the running app: the background checker
    /// starts or stops at once.
    fn toggle_check_updates(&mut self) {
        let want = !self.config.check_updates;
        let path = config::path(std::env::consts::OS, &|k| std::env::var(k).ok());
        let result = match path {
            Some(p) => settings::write_check_updates(&p, want),
            None => Err("no config location (set MENEL_CONFIG)".to_owned()),
        };
        if let Some(s) = self.settings.as_mut() {
            s.set_updates_error(result.clone().err());
        }
        if result.is_ok() {
            self.apply_check_updates(want);
            if let Some(g) = self.settings.as_mut().and_then(Settings::general_mut) {
                g.sync_check(want);
            }
        }
    }

    /// Starts or stops the background update checker to match `[updates] check`.
    fn apply_check_updates(&mut self, want: bool) {
        self.config.check_updates = want;
        if want && self.update_check_tx.is_none() {
            let (tx, rx) = channel();
            self.update_check_tx = Some(tx);
            spawn_update_checker(self.proxy.clone(), rx);
        } else if !want {
            self.update_check_tx = None;
        }
    }

    // ----- general, following files, open in pane, restarts ----------------------------------

    fn config_file(&self) -> Option<PathBuf> {
        config::path(std::env::consts::OS, &|k| std::env::var(k).ok())
    }

    /// What the running app uses of the settings the General form edits.
    fn running_general(&self) -> General {
        let c = &self.config;
        General {
            font_family: c.font_family.clone(),
            font_size: Some(c.font_size),
            shell: c.shell.clone(),
            warn_multiline: c.warn_multiline_paste,
            copy_on_select: c.copy_on_select,
            check_updates: c.check_updates,
            editor_command: c.editor_command.clone(),
            title_bar: Some(c.title_bar),
        }
    }

    /// Opens `config.toml` in the General form when that section is shown and has no form.
    fn ensure_general(&mut self) {
        if self
            .settings
            .as_ref()
            .is_none_or(|s| s.section() != Section::General || s.general().is_some())
        {
            return;
        }
        let opened = match self.config_file() {
            Some(path) => GeneralForm::open(
                &path,
                self.running_general(),
                std::env::var("EDITOR").ok(),
                self.default_shell(),
            ),
            None => Err("no config location (set MENEL_CONFIG)".to_owned()),
        };
        if let Some(s) = self.settings.as_mut() {
            s.set_general(opened);
        }
    }

    /// What a key or click on the General form asks of the app.
    fn general_outcome(&mut self, outcome: GeneralOutcome) {
        if outcome != GeneralOutcome::Written {
            return;
        }
        let saved = self
            .settings
            .as_ref()
            .and_then(Settings::general)
            .map(|g| g.saved().clone());
        if let Some(g) = saved {
            self.apply_general(&g);
        }
        self.banner("Saved config.toml".to_owned());
    }

    /// The settings the running app can take at once. The font, the size and the shell are read
    /// at start.
    fn apply_general(&mut self, g: &General) {
        self.config.warn_multiline_paste = g.warn_multiline;
        self.config.copy_on_select = g.copy_on_select;
        self.config.editor_command = g.editor_command.clone();
        self.apply_check_updates(g.check_updates);
    }

    /// Looks at the files the Settings tab shows. `config.toml` is a stat on this thread; the
    /// workspace file goes to a worker, as it may be behind `\\wsl.localhost`.
    fn follow_tick(&mut self) {
        let Some(s) = self.settings.as_mut() else {
            self.follow_due = None;
            return;
        };
        self.follow_due = Some(Instant::now() + FOLLOW_EVERY);
        let polled = s.general_mut().map(GeneralForm::poll);
        let deleting = s.is_deleting();
        let watch = s
            .editor()
            .filter(|e| e.is_ready() && e.exists())
            .map(|e| e.path().to_path_buf());
        match polled {
            Some(Polled::Reloaded) => {
                let saved = self
                    .settings
                    .as_ref()
                    .and_then(Settings::general)
                    .map(|g| g.saved().clone());
                if let Some(g) = saved {
                    self.apply_general(&g);
                }
                self.redraw();
            }
            Some(Polled::Conflict) => self.redraw(),
            Some(Polled::Nothing) => {}
            None => self.ensure_general(),
        }
        if let Some(path) = watch.filter(|_| !self.follow_inflight && !deleting) {
            self.follow_inflight = true;
            let seen = self
                .follow_seen
                .as_ref()
                .filter(|(p, _)| *p == path)
                .map(|(_, st)| *st);
            let (ticket, proxy) = (self.editor_ticket, self.proxy.clone());
            thread::spawn(move || {
                let probe = follow::probe(&path, seen.as_ref());
                let _ = proxy.send_event(UserEvent::Followed {
                    ticket,
                    path,
                    probe,
                });
            });
        }
    }

    /// The answer of a look at the workspace file: reload it, or say it changed under the edits.
    fn followed(&mut self, ticket: u64, path: &Path, probe: follow::Probe) {
        self.follow_inflight = false;
        if ticket != self.editor_ticket {
            return;
        }
        let Some(ed) = self.editor_mut() else {
            return;
        };
        if ed.path() != path {
            return;
        }
        let decision = follow::decide(probe.changed, ed.is_dirty(), !ed.is_ready());
        let effect = match decision {
            Follow::Nothing => editor::Effect::None,
            Follow::Reload => ed.reload_now(),
            Follow::Conflict => {
                ed.disk_conflict();
                editor::Effect::None
            }
        };
        self.follow_seen = match (decision, probe.now) {
            (Follow::Reload, _) | (_, None) => None,
            (_, Some(now)) => Some((path.to_path_buf(), now)),
        };
        self.editor_effect(effect);
    }

    /// "Open in pane ↗": a new session, in the workspace's project, runs the editor on the file of
    /// the section shown, and takes the focus.
    fn open_in_pane(&mut self) {
        let Some(s) = self.settings.as_ref() else {
            return;
        };
        let (file, group, shell) = match (s.section(), s.editor()) {
            (Section::Workspaces, Some(ed)) if ed.exists() => (
                ed.path().to_path_buf(),
                Some(ed.opened_name().to_owned()).filter(|n| !n.is_empty()),
                ed.default_shell().map(str::to_owned),
            ),
            (Section::Workspaces, Some(_)) => {
                return self.banner("Save the workspace before opening its file".to_owned());
            }
            (Section::General, _) => match self.config_file() {
                Some(path) => (path, None, None),
                None => return self.banner("No config location (set MENEL_CONFIG)".to_owned()),
            },
            _ => return,
        };
        let os = std::env::consts::OS;
        let shell = shell.unwrap_or_else(|| self.default_shell());
        let (kind, _, _) = menel_workspace::resolve_shell(&shell, os);
        let env_editor = std::env::var("EDITOR").ok();
        let editor = config::editor_command_for(
            self.config.editor_command.as_deref(),
            env_editor.as_deref(),
            open_pane::is_wsl_shell(&shell),
            os,
        );
        let Some(cmd) = open_pane::edit_command(&editor, &file, &kind) else {
            return self.banner("The editor command is empty".to_owned());
        };
        let stem = file
            .file_stem()
            .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
        let home = user_home();
        let mut spec = self.state.new_session_spec(
            os,
            &shell,
            None,
            Some(&format!("edit-{stem}")),
            group.as_deref(),
            home.as_deref(),
        );
        spec.program = cmd.program;
        spec.args = cmd.args;
        self.send(vec![ClientMsg::Spawn(spec)]);
        self.leave_settings();
    }

    /// "Restart now" and "Restart changed": reads the file for the current declarations, then
    /// kills the running sessions of `scope` and spawns them again when the host reports them
    /// ended.
    fn restart(&mut self, scope: RestartScope) {
        let infos = self.state.infos();
        let Some(ed) = self.settings.as_ref().and_then(Settings::editor) else {
            return;
        };
        let group = ed.opened_name().to_owned();
        let running = settings::declared_running(&infos, &group);
        let mut names = ed.stale_names(&running);
        if scope == RestartScope::Selected {
            names.retain(|n| ed.selected_session() == Some(n.as_str()));
        }
        if names.is_empty() {
            return;
        }
        let path = ed.path().to_path_buf();
        let shell = self.default_shell();
        let proxy = self.proxy.clone();
        thread::spawn(move || {
            let result = menel_workspace::Workspace::load(&path)
                .map(|(ws, _)| ws.sessions(std::env::consts::OS, &shell))
                .map_err(|e| format!("menel.toml: {e}"));
            let _ = proxy.send_event(UserEvent::RestartPlan {
                group,
                names,
                result,
            });
        });
    }

    fn restart_plan(
        &mut self,
        group: &str,
        names: &[String],
        result: Result<Vec<DeclaredSession>, String>,
    ) {
        let declared = match result {
            Ok(d) => d,
            Err(e) => return self.banner(format!("Cannot restart: {e}")),
        };
        let kills =
            self.restarts
                .plan(&declared, names, &self.state.infos(), group, Instant::now());
        if kills.is_empty() {
            return self.banner("Nothing to restart".to_owned());
        }
        if let Some(ed) = self.editor_mut() {
            ed.mark_started(names);
        }
        self.banner(format!("Restarting {} session(s)", kills.len()));
        self.send(
            kills
                .into_iter()
                .map(|session| ClientMsg::Kill { session })
                .collect(),
        );
        self.redraw();
    }

    /// Gives up the restarts whose old session never ended.
    fn expire_restarts(&mut self) {
        let gone = self.restarts.expire(Instant::now());
        if !gone.is_empty() {
            self.banner(format!("Could not restart {}", gone.join(", ")));
        }
    }

    /// Tab moves between the controls of the Updates section; Enter and Space press the focused
    /// one.
    fn updates_key(&mut self, key: &Key) {
        let controls = settings::updates_controls(&self.updater.view(Instant::now()));
        let delta = if self.mods.shift { -1 } else { 1 };
        let press = match key {
            Key::Tab if !self.mods.ctrl && !self.mods.alt => {
                if let Some(s) = self.settings.as_mut() {
                    s.move_updates_focus(&controls, delta);
                }
                None
            }
            Key::Enter => self.settings.as_ref().and_then(Settings::updates_focus),
            Key::Char(c) if c == " " => self.settings.as_ref().and_then(Settings::updates_focus),
            _ => None,
        };
        match press {
            Some(UpdatesFocus::CheckNow) => self.settings_hit(SettingsHit::CheckNow),
            Some(UpdatesFocus::Switch) => self.settings_hit(SettingsHit::ToggleCheck),
            Some(UpdatesFocus::UpdateNow) => self.update_hit(Hit::UpdateConfirm),
            Some(UpdatesFocus::Notes) => self.settings_hit(SettingsHit::AllNotes),
            None => {}
        }
        self.redraw();
    }

    /// Acts on a caption button released over the button that got the press.
    fn caption_action(&mut self, kind: CaptionKind) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        match kind {
            CaptionKind::Minimize => window.set_minimized(true),
            CaptionKind::Maximize => window.set_maximized(!window.is_maximized()),
            CaptionKind::Close => self.close_pending = true,
        }
    }

    fn set_caption_hover(&mut self, hover: Option<CaptionKind>) {
        if self.cfg.title_bar.hover != hover {
            self.cfg.title_bar.hover = hover;
            self.redraw();
        }
    }

    /// Gives the window the drag and maximise regions of the last frame when they changed.
    fn send_caption_regions(&mut self) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        let tb = self.cfg.title_bar;
        let regions = (tb.integrated && !tb.fullscreen).then(|| {
            caption_regions(
                &view::caption_layout(&self.hits),
                window.scale_factor() as f32,
            )
        });
        if self.sent_regions.as_ref() != Some(&regions) {
            menel_window::set_caption_regions(window, self.window_bar, regions.as_ref());
            self.sent_regions = Some(regions);
        }
    }

    fn set_window_title(&mut self, focused: Option<&str>) {
        let title = window_title(focused);
        if title != self.window_title {
            if let Some(w) = &self.window {
                w.set_title(&title);
            }
            self.window_title = title;
        }
    }

    /// The window's close button. When the user chose to install the update on close, the
    /// update runs first with its progress in the chip and the process exits when it is done;
    /// the host connection drops meanwhile and nothing needs the UI thread to wait.
    fn close_requested(&mut self, event_loop: &ActiveEventLoop) {
        if self.closing_for_update {
            self.banner("Installing the update; MENEL closes when it is done".into());
            return self.redraw();
        }
        if self.updater.on_close_pending() {
            self.closing_for_update = true;
            self.start_update();
            if self.updater.is_busy() {
                return self.redraw();
            }
            self.closing_for_update = false;
        }
        event_loop.exit();
    }

    fn update_done(&mut self, event_loop: &ActiveEventLoop, result: Result<Applied, UpdateError>) {
        match result {
            Ok(applied) => {
                if let Some(e) = &applied.guest_error {
                    eprintln!("menel: the update was installed, but the WSL guest was not: {e}");
                }
                if self.closing_for_update {
                    event_loop.exit();
                    return;
                }
                match relaunch() {
                    Ok(()) => {
                        event_loop.exit();
                        return;
                    }
                    Err(e) => {
                        self.updater.installed();
                        self.banner(format!(
                            "MENEL v{} is installed; restart MENEL to use it ({e})",
                            applied.version
                        ));
                    }
                }
            }
            Err(e) => {
                self.closing_for_update = false;
                self.updater.failed(&e);
            }
        }
        if self.retry_pending {
            self.request_reconnect();
        }
        self.redraw();
    }

    fn palette_key(&mut self, key: Key) {
        if keys::shortcut(&key, self.mods) == Some(Shortcut::Paste) {
            let text = self.clipboard().and_then(|cb| cb.get_text().ok());
            let outcome = match (text, self.palette.as_mut()) {
                (Some(t), Some(p)) => p.insert_text(&t),
                _ => Outcome::Stay,
            };
            self.palette_outcome(outcome);
            return;
        }
        let mods = self.mods;
        let Some(outcome) = self.palette.as_mut().map(|p| p.key(&key, mods)) else {
            return;
        };
        self.palette_outcome(outcome);
    }

    fn palette_click(&mut self) {
        let (x, y) = self.cursor;
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.hit.clone());
        let outcome = match (hit, self.palette.as_mut()) {
            (Some(Hit::PaletteItem(i)), Some(p)) => p.click(i),
            (Some(Hit::PaletteAction(i)), Some(p)) => p.click_action(i),
            (Some(Hit::Folder(h)), Some(p)) => p.folder_hit(&h),
            (Some(Hit::PaletteDismiss), _) => Outcome::Close,
            _ => return,
        };
        self.palette_outcome(outcome);
    }

    /// Cleans up the previous update's leftovers and starts the automatic checker (unless
    /// `[updates] check = false`).
    fn start_update_threads(&mut self) {
        thread::spawn(|| {
            if let Ok(dir) = menel_update::bin_dir() {
                menel_update::cleanup_old(&dir);
            }
        });
        self.start_installed_chip();
        if self.config.check_updates {
            let (tx, rx) = channel();
            self.update_check_tx = Some(tx);
            spawn_update_checker(self.proxy.clone(), rx);
        }
    }

    /// Applies `font_family` to the renderer; the warning when the font is not installed.
    fn apply_font_family(&mut self) -> Option<String> {
        let family = self.config.font_family.clone();
        let renderer = self.renderer.as_mut()?;
        if renderer.set_mono_family(family.as_deref()) {
            None
        } else {
            Some(format!(
                "font `{}` is not installed, using the default",
                family.unwrap_or_default()
            ))
        }
    }

    fn reload_config(&mut self) {
        let (config, path, mut messages) = config::load(std::env::consts::OS);
        self.config = config;
        self.font_px = self.config.font_size;
        messages.extend(self.apply_font_family());
        self.relayout();
        let text = if messages.is_empty() {
            match &path {
                Some(p) if p.exists() => format!("Config reloaded from {}", p.display()),
                Some(p) => format!("No config file at {}, using defaults", p.display()),
                None => "No config location (set MENEL_CONFIG)".to_owned(),
            }
        } else {
            messages.join("; ")
        };
        self.banner(text);
        self.redraw();
    }

    /// The topmost clickable region of the last frame at `(x, y)`.
    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.hit.clone())
    }

    /// A select list is open and shown. A list left open in a hidden Settings tab does not
    /// count: it must not take clicks meant for the terminals.
    fn dropdown_open(&self) -> bool {
        self.in_settings()
            && self.settings.as_ref().is_some_and(|s| {
                s.editor().is_some_and(Editor::dropdown_open)
                    || s.general().is_some_and(GeneralForm::dropdown_open)
            })
    }

    fn click(&mut self) {
        let (x, y) = self.cursor;
        let hit = self.hit_at(x, y);
        let on_option = matches!(
            hit,
            Some(Hit::Editor(EditorHit::Option(_)) | Hit::Settings(SettingsHit::GeneralOption(_)))
        );
        // An open select list is modal: a click outside it only closes it.
        if !on_option && self.settings.as_mut().is_some_and(Settings::close_dropdown) {
            return self.redraw();
        }
        let Some(hit) = hit else {
            return;
        };
        match hit {
            Hit::Session(id) | Hit::Pane(id) | Hit::Tab(id) => {
                self.leave_settings();
                if self.state.focus(id) {
                    self.after_change(Vec::new());
                }
            }
            Hit::NewSession if std::env::consts::OS == "windows" => self.open_shell_menu(),
            Hit::NewSession => {
                self.leave_settings();
                self.spawn_session();
            }
            Hit::NewTabIn(group) => {
                self.leave_settings();
                self.spawn_tab_in(&group);
            }
            Hit::SettingsTab => {
                if let Some(s) = self.settings.as_mut() {
                    s.focus();
                }
                self.redraw();
            }
            Hit::CloseSettings => self.close_settings(),
            Hit::ToggleProject(group) => {
                self.state.toggle_group(&group);
                self.redraw();
            }
            Hit::Preset(p) => {
                self.state.set_preset(p);
                self.after_change(Vec::new());
            }
            // Handled by `picker_click` while the picker is open, the only time it is drawn.
            Hit::SplitTo(_) => {}
            // Handled by `shell_menu_click`, as the split picker's.
            Hit::NewSessionShell(_) => {}
            Hit::CloseTab(id) => {
                if self.state.focus(id) {
                    self.after_change(Vec::new());
                }
                self.kill_focused();
            }
            Hit::ToggleRightPanel => {
                self.state.toggle_right_panel();
                self.after_change(Vec::new());
            }
            Hit::ToggleSidebar => {
                self.state.toggle_sidebar();
                self.after_change(Vec::new());
            }
            Hit::AttentionOpen(id) => {
                self.leave_settings();
                let msgs = self.state.open_attention(id);
                self.after_change(msgs);
            }
            Hit::AttentionDismiss(id) => {
                let msg = self.state.ack(id);
                self.send(vec![msg]);
            }
            Hit::OpenPalette => {
                if self.palette.is_none() {
                    self.toggle_palette();
                }
            }
            // Handled by `palette_click` before a click gets here.
            Hit::PaletteItem(_) | Hit::PaletteAction(_) | Hit::PaletteDismiss | Hit::Folder(_) => {}
            Hit::GitChip(session) => self.open_switcher(session),
            Hit::EditWorkspace(group) => self.edit_workspace(Some(group)),
            Hit::Editor(hit) => self.editor_hit(hit),
            Hit::Settings(hit) => self.settings_hit(hit),
            Hit::VersionMark
            | Hit::UpdateChip
            | Hit::UpdatePopover
            | Hit::UpdateConfirm
            | Hit::UpdateLater
            | Hit::UpdateOnClose
            | Hit::UpdateDetails
            | Hit::UpdateNotes => self.update_hit(hit),
            // Caption buttons act on release and the drag area on press (`mouse_press`).
            Hit::Caption(_) | Hit::TitleDrag => {}
        }
    }

    // ----- mouse -----------------------------------------------------------------------------

    /// Visible sessions with their content rects, from the current layout.
    fn panes(&self) -> Vec<(SessionId, Rect)> {
        if self.in_settings() {
            return Vec::new();
        }
        let tree = self.state.current_tree();
        let visible = tree.as_ref().map(layout::leaves).unwrap_or_default();
        let rects = view::pane_rects(
            self.size.0 as f32,
            self.size.1 as f32,
            tree.as_ref(),
            self.state.show_right_panel,
            &self.cfg,
        );
        visible.into_iter().zip(rects).collect()
    }

    /// Visible sessions with their outer rects (card and header), from the current layout.
    fn pane_outers(&self) -> Vec<(SessionId, Rect)> {
        if self.in_settings() {
            return Vec::new();
        }
        let tree = self.state.current_tree();
        let visible = tree.as_ref().map(layout::leaves).unwrap_or_default();
        let outers = view::pane_outers(
            self.size.0 as f32,
            self.size.1 as f32,
            tree.as_ref(),
            self.state.show_right_panel,
            &self.cfg,
        );
        visible.into_iter().zip(outers).collect()
    }

    fn divider_at(&self, x: f32, y: f32) -> Option<layout::Divider> {
        if self.in_settings() {
            return None;
        }
        let tree = self.state.current_tree()?;
        let area = view::layout_area(
            self.size.0 as f32,
            self.size.1 as f32,
            self.state.show_right_panel,
            &self.cfg,
        );
        layout::dividers(&tree, area, view::layout_gap(&self.cfg))
            .into_iter()
            .find(|d| d.rect.contains(x, y))
    }

    /// Starts a divider drag or a pending dock drag when the left button went down on one.
    fn begin_chrome_drag(&mut self) -> bool {
        let start @ (x, y) = self.cursor;
        if let Some(d) = self.divider_at(x, y)
            && let Some(tree) = self.state.current_tree()
        {
            self.state.set_resize_frozen(true);
            // The release does the one resize, which also covers pending keyboard steps.
            self.resize_deadline = None;
            self.held = Some(Held::Divider {
                path: d.path,
                index: d.index,
                axis: d.axis,
                start,
                tree,
            });
            return true;
        }
        let header_h = view::pane_header_h(&self.cfg);
        let on_header = self.pane_outers().into_iter().find_map(|(id, o)| {
            let header = Rect { h: header_h, ..o };
            let top = matches!(self.hit_at(x, y), Some(Hit::Pane(p)) if p == id);
            (top && header.contains(x, y)).then_some(id)
        });
        let on_tab = match self.hit_at(x, y) {
            Some(Hit::Tab(id)) => Some(id),
            _ => None,
        };
        match (on_header, on_tab) {
            (Some(source), _) => {
                self.held = Some(Held::Pending {
                    source,
                    start,
                    from_tab: false,
                });
                true
            }
            (None, Some(source)) => {
                self.held = Some(Held::Pending {
                    source,
                    start,
                    from_tab: true,
                });
                true
            }
            (None, None) => false,
        }
    }

    /// Moves the held divider to the pointer. Only the layout changes: no `Resize` goes out while
    /// the state is frozen.
    fn drag_divider(&mut self) {
        let Some(Held::Divider {
            path,
            index,
            axis,
            start,
            tree,
        }) = self.held.clone()
        else {
            return;
        };
        let (x, y) = self.cursor;
        let delta = match axis {
            Axis::Row => x - start.0,
            Axis::Column => y - start.1,
        };
        let area = view::layout_area(
            self.size.0 as f32,
            self.size.1 as f32,
            self.state.show_right_panel,
            &self.cfg,
        );
        let moved = layout::move_divider(
            tree,
            &path,
            index,
            delta,
            area,
            view::layout_gap(&self.cfg),
            view::min_pane(&self.cfg),
        );
        if self.state.current_tree().as_ref() != Some(&moved) {
            self.state.set_custom_tree(moved);
            self.relayout();
            self.redraw();
        }
    }

    fn drop_target(&self, source: SessionId) -> Option<(SessionId, DropZone)> {
        let (x, y) = self.cursor;
        layout::drop_target(&self.pane_outers(), source, x, y)
    }

    /// The preview rectangle while a pane or tab is dragged over a pane.
    fn drop_preview(&self) -> Option<Rect> {
        let Some(Held::Dock { source, .. }) = self.held else {
            return None;
        };
        if self.reordering_tab() {
            return None;
        }
        let (target, zone) = self.drop_target(source)?;
        let (_, outer) = self
            .pane_outers()
            .into_iter()
            .find(|(id, _)| *id == target)?;
        Some(view::drop_preview_rect(outer, zone, &self.cfg))
    }

    /// A tab is being dragged and the pointer is over the tab bar: the drop reorders.
    fn reordering_tab(&self) -> bool {
        let Some(Held::Dock { from_tab: true, .. }) = self.held else {
            return false;
        };
        let (x, y) = self.cursor;
        view::tab_bar_rect(
            self.size.0 as f32,
            self.size.1 as f32,
            self.state.show_right_panel,
            &self.cfg,
        )
        .contains(x, y)
    }

    /// Where a tab dropped at the pointer would go: the x of the insertion mark and the top-level
    /// tab it goes before (`None`: last). Uses the tabs drawn in the last frame.
    fn tab_insertion(&self) -> Option<(f32, Option<SessionId>)> {
        let mut tabs: Vec<(SessionId, Rect)> = self
            .hits
            .iter()
            .filter_map(|h| match h.hit {
                Hit::Tab(id) => Some((id, h.rect)),
                _ => None,
            })
            .collect();
        tabs.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        let x = self.cursor.0;
        let before = tabs
            .iter()
            .find(|(id, r)| r.x + r.w / 2.0 > x && self.state.top_level_of(*id) == Some(*id));
        match before {
            Some((id, r)) => Some((r.x, Some(*id))),
            None => tabs.last().map(|(_, r)| (r.x + r.w, None)),
        }
    }

    fn finish_dock(&mut self, source: SessionId, from_tab: bool) {
        if from_tab && self.reordering_tab() {
            if let Some((_, before)) = self.tab_insertion() {
                self.state.move_tab(source, before);
                self.after_change(Vec::new());
            } else {
                self.redraw();
            }
            return;
        }
        match self.drop_target(source) {
            Some((target, zone)) if self.state.dock(source, target, zone) => {
                self.after_change(Vec::new());
            }
            Some(_) => {
                self.banner("No room to dock the pane there".into());
                self.redraw();
            }
            None => self.redraw(),
        }
    }

    // ----- shell menu ------------------------------------------------------------------------

    fn open_shell_menu(&mut self) {
        let (choices, current) =
            shells::new_session_choices(&self.distros, self.pwsh, &self.default_shell());
        let (labels, shells) = choices.into_iter().map(|c| (c.label, c.shell)).unzip();
        self.state.close_search();
        self.cancel_held();
        self.last_motion = None;
        self.picker = None;
        self.shell_menu = Some(ShellMenu {
            list: Dropdown::new(labels, current),
            shells,
        });
        self.update_hover();
        spawn_shell_list(self.proxy.clone());
        self.redraw();
    }

    fn shell_menu_key(&mut self, key: &Key) {
        let Some(menu) = self.shell_menu.as_mut() else {
            return;
        };
        match menu.list.key(key) {
            Step::Stay => self.redraw(),
            Step::Pick(i) => self.choose_shell(i),
            Step::Close => {
                self.shell_menu = None;
                self.redraw();
            }
        }
    }

    fn shell_menu_click(&mut self, button: MouseButton) {
        let (x, y) = self.cursor;
        match self.hit_at(x, y) {
            Some(Hit::NewSessionShell(i)) if button == MouseButton::Left => self.choose_shell(i),
            _ => {
                self.shell_menu = None;
                self.redraw();
            }
        }
    }

    fn choose_shell(&mut self, index: usize) {
        let Some(menu) = self.shell_menu.take() else {
            return;
        };
        if let Some(shell) = menu.shells.get(index) {
            self.leave_settings();
            self.spawn(shell, None, None, None);
        }
        self.redraw();
    }

    // ----- split picker ----------------------------------------------------------------------

    fn open_picker(&mut self) {
        let focused = self
            .state
            .focused
            .filter(|f| self.state.visible().contains(f));
        match focused {
            None => self.banner("No pane to split".into()),
            Some(_) if self.state.visible().len() >= layout::MAX_PANES => {
                self.banner(format!(
                    "A layout shows at most {} panes",
                    layout::MAX_PANES
                ));
            }
            Some(id) => {
                self.state.close_search();
                self.cancel_held();
                self.last_motion = None;
                self.picker = Some(id);
                self.update_hover();
            }
        }
        self.redraw();
    }

    fn picker_key(&mut self, key: &Key) {
        match key {
            Key::Left => self.choose_split(Side::Left),
            Key::Right => self.choose_split(Side::Right),
            Key::Up => self.choose_split(Side::Up),
            Key::Down => self.choose_split(Side::Down),
            Key::Escape => {
                self.picker = None;
                self.redraw();
            }
            _ => {}
        }
    }

    fn picker_click(&mut self, button: MouseButton) {
        let (x, y) = self.cursor;
        match self.hit_at(x, y) {
            Some(Hit::SplitTo(side)) if button == MouseButton::Left => self.choose_split(side),
            _ => {
                self.picker = None;
                self.redraw();
            }
        }
    }

    /// Opens a new tab like "New tab here", on `side` of the pane the picker is over.
    fn choose_split(&mut self, side: Side) {
        let Some(id) = self.picker.take() else {
            return;
        };
        if self.state.focused == Some(id) {
            self.spawn_tab_here();
            self.state.split_pending(side);
        }
        self.redraw();
    }

    /// The pane content under the cursor: session, rect and cell.
    fn pane_at(&self) -> Option<(SessionId, Rect, (u16, u16))> {
        let (x, y) = self.cursor;
        self.panes().into_iter().find_map(|(id, r)| {
            selection::cell_at(&r, self.cfg.cell, x, y).map(|cell| (id, r, cell))
        })
    }

    fn send_to(&mut self, session: SessionId, bytes: Vec<u8>) {
        self.send(vec![ClientMsg::Input { session, bytes }]);
    }

    fn mouse_button(&mut self, st: ElementState, button: MouseButton) {
        if self.updater.popover_open() {
            if st == ElementState::Pressed && button == MouseButton::Left {
                self.update_click();
            }
            return;
        }
        if self.palette.is_some() {
            if st == ElementState::Pressed && button == MouseButton::Left {
                self.palette_click();
            }
            return;
        }
        if self.shell_menu.is_some() {
            if st == ElementState::Pressed {
                self.shell_menu_click(button);
            }
            return;
        }
        if self.picker.is_some() {
            if st == ElementState::Pressed {
                self.picker_click(button);
            }
            return;
        }
        let btn = match button {
            MouseButton::Left => MouseBtn::Left,
            MouseButton::Right => MouseBtn::Right,
            MouseButton::Middle => MouseBtn::Middle,
            _ => return,
        };
        if st == ElementState::Released {
            self.mouse_release(btn);
        } else {
            self.mouse_press(btn);
        }
    }

    fn mouse_release(&mut self, btn: MouseBtn) {
        self.last_motion = None;
        if btn == MouseBtn::Left
            && let Some(kind) = self.caption_pressed.take()
        {
            let (x, y) = self.cursor;
            if self.hit_at(x, y) == Some(Hit::Caption(kind)) {
                self.caption_action(kind);
            }
            return;
        }
        if btn == MouseBtn::Left && self.settings.as_ref().is_some_and(Settings::is_dragging) {
            return self.finish_tree_drag();
        }
        match self.held.clone() {
            Some(Held::Select) if btn == MouseBtn::Left => {
                self.held = None;
                self.state.selection_release();
                self.copy_on_select();
            }
            Some(Held::Divider { .. }) if btn == MouseBtn::Left => {
                self.cancel_held();
                self.update_cursor();
            }
            Some(Held::Pending { .. }) if btn == MouseBtn::Left => {
                self.held = None;
                self.click();
            }
            Some(Held::Dock { source, from_tab }) if btn == MouseBtn::Left => {
                self.held = None;
                self.finish_dock(source, from_tab);
            }
            Some(Held::Report(session, b)) if b == btn => {
                self.held = None;
                let Some((_, rect)) = self.panes().into_iter().find(|(id, _)| *id == session)
                else {
                    return;
                };
                let (x, y) = self.cursor;
                let (col, row) = selection::cell_clamped(&rect, self.cfg.cell, x, y);
                let modes = self.state.session_modes(session).unwrap_or_default();
                if modes.mouse_reporting
                    && let Some(bytes) =
                        input::encode_mouse(MouseEvent::Release(btn), self.mods, col, row, modes)
                {
                    self.send_to(session, bytes);
                }
            }
            _ => {}
        }
    }

    /// Copies the finished mouse selection when `[selection] copy_on_select` is on; the
    /// selection stays highlighted. Does nothing when no text is selected (a plain click).
    fn copy_on_select(&mut self) {
        if !self.config.copy_on_select {
            return;
        }
        if let Some(text) = self.state.selected_text() {
            self.copy_text(text, None);
        }
    }

    /// A left press on the title bar's drag area when the app moves the window: a second press
    /// within the double-click interval toggles maximise, any other starts the drag.
    fn title_press(&mut self) {
        let Some(window) = self.window.as_ref() else {
            return;
        };
        if self
            .title_clicks
            .register(Instant::now(), SessionId(0), (0, 0))
            == 2
        {
            window.set_maximized(!window.is_maximized());
        } else if let Err(e) = window.drag_window() {
            eprintln!("menel: cannot start the window drag: {e}");
        }
    }

    fn mouse_press(&mut self, btn: MouseBtn) {
        self.last_motion = None;
        let (cx, cy) = self.cursor;
        // An open select list takes the press before drags, panes and the tree start anything.
        if self.dropdown_open() {
            if btn == MouseBtn::Left {
                self.click();
            } else if let Some(s) = self.settings.as_mut() {
                s.close_dropdown();
                self.redraw();
            }
            return;
        }
        if btn == MouseBtn::Left
            && self.in_settings()
            && self.settings.as_ref().and_then(Settings::asking).is_none()
            && !self.delete_blocks_form()
            && let Some(Hit::Settings(SettingsHit::TreeHandle(n))) = self.hit_at(cx, cy)
        {
            if let Some(s) = self.settings.as_mut() {
                s.begin_drag(n);
            }
            self.tree_press = Some((cx, cy));
            return self.redraw();
        }
        if btn == MouseBtn::Left {
            match self.hit_at(cx, cy) {
                Some(Hit::Caption(kind)) => {
                    self.caption_pressed = Some(kind);
                    return;
                }
                Some(Hit::TitleDrag) if menel_window::app_starts_drag(self.window_bar) => {
                    return self.title_press();
                }
                _ => {}
            }
        }
        if btn == MouseBtn::Left && self.begin_chrome_drag() {
            self.update_cursor();
            return;
        }
        let Some((id, _, (col, row))) = self.pane_at() else {
            // Chrome: sidebar, buttons, pane headers.
            if btn == MouseBtn::Left {
                self.click();
            }
            return;
        };
        let modes = self.state.session_modes(id).unwrap_or_default();
        if self.state.focus(id) {
            self.after_change(Vec::new());
        }
        if opens_link(btn, self.mods)
            && let Some(link) = self.state.link_at(id, col, row)
        {
            self.open_link(&link.uri);
            return;
        }
        // Shift always selects, whatever the program asked for.
        if modes.mouse_reporting && !self.mods.shift {
            if let Some(bytes) =
                input::encode_mouse(MouseEvent::Press(btn), self.mods, col, row, modes)
            {
                self.send_to(id, bytes);
            }
            self.held = Some(Held::Report(id, btn));
            return;
        }
        match btn {
            MouseBtn::Left => {
                let count = self.clicks.register(Instant::now(), id, (col, row));
                self.state.selection_press(id, col, row, count);
                self.held = (count == 1).then_some(Held::Select);
                if count > 1 {
                    self.copy_on_select();
                }
                self.redraw();
            }
            MouseBtn::Right => {
                if self.state.selection.is_some() {
                    if let Some(text) = self.state.selected_text() {
                        self.copy_text(text, None);
                    }
                    self.state.clear_selection();
                    self.redraw();
                } else {
                    self.paste();
                }
            }
            MouseBtn::Middle => {}
        }
    }

    fn open_link(&mut self, uri: &str) {
        let text = if !links::openable(uri) {
            "MENEL only opens http and https links".to_owned()
        } else {
            match menel_proc::open_url(uri) {
                Ok(()) => format!("Opening {uri}"),
                Err(e) => format!("cannot open the link: {e}"),
            }
        };
        self.banner(text);
        self.redraw();
    }

    /// Highlights the link under the pointer while Ctrl is held (Shift means "select").
    fn update_hover(&mut self) {
        let eligible =
            self.mods.ctrl && !self.mods.shift && self.palette.is_none() && self.held.is_none();
        let target = if eligible { self.pane_at() } else { None }.map(|(id, _, cell)| (id, cell));
        // The state drops the link on output or scroll; look again then, even in the same cell.
        if target == self.hover_probe && self.state.has_hover_link() == self.pointer_cursor {
            return;
        }
        self.hover_probe = target;
        let link =
            target.and_then(|(id, (col, row))| self.state.link_at(id, col, row).map(|l| (id, l)));
        self.apply_hover(link);
    }

    fn clear_hover(&mut self) {
        self.hover_probe = None;
        self.apply_hover(None);
    }

    fn apply_hover(&mut self, link: Option<(SessionId, menel_core::Link)>) {
        let hovered = link.is_some();
        if self.state.set_hover_link(link) {
            self.redraw();
        }
        self.pointer_cursor = hovered;
        self.update_cursor();
    }

    /// Sets the window's cursor icon when it changes: a resize arrow over or while dragging a
    /// divider, a hand over a link, the arrow otherwise.
    fn update_cursor(&mut self) {
        let (x, y) = self.cursor;
        let axis = match &self.held {
            Some(Held::Divider { axis, .. }) => Some(*axis),
            Some(_) => None,
            None if self.palette.is_some()
                || self.picker.is_some()
                || self.shell_menu.is_some()
                || self.updater.popover_open() =>
            {
                None
            }
            None => self.divider_at(x, y).map(|d| d.axis),
        };
        let icon = match axis {
            Some(Axis::Row) => CursorIcon::EwResize,
            Some(Axis::Column) => CursorIcon::NsResize,
            None if self.pointer_cursor => CursorIcon::Pointer,
            None => CursorIcon::Default,
        };
        if icon != self.cursor_icon {
            self.cursor_icon = icon;
            if let Some(w) = &self.window {
                w.set_cursor(icon);
            }
        }
    }

    fn pointer_moved(&mut self) {
        if self.palette.is_some() {
            let (x, y) = self.cursor;
            self.pointer_cursor = matches!(
                self.hit_at(x, y),
                Some(Hit::PaletteItem(_) | Hit::PaletteAction(_) | Hit::Folder(_))
            );
        }
        self.update_cursor();
        let overlay = self.palette.is_some()
            || self.updater.popover_open()
            || self.picker.is_some()
            || self.shell_menu.is_some();
        let (x, y) = self.cursor;
        let hover = match self.hit_at(x, y) {
            Some(Hit::Caption(kind)) if !overlay => Some(kind),
            _ => None,
        };
        self.set_caption_hover(hover);
        if overlay {
            return;
        }
        if self.settings.as_ref().is_some_and(Settings::is_dragging) {
            return self.drag_tree();
        }
        self.update_hover();
        match &self.held {
            Some(Held::Select) => self.drag_selection(),
            Some(Held::Report(session, btn)) => {
                let (session, btn) = (*session, *btn);
                self.report_motion(session, Some(btn));
            }
            Some(Held::Divider { .. }) => self.drag_divider(),
            Some(Held::Pending {
                source,
                start,
                from_tab,
            }) => {
                let (source, start, from_tab) = (*source, *start, *from_tab);
                let (dx, dy) = (self.cursor.0 - start.0, self.cursor.1 - start.1);
                if dx.hypot(dy) > DRAG_SLOP * self.cfg.scale {
                    self.held = Some(Held::Dock { source, from_tab });
                    self.redraw();
                }
            }
            Some(Held::Dock { .. }) => self.redraw(),
            None => self.report_hover(),
        }
    }

    /// A session card is being dragged: the card under the pointer and the part of it say where it
    /// would drop.
    fn drag_tree(&mut self) {
        let (x, y) = self.cursor;
        // The cards collapse once a drag starts: a click that jitters must not move them.
        if let Some((sx, sy)) = self.tree_press {
            if (x - sx).hypot(y - sy) <= DRAG_SLOP * self.cfg.scale {
                return;
            }
            self.tree_press = None;
        }
        let row = self.hits.iter().rev().find_map(|h| match h.hit {
            Hit::Editor(EditorHit::Session(n)) if h.rect.contains(x, y) => {
                Some((n, (y - h.rect.y) / h.rect.h.max(1.0)))
            }
            _ => None,
        });
        if let Some(s) = self.settings.as_mut() {
            s.drag_over(row);
        }
        self.redraw();
    }

    /// The release of a tree drag: drops the session, or selects it when the pointer never moved.
    fn finish_tree_drag(&mut self) {
        let end = self.settings.as_mut().map(Settings::finish_drag);
        match end {
            Some(settings::Dragged::Click(n)) => self.editor_hit(EditorHit::Session(n)),
            Some(settings::Dragged::Dropped) => self.settings_changed(),
            _ => self.redraw(),
        }
    }

    /// Selection drag. Past the top of the pane the view scrolls up, past the bottom it scrolls
    /// back down (only while scrolled back), `edge_scroll_lines` lines per event. There is no
    /// timer: the scrolling happens on pointer-move events, so it stops when the mouse stops.
    fn drag_selection(&mut self) {
        let Some(session) = self.state.drag_session() else {
            return;
        };
        let Some((_, rect)) = self.panes().into_iter().find(|(id, _)| *id == session) else {
            return;
        };
        let (x, y) = self.cursor;
        let lines = selection::edge_scroll_lines(&rect, self.cfg.cell.1, y);
        let scrolls = lines > 0 || (lines < 0 && self.state.session_display_offset(session) > 0);
        if scrolls {
            self.state.scroll_session(session, lines);
        }
        let (col, row) = selection::cell_clamped(&rect, self.cfg.cell, x, y);
        if self.state.selection_drag(col, row) || scrolls {
            self.redraw();
        }
    }

    /// Reports motion to `session` (a button held when `btn` is `Some`) when the program asked
    /// for drag (1002) or motion (1003) reports and the pointer entered another cell.
    fn report_motion(&mut self, session: SessionId, btn: Option<MouseBtn>) {
        let modes = self.state.session_modes(session).unwrap_or_default();
        let wanted = modes.mouse_motion || (btn.is_some() && modes.mouse_drag);
        if !wanted {
            return;
        }
        let Some((_, rect)) = self.panes().into_iter().find(|(id, _)| *id == session) else {
            return;
        };
        let (x, y) = self.cursor;
        let cell = selection::cell_clamped(&rect, self.cfg.cell, x, y);
        if self.last_motion == Some((session, cell)) {
            return;
        }
        self.last_motion = Some((session, cell));
        if let Some(bytes) =
            input::encode_mouse(MouseEvent::Motion(btn), self.mods, cell.0, cell.1, modes)
        {
            self.send_to(session, bytes);
        }
    }

    /// Pointer motion with no button held: reported only to a pane whose program asked for all
    /// motion (1003), and never while Shift is held (Shift means "select").
    fn report_hover(&mut self) {
        let Some((id, _, cell)) = self.pane_at() else {
            self.last_motion = None;
            return;
        };
        let modes = self.state.session_modes(id).unwrap_or_default();
        if !modes.mouse_motion || self.mods.shift {
            self.last_motion = None;
            return;
        }
        if self.last_motion == Some((id, cell)) {
            return;
        }
        self.report_motion(id, None);
    }

    /// Whole wheel notches to deliver now (positive = up); keeps the remainder.
    fn wheel_notches(&mut self, delta: MouseScrollDelta) -> i32 {
        self.wheel_accum += match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / (self.cfg.cell.1 * WHEEL_LINES),
        };
        let n = self.wheel_accum.trunc();
        self.wheel_accum -= n;
        n as i32
    }

    /// Wheel over a side panel: one notch scrolls one row or card.
    fn wheel_panel(&mut self, delta: MouseScrollDelta) {
        let (x, y) = self.cursor;
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let Some(panel) = view::panel_at(x, y, w, h, self.state.show_right_panel, &self.cfg) else {
            return;
        };
        let n = self.wheel_notches(delta);
        if n == 0 {
            return;
        }
        let changed = match panel {
            view::Panel::Sidebar => self.state.scroll_sidebar(n),
            view::Panel::Attention => self.state.scroll_attention(n),
        };
        if changed {
            self.redraw();
        }
    }

    fn wheel(&mut self, delta: MouseScrollDelta) {
        if self.mods.ctrl && !self.mods.shift {
            let n = self.wheel_notches(delta);
            if n != 0 {
                self.set_font_px(self.font_px + n as f32);
            }
            return;
        }
        if self.palette.is_some() || self.updater.popover_open() || self.shell_menu.is_some() {
            return;
        }
        if self.in_settings() && (self.wheel_toml(delta) || self.wheel_form(delta)) {
            return;
        }
        let Some((id, rect, (col, row))) = self.pane_at() else {
            self.wheel_panel(delta);
            return;
        };
        let Some(modes) = self.state.session_modes(id) else {
            return;
        };
        if modes.mouse_reporting && !self.mods.shift {
            // The program owns the wheel.
            let n = self.wheel_notches(delta);
            if n == 0 {
                return;
            }
            let ev = if n > 0 {
                MouseEvent::WheelUp
            } else {
                MouseEvent::WheelDown
            };
            if let Some(one) = input::encode_mouse(ev, self.mods, col, row, modes) {
                self.send_to(id, one.repeat(n.unsigned_abs() as usize));
            }
        } else if modes.alt_screen {
            let n = self.wheel_notches(delta);
            if n != 0 {
                let bytes = input::wheel_arrows(n > 0, n.unsigned_abs(), modes);
                self.send_to(id, bytes);
            }
        } else {
            let lines = match delta {
                MouseScrollDelta::LineDelta(_, y) => y * WHEEL_LINES,
                MouseScrollDelta::PixelDelta(p) => p.y as f32 / self.cfg.cell.1,
            };
            let lines = lines.round() as i32;
            if lines != 0 {
                self.state.scroll_session(id, lines);
                if self.held == Some(Held::Select) && self.state.drag_session() == Some(id) {
                    // The text under the pointer changed: keep the selection under it.
                    let (x, y) = self.cursor;
                    let (c, r) = selection::cell_clamped(&rect, self.cfg.cell, x, y);
                    self.state.selection_drag(c, r);
                }
                self.redraw();
            }
        }
    }

    /// Looks for the folders of the workspace form when they change, one look at a time, and again
    /// each time Settings gets the focus back.
    fn check_folders(&mut self) {
        let Some(ed) = self
            .settings
            .as_ref()
            .filter(|s| s.is_focused())
            .and_then(Settings::editor)
        else {
            self.folder_check = None;
            return;
        };
        if self.folder_check_running {
            return;
        }
        let infos = self.state.infos();
        // Reading a folder of a stopped distro would start it.
        let runs = |distro: &str| {
            infos.iter().any(|i| {
                matches!(i.state, menel_ipc::msg::SessionState::Running)
                    && matches!(&i.kind, menel_ipc::msg::SessionKind::Wsl { distro: d }
                        if self.distros.same(d, distro))
            })
        };
        let paths: Vec<String> = ed
            .folders_to_check()
            .into_iter()
            .filter(|(distro, _)| distro.as_deref().is_none_or(runs))
            .map(|(_, path)| path)
            .collect();
        let check = (self.editor_ticket, paths);
        if self.folder_check.as_ref() == Some(&check) {
            return;
        }
        spawn_folder_check(check.0, check.1.clone(), self.proxy.clone());
        self.folder_check = Some(check);
        self.folder_check_running = true;
    }

    /// Adds the Settings tab to the view model: its tab in the tab bar of every project, which
    /// then shows no focused session while the tab has the focus, and its content.
    fn settings_view(&mut self, vm: &mut view::vm::ViewModel) {
        let Some(s) = self.settings.as_mut() else {
            return;
        };
        let focused = s.is_focused();
        if focused
            && let Some((_, visible)) = view::settings_toml(
                self.size.0 as f32,
                self.size.1 as f32,
                self.state.show_right_panel,
                &self.cfg,
            )
        {
            s.reveal_selection(visible);
        }
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let infos = self.state.infos();
        let now = Instant::now();
        let mut update = self.updater.view(now);
        update.sessions = settings::running_names(&infos);
        let update_available = matches!(update.state, UpdateState::Available { .. });
        let state = &self.state;
        let mut view = s.view(focused, &infos, update_available, &|g| {
            state.project_color(g)
        });
        view.updates = s.updates_view(UpdatesView {
            update,
            checked_minutes: self.updater.checked_minutes(now),
            check_enabled: self.config.check_updates,
            focus: None,
            error: None,
        });
        if let Some(renderer) = self.renderer.as_mut()
            && let Some(layout) = view::settings_form_layout(
                &view,
                w,
                h,
                self.state.show_right_panel,
                &self.cfg,
                &mut |t, s, r, wt, tr| renderer.measure(t, s, r, wt, tr),
            )
        {
            view.workspaces.scroll = s.settle_form(&layout);
        }
        vm.settings = Some(view);
        let bar = vm.tab_bar.get_or_insert_with(|| view::vm::TabBarView {
            project: String::new(),
            monogram: String::new(),
            color: None,
            tabs: Vec::new(),
            preset: layout::Preset::Grid,
            custom: false,
        });
        if focused {
            for tab in &mut bar.tabs {
                tab.focused = false;
            }
        }
    }

    fn draw(&mut self) {
        let now = Instant::now();
        let mut vm = self.state.view_model(now);
        vm.palette = self.palette.as_ref().map(Palette::view);
        self.check_folders();
        self.settings_view(&mut vm);
        vm.update = self.update_view(now);
        vm.drop_preview = self.drop_preview();
        vm.tab_insert = self
            .reordering_tab()
            .then(|| self.tab_insertion().map(|(x, _)| x))
            .flatten();
        if self.picker.is_some_and(|id| self.state.focused != Some(id)) {
            self.picker = None;
        }
        vm.picker = self.picker;
        vm.shell_menu = self.shell_menu.as_ref().map(|m| m.list.view());
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let focused_label = vm.panes.iter().find(|p| p.focused).map(|p| p.title.clone());
        let (frame, hits) = view::build(&vm, w, h, &self.cfg, &mut |t, s, r, wt, tr| {
            renderer.measure(t, s, r, wt, tr)
        });
        self.hits = hits;
        if let Err(e) = renderer.render(&frame) {
            self.banner(format!("render error: {e}"));
        }
        self.send_caption_regions();
        self.set_window_title(focused_label.as_deref());
    }
}

/// The title bar as the view lays it out: integrated only where the app draws it (Windows
/// buttons, macOS drag); elsewhere the system keeps the frame.
fn title_bar_view(
    bar: menel_window::TitleBar,
    maximized: bool,
    fullscreen: bool,
    hover: Option<CaptionKind>,
) -> TitleBarView {
    let buttons = menel_window::draws_caption_buttons(bar);
    TitleBarView {
        integrated: bar == menel_window::TitleBar::Integrated
            && (buttons || menel_window::app_starts_drag(bar)),
        buttons,
        leading_inset: menel_window::leading_inset(bar),
        maximized,
        fullscreen,
        hover,
    }
}

/// The band keeps its size under chrome zoom, so it takes the window scale, not `cfg.scale`.
fn caption_regions(
    layout: &view::CaptionLayout,
    window_scale: f32,
) -> menel_window::CaptionRegions {
    let rect = |r: &Rect| menel_window::Rect {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    };
    menel_window::CaptionRegions {
        drag: layout.drag.iter().map(rect).collect(),
        maximize: layout.maximize.as_ref().map(rect),
        resize_band: view::theme::size::RESIZE_BAND * window_scale,
    }
}

fn window_title(focused: Option<&str>) -> String {
    match focused {
        Some(label) => format!("MENEL \u{2014} {label}"),
        None => "MENEL".to_owned(),
    }
}

/// Maps a winit key event to a terminal key. Ctrl and Alt use the logical key so the result does
/// not depend on control characters in `text`; otherwise `text` carries layout and compose
/// results.
fn map_key(event: &winit::event::KeyEvent, mods: Mods) -> Option<Key> {
    let text = event
        .text
        .as_ref()
        .map(|t| t.to_string())
        .filter(|t| !t.is_empty() && t.chars().all(|c| !c.is_control()));
    Some(match &event.logical_key {
        WKey::Named(n) => match n {
            NamedKey::Enter => Key::Enter,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Tab => Key::Tab,
            NamedKey::Escape => Key::Escape,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::Insert => Key::Insert,
            NamedKey::Delete => Key::Delete,
            NamedKey::Space => Key::Char(" ".into()),
            NamedKey::F1 => Key::F(1),
            NamedKey::F2 => Key::F(2),
            NamedKey::F3 => Key::F(3),
            NamedKey::F4 => Key::F(4),
            NamedKey::F5 => Key::F(5),
            NamedKey::F6 => Key::F(6),
            NamedKey::F7 => Key::F(7),
            NamedKey::F8 => Key::F(8),
            NamedKey::F9 => Key::F(9),
            NamedKey::F10 => Key::F(10),
            NamedKey::F11 => Key::F(11),
            NamedKey::F12 => Key::F(12),
            _ if !mods.ctrl && !mods.alt => Key::Char(text?),
            _ => return None,
        },
        WKey::Character(s) => {
            if mods.ctrl || mods.alt {
                Key::Char(s.to_string())
            } else {
                Key::Char(text.unwrap_or_else(|| s.to_string()))
            }
        }
        _ => return None,
    })
}

/// Starts the installed `menel` with this process's arguments, detached from it.
fn relaunch() -> Result<(), String> {
    let dir = menel_update::bin_dir().map_err(|e| e.to_string())?;
    let exe = dir.join(format!("menel{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(exe);
    cmd.args(std::env::args_os().skip(1));
    menel_proc::detach_background(&mut cmd);
    cmd.spawn().map(drop).map_err(|e| e.to_string())
}

fn opens_link(btn: MouseBtn, mods: Mods) -> bool {
    btn == MouseBtn::Left && mods.ctrl && !mods.shift
}

/// `from` is the session whose program set the clipboard; the Ctrl+Shift+C text stays as is.
fn copied_banner(lines: usize, from: Option<&str>) -> String {
    match from {
        None => format!("Copied {lines} lines"),
        Some(name) => {
            let n = lines.max(1);
            let noun = if n == 1 { "line" } else { "lines" };
            format!("Copied {n} {noun} from {name}")
        }
    }
}

fn mods_from(m: ModifiersState) -> Mods {
    Mods {
        ctrl: m.control_key(),
        alt: m.alt_key(),
        shift: m.shift_key(),
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        self.window_bar = self.config.title_bar;
        let mut attrs = menel_window::attributes(
            Window::default_attributes()
                .with_title("MENEL")
                .with_inner_size(LogicalSize::new(1440.0, 900.0))
                .with_min_inner_size(LogicalSize::new(900.0, 560.0)),
            self.window_bar,
        );
        match winit::window::Icon::from_rgba(menel_render::icons::app_icon(64), 64, 64) {
            Ok(icon) => attrs = attrs.with_window_icon(Some(icon)),
            Err(e) => eprintln!("menel: cannot build the window icon: {e}"),
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("menel: cannot create the window: {e}");
                self.failed = true;
                event_loop.exit();
                return;
            }
        };
        window.set_ime_allowed(true);
        let size = window.inner_size();
        let renderer = match Renderer::new(window.clone(), size.width, size.height) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("menel: cannot start the renderer: {e}");
                self.failed = true;
                event_loop.exit();
                return;
            }
        };
        self.size = (size.width.max(1), size.height.max(1));
        self.window = Some(window);
        self.renderer = Some(renderer);
        spawn_shell_list(self.proxy.clone());
        if let Some(warning) = self.apply_font_family() {
            let text = match &self.state.banner {
                Some((prev, _)) => format!("{prev}; {warning}"),
                None => warning,
            };
            self.banner(text);
        }
        self.relayout();

        let (tx, rx) = channel();
        self.retry_tx = Some(tx);
        spawn_connector(self.host.clone(), self.proxy.clone(), rx);
        self.start_update_threads();
        self.redraw();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Host => self.drain_host(),
            UserEvent::Connected(mut client) => {
                self.state.host = crate::view::vm::HostStatus::Connected;
                // The host also pushes its state after `Hello`; this makes the first list certain.
                let _ = client.send(ClientMsg::List);
                self.state.set_host_features(client.features());
                self.adopt_enabled = client.features().iter().any(|f| f == FEATURE_ADOPT);
                self.client = Some(client);
                self.after_change(Vec::new());
            }
            UserEvent::ConnectFailed(msg) => {
                if self.client.is_none() {
                    self.state.host = crate::view::vm::HostStatus::Disconnected(msg);
                    self.redraw();
                }
            }
            UserEvent::UpdateChecked { result, manual } => {
                if let Some(text) = self.updater.checked(result, manual) {
                    self.banner(text);
                }
                self.redraw();
            }
            UserEvent::UpdateProgress(p) => {
                self.updater.progress(p);
                self.redraw();
            }
            UserEvent::UpdateDone(result) => self.update_done(event_loop, result),
            UserEvent::KnownWorkspaces { want, list } => self.known_workspaces(want, list),
            UserEvent::EditorOpened { ticket, result } => self.editor_opened(ticket, result),
            UserEvent::EditorDistros { ticket, distros } => {
                if ticket == self.editor_ticket
                    && let Some(s) = self.settings.as_mut()
                {
                    s.set_distros(distros.clone());
                }
                if let Some(ed) = self.editor_for(ticket) {
                    ed.set_distros(distros);
                    self.redraw();
                }
            }
            UserEvent::Shells { distros, pwsh } => {
                // An open menu keeps its options, so a click cannot land on a moved row. An empty
                // list may be a call that failed or timed out: the last known one is better.
                if !distros.names.is_empty() {
                    self.distros = distros;
                }
                self.pwsh = pwsh;
                let systems = self.folder_systems();
                if let Some(p) = self.palette.as_mut() {
                    p.set_folder_systems(systems);
                    self.redraw();
                }
            }
            UserEvent::FolderListed { ticket, result } => {
                let outcome = self
                    .palette
                    .as_mut()
                    .map_or(Outcome::Stay, |p| p.set_listing(ticket, result));
                self.palette_outcome(outcome);
            }
            UserEvent::FoldersChecked { ticket, missing } => {
                self.folder_check_running = false;
                if let Some(ed) = self.editor_for(ticket) {
                    ed.set_missing_folders(missing);
                }
                self.redraw();
            }
            UserEvent::FolderPlaces(places) => {
                if let Some(p) = self.palette.as_mut() {
                    p.add_folder_places(places);
                    self.redraw();
                }
            }
            UserEvent::EditorSaved { ticket, done } => self.editor_saved(ticket, *done),
            UserEvent::EditorReloaded { ticket, done } => self.editor_reloaded(ticket, *done),
            UserEvent::WorkspaceDeleted(done) => self.workspace_deleted(*done),
            UserEvent::Followed {
                ticket,
                path,
                probe,
            } => self.followed(ticket, &path, probe),
            UserEvent::RestartPlan {
                group,
                names,
                result,
            } => self.restart_plan(&group, &names, result),
        }
    }

    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        self.run_deadlines();
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.poll_git();
        }
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.redraw();
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.save_layouts(true);
        self.save_zoom();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let tick = self.state.needs_tick(now).then(|| {
            let tick = now + Duration::from_secs(1);
            self.state.flash_deadline(now).map_or(tick, |d| d.min(tick))
        });
        let git = self.state.git_deadline(self.focused);
        self.tick_updates();
        let wake = [
            tick,
            git,
            self.resize_deadline,
            self.layouts_save_due,
            self.updater.installed_deadline(),
            self.follow_due,
            self.restarts.deadline(),
        ]
        .into_iter()
        .flatten()
        .min();
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            // Sessions keep running in the host: no Kill, no Shutdown.
            WindowEvent::CloseRequested => self.close_requested(event_loop),
            WindowEvent::Resized(size) => {
                self.size = (size.width.max(1), size.height.max(1));
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(size.width, size.height);
                }
                self.relayout();
                self.redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(w) = &self.window {
                    let s = w.inner_size();
                    self.size = (s.width.max(1), s.height.max(1));
                    if let Some(r) = self.renderer.as_mut() {
                        r.resize(s.width, s.height);
                    }
                }
                self.relayout();
                self.redraw();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::ModifiersChanged(m) => {
                self.mods = mods_from(m.state());
                self.update_hover();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                let Some(key) = map_key(&event, self.mods) else {
                    return;
                };
                if self.updater.popover_open() {
                    self.update_key(&key);
                } else if self.palette.is_some() {
                    self.palette_key(key);
                } else if self.shell_menu.is_some() {
                    self.shell_menu_key(&key);
                } else if self.in_settings() {
                    self.settings_key(key);
                } else if self.picker.is_some() {
                    self.picker_key(&key);
                } else if self.state.search_open() {
                    match keys::shortcut(&key, self.mods) {
                        Some(Shortcut::Paste) => {
                            let text = self.clipboard().and_then(|cb| cb.get_text().ok());
                            if let Some(t) = text {
                                self.state.search_insert(&t);
                            }
                        }
                        Some(sc) => self.run_shortcut(sc),
                        None => self.state.search_key(&key, self.mods),
                    }
                    self.redraw();
                } else if let Some(sc) = keys::shortcut(&key, self.mods) {
                    self.run_shortcut(sc);
                } else {
                    self.type_key(key);
                }
            }
            WindowEvent::Ime(Ime::Commit(_))
                if self.updater.popover_open()
                    || self.picker.is_some()
                    || self.shell_menu.is_some() => {}
            WindowEvent::Ime(Ime::Commit(s)) if self.palette.is_some() => {
                let outcome = self
                    .palette
                    .as_mut()
                    .map_or(Outcome::Stay, |p| p.insert_text(&s));
                self.palette_outcome(outcome);
            }
            WindowEvent::Ime(Ime::Commit(s)) if self.in_settings() => {
                self.settings_insert(&s);
                self.settings_changed();
            }
            WindowEvent::Ime(Ime::Commit(s)) if self.state.search_open() => {
                self.state.search_insert(&s);
                self.redraw();
            }
            WindowEvent::Ime(Ime::Commit(s)) => {
                let modes = self.state.focused_modes().unwrap_or_default();
                if let Some(bytes) = input::encode(&Key::Char(s), Mods::default(), modes) {
                    self.send_input(bytes);
                }
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if focused {
                    self.state.git_refresh_all();
                    self.poll_git();
                } else {
                    self.clear_hover();
                }
                if self
                    .state
                    .focused_modes()
                    .is_some_and(|m| m.focus_reporting)
                    && let Some(session) = self.state.focused
                {
                    self.send(vec![ClientMsg::Input {
                        session,
                        bytes: input::focus_report(focused).to_vec(),
                    }]);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                self.pointer_moved();
            }
            WindowEvent::CursorLeft { .. } => {
                self.last_motion = None;
                self.clear_hover();
                self.set_caption_hover(None);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.mouse_button(state, button);
                if std::mem::take(&mut self.close_pending) {
                    self.close_requested(event_loop);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => self.wheel(delta),
            _ => {}
        }
    }
}

/// The shortcuts that still work while the Settings tab is focused: the ones that do not act on
/// a terminal.
fn settings_shortcut(sc: Shortcut) -> bool {
    matches!(
        sc,
        Shortcut::Palette
            | Shortcut::OpenSettings
            | Shortcut::NextSession
            | Shortcut::PrevSession
            | Shortcut::NewTabHere
            | Shortcut::OpenAttention
            | Shortcut::ToggleRightPanel
            | Shortcut::ToggleSidebar
            | Shortcut::ZoomIn
            | Shortcut::ZoomOut
            | Shortcut::ZoomReset
    )
}

/// The known workspace to open for project `want`: the first one of that name.
fn pick_known(want: Option<&str>, list: &KnownList) -> Option<PathBuf> {
    let want = want?;
    list.items
        .iter()
        .find(|k| k.name == want)
        .map(|k| k.path.clone())
}

fn dropped_banner(dropped: &[PathBuf]) -> String {
    let paths: Vec<String> = dropped.iter().map(|p| p.display().to_string()).collect();
    format!("Forgot missing workspaces: {}", paths.join(", "))
}

/// Said once per connection when the host lists lost sessions it can restart.
fn lost_banner(n: usize) -> String {
    let what = match n {
        1 => "1 session was".to_owned(),
        n => format!("{n} sessions were"),
    };
    format!(
        "{what} lost when the host or WSL stopped · Enter restarts one, \"Restart lost sessions\" \
         in the palette restarts all"
    )
}

fn restarting_banner(n: usize) -> String {
    match n {
        0 => "No lost sessions to restart".to_owned(),
        1 => "Restarting the session…".to_owned(),
        n => format!("Restarting {n} sessions…"),
    }
}

/// What "Save and start" spawns: the workspace as just written, against the host's sessions.
fn editor_launch(
    (ws, warnings): (menel_workspace::Workspace, Vec<String>),
    existing: &[SessionInfo],
    os: &str,
    env_shell: Option<&str>,
) -> workspace::Launch {
    workspace::launch_of(&ws, warnings, existing, os, env_shell)
}

const NO_HOME: &str =
    "No config folder to keep workspaces in: set APPDATA, XDG_CONFIG_HOME, HOME or MENEL_CONFIG";

const CANNOT_ADOPT: &str = "Saved. This host cannot adopt open sessions: restart them with Save and start or menel-cli up.";

/// What became of the open sessions of a saved workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Adopted {
    /// The draft had none.
    Nothing,
    Sent,
    /// The host does not know `Adopt`.
    Unsupported,
}

fn started_banner(path: &Path, spawned: usize, warnings: &[String]) -> String {
    let started = match spawned {
        0 => "every session is already running".to_owned(),
        1 => "starting 1 session".to_owned(),
        n => format!("starting {n} sessions"),
    };
    let mut text = format!("Saved {}; {started}", path.display());
    if !warnings.is_empty() {
        text.push_str(&format!(" (menel.toml: {})", warnings.join("; ")));
    }
    text
}

fn user_home() -> Option<String> {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(ctrl: bool, shift: bool) -> Mods {
        Mods {
            ctrl,
            shift,
            ..Mods::default()
        }
    }

    #[test]
    fn caption_regions_keep_the_rects_and_scale_only_the_band() {
        let layout = view::CaptionLayout {
            drag: vec![Rect {
                x: 10.0,
                y: 0.0,
                w: 200.0,
                h: 36.0,
            }],
            maximize: Some(Rect {
                x: 900.0,
                y: 0.0,
                w: 46.0,
                h: 36.0,
            }),
        };
        let r = caption_regions(&layout, 1.5);
        assert_eq!(r.drag.len(), 1);
        assert_eq!((r.drag[0].x, r.drag[0].w), (10.0, 200.0));
        assert_eq!(r.maximize.map(|m| m.x), Some(900.0));
        assert_eq!(r.resize_band, view::theme::size::RESIZE_BAND * 1.5);
    }

    #[test]
    fn window_title_names_the_focused_session() {
        assert_eq!(window_title(None), "MENEL");
        assert_eq!(
            window_title(Some("api › main")),
            "MENEL \u{2014} api › main"
        );
    }

    #[test]
    fn native_bar_never_integrates() {
        let v = title_bar_view(menel_window::TitleBar::Native, true, false, None);
        assert!(!v.integrated && !v.buttons);
        assert!(v.maximized);
    }

    #[test]
    fn ctrl_left_click_opens_links() {
        assert!(opens_link(MouseBtn::Left, mods(true, false)));
        assert!(!opens_link(MouseBtn::Left, mods(false, false)));
        assert!(!opens_link(MouseBtn::Left, mods(true, true)));
        assert!(!opens_link(MouseBtn::Right, mods(true, false)));
    }

    fn known(names: &[&str]) -> KnownList {
        KnownList {
            items: names
                .iter()
                .map(|n| editor_io::Known {
                    name: (*n).into(),
                    path: PathBuf::from(format!("/w/{n}/menel.toml")),
                    color: None,
                })
                .collect(),
            dropped: Vec::new(),
        }
    }

    #[test]
    fn the_focused_project_opens_its_known_workspace_and_otherwise_the_list() {
        let list = known(&["acl", "shop"]);
        assert_eq!(
            pick_known(Some("shop"), &list),
            Some(PathBuf::from("/w/shop/menel.toml"))
        );
        assert_eq!(pick_known(Some("gone"), &list), None);
        assert_eq!(pick_known(None, &list), None);
    }

    #[test]
    fn a_file_opens_as_is_and_a_folder_shows_its_menel_toml_while_loading() {
        let file = OpenWhat::File(PathBuf::from("/w/acl/menel.toml"));
        assert_eq!(file.shown(), PathBuf::from("/w/acl/menel.toml"));
        let dir = OpenWhat::Dir {
            dir: "~/src/api".into(),
            home: None,
            shell: "bash".into(),
        };
        assert_eq!(dir.shown(), Path::new("~/src/api").join("menel.toml"));
    }

    /// The workspace as "Save and start" reads it back after the write.
    fn written(text: &str) -> (menel_workspace::Workspace, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("menel-app-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("menel.toml");
        std::fs::write(&file, text).unwrap();
        let loaded = menel_workspace::Workspace::load(&file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        loaded
    }

    fn declared(id: u64, name: &str, state: menel_ipc::msg::SessionState) -> SessionInfo {
        SessionInfo {
            id: SessionId(id),
            name: name.into(),
            kind: menel_ipc::msg::SessionKind::Native,
            state,
            size: Size { cols: 80, rows: 24 },
            created_ms: id,
            pid: None,
            last_seq: 0,
            cwd: None,
            group: Some("demo".into()),
            parent: None,
            declared: true,
            color: None,
        }
    }

    #[test]
    fn save_and_start_spawns_only_the_missing_sessions() {
        use menel_ipc::msg::SessionState;
        let ws = written(
            "[workspace]\nname = \"demo\"\n\n[[session]]\nname = \"agent\"\n\n\
             [[session]]\nname = \"api\"\n\n[[session]]\nname = \"web\"\n",
        );
        let existing = [
            declared(1, "agent", SessionState::Running),
            declared(2, "api", SessionState::Booting),
            declared(3, "web", SessionState::Exited(Some(0))),
        ];
        let l = editor_launch(ws, &existing, "linux", Some("/bin/sh"));
        let names: Vec<&str> = l.specs.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            ["web"],
            "running and booting sessions are left alone"
        );
        assert_eq!(l.name, "demo");
        assert_eq!(l.first.as_deref(), Some("agent"));
    }

    #[test]
    fn editor_banners() {
        let path = Path::new("/w/acl/menel.toml");
        let shown = path.display();
        assert_eq!(
            started_banner(path, 0, &[]),
            format!("Saved {shown}; every session is already running")
        );
        assert_eq!(
            started_banner(path, 1, &[]),
            format!("Saved {shown}; starting 1 session")
        );
        assert_eq!(
            started_banner(path, 2, &["unknown key `x`".into()]),
            format!("Saved {shown}; starting 2 sessions (menel.toml: unknown key `x`)")
        );
        assert_eq!(
            dropped_banner(&[PathBuf::from("/a/menel.toml")]),
            format!(
                "Forgot missing workspaces: {}",
                Path::new("/a/menel.toml").display()
            )
        );
    }

    #[test]
    fn copy_banners() {
        assert_eq!(copied_banner(3, None), "Copied 3 lines");
        assert_eq!(copied_banner(1, Some("a")), "Copied 1 line from a");
        assert_eq!(copied_banner(0, Some("a")), "Copied 1 line from a");
        assert_eq!(copied_banner(4, Some("a")), "Copied 4 lines from a");
    }
}
