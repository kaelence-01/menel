//! Window, host connection and event loop.
//!
//! The winit loop runs on the main thread and never waits for I/O: a connector thread starts or
//! reaches the host and hands the connected [`Client`] over as a [`UserEvent`]; the client's
//! reader thread wakes the loop for every host message. Closing the window leaves the sessions
//! running in the host.
//!
//! Nothing is ever sent to a session except the user's keys, paste, focus reports and clicks or
//! wheel over a program that enabled mouse reporting (ADR-0005 §5). The only automatic action is
//! the `Spawn` of the missing sessions of `--workspace`.

use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use menel_client::{Client, HostLaunch, Recv, ensure_host};
use menel_ipc::msg::{ClientMsg, HostMsg, SessionId, SessionInfo, Size};
use menel_render::{Rect, Renderer};
use menel_update::{Applied, Progress, Release, UpdateError};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowId};

use crate::config::{self, Config, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::input::{self, Key, Mods, MouseBtn, MouseEvent};
use crate::keys::{self, KillConfirm, Shortcut};
use crate::links;
use crate::palette::{self, Action, Outcome, Palette};
use crate::selection::{self, ClickTracker};
use crate::state::{Here, State};
use crate::update::Updater;
use crate::view;
use crate::view::vm::{Hit, HitRegion, ViewConfig};
use crate::workspace;

/// Client name announced to the host. It does not start with `tty:`: the host answers terminal
/// queries on behalf of this UI.
const CLIENT_NAME: &str = "ui:menel";
/// How long the connector waits for the host to start.
const HOST_START_TIMEOUT: Duration = Duration::from_secs(8);
/// Pause before reconnecting.
const RECONNECT_DELAY: Duration = Duration::from_secs(2);
/// Lines scrolled per wheel step.
const WHEEL_LINES: f32 = 3.0;
/// Largest scale zoom applies to the chrome (2.0 = 200 %).
const MAX_CHROME_ZOOM: f32 = 2.0;
/// Wait before the first update check, so startup is not slowed down.
const UPDATE_FIRST_CHECK: Duration = Duration::from_secs(5);
/// Time between automatic update checks.
const UPDATE_CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// Events sent to the loop from other threads.
enum UserEvent {
    /// The reader thread queued host messages (or the connection closed).
    Host,
    /// The connector reached the host.
    Connected(Client),
    /// The connector could not reach the host; it retries by itself.
    ConnectFailed(String),
    /// A background update check finished; `manual` when the user asked for it.
    UpdateChecked {
        result: Result<Option<Release>, UpdateError>,
        manual: bool,
    },
    /// The update worker advanced (download bytes or install phase).
    UpdateProgress(Progress),
    /// The update worker finished.
    UpdateDone(Result<Applied, UpdateError>),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// A drag selection with the left button.
    Select,
    /// The button was reported to a program; the release goes to the same session.
    Report(SessionId, MouseBtn),
}

/// Minimum time between samples of MENEL's own CPU and memory.
const OVERHEAD_EVERY: Duration = Duration::from_secs(2);

struct App {
    host: String,
    /// `--workspace` still to start (taken once, with the first session list).
    workspace: Option<PathBuf>,
    clicks: ClickTracker,
    held: Option<Held>,
    /// Last cell reported to a program as pointer motion, to report only changes.
    last_motion: Option<(SessionId, (u16, u16))>,
    /// Cell of the last link lookup while Ctrl is held, so a still pointer costs nothing.
    hover_probe: Option<(SessionId, (u16, u16))>,
    pointer_cursor: bool,
    /// Fraction of a wheel notch not reported yet.
    wheel_accum: f32,
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    state: State,
    client: Option<Client>,
    retry_tx: Option<Sender<()>>,
    /// The host connection dropped while an update was installing; the reconnect request is
    /// held back so the connector does not relaunch the old host before it is replaced.
    retry_pending: bool,
    updater: Updater,
    /// Manual checks for the background checker; `None` when `[updates] check = false`.
    update_check_tx: Option<Sender<()>>,
    hits: Vec<HitRegion>,
    mods: Mods,
    cursor: (f32, f32),
    clipboard: Option<arboard::Clipboard>,
    kill: KillConfirm,
    cfg: ViewConfig,
    config: Config,
    /// Current terminal font size in logical px: the config's, moved by zoom.
    font_px: f32,
    palette: Option<Palette>,
    /// When MENEL's own processes were last sampled.
    last_overhead: Option<Instant>,
    /// Surface size in physical pixels.
    size: (u32, u32),
    /// Startup or fatal render failure: exit with an error code.
    failed: bool,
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
        if !messages.is_empty() {
            state.set_banner(messages.join("; "), Instant::now());
        }
        Self {
            host,
            workspace,
            clicks: ClickTracker::default(),
            held: None,
            last_motion: None,
            hover_probe: None,
            pointer_cursor: false,
            wheel_accum: 0.0,
            proxy,
            window: None,
            renderer: None,
            state,
            client: None,
            retry_tx: None,
            retry_pending: false,
            updater: Updater::new(menel_update::CURRENT),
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
            },
            font_px: zoom,
            config,
            palette: None,
            last_overhead: None,
            size: (1, 1),
            failed: false,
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
        };
        let visible = self.state.visible();
        let rects = view::pane_rects(
            self.size.0 as f32,
            self.size.1 as f32,
            self.state.layout,
            visible.len(),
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

    /// After anything that can change focus, layout or the session list: attach/detach, resize,
    /// release renderer caches, redraw.
    fn after_change(&mut self, mut msgs: Vec<ClientMsg>) {
        msgs.extend(self.state.sync_attachments());
        self.send(msgs);
        self.relayout();
        if let Some(r) = self.renderer.as_mut() {
            for id in self.state.take_forgotten() {
                r.forget_grid(id);
            }
        }
        self.redraw();
    }

    fn drain_host(&mut self) {
        let mut out = Vec::new();
        let mut closed = false;
        let mut got_list = false;
        if let Some(c) = &self.client {
            while let Some(r) = c.try_recv() {
                match r {
                    Recv::Msg((at, m)) => {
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
            self.state
                .on_disconnected("connection to the host was lost".into());
            if self.updater.is_busy() {
                self.retry_pending = true;
            } else {
                self.request_reconnect();
            }
        }
        if got_list {
            out.extend(self.start_workspace());
        }
        for (id, text) in self.state.take_clipboard() {
            let from = self.state.sessions.get(&id).map(|s| s.info.name.clone());
            self.copy_text(text, Some(from.unwrap_or_default()));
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
                self.state.set_workspace(l.name, l.first);
                if !l.warnings.is_empty() {
                    self.banner(format!("menel.toml: {}", l.warnings.join("; ")));
                }
                l.specs.into_iter().map(ClientMsg::Spawn).collect()
            }
            Err(e) => {
                self.banner(e);
                Vec::new()
            }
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
            self.banner(note);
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
                    self.held = None;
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

    fn run_shortcut(&mut self, sc: Shortcut) {
        match sc {
            Shortcut::NewTabHere => self.spawn_tab_here(),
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
            Shortcut::KillFocused => {
                if let Some(id) = self.state.focused {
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
            }
            Shortcut::ToggleLayout => {
                self.state.toggle_layout();
                self.after_change(Vec::new());
            }
            Shortcut::ToggleRightPanel => {
                self.state.toggle_right_panel();
                self.after_change(Vec::new());
            }
            Shortcut::OpenAttention => {
                if let Some(id) = self.state.oldest_attention() {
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
            Shortcut::NextSession | Shortcut::PrevSession => {
                let d = if sc == Shortcut::NextSession { 1 } else { -1 };
                if self.state.focus_next(d) {
                    self.after_change(Vec::new());
                }
            }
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
                self.held = None;
                self.last_motion = None;
                self.update_hover();
            }
        }
        self.redraw();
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

    /// The `+` of a project block; an empty `group` is the ungrouped block.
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
        self.spawn_here(here);
    }

    // ----- command palette -------------------------------------------------------------------

    fn toggle_palette(&mut self) {
        if self.palette.take().is_none() {
            let env_shell = std::env::var("SHELL").ok();
            let here = self.state.here(
                &self.default_shell(),
                env_shell.as_deref(),
                std::env::consts::OS,
            );
            let entries = palette::entries(
                &self.default_shell(),
                &self.config.profiles,
                std::env::consts::OS,
                here,
            );
            self.palette = Some(Palette::new(entries));
            self.held = None;
            self.last_motion = None;
            self.update_hover();
        }
        self.redraw();
    }

    fn palette_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Stay => {}
            Outcome::Close => self.palette = None,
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
            Hit::UpdateOpen => {
                self.updater.open();
            }
            Hit::UpdateLater => self.updater.close(),
            Hit::UpdateNotes => {
                if let Some(url) = self.updater.notes_url()
                    && let Err(e) = menel_proc::open_url(&url)
                {
                    self.banner(format!("cannot open the release notes: {e}"));
                }
            }
            Hit::UpdateConfirm => self.start_update(),
            _ => {}
        }
        self.redraw();
    }

    fn start_update(&mut self) {
        if let Some(release) = self.updater.start() {
            spawn_update_worker(release, self.host.clone(), self.proxy.clone());
        }
    }

    /// A click while the update dialog is open: only its own regions react.
    fn update_click(&mut self) {
        let (x, y) = self.cursor;
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.hit.clone());
        if let Some(
            hit @ (Hit::UpdateConfirm | Hit::UpdateLater | Hit::UpdateNotes | Hit::UpdateOpen),
        ) = hit
        {
            self.update_hit(hit);
        }
    }

    /// Enter confirms and Escape dismisses; every other key is swallowed.
    fn update_key(&mut self, key: &Key) {
        match key {
            Key::Enter => self.update_hit(Hit::UpdateConfirm),
            Key::Escape => self.update_hit(Hit::UpdateLater),
            _ => {}
        }
    }

    fn update_done(&mut self, event_loop: &ActiveEventLoop, result: Result<Applied, UpdateError>) {
        match result {
            Ok(applied) => {
                if let Some(e) = &applied.guest_error {
                    eprintln!("menel: the update was installed, but the WSL guest was not: {e}");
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
            Err(e) => self.updater.failed(&e),
        }
        if self.retry_pending {
            self.request_reconnect();
        }
        self.redraw();
    }

    fn palette_key(&mut self, key: Key) {
        if keys::shortcut(&key, self.mods) == Some(Shortcut::Paste) {
            let text = self.clipboard().and_then(|cb| cb.get_text().ok());
            if let (Some(t), Some(p)) = (text, self.palette.as_mut()) {
                p.insert_text(&t);
            }
            self.redraw();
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

    fn click(&mut self) {
        let (x, y) = self.cursor;
        let Some(hit) = self
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.hit.clone())
        else {
            return;
        };
        match hit {
            Hit::Session(id) | Hit::Pane(id) => {
                if self.state.focus(id) {
                    self.after_change(Vec::new());
                }
            }
            Hit::NewSession => self.spawn_session(),
            Hit::NewTabIn(group) => self.spawn_tab_in(&group),
            Hit::ToggleProject(group) => {
                self.state.toggle_group(&group);
                self.redraw();
            }
            Hit::ToggleLayout => {
                self.state.toggle_layout();
                self.after_change(Vec::new());
            }
            Hit::ToggleRightPanel => {
                self.state.toggle_right_panel();
                self.after_change(Vec::new());
            }
            Hit::AttentionOpen(id) => {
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
            Hit::PaletteItem(_) | Hit::PaletteDismiss => {}
            Hit::UpdateOpen | Hit::UpdateConfirm | Hit::UpdateLater | Hit::UpdateNotes => {
                self.update_hit(hit);
            }
        }
    }

    // ----- mouse -----------------------------------------------------------------------------

    /// Visible sessions with their content rects, from the current layout.
    fn panes(&self) -> Vec<(SessionId, Rect)> {
        let visible = self.state.visible();
        let rects = view::pane_rects(
            self.size.0 as f32,
            self.size.1 as f32,
            self.state.layout,
            visible.len(),
            self.state.show_right_panel,
            &self.cfg,
        );
        visible.into_iter().zip(rects).collect()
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
        if self.updater.dialog_open() {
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
        match self.held {
            Some(Held::Select) if btn == MouseBtn::Left => {
                self.held = None;
                self.state.selection_release();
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

    fn mouse_press(&mut self, btn: MouseBtn) {
        self.last_motion = None;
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
        if hovered != self.pointer_cursor {
            self.pointer_cursor = hovered;
            if let Some(w) = &self.window {
                w.set_cursor(if hovered {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                });
            }
        }
    }

    fn pointer_moved(&mut self) {
        if self.palette.is_some() || self.updater.dialog_open() {
            return;
        }
        self.update_hover();
        match self.held {
            Some(Held::Select) => self.drag_selection(),
            Some(Held::Report(session, btn)) => self.report_motion(session, Some(btn)),
            None => self.report_hover(),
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
        if self.palette.is_some() || self.updater.dialog_open() {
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

    fn draw(&mut self) {
        let now = Instant::now();
        let mut vm = self.state.view_model(now);
        vm.palette = self.palette.as_ref().map(Palette::view);
        vm.update = self.updater.view();
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let (frame, hits) = view::build(&vm, w, h, &self.cfg, &mut |t, s, r, wt, tr| {
            renderer.measure(t, s, r, wt, tr)
        });
        self.hits = hits;
        if let Err(e) = renderer.render(&frame) {
            self.banner(format!("render error: {e}"));
        }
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
        let mut attrs = Window::default_attributes()
            .with_title("MENEL")
            .with_inner_size(LogicalSize::new(1440.0, 900.0))
            .with_min_inner_size(LogicalSize::new(900.0, 560.0));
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
        }
    }

    fn new_events(&mut self, _event_loop: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.redraw();
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.save_zoom();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        event_loop.set_control_flow(if self.state.needs_tick(now) {
            let tick = now + Duration::from_secs(1);
            let wake = self.state.flash_deadline(now).map_or(tick, |d| d.min(tick));
            ControlFlow::WaitUntil(wake)
        } else {
            ControlFlow::Wait
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            // Sessions keep running in the host: no Kill, no Shutdown.
            WindowEvent::CloseRequested => event_loop.exit(),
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
                if self.updater.dialog_open() {
                    self.update_key(&key);
                } else if self.palette.is_some() {
                    self.palette_key(key);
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
            WindowEvent::Ime(Ime::Commit(_)) if self.updater.dialog_open() => {}
            WindowEvent::Ime(Ime::Commit(s)) if self.palette.is_some() => {
                if let Some(p) = self.palette.as_mut() {
                    p.insert_text(&s);
                }
                self.redraw();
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
                if !focused {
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
            }
            WindowEvent::MouseInput { state, button, .. } => self.mouse_button(state, button),
            WindowEvent::MouseWheel { delta, .. } => self.wheel(delta),
            _ => {}
        }
    }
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
    fn ctrl_left_click_opens_links() {
        assert!(opens_link(MouseBtn::Left, mods(true, false)));
        assert!(!opens_link(MouseBtn::Left, mods(false, false)));
        assert!(!opens_link(MouseBtn::Left, mods(true, true)));
        assert!(!opens_link(MouseBtn::Right, mods(true, false)));
    }

    #[test]
    fn copy_banners() {
        assert_eq!(copied_banner(3, None), "Copied 3 lines");
        assert_eq!(copied_banner(1, Some("a")), "Copied 1 line from a");
        assert_eq!(copied_banner(0, Some("a")), "Copied 1 line from a");
        assert_eq!(copied_banner(4, Some("a")), "Copied 4 lines from a");
    }
}
