//! Application state: sessions, agents, attention, focus, layout and the per-session terminal
//! engines of the visible sessions. Pure logic (no windowing, no renderer): host messages go in
//! through [`State::apply`], messages for the host come out as `Vec<ClientMsg>`.
//!
//! Only visible sessions are attached (ADR-0004 §6): the others are neither received nor drawn.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Bound;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use menel_core::{AlacrittyEngine, EngineEvent, Link, Modes, Rgb, TerminalEngine, Theme};
use menel_ipc::msg::{
    AgentId, AgentInfo, AgentState, AttentionId, AttentionItem, ClientMsg, FEATURE_GIT,
    FEATURE_RESTART, GitError, GitInfo, HostMsg, MetricsScope, ProjectColor, SessionId,
    SessionInfo, SessionKind, SessionSpec, SessionState, Size, check_session_name,
};
use menel_render::{GridSnapshot, Rect};

use crate::input::{Key, Mods};
use crate::layout::{self, DropZone, Layout, MAX_PANES, Node, Preset, Side};
use crate::layout_store::{self, SavedFile, SavedLayout};
use crate::links;
use crate::search::{self, Search, SearchOutcome};
use crate::selection::{self, Selection};
use crate::shells::Distros;
use crate::switcher::{Branches, Seed, same_path};
use crate::view::vm::{
    AttentionRow, BELL_FLASH, CPU_HISTORY, Dot, GitChip, HostStatus, PaneView, ProjectView,
    ResourceRow, SessionRow, TabBarView, TabView, UpdateView, ViewModel, monogram, session_label,
};

const GIT_POLL: Duration = Duration::from_secs(5);

const BANNER_TTL: Duration = Duration::from_secs(5);
const MAX_DEPTH: u8 = 2;
const NEW_SESSION_SIZE: Size = Size {
    cols: 120,
    rows: 32,
};
const MIN_CPU_WINDOW: Duration = Duration::from_millis(50);

/// Previous sample of MENEL's own processes, and the usage computed from it.
#[derive(Debug, Default)]
struct Overhead {
    prev: Option<(u64, Instant)>,
    usage: Option<(f32, u64)>,
}

/// CPU percent of one core from two accumulated-time samples; `None` when too close in time.
fn cpu_percent(prev_ms: u64, cpu_ms: u64, dt: Duration) -> Option<f32> {
    (dt >= MIN_CPU_WINDOW)
        .then(|| cpu_ms.saturating_sub(prev_ms) as f32 / dt.as_millis() as f32 * 100.0)
}

/// A left press waiting to become a selection once the pointer moves to another cell.
#[derive(Debug, Clone, Copy)]
struct Drag {
    session: SessionId,
    anchor: (u16, i64),
}

/// Workspace given with `--workspace`.
#[derive(Debug, Clone)]
struct WorkspaceInfo {
    name: String,
    focus_on: Option<String>,
}

/// Where a new tab opens: the shell that gives the same kind of session as the source, and its
/// project and folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Here {
    pub shell: String,
    pub cwd: Option<String>,
    /// `cwd` as displayed.
    pub shown: Option<String>,
    pub group: Option<String>,
}

impl Here {
    /// The same place with `shell` instead of the source's. The folder is dropped when `shell`
    /// cannot open it: a WSL folder in a native shell, or in another distro unless it is on a
    /// Windows drive, which every distro mounts.
    pub fn with_shell(self, shell: &str, distros: &Distros, os: &str) -> Self {
        let kind = |s: &str| menel_workspace::resolve_shell(s, os).0;
        let opens = |cwd: &String| match (kind(&self.shell), kind(shell)) {
            (SessionKind::Wsl { distro: from }, SessionKind::Wsl { distro: to }) => {
                distros.same(&from, &to) || cwd.starts_with("/mnt/")
            }
            (SessionKind::Wsl { .. }, SessionKind::Native) => false,
            (SessionKind::Native, _) => true,
        };
        let cwd = self.cwd.filter(opens);
        Self {
            shell: shell.to_owned(),
            shown: self.shown.filter(|_| cwd.is_some()),
            cwd,
            group: self.group,
        }
    }
}

/// One session as the UI knows it.
pub struct Sess {
    pub info: SessionInfo,
    pub engine: Option<AlacrittyEngine>,
    pub last_seq: Option<u64>,
    pub attached: bool,
    pub size: Size,
    desired: Option<Size>,
    pub title: Option<String>,
    pub cpu_pct: Option<f32>,
    pub rss: Option<u64>,
    cpu_history: VecDeque<f32>,
    last_cpu: Option<(u64, Instant)>,
    cache: Option<Arc<GridSnapshot>>,
    bell: bool,
    flash_until: Option<Instant>,
    clipboard: Vec<String>,
    git: Option<GitInfo>,
    git_asked: Option<Instant>,
}

impl Sess {
    fn new(info: SessionInfo) -> Self {
        let size = info.size;
        Self {
            info,
            engine: None,
            last_seq: None,
            attached: false,
            size,
            desired: None,
            title: None,
            cpu_pct: None,
            rss: None,
            cpu_history: VecDeque::new(),
            last_cpu: None,
            cache: None,
            bell: false,
            flash_until: None,
            clipboard: Vec::new(),
            git: None,
            git_asked: None,
        }
    }

    fn drop_engine(&mut self) {
        self.engine = None;
        self.last_seq = None;
        self.cache = None;
    }
}

/// Everything the UI knows.
pub struct State {
    pub sessions: BTreeMap<SessionId, Sess>,
    pub agents: BTreeMap<AgentId, AgentInfo>,
    pub attention: BTreeMap<AttentionId, AttentionItem>,
    pub focused: Option<SessionId>,
    layouts: BTreeMap<String, Layout>,
    tab_order: BTreeMap<String, Vec<SessionId>>,
    unrestored: BTreeMap<String, SavedLayout>,
    restore_pending: bool,
    layouts_changed: u64,
    area: Option<(Rect, f32, (f32, f32))>,
    pub show_right_panel: bool,
    /// The sidebar is the compact rail (ADR-0021).
    pub sidebar_compact: bool,
    pub host: HostStatus,
    pub banner: Option<(String, Instant)>,
    pending_focus: Option<(Option<String>, String)>,
    pending_place: Option<(SessionId, Side)>,
    resize_frozen: bool,
    collapsed: BTreeSet<String>,
    forgotten: Vec<u64>,
    /// Current mouse selection, drawn on its pane.
    pub selection: Option<Selection>,
    drag: Option<Drag>,
    workspace: Option<WorkspaceInfo>,
    sidebar_scroll: usize,
    attention_scroll: usize,
    search: Option<Search>,
    search_stale: bool,
    hover_link: Option<(SessionId, Link)>,
    cores: u32,
    host_pid: Option<u32>,
    overhead: Overhead,
    home: Option<String>,
    git_enabled: bool,
    /// The host has the `"restart"` feature (ADR-0018).
    restart_enabled: bool,
    git_branches: BTreeMap<SessionId, Branches>,
    git_events: Vec<GitEvent>,
}

/// A Git answer for the app to hand to the branch switcher, or to show as a banner when no
/// switcher waits for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitEvent {
    Branches(SessionId),
    Done(SessionId, Result<String, GitError>),
}

/// An agent that a branch switch would pull the files from under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusyAgent {
    pub kind: String,
    pub session: String,
    pub waiting: bool,
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

/// Native working directory as typed: `~` is the user's home and a relative path is relative to
/// it, when the home is known. Strings, not `Path`, so Windows paths behave the same on any host.
fn native_cwd(cwd: &str, home: Option<&str>) -> String {
    let Some(home) = home.filter(|h| !h.is_empty()) else {
        return cwd.to_owned();
    };
    let join = |rest: &str| {
        let sep = if home.contains('\\') { '\\' } else { '/' };
        format!("{}{sep}{rest}", home.trim_end_matches(['/', '\\']))
    };
    if cwd == "~" {
        return home.to_owned();
    }
    if let Some(rest) = cwd.strip_prefix("~/").or_else(|| cwd.strip_prefix("~\\")) {
        return join(rest);
    }
    if is_relative_path(cwd) {
        join(cwd)
    } else {
        cwd.to_owned()
    }
}

/// A folder that is relative: not absolute, not `~`, not a Windows drive or UNC path.
fn is_relative_path(cwd: &str) -> bool {
    let b = cwd.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    !(cwd.starts_with(['/', '~', '\\']) || drive)
}

/// A path split into its root (`/`, `C:\`, `\\`, or empty for a relative path) and components.
fn split_path(path: &str) -> (&str, Vec<&str>) {
    let is_sep = |c: char| c == '/' || c == '\\';
    let b = path.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    let after_drive = if drive { 2 } else { 0 };
    let lead = path[after_drive..]
        .find(|c| !is_sep(c))
        .unwrap_or(path.len() - after_drive);
    // A drive keeps only one separator; a rooted Unix path is just `/`, a UNC path `\\`.
    let root_len = match (drive, path[after_drive..].starts_with("\\\\")) {
        (true, _) => after_drive + lead.min(1),
        (false, true) => 2,
        (false, false) => lead.min(1),
    };
    let rest = path[root_len..].trim_start_matches(is_sep);
    (
        &path[..root_len],
        rest.split(is_sep).filter(|c| !c.is_empty()).collect(),
    )
}

fn is_windows_path(path: &str) -> bool {
    let b = path.as_bytes();
    path.contains('\\') || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

/// Folder as shown in a pane header: the home as `~`, and only the last three components when
/// the path is deeper. `cwd` is a path in the session's own system and keeps its separators;
/// `home` is the app's home, which only a native session shares.
pub(crate) fn display_folder(cwd: &str, kind: &SessionKind, home: Option<&str>) -> String {
    const KEEP: usize = 3;
    let sep = cwd.chars().find(|c| matches!(c, '/' | '\\')).unwrap_or('/');
    let (root, comps) = split_path(cwd);
    let mut under_home = None;
    match kind {
        SessionKind::Wsl { .. } if root == "/" => match comps.as_slice() {
            ["home", _, rest @ ..] | ["root", rest @ ..] => under_home = Some(rest.to_vec()),
            _ => {}
        },
        SessionKind::Wsl { .. } => {}
        SessionKind::Native => {
            if let Some(home) = home.filter(|h| !h.is_empty()) {
                let fold = is_windows_path(cwd) || is_windows_path(home);
                let same = |a: &str, b: &str| {
                    if fold {
                        a.replace('\\', "/")
                            .eq_ignore_ascii_case(&b.replace('\\', "/"))
                    } else {
                        a == b
                    }
                };
                let (home_root, home_comps) = split_path(home);
                if !home_comps.is_empty()
                    && same(root, home_root)
                    && comps.len() >= home_comps.len()
                    && home_comps.iter().zip(&comps).all(|(h, c)| same(h, c))
                {
                    under_home = Some(comps[home_comps.len()..].to_vec());
                }
            }
        }
    }
    let (head, comps) = match under_home {
        Some(rest) => ("~", rest),
        None => (root, comps),
    };
    let tail = |parts: &[&str]| parts.join(&sep.to_string());
    if comps.len() > KEEP {
        return format!("…{sep}{}", tail(&comps[comps.len() - KEEP..]));
    }
    match (head, comps.is_empty()) {
        ("~", true) => "~".into(),
        ("~", false) => format!("~{sep}{}", tail(&comps)),
        (root, true) => root.to_owned(),
        (root, false) if root.ends_with(['/', '\\']) => format!("{root}{}", tail(&comps)),
        (root, false) => format!("{root}{sep}{}", tail(&comps)),
    }
}

/// New offset after moving `delta` items towards the top, clamped to `0 ..= len - 1`, and whether
/// it differs from `cur`.
fn scrolled(cur: usize, delta: i32, len: usize) -> (usize, bool) {
    let max = len.saturating_sub(1) as i64;
    let new = (cur as i64 - i64::from(delta)).clamp(0, max) as usize;
    (new, new != cur)
}

/// Copy of `grid` with the background of the selected cells set to the selection colour.
fn highlight(grid: &GridSnapshot, sel: &Selection) -> GridSnapshot {
    let mut out = grid.clone();
    let bg: Rgb = Theme::menel().selection;
    let cols = usize::from(grid.cols);
    for row in 0..grid.rows {
        let line = selection::line_of_row(row, grid.display_offset);
        if let Some((a, b)) = sel.span(line, grid.cols) {
            let start = usize::from(row) * cols;
            for c in &mut out.cells[start + usize::from(a)..start + usize::from(b)] {
                c.bg = bg;
            }
        }
    }
    out
}

/// Formats an age in milliseconds as `12s`, `3m` or `1h`.
pub fn age_label(ms: u64) -> String {
    let s = ms / 1000;
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else {
        format!("{}h", s / 3600)
    }
}

fn agent_dot(a: AgentState) -> Dot {
    match a {
        AgentState::Starting => Dot::Starting,
        AgentState::Working => Dot::Working,
        AgentState::WaitingForInput => Dot::Waiting,
        AgentState::Idle => Dot::Idle,
        AgentState::Done => Dot::Done,
        AgentState::Failed => Dot::Failed,
    }
}

fn kind_label(k: &SessionKind) -> String {
    match k {
        SessionKind::Native => "native".into(),
        SessionKind::Wsl { distro } if distro.is_empty() => "wsl".into(),
        SessionKind::Wsl { distro } => format!("wsl:{distro}"),
    }
}

/// Chip label of an agent state.
fn agent_status(a: AgentState) -> &'static str {
    match a {
        AgentState::Starting => "Starting",
        AgentState::Working => "Working",
        AgentState::WaitingForInput => "Waiting",
        AgentState::Idle => "Idle",
        AgentState::Done => "Done",
        AgentState::Failed => "Failed",
    }
}

/// Chip label of a session without an agent.
pub(crate) fn session_status(s: SessionState) -> String {
    match s {
        SessionState::Booting | SessionState::Running => "Shell".into(),
        SessionState::Exited(Some(c)) => format!("Exited {c}"),
        SessionState::Exited(None) => "Exited".into(),
        SessionState::Killed => "Killed".into(),
        SessionState::Lost => "Lost".into(),
    }
}

/// What a finished session offers: `Enter` only when the host can restart it (ADR-0018).
fn ended_actions(restart: bool) -> &'static str {
    if restart {
        "Enter restarts it · Ctrl+Shift+W removes it"
    } else {
        "Ctrl+Shift+W removes it"
    }
}

/// Text drawn in a pane that has no screen yet, from what the UI knows about the session.
/// `restart`: the host has the `"restart"` feature.
pub(crate) fn pane_note(s: SessionState, restart: bool) -> String {
    let act = ended_actions(restart);
    match s {
        SessionState::Booting | SessionState::Running => "Attaching…".into(),
        SessionState::Exited(Some(c)) => format!("Session ended (exit code {c}) · {act}"),
        SessionState::Exited(None) => format!("Session ended · {act}"),
        SessionState::Killed => format!("Session killed · {act}"),
        SessionState::Lost => {
            format!("Session lost (WSL stopped or the host restarted); its screen is gone · {act}")
        }
    }
}

/// Status-line text for typing into a finished session; `None` while it runs.
pub(crate) fn ended_note(s: SessionState, restart: bool) -> Option<String> {
    match s {
        SessionState::Booting | SessionState::Running => None,
        // Unlike in `pane_note`, the screen may still be there: a guest that died leaves it.
        SessionState::Lost => Some(format!(
            "Session lost (WSL stopped or the host restarted); the host log says why · {}",
            ended_actions(restart)
        )),
        other => Some(pane_note(other, restart)),
    }
}

/// Whether the session's process is still alive (or about to be).
fn is_active(s: SessionState) -> bool {
    matches!(s, SessionState::Booting | SessionState::Running)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl State {
    /// Empty state, connecting to the host.
    pub fn new() -> Self {
        Self {
            sessions: BTreeMap::new(),
            agents: BTreeMap::new(),
            attention: BTreeMap::new(),
            focused: None,
            layouts: BTreeMap::new(),
            tab_order: BTreeMap::new(),
            unrestored: BTreeMap::new(),
            restore_pending: false,
            layouts_changed: 0,
            area: None,
            show_right_panel: true,
            sidebar_compact: false,
            host: HostStatus::Connecting,
            banner: None,
            pending_focus: None,
            pending_place: None,
            resize_frozen: false,
            collapsed: BTreeSet::new(),
            forgotten: Vec::new(),
            selection: None,
            drag: None,
            workspace: None,
            sidebar_scroll: 0,
            attention_scroll: 0,
            search: None,
            search_stale: false,
            hover_link: None,
            cores: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
            host_pid: None,
            overhead: Overhead::default(),
            home: None,
            git_enabled: false,
            restart_enabled: false,
            git_branches: BTreeMap::new(),
            git_events: Vec::new(),
        }
    }

    // ----- host messages -------------------------------------------------------------------

    /// Applies one host message; returns what to send back to the host. The app uses
    /// [`State::apply_at`] with the receive instant; this form is for callers without one.
    #[allow(dead_code)]
    pub fn apply(&mut self, msg: HostMsg) -> Vec<ClientMsg> {
        self.apply_at(msg, Instant::now())
    }

    /// Like [`State::apply`] with the instant the message was received (used for CPU%).
    pub fn apply_at(&mut self, msg: HostMsg, at: Instant) -> Vec<ClientMsg> {
        let mut out = Vec::new();
        match msg {
            HostMsg::Hello {
                host_pid, features, ..
            } => {
                self.host_pid = Some(host_pid);
                self.set_git_enabled(features.iter().any(|f| f == FEATURE_GIT));
                self.restart_enabled = features.iter().any(|f| f == FEATURE_RESTART);
            }
            HostMsg::Sessions(list) => {
                let successors = self
                    .focused
                    .map(|f| self.focus_successors(f))
                    .unwrap_or_default();
                let mut old = std::mem::take(&mut self.sessions);
                for info in list {
                    let id = info.id;
                    let sess = match old.remove(&id) {
                        Some(mut s) => {
                            s.info = info;
                            s
                        }
                        None => Sess::new(info),
                    };
                    self.sessions.insert(id, sess);
                }
                self.forgotten.extend(old.keys().map(|id| id.0));
                self.restore_saved_layouts();
                if self
                    .focused
                    .is_some_and(|f| !self.sessions.contains_key(&f))
                {
                    self.focused = successors
                        .into_iter()
                        .find(|t| self.sessions.contains_key(t));
                }
                self.fix_focus();
                self.focus_workspace_session(true);
            }
            HostMsg::SessionCreated(info) => {
                let id = info.id;
                let key = (info.group.clone(), info.name.clone());
                let (project, parent) = (info.group.clone().unwrap_or_default(), info.parent);
                let is_new = !self.sessions.contains_key(&id);
                match self.sessions.get_mut(&id) {
                    Some(s) => s.info = info,
                    None => {
                        self.sessions.insert(id, Sess::new(info));
                    }
                }
                let asked = self.pending_focus.as_ref() == Some(&key);
                let place = if asked {
                    self.pending_place.take()
                } else {
                    None
                };
                if is_new {
                    let source = place.or(parent.map(|p| (p, Side::Down)));
                    self.place_new_tab(&project, id, source);
                }
                let prev = self.focused;
                if asked {
                    self.pending_focus = None;
                    self.focused = Some(id);
                } else if self.focused.is_none() {
                    self.focused = Some(id);
                }
                self.place_focus(prev);
                self.focus_workspace_session(false);
            }
            HostMsg::SessionState { session, state } => {
                if let Some(s) = self.sessions.get_mut(&session) {
                    s.info.state = state;
                }
            }
            HostMsg::SessionRemoved { session } => self.remove_session(session),
            HostMsg::SessionReplaced { old, new } => self.replace_session(old, new),
            // Only `menel-cli screen` asks for it.
            HostMsg::ScreenText { .. } => {}
            HostMsg::SessionRenamed { session, name } => {
                if let Some(s) = self.sessions.get_mut(&session) {
                    s.info.name = name;
                }
            }
            HostMsg::SessionUpdated(info) => match self.sessions.get_mut(&info.id) {
                Some(s) => s.info = info,
                None => {
                    self.sessions.insert(info.id, Sess::new(info));
                }
            },
            HostMsg::Snapshot {
                session,
                seq,
                size,
                vt,
            } => {
                if let Some(s) = self.sessions.get_mut(&session).filter(|s| s.attached) {
                    let mut engine = AlacrittyEngine::new(size.cols, size.rows);
                    engine.feed(&vt);
                    Self::drain_events(s, &mut engine, false);
                    s.size = size;
                    if let Some(d) = s.desired.filter(|d| *d != size) {
                        engine.resize(d.cols, d.rows);
                        s.size = d;
                    }
                    s.engine = Some(engine);
                    s.last_seq = Some(seq);
                    s.cache = None;
                    Self::clear_hover(&mut self.hover_link, session);
                    if self.selection.is_some_and(|sel| sel.session == session) {
                        self.selection = None;
                    }
                    self.search_stale |=
                        self.search.as_ref().is_some_and(|q| q.session() == session);
                }
            }
            HostMsg::Output {
                session,
                seq,
                bytes,
            } => {
                if let Some(s) = self.sessions.get_mut(&session).filter(|s| s.attached) {
                    match s.last_seq {
                        // Waiting for a snapshot: live output before it is useless.
                        None => {}
                        Some(p) if seq <= p => {}
                        Some(p) if seq != p + 1 => {
                            s.drop_engine();
                            Self::clear_hover(&mut self.hover_link, session);
                            out.push(ClientMsg::Attach {
                                session,
                                from_seq: None,
                            });
                        }
                        Some(_) => {
                            if let Some(mut engine) = s.engine.take() {
                                engine.feed(&bytes);
                                Self::drain_events(s, &mut engine, true);
                                s.engine = Some(engine);
                                s.last_seq = Some(seq);
                                Self::clear_hover(&mut self.hover_link, session);
                                self.search_stale |=
                                    self.search.as_ref().is_some_and(|q| q.session() == session);
                                // Simplification: new output invalidates a selection made on the
                                // live screen (scrolled views keep theirs).
                                if self.selection.is_some_and(|sel| sel.session == session)
                                    && Self::display_offset(s) == 0
                                {
                                    self.selection = None;
                                    self.drag = None;
                                }
                            }
                        }
                    }
                }
            }
            HostMsg::Metrics(m) => {
                if let MetricsScope::Session(id) = m.scope
                    && let Some(s) = self.sessions.get_mut(&id)
                {
                    s.rss = Some(m.rss_bytes);
                    match s.last_cpu {
                        Some((prev_ms, prev_at)) => {
                            let dt = at.saturating_duration_since(prev_at);
                            if let Some(pct) = cpu_percent(prev_ms, m.cpu_ms, dt) {
                                s.cpu_pct = Some(pct);
                                s.last_cpu = Some((m.cpu_ms, at));
                                if s.cpu_history.len() == CPU_HISTORY {
                                    s.cpu_history.pop_front();
                                }
                                s.cpu_history.push_back(pct);
                            }
                        }
                        None => s.last_cpu = Some((m.cpu_ms, at)),
                    }
                }
            }
            HostMsg::Agents(list) => {
                self.agents = list.into_iter().map(|a| (a.id, a)).collect();
            }
            HostMsg::AgentDetected(a) => {
                self.agents.insert(a.id, a);
            }
            HostMsg::AgentState {
                agent,
                state,
                confidence,
            } => {
                if let Some(a) = self.agents.get_mut(&agent) {
                    a.state = state;
                    a.confidence = confidence;
                }
            }
            HostMsg::AgentGone { agent } => {
                self.agents.remove(&agent);
            }
            HostMsg::Attention(item) => {
                self.attention.insert(item.id, item);
            }
            HostMsg::AttentionResolved { id } => {
                self.attention.remove(&id);
            }
            HostMsg::Error { message, .. } => self.set_banner(message, at),
            HostMsg::Bell { session } => {
                let shown = self.visible().contains(&session);
                let unfocused = self.focused != Some(session);
                if let Some(s) = self.sessions.get_mut(&session) {
                    if shown {
                        s.flash_until = Some(at + BELL_FLASH);
                    }
                    if unfocused {
                        s.bell = true;
                    }
                }
            }
            HostMsg::SessionCwd { session, cwd } => {
                if let Some(s) = self.sessions.get_mut(&session) {
                    s.info.cwd = Some(cwd);
                    s.git_asked = None;
                }
            }
            HostMsg::GitStatus { session, info } => {
                if self.git_enabled
                    && let Some(s) = self.sessions.get_mut(&session)
                {
                    s.git = info;
                }
            }
            HostMsg::GitBranches {
                session,
                local,
                remote,
                worktrees,
            } => {
                if self.git_enabled {
                    let branches = Branches {
                        local,
                        remote,
                        worktrees,
                    };
                    self.git_branches.insert(session, branches);
                    self.git_events.push(GitEvent::Branches(session));
                }
            }
            HostMsg::GitDone { session, result } => {
                self.git_events.push(GitEvent::Done(session, result));
            }
        }
        self.close_search_if_orphaned();
        out
    }

    /// Keeps the window title and, when `keep_copies`, the OSC 52 copies; drops the other engine
    /// events (the host answers queries).
    fn drain_events(s: &mut Sess, engine: &mut AlacrittyEngine, keep_copies: bool) {
        for ev in engine.drain_events() {
            match ev {
                EngineEvent::Title(t) => s.title = Some(t),
                EngineEvent::ResetTitle => s.title = None,
                // The host tracks the folder and sends `SessionCwd`.
                EngineEvent::Bell | EngineEvent::Reply(_) | EngineEvent::WorkingDir(_) => {}
                EngineEvent::ClipboardStore(text) => {
                    if keep_copies {
                        s.clipboard.push(text);
                    }
                }
            }
        }
    }

    /// Takes the OSC 52 copies received since the last call, oldest first, with their session.
    /// Copies found while redrawing a `Snapshot` are not kept: they were made before.
    pub fn take_clipboard(&mut self) -> Vec<(SessionId, String)> {
        let mut out = Vec::new();
        for (id, s) in &mut self.sessions {
            out.extend(s.clipboard.drain(..).map(|t| (*id, t)));
        }
        out
    }

    /// The link under cell `(col, row)` of the shown rows of `session`'s pane, if its engine is
    /// there (absolute line = `row - display_offset`).
    pub fn link_at(&self, session: SessionId, col: u16, row: u16) -> Option<Link> {
        let s = self.sessions.get(&session)?;
        let engine = s.engine.as_ref()?;
        let line = i64::from(row) - Self::display_offset(s) as i64;
        engine.link_at((col, line))
    }

    /// Sets the link drawn under the pointer (`None` clears it). Returns whether it changed, so
    /// the app redraws only then. A hovered link is painted on its pane with [`links::paint`]
    /// and dropped when its session gets output, scrolls, or loses its engine.
    pub fn set_hover_link(&mut self, link: Option<(SessionId, Link)>) -> bool {
        let changed = self.hover_link != link;
        self.hover_link = link;
        changed
    }

    pub fn has_hover_link(&self) -> bool {
        self.hover_link.is_some()
    }

    fn drop_hover_of(&mut self, session: SessionId) {
        Self::clear_hover(&mut self.hover_link, session);
    }

    /// Field form of [`State::drop_hover_of`], for callers that hold a borrow of a session.
    fn clear_hover(hover: &mut Option<(SessionId, Link)>, session: SessionId) {
        if hover.as_ref().is_some_and(|(id, _)| *id == session) {
            *hover = None;
        }
    }

    /// The other sessions of `id`'s project, in the order they should inherit its focus: those
    /// after it in the sidebar, then those before it, nearest first. Call it before removing `id`.
    fn focus_successors(&self, id: SessionId) -> Vec<SessionId> {
        let Some(s) = self.sessions.get(&id) else {
            return Vec::new();
        };
        let mut before = self.project_tabs(s.info.group.as_deref().unwrap_or_default());
        let Some(at) = before.iter().position(|t| *t == id) else {
            return Vec::new();
        };
        let after = before.split_off(at + 1);
        before.pop();
        after.into_iter().chain(before.into_iter().rev()).collect()
    }

    fn remove_session(&mut self, id: SessionId) {
        let successor = self.focus_successors(id).first().copied();
        if self.sessions.remove(&id).is_none() {
            return;
        }
        self.forgotten.push(id.0);
        for s in self.sessions.values_mut() {
            if s.info.parent == Some(id) {
                s.info.parent = None;
            }
        }
        self.drop_hover_of(id);
        self.agents.retain(|_, a| a.session != id);
        self.attention.retain(|_, i| i.session != id);
        for l in self.layouts.values_mut() {
            if let Some(root) = l.root.take() {
                l.root = layout::remove(root, id);
            }
            if l.root.is_none() {
                l.custom = false;
            }
        }
        for order in self.tab_order.values_mut() {
            order.retain(|t| *t != id);
        }
        self.tab_order.retain(|_, o| !o.is_empty());
        self.layouts_changed += 1;
        let prev = self.focused;
        if self.focused == Some(id) {
            self.focused = successor.or_else(|| {
                self.sessions
                    .range((Bound::Excluded(id), Bound::Unbounded))
                    .next()
                    .map(|(k, _)| *k)
            });
        }
        self.fix_focus();
        self.place_focus(prev);
    }

    /// `new` restarted `old` (ADR-0018 §3): it takes `old`'s pane in every layout, its place in
    /// the tab order, its children and the focus. `SessionRemoved { old }` follows and then only
    /// drops `old`'s metadata.
    fn replace_session(&mut self, old: SessionId, new: SessionId) {
        if !self.sessions.contains_key(&old) || !self.sessions.contains_key(&new) {
            return;
        }
        for l in self.layouts.values_mut() {
            let Some(root) = l.root.take() else {
                continue;
            };
            l.root = if layout::contains(&root, old) {
                // `new` may already have a pane of its own, from `SessionCreated`.
                let root = if layout::contains(&root, new) {
                    layout::remove(root, new)
                } else {
                    Some(root)
                };
                root.map(|r| layout::replace(r, old, new))
            } else {
                Some(root)
            };
        }
        // Without a saved order tabs sort by id, and `new` is the highest: write the order down
        // so it lands where `old` was.
        let project = self.sessions[&old].info.group.clone().unwrap_or_default();
        let depths: BTreeMap<SessionId, u8> = self.sidebar_order().into_iter().collect();
        if depths.get(&old) == Some(&0) {
            let order: Vec<SessionId> = self
                .project_tabs(&project)
                .into_iter()
                .filter(|t| *t != new && depths.get(t) == Some(&0))
                .map(|t| if t == old { new } else { t })
                .collect();
            self.tab_order.insert(project, order);
        }
        for s in self.sessions.values_mut() {
            if s.info.parent == Some(old) {
                s.info.parent = Some(new);
            }
        }
        if self.focused == Some(old) {
            self.focused = Some(new);
        }
        self.layouts_changed += 1;
    }

    /// In a custom layout, a new tab lands on `side` of `source` when that is a pane of the tree;
    /// otherwise it stays hidden.
    fn place_new_tab(&mut self, project: &str, id: SessionId, source: Option<(SessionId, Side)>) {
        let Some(l) = self.layouts.get_mut(project).filter(|l| l.custom) else {
            return;
        };
        let Some(root) = l.root.take() else {
            return;
        };
        self.layouts_changed += 1;
        l.root = Some(match source {
            Some((src, side)) if layout::contains(&root, src) => {
                layout::insert_beside(Some(root), src, id, side)
            }
            _ => root,
        });
    }

    /// Keeps the focused tab on screen in a custom layout: a hidden tab that takes the focus
    /// replaces the pane that had it (ADR-0013 §3). `prev` is the tab that was focused before;
    /// without it in the tree the last pane gives way.
    fn place_focus(&mut self, prev: Option<SessionId>) {
        let (Some(f), Some(project)) = (self.focused, self.active_project()) else {
            return;
        };
        let Some(l) = self.layouts.get_mut(&project).filter(|l| l.custom) else {
            return;
        };
        let Some(root) = l.root.take() else {
            return;
        };
        if layout::contains(&root, f) {
            l.root = Some(root);
            return;
        }
        self.layouts_changed += 1;
        let old = prev
            .filter(|p| layout::contains(&root, *p))
            .or_else(|| layout::leaves(&root).last().copied());
        l.root = Some(match old {
            Some(o) => layout::replace(root, o, f),
            None => root,
        });
    }

    /// Makes sure the focus points to an existing session when there is one.
    fn fix_focus(&mut self) {
        if self.focused.is_none_or(|f| !self.sessions.contains_key(&f)) {
            self.focused = self.sessions.keys().next().copied();
        }
    }

    /// The Git answers received since the last call, oldest first.
    pub fn take_git_events(&mut self) -> Vec<GitEvent> {
        std::mem::take(&mut self.git_events)
    }

    /// The last `GitBranches` answer for `session`.
    pub fn git_branches(&self, session: SessionId) -> Option<&Branches> {
        self.git_branches.get(&session)
    }

    /// What the switcher of `session` starts from; `None` without Git info or the host's `"git"`
    /// feature.
    pub fn switcher_seed(&self, session: SessionId) -> Option<Seed> {
        let s = self.sessions.get(&session)?;
        let info = s.git.as_ref().filter(|_| self.git_enabled)?;
        Some(Seed {
            session,
            root: info.root.clone(),
            chip: GitChip::from(info),
            kind: s.info.kind.clone(),
            home: self.home.clone(),
        })
    }

    /// Whether the focused session has Git info to switch branches with.
    pub fn focused_has_git(&self) -> bool {
        self.focused.is_some_and(|id| self.git_chip(id).is_some())
    }

    /// The agents Working or WaitingForInput in a session whose repository is `session`'s, in
    /// agent order. A switch changes the files under all of them.
    pub fn busy_agents(&self, session: SessionId) -> Vec<BusyAgent> {
        let root = match self.sessions.get(&session).and_then(|s| s.git.as_ref()) {
            Some(info) if self.git_enabled => info.root.as_str(),
            _ => return Vec::new(),
        };
        self.agents
            .values()
            .filter(|a| matches!(a.state, AgentState::Working | AgentState::WaitingForInput))
            .filter_map(|a| {
                let s = self.sessions.get(&a.session)?;
                let info = s.git.as_ref()?;
                same_path(&info.root, root).then(|| BusyAgent {
                    kind: a.kind.0.clone(),
                    session: session_label(s.info.group.as_deref().unwrap_or(""), &s.info.name),
                    waiting: a.state == AgentState::WaitingForInput,
                })
            })
            .collect()
    }

    /// Records the features of the host a client just connected to. The client's handshake
    /// consumes `Hello`, so this is the only way they reach the state on a real connection.
    pub fn set_host_features(&mut self, features: &[String]) {
        self.set_git_enabled(features.iter().any(|f| f == FEATURE_GIT));
        self.restart_enabled = features.iter().any(|f| f == FEATURE_RESTART);
    }

    /// Records whether the connected host has [`FEATURE_GIT`]. Every connection starts from
    /// nothing: the answers and request times of the previous host are dropped.
    pub fn set_git_enabled(&mut self, enabled: bool) {
        self.git_enabled = enabled;
        self.git_branches.clear();
        for s in self.sessions.values_mut() {
            s.git = None;
            s.git_asked = None;
        }
    }

    /// Makes every session's Git status due at the next [`State::git_requests`]: the window
    /// regained focus, so the chips may be stale.
    pub fn git_refresh_all(&mut self) {
        for s in self.sessions.values_mut() {
            s.git_asked = None;
        }
    }

    /// Sessions whose Git state is shown: the visible panes, and the first top-level tab of each
    /// project for the sidebar. Only running sessions: a finished one has no folder to watch.
    fn git_targets(&self) -> Vec<SessionId> {
        let mut out = self.visible();
        let mut seen = BTreeSet::new();
        for (id, depth) in self.sidebar_order() {
            let Some(s) = self.sessions.get(&id) else {
                continue;
            };
            let group = s.info.group.as_deref().unwrap_or_default();
            if depth == 0 && !group.is_empty() && seen.insert(group) && !out.contains(&id) {
                out.push(id);
            }
        }
        out.retain(|id| {
            self.sessions
                .get(id)
                .is_some_and(|s| s.info.state == SessionState::Running)
        });
        out
    }

    /// The `GitStatus` requests due at `now`, and records them as asked. A session never asked, or
    /// whose folder changed, is due at once; otherwise every [`GIT_POLL`] while the window has
    /// focus. Nothing when the host lacks [`FEATURE_GIT`].
    pub fn git_requests(&mut self, now: Instant, window_focused: bool) -> Vec<ClientMsg> {
        if !self.git_enabled {
            return Vec::new();
        }
        let due = |s: &Sess| match s.git_asked {
            None => true,
            Some(at) => window_focused && now.saturating_duration_since(at) >= GIT_POLL,
        };
        // Cheap exit: this runs after every host message.
        if !self.sessions.values().any(due) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for id in self.git_targets() {
            if let Some(s) = self.sessions.get_mut(&id)
                && due(s)
            {
                s.git_asked = Some(now);
                out.push(ClientMsg::GitStatus { session: id });
            }
        }
        out
    }

    /// The instant the next poll falls due, for the app to wake at; `None` while the window is
    /// unfocused or Git is off, since polling only runs with focus.
    pub fn git_deadline(&self, window_focused: bool) -> Option<Instant> {
        if !self.git_enabled || !window_focused {
            return None;
        }
        self.git_targets()
            .into_iter()
            .filter_map(|id| self.sessions.get(&id)?.git_asked)
            .map(|at| at + GIT_POLL)
            .min()
    }

    /// The branch chip of `id`, built from its last answer.
    fn git_chip(&self, id: SessionId) -> Option<GitChip> {
        if !self.git_enabled {
            return None;
        }
        self.sessions.get(&id)?.git.as_ref().map(GitChip::from)
    }

    /// The connection to the host dropped: engines stay for display but nothing is attached.
    pub fn on_disconnected(&mut self, reason: String) {
        self.host = HostStatus::Disconnected(reason);
        for s in self.sessions.values_mut() {
            s.attached = false;
            s.last_seq = None;
        }
    }

    /// Takes the grid ids the renderer must forget (sessions removed or no longer visible).
    pub fn take_forgotten(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.forgotten)
    }

    /// Shows `text` on the status line.
    pub fn set_banner(&mut self, text: String, at: Instant) {
        self.banner = Some((text, at));
    }

    // ----- visibility and attachment ---------------------------------------------------------

    /// Session ids in sidebar order, see [`State::sidebar_order`].
    pub fn ordered_ids(&self) -> Vec<SessionId> {
        self.sidebar_order().into_iter().map(|(id, _)| id).collect()
    }

    /// Sessions in sidebar order with their indent depth: projects by name, ungrouped sessions
    /// last; in a project the top-level tabs in their saved order (see [`State::move_tab`]; tabs
    /// not in it follow by id), each followed depth-first by its children (by id).
    /// A session whose parent is unknown or in another group is a top-level tab. Depth stops
    /// at [`MAX_DEPTH`].
    pub fn sidebar_order(&self) -> Vec<(SessionId, u8)> {
        let mut blocks: BTreeMap<&str, Vec<&Sess>> = BTreeMap::new();
        let mut ungrouped = Vec::new();
        for s in self.sessions.values() {
            match s.info.group.as_deref() {
                Some(g) => blocks.entry(g).or_default().push(s),
                None => ungrouped.push(s),
            }
        }
        let mut out = Vec::with_capacity(self.sessions.len());
        for (name, block) in blocks.into_iter().chain(std::iter::once(("", ungrouped))) {
            let mut roots = Vec::new();
            let mut children: BTreeMap<SessionId, Vec<SessionId>> = BTreeMap::new();
            for s in &block {
                match self.parent_in_group(s) {
                    Some(p) => children.entry(p).or_default().push(s.info.id),
                    None => roots.push(s.info.id),
                }
            }
            if let Some(order) = self.tab_order.get(name) {
                roots.sort_by_key(|id| {
                    (
                        order.iter().position(|t| t == id).unwrap_or(usize::MAX),
                        *id,
                    )
                });
            }
            let mut stack: Vec<_> = roots.into_iter().rev().map(|id| (id, 0u8)).collect();
            while let Some((id, depth)) = stack.pop() {
                out.push((id, depth));
                let next = (depth + 1).min(MAX_DEPTH);
                stack.extend(
                    children
                        .get(&id)
                        .into_iter()
                        .flatten()
                        .rev()
                        .map(|c| (*c, next)),
                );
            }
        }
        out
    }

    /// The parent of `s` when it is a session of the same group the UI knows.
    fn parent_in_group(&self, s: &Sess) -> Option<SessionId> {
        let p = self.sessions.get(&s.info.parent?)?;
        (p.info.group == s.info.group).then_some(p.info.id)
    }

    /// Colour of a project: the one set on its oldest session that has one, else the stable
    /// colour of its name.
    pub fn project_color(&self, group: &str) -> ProjectColor {
        self.sessions
            .values()
            .filter(|s| s.info.group.as_deref() == Some(group))
            .find_map(|s| s.info.color)
            .unwrap_or_else(|| ProjectColor::for_group(group))
    }

    /// Collapses or expands a project block. The focus stays where it is.
    pub fn toggle_group(&mut self, group: &str) {
        if !self.collapsed.remove(group) {
            self.collapsed.insert(group.to_owned());
        }
    }

    /// Group of the focused session (`""` when ungrouped); `None` without a focused session.
    fn active_project(&self) -> Option<String> {
        let s = self.sessions.get(&self.focused?)?;
        Some(s.info.group.clone().unwrap_or_default())
    }

    /// The top-level tab that `id` belongs to: itself, or the ancestor a sub-agent hangs from.
    pub fn top_level_of(&self, id: SessionId) -> Option<SessionId> {
        let mut cur = self.sessions.get(&id)?;
        for _ in 0..self.sessions.len() {
            match self.parent_in_group(cur) {
                Some(p) => cur = self.sessions.get(&p)?,
                None => return Some(cur.info.id),
            }
        }
        None
    }

    /// Moves the top-level tab of `id` in the active project before the top-level tab of `before`
    /// (`None`: to the end). Sub-agents travel with their parent. Does nothing when either session
    /// is unknown or not in the active project, or the order would not change.
    pub fn move_tab(&mut self, id: SessionId, before: Option<SessionId>) {
        let Some(project) = self.active_project() else {
            return;
        };
        let depths: BTreeMap<SessionId, u8> = self.sidebar_order().into_iter().collect();
        let in_project = |s: &Self, t: SessionId| {
            s.sessions
                .get(&t)
                .is_some_and(|x| x.info.group.as_deref().unwrap_or_default() == project)
        };
        let Some(source) = self.top_level_of(id).filter(|t| in_project(self, *t)) else {
            return;
        };
        let before = match before {
            None => None,
            Some(b) => match self.top_level_of(b).filter(|t| in_project(self, *t)) {
                Some(t) => Some(t),
                None => return,
            },
        };
        let current: Vec<SessionId> = self
            .project_tabs(&project)
            .into_iter()
            .filter(|t| depths.get(t) == Some(&0))
            .collect();
        let mut order = current.clone();
        order.retain(|t| *t != source);
        let at = before
            .and_then(|b| order.iter().position(|t| *t == b))
            .unwrap_or(order.len());
        order.insert(at, source);
        if order != current {
            self.tab_order.insert(project, order);
            self.layouts_changed += 1;
        }
    }

    /// The sessions of `project` in sidebar order (`""` is the ungrouped ones).
    pub fn project_tabs(&self, project: &str) -> Vec<SessionId> {
        self.sidebar_order()
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| {
                self.sessions
                    .get(id)
                    .is_some_and(|s| s.info.group.as_deref().unwrap_or_default() == project)
            })
            .collect()
    }

    /// Records the panes' area, the gap between panes and the smallest pane, in physical pixels.
    /// A preset layout drops panes that would not fit.
    pub fn set_layout_area(&mut self, area: Rect, gap: f32, min: (f32, f32)) {
        self.area = Some((area, gap, min));
    }

    /// Split tree of the active project. A custom tree loses the leaves that no longer belong to
    /// the project; a preset is rebuilt from the project's tabs.
    pub fn current_tree(&self) -> Option<Node> {
        let project = self.active_project()?;
        let tabs = self.project_tabs(&project);
        let l = self.layouts.get(&project).cloned().unwrap_or_default();
        if l.custom
            && let Some(mut root) = l.root
        {
            for leaf in layout::leaves(&root) {
                if !tabs.contains(&leaf) {
                    match layout::remove(root, leaf) {
                        Some(r) => root = r,
                        None => return self.preset_tree(l.preset, &tabs),
                    }
                }
            }
            return Some(root);
        }
        self.preset_tree(l.preset, &tabs)
    }

    fn preset_tree(&self, preset: Preset, tabs: &[SessionId]) -> Option<Node> {
        let focused_tree;
        let tabs = if preset == Preset::MainStack {
            focused_tree = self.focused_tree(tabs);
            &focused_tree[..]
        } else {
            tabs
        };
        match self.area {
            Some((area, gap, min)) => {
                layout::build_fitting(preset, tabs, self.focused, area, gap, min)
            }
            None => layout::build(preset, tabs, self.focused, MAX_PANES),
        }
    }

    /// The tabs of the focused session's tree, root first, for Main + stack (ADR-0022). `tabs` is
    /// in sidebar order, so a root's descendants follow it and the filter keeps that order.
    /// Without a focused tab among `tabs`, the first tab's tree.
    fn focused_tree(&self, tabs: &[SessionId]) -> Vec<SessionId> {
        let Some(root) = self
            .focused
            .filter(|f| tabs.contains(f))
            .or_else(|| tabs.first().copied())
            .and_then(|id| self.top_level_of(id))
        else {
            return tabs.to_vec();
        };
        tabs.iter()
            .copied()
            .filter(|id| self.top_level_of(*id) == Some(root))
            .collect()
    }

    /// Sessions shown in the centre, in pane order: the panes of the active project's layout.
    pub fn visible(&self) -> Vec<SessionId> {
        self.current_tree()
            .map(|t| layout::leaves(&t))
            .unwrap_or_default()
    }

    /// Attaches visible sessions that are not attached and detaches the ones that left the view.
    pub fn sync_attachments(&mut self) -> Vec<ClientMsg> {
        let visible = self.visible();
        let mut out = Vec::new();
        for id in &visible {
            if let Some(s) = self.sessions.get_mut(id)
                && !s.attached
            {
                s.attached = true;
                out.push(ClientMsg::Attach {
                    session: *id,
                    from_seq: None,
                });
            }
        }
        for (id, s) in &mut self.sessions {
            if s.attached && !visible.contains(id) {
                s.attached = false;
                s.drop_engine();
                s.flash_until = None;
                self.forgotten.push(id.0);
                out.push(ClientMsg::Detach { session: *id });
            }
        }
        if self
            .hover_link
            .as_ref()
            .is_some_and(|(id, _)| !visible.contains(id))
        {
            self.hover_link = None;
        }
        out
    }

    /// While frozen, [`State::resize_visible`] only records the sizes the layout asks for. Nothing
    /// is applied on unfreezing: the next `resize_visible` sends one `Resize` per pane whose size
    /// changed, which is how a divider drag resizes the terminals once, on release.
    pub fn set_resize_frozen(&mut self, frozen: bool) {
        self.resize_frozen = frozen;
    }

    /// Applies the pane sizes of the layout (`sizes` in [`State::visible`] order). Visible
    /// sessions whose size changed are resized locally and on the host, unless frozen.
    pub fn resize_visible(&mut self, sizes: &[(SessionId, Size)]) -> Vec<ClientMsg> {
        let visible = self.visible();
        let mut out = Vec::new();
        for (id, size) in sizes {
            if !visible.contains(id) {
                continue;
            }
            let Some(s) = self.sessions.get_mut(id) else {
                continue;
            };
            s.desired = Some(*size);
            if !self.resize_frozen && s.size != *size {
                s.size = *size;
                if let Some(e) = s.engine.as_mut() {
                    e.resize(size.cols, size.rows);
                }
                out.push(ClientMsg::Resize {
                    session: *id,
                    size: *size,
                });
            }
        }
        out
    }

    // ----- actions ---------------------------------------------------------------------------

    /// Focuses a session; returns whether the focus changed.
    pub fn focus(&mut self, id: SessionId) -> bool {
        if !self.sessions.contains_key(&id) || self.focused == Some(id) {
            return false;
        }
        let prev = self.focused;
        self.focused = Some(id);
        self.place_focus(prev);
        self.selection = None;
        self.drag = None;
        self.close_search_if_orphaned();
        // Only the "above the window" case can be handled here: the state does not know how many
        // rows fit, so a session below the visible rows is not scrolled into view.
        if let Some(i) = self.ordered_ids().iter().position(|s| *s == id) {
            self.sidebar_scroll = self.sidebar_scroll.min(i);
        }
        true
    }

    /// Scrolls the sidebar; positive `delta` goes towards the top. Returns whether it moved.
    pub fn scroll_sidebar(&mut self, delta: i32) -> bool {
        let (new, changed) = scrolled(self.sidebar_scroll, delta, self.sessions.len());
        self.sidebar_scroll = new;
        changed
    }

    /// Scrolls the attention list; positive `delta` goes towards the top. Returns whether it
    /// moved.
    pub fn scroll_attention(&mut self, delta: i32) -> bool {
        let (new, changed) = scrolled(self.attention_scroll, delta, self.attention.len());
        self.attention_scroll = new;
        changed
    }

    /// Moves the focus `delta` sessions along the sidebar order, wrapping around inside the
    /// focused session's workspace (ungrouped sessions count as one). Without a focused session
    /// it walks every session.
    pub fn focus_next(&mut self, delta: i32) -> bool {
        let group = self.active_project();
        let ids: Vec<SessionId> = self
            .ordered_ids()
            .into_iter()
            .filter(|id| {
                group.as_deref().is_none_or(|g| {
                    self.sessions[id].info.group.as_deref().unwrap_or_default() == g
                })
            })
            .collect();
        if ids.is_empty() {
            return false;
        }
        let cur = self
            .focused
            .and_then(|f| ids.iter().position(|id| *id == f))
            .unwrap_or(0) as i64;
        let n = ids.len() as i64;
        let next = (cur + i64::from(delta)).rem_euclid(n) as usize;
        self.focus(ids[next])
    }

    /// Next preset for the active project; the layout is rebuilt from it.
    pub fn cycle_preset(&mut self) {
        self.layouts_changed += 1;
        if let Some(l) = self.active_layout_mut() {
            let next = l.preset.next();
            *l = Layout {
                preset: next,
                custom: false,
                root: None,
            };
        }
    }

    /// Applies `preset` to the active project, dropping any custom arrangement.
    pub fn set_preset(&mut self, preset: Preset) {
        self.layouts_changed += 1;
        if let Some(l) = self.active_layout_mut() {
            *l = Layout {
                preset,
                custom: false,
                root: None,
            };
        }
    }

    /// Stores a hand-made tree for the active project; it keeps its shape from now on.
    pub fn set_custom_tree(&mut self, root: Node) {
        self.layouts_changed += 1;
        if let Some(l) = self.active_layout_mut() {
            l.custom = true;
            l.root = Some(root);
        }
    }

    /// Docks `source` (a pane or a hidden tab of the active project) on `target` and focuses it:
    /// beside it for an edge, in its place (a swap, when `source` is a pane) for the centre.
    /// Returns false, changing nothing, when there is no tree, `source` or `target` do not belong
    /// to it, the result would show more than [`MAX_PANES`] panes, or an edge drop would push a
    /// pane below the minimum size.
    pub fn dock(&mut self, source: SessionId, target: SessionId, zone: DropZone) -> bool {
        let Some(tree) = self.current_tree() else {
            return false;
        };
        if source == target
            || !layout::contains(&tree, target)
            || !self.project_tabs_of_active().contains(&source)
        {
            return false;
        }
        let docked = layout::dock(tree, source, target, zone);
        let edge = matches!(zone, DropZone::Edge(_));
        if layout::leaves(&docked).len() > MAX_PANES || (edge && !self.fits(&docked)) {
            return false;
        }
        self.set_custom_tree(docked);
        self.focus(source);
        true
    }

    /// Prepares the layout for a split: it becomes custom, so the session that is about to be
    /// created lands on `side` of the pane that asked for it. Call after
    /// [`State::new_session_spec`]. Does nothing when no session was asked for.
    pub fn split_pending(&mut self, side: Side) {
        let Some((_, s)) = self.pending_place.as_mut() else {
            return;
        };
        *s = side;
        let custom = self
            .active_project()
            .and_then(|p| self.layouts.get(&p))
            .is_some_and(|l| l.custom);
        if !custom && let Some(tree) = self.current_tree() {
            self.set_custom_tree(tree);
        }
    }

    fn project_tabs_of_active(&self) -> Vec<SessionId> {
        self.active_project()
            .map(|p| self.project_tabs(&p))
            .unwrap_or_default()
    }

    /// Whether every pane of `tree` reaches the minimum size; true while the area is unknown.
    fn fits(&self, tree: &Node) -> bool {
        let Some((area, gap, min)) = self.area else {
            return true;
        };
        layout::rects(tree, area, gap)
            .iter()
            .all(|(_, r)| r.w >= min.0 && r.h >= min.1)
    }

    /// Counts layout changes since the state was created; compare two readings to see whether
    /// anything changed.
    pub fn layouts_changed(&self) -> u64 {
        self.layouts_changed
    }

    /// What `layouts.json` should hold: the live layouts plus the saved ones of projects with no
    /// session yet.
    pub fn layouts_snapshot(&self) -> SavedFile {
        let mut file = layout_store::to_saved(&self.layouts, &self.tab_order, |id| {
            self.sessions.get(&id).map(|s| s.info.name.clone())
        });
        for (project, saved) in &self.unrestored {
            file.projects
                .entry(project.clone())
                .or_insert_with(|| saved.clone());
        }
        file
    }

    /// Keeps `saved` until the first full session list, which is when the sessions to match are
    /// known.
    pub fn set_saved_layouts(&mut self, saved: SavedFile) {
        self.unrestored = saved.projects;
        self.restore_pending = true;
    }

    fn restore_saved_layouts(&mut self) {
        if !std::mem::take(&mut self.restore_pending) {
            return;
        }
        let sessions: Vec<_> = self
            .sessions
            .values()
            .map(|s| (s.info.id, s.info.group.clone(), s.info.name.clone()))
            .collect();
        let has = |p: &str| {
            sessions
                .iter()
                .any(|(_, g, _)| g.as_deref().unwrap_or("") == p)
        };
        for project in self.unrestored.keys().cloned().collect::<Vec<_>>() {
            if has(&project)
                && let Some(saved) = self.unrestored.remove(&project)
            {
                let l = layout_store::restore(&saved, &project, &sessions);
                let order = layout_store::restore_order(&saved, &project, &sessions);
                if !order.is_empty() {
                    self.tab_order.insert(project.clone(), order);
                }
                self.layouts.insert(project, l);
            }
        }
    }

    fn active_layout_mut(&mut self) -> Option<&mut Layout> {
        let project = self.active_project()?;
        Some(self.layouts.entry(project).or_default())
    }

    /// Shows or hides the right panel.
    pub fn toggle_right_panel(&mut self) {
        self.show_right_panel = !self.show_right_panel;
    }

    /// Switches the sidebar between the full one and the compact rail.
    pub fn toggle_sidebar(&mut self) {
        self.sidebar_compact = !self.sidebar_compact;
    }

    /// Message that acknowledges an attention item.
    pub fn ack(&self, id: AttentionId) -> ClientMsg {
        ClientMsg::AckAttention { id }
    }

    /// Focuses the session of an attention item and acknowledges it.
    pub fn open_attention(&mut self, id: AttentionId) -> Vec<ClientMsg> {
        if let Some(item) = self.attention.get(&id) {
            let session = item.session;
            self.focus(session);
        }
        vec![self.ack(id)]
    }

    /// The oldest open attention item.
    pub fn oldest_attention(&self) -> Option<AttentionId> {
        self.attention
            .values()
            .min_by_key(|i| (i.ts_ms, i.id))
            .map(|i| i.id)
    }

    /// Spec of a new session running `shell` (a `menel.toml` shell value); the next created
    /// session with that group and name takes focus. `name` is wanted: one taken within `group`
    /// gets `-2`, `-3`, ... `cwd` is as typed by the user; `home` is the user's home on this
    /// machine.
    pub fn new_session_spec(
        &mut self,
        os: &str,
        shell: &str,
        cwd: Option<&str>,
        name: Option<&str>,
        group: Option<&str>,
        home: Option<&str>,
    ) -> SessionSpec {
        let (kind, program, args) = menel_workspace::resolve_shell(shell, os);
        let free = |n: &String| {
            self.sessions
                .values()
                .all(|s| s.info.group.as_deref() != group || s.info.name != *n)
        };
        let name = match name {
            Some(n) => std::iter::once(n.to_owned())
                .chain((2u32..).map(|i| format!("{n}-{i}")))
                .find(free)
                .unwrap_or_default(),
            None => (1u32..)
                .map(|n| format!("shell-{n}"))
                .find(free)
                .unwrap_or_default(),
        };
        let group = group.map(str::to_owned);
        self.pending_focus = Some((group.clone(), name.clone()));
        self.pending_place = self.focused.map(|f| (f, Side::Down));
        let cwd = cwd.map(str::trim).filter(|c| !c.is_empty());
        let cwd = match (&kind, cwd) {
            // A new session starts in the user's home, not wherever the app happens to have been
            // started from. Launched from a WSL directory, that would be a UNC path, which
            // Windows cannot use as a working directory: PowerShell falls back to showing
            // `Microsoft.PowerShell.Core\FileSystem::\\wsl.localhost\…` and every command in it
            // goes over the WSL bridge. A WSL session keeps `None`, the guest starts in its own
            // home.
            (SessionKind::Native, None) => home.filter(|h| !h.is_empty()).map(str::to_owned),
            (SessionKind::Wsl { .. }, None) => None,
            (SessionKind::Native, Some(c)) => Some(native_cwd(c, home)),
            (SessionKind::Wsl { .. }, Some(c)) => {
                let c = if is_relative_path(c) {
                    format!("~/{c}")
                } else {
                    c.to_owned()
                };
                menel_workspace::resolve_cwd(Path::new("/"), Some(&c), &kind)
            }
        };
        SessionSpec {
            name,
            kind,
            program,
            args,
            cwd,
            env: Vec::new(),
            size: NEW_SESSION_SIZE,
            group,
            parent: None,
            declared: false,
            color: None,
        }
    }

    pub fn set_home(&mut self, home: Option<String>) {
        self.home = home;
    }

    /// What "New tab here" needs, from the focused session; `None` without one. `env_shell` is
    /// the `SHELL` value, read by the app.
    pub fn here(&self, default_shell: &str, env_shell: Option<&str>, os: &str) -> Option<Here> {
        let s = self.sessions.get(&self.focused?)?;
        Some(self.here_of(s, default_shell, env_shell, os))
    }

    /// Like [`State::here`] for the session `id`, which need not be the focused one.
    pub fn here_for(
        &self,
        id: SessionId,
        default_shell: &str,
        env_shell: Option<&str>,
        os: &str,
    ) -> Option<Here> {
        let s = self.sessions.get(&id)?;
        Some(self.here_of(s, default_shell, env_shell, os))
    }

    /// Like [`State::here`] for the `+` of a project block: the focused session when it is in
    /// `group`, else the newest running one of the group, else the default shell in no folder.
    pub fn here_in(
        &self,
        group: &str,
        default_shell: &str,
        env_shell: Option<&str>,
        os: &str,
    ) -> Here {
        let in_group = |s: &&Sess| s.info.group.as_deref() == Some(group);
        let source = self
            .focused
            .and_then(|f| self.sessions.get(&f))
            .filter(in_group)
            .or_else(|| {
                self.sessions
                    .values()
                    .rev()
                    .filter(in_group)
                    .find(|s| is_active(s.info.state))
            });
        match source {
            Some(s) => self.here_of(s, default_shell, env_shell, os),
            None => Here {
                shell: default_shell.to_owned(),
                cwd: None,
                shown: None,
                group: Some(group.to_owned()),
            },
        }
    }

    fn here_of(&self, s: &Sess, default_shell: &str, env_shell: Option<&str>, os: &str) -> Here {
        let shell = match &s.info.kind {
            SessionKind::Wsl { distro } if distro.is_empty() => "wsl".to_owned(),
            SessionKind::Wsl { distro } => format!("wsl:{distro}"),
            SessionKind::Native => {
                if matches!(
                    menel_workspace::resolve_shell(default_shell, os).0,
                    SessionKind::Native
                ) {
                    default_shell.to_owned()
                } else {
                    menel_workspace::default_shell_for(os, env_shell)
                }
            }
        };
        let cwd = s
            .info
            .cwd
            .as_deref()
            .filter(|c| !c.is_empty() && is_active(s.info.state));
        Here {
            shell,
            cwd: cwd.map(str::to_owned),
            shown: cwd.map(|c| display_folder(c, &s.info.kind, self.home.as_deref())),
            group: s.info.group.clone(),
        }
    }

    /// Whether the focused session is still running, so closing it destroys work and needs the
    /// confirmation press.
    pub fn focused_is_active(&self) -> bool {
        self.focused
            .and_then(|id| self.sessions.get(&id))
            .is_some_and(|s| is_active(s.info.state))
    }

    /// Why input to the focused session goes nowhere, when it has finished.
    pub fn focused_ended_note(&self) -> Option<String> {
        let id = self.focused?;
        ended_note(self.sessions.get(&id)?.info.state, self.restart_enabled)
    }

    /// `Restart` of the focused session when it has finished and the host can restart it.
    pub fn restart_focused(&self) -> Option<ClientMsg> {
        let session = self.focused?;
        let s = self.sessions.get(&session)?;
        (self.restart_enabled && !is_active(s.info.state)).then_some(ClientMsg::Restart { session })
    }

    /// The `Restart` of every lost session, in id order; empty without the host's feature.
    pub fn restart_lost(&self) -> Vec<ClientMsg> {
        if !self.restart_enabled {
            return Vec::new();
        }
        self.lost_sessions()
            .into_iter()
            .map(|session| ClientMsg::Restart { session })
            .collect()
    }

    pub fn lost_sessions(&self) -> Vec<SessionId> {
        self.sessions
            .values()
            .filter(|s| s.info.state == SessionState::Lost)
            .map(|s| s.info.id)
            .collect()
    }

    /// Message that closes the focused session: `Kill` while it runs, `Forget` once it has
    /// finished, which removes it from the host and from this list.
    pub fn close_focused(&self) -> Option<ClientMsg> {
        let session = self.focused?;
        if self.focused_is_active() {
            Some(ClientMsg::Kill { session })
        } else {
            Some(ClientMsg::Forget { session })
        }
    }

    /// Checks a new name for the focused session; `Ok(None)` when it is already the name.
    pub fn rename_focused(&self, name: &str) -> Result<Option<ClientMsg>, String> {
        let session = self.focused.ok_or("No session to rename")?;
        let info = &self
            .sessions
            .get(&session)
            .ok_or("No session to rename")?
            .info;
        if info.declared {
            return Err("Workspace sessions keep the name from menel.toml".into());
        }
        let name = check_session_name(name)?;
        if name == info.name {
            return Ok(None);
        }
        if self
            .sessions
            .values()
            .any(|s| s.info.group == info.group && s.info.name == name)
        {
            return Err("Name already in use".into());
        }
        Ok(Some(ClientMsg::Rename { session, name }))
    }

    /// The project of the focused session when that session comes from a `menel.toml`.
    pub fn focused_declared_group(&self) -> Option<String> {
        let info = &self.sessions.get(&self.focused?)?.info;
        info.declared.then(|| info.group.clone()).flatten()
    }

    fn has_declared_in(&self, group: &str) -> bool {
        self.sessions
            .values()
            .any(|s| s.info.declared && s.info.group.as_deref() == Some(group))
    }

    /// The host's description of every session, as `--workspace` compares them with a plan.
    pub fn infos(&self) -> Vec<SessionInfo> {
        self.sessions.values().map(|s| s.info.clone()).collect()
    }

    /// Display name of the focused session.
    pub fn focused_name(&self) -> Option<String> {
        let s = self.sessions.get(&self.focused?)?;
        Some(s.info.name.clone())
    }

    // ----- workspace ---------------------------------------------------------------------------

    /// Records the workspace given with `--workspace`: its name is shown at the top of the
    /// sidebar and the session named `first` in the workspace's group takes the focus once it
    /// exists.
    pub fn set_workspace(&mut self, name: String, first: Option<String>) {
        self.workspace = Some(WorkspaceInfo {
            name,
            focus_on: first,
        });
        self.focus_workspace_session(true);
    }

    /// Focuses the workspace's first session when it is there. From a full session list only a
    /// live session counts (a finished one is about to be spawned again).
    fn focus_workspace_session(&mut self, from_list: bool) {
        let Some((group, target)) = self
            .workspace
            .as_ref()
            .and_then(|w| Some((w.name.clone(), w.focus_on.clone()?)))
        else {
            return;
        };
        let found = self
            .sessions
            .values()
            .filter(|s| {
                s.info.group.as_deref() == Some(group.as_str())
                    && s.info.name == target
                    && (!from_list || is_active(s.info.state))
            })
            .map(|s| s.info.id)
            .min();
        if let Some(id) = found {
            if let Some(w) = self.workspace.as_mut() {
                w.focus_on = None;
            }
            self.focus(id);
        }
    }

    // ----- search ----------------------------------------------------------------------------

    fn close_search_if_orphaned(&mut self) {
        let Some(id) = self.search.as_ref().map(Search::session) else {
            return;
        };
        let alive =
            self.focused == Some(id) && self.sessions.get(&id).is_some_and(|s| s.engine.is_some());
        if !alive {
            self.close_search();
        }
    }

    /// Opens the search on the focused session, or closes it when open. Returns whether it is
    /// open afterwards; opening needs a session with an engine.
    pub fn toggle_search(&mut self) -> bool {
        if self.search.is_some() {
            self.close_search();
            return false;
        }
        let Some(id) = self
            .focused
            .filter(|id| self.sessions.get(id).is_some_and(|s| s.engine.is_some()))
        else {
            return false;
        };
        self.search = Some(Search::new(id));
        self.search_stale = false;
        true
    }

    pub fn search_open(&self) -> bool {
        self.search.is_some()
    }

    pub fn close_search(&mut self) {
        self.search = None;
        self.search_stale = false;
    }

    pub fn search_key(&mut self, key: &Key, mods: Mods) {
        let Some(search) = self.search.as_mut() else {
            return;
        };
        let outcome = search.key(key, mods);
        self.apply_search_outcome(outcome);
    }

    pub fn search_insert(&mut self, text: &str) {
        let Some(search) = self.search.as_mut() else {
            return;
        };
        let outcome = search.insert_text(text);
        self.apply_search_outcome(outcome);
    }

    fn apply_search_outcome(&mut self, outcome: SearchOutcome) {
        match outcome {
            SearchOutcome::Stay => {}
            SearchOutcome::Close => self.close_search(),
            SearchOutcome::QueryChanged => {
                self.run_search(false);
                self.show_current_match();
            }
            SearchOutcome::Moved => self.show_current_match(),
        }
    }

    fn run_search(&mut self, keep: bool) {
        let Some(search) = self.search.as_mut() else {
            return;
        };
        let matches = match self
            .sessions
            .get(&search.session())
            .and_then(|s| s.engine.as_ref())
        {
            Some(e) if !search.query().is_empty() => e.search(search.query()),
            _ => Vec::new(),
        };
        search.set_matches(matches, keep);
        self.search_stale = false;
    }

    fn show_current_match(&mut self) {
        let Some(search) = self.search.as_ref() else {
            return;
        };
        let Some(m) = search.current() else {
            return;
        };
        let Some(engine) = self
            .sessions
            .get_mut(&search.session())
            .and_then(|s| s.engine.as_mut())
        else {
            return;
        };
        let g = engine.grid(&Theme::menel());
        if let Some(new) = search::offset_to_show(m.start.1, g.rows, g.display_offset, g.history) {
            engine.scroll_display(new as i32 - g.display_offset as i32);
        }
    }

    // ----- selection -------------------------------------------------------------------------

    /// Lines the session's view is scrolled up. Read from the engine when there is one: the cached
    /// grid lags behind a scroll until the next frame.
    fn display_offset(s: &Sess) -> usize {
        match (&s.engine, &s.cache) {
            (Some(e), _) => e.grid(&Theme::menel()).display_offset,
            (None, Some(g)) => g.display_offset,
            _ => 0,
        }
    }

    /// Lines the session's view is scrolled up (0 = live screen).
    pub fn session_display_offset(&self, id: SessionId) -> usize {
        self.sessions.get(&id).map_or(0, Self::display_offset)
    }

    /// Left press on cell `(col, row)` of a pane: a double or triple click (`count`) selects the
    /// word or the line at once; a single press clears the selection and waits for a drag.
    pub fn selection_press(&mut self, id: SessionId, col: u16, row: u16, count: u8) {
        self.selection = None;
        self.drag = None;
        let Some(sess) = self.sessions.get(&id) else {
            return;
        };
        let Some(engine) = sess.engine.as_ref() else {
            return;
        };
        let grid = engine.grid(&Theme::menel());
        if row >= grid.rows || col >= grid.cols {
            return;
        }
        self.selection = match count {
            2 => Some(selection::word_selection(id, &grid, col, row)),
            3 => Some(selection::line_selection(id, &grid, row)),
            _ => {
                self.drag = Some(Drag {
                    session: id,
                    anchor: (col, selection::line_of_row(row, grid.display_offset)),
                });
                None
            }
        };
    }

    /// The pointer moved with the left button held: extends the selection to `(col, row)`.
    /// Returns whether the selection changed.
    pub fn selection_drag(&mut self, col: u16, row: u16) -> bool {
        let Some(d) = self.drag else {
            return false;
        };
        let Some(sess) = self.sessions.get(&d.session) else {
            return false;
        };
        let head = (col, selection::line_of_row(row, Self::display_offset(sess)));
        if head == d.anchor && self.selection.is_none() {
            return false;
        }
        let next = Selection {
            session: d.session,
            anchor: d.anchor,
            head,
        };
        let changed = self.selection != Some(next);
        self.selection = Some(next);
        changed
    }

    /// The left button was released.
    pub fn selection_release(&mut self) {
        self.drag = None;
    }

    /// Session of the drag in progress, if any.
    pub fn drag_session(&self) -> Option<SessionId> {
        self.drag.map(|d| d.session)
    }

    /// Drops the selection (typing, focus change).
    pub fn clear_selection(&mut self) {
        self.selection = None;
        self.drag = None;
    }

    /// Text of the selection, scrollback included (independent of the view offset); `None`
    /// without a selection or when it covers no text.
    pub fn selected_text(&self) -> Option<String> {
        let sel = self.selection?;
        let (start, end) = sel.normalized();
        let text = self
            .sessions
            .get(&sel.session)?
            .engine
            .as_ref()?
            .text_range(start, end);
        (!text.trim().is_empty()).then_some(text)
    }

    /// Input modes of any session's engine.
    pub fn session_modes(&self, id: SessionId) -> Option<Modes> {
        self.sessions.get(&id)?.engine.as_ref().map(|e| e.modes())
    }

    /// Scrolls a session's local view: positive = up into the scrollback.
    pub fn scroll_session(&mut self, id: SessionId, delta: i32) {
        self.drop_hover_of(id);
        if let Some(e) = self.sessions.get_mut(&id).and_then(|s| s.engine.as_mut()) {
            e.scroll_display(delta);
        }
    }

    // ----- focused engine helpers ------------------------------------------------------------

    /// Input modes of the focused session's engine.
    pub fn focused_modes(&self) -> Option<Modes> {
        let s = self.sessions.get(&self.focused?)?;
        s.engine.as_ref().map(|e| e.modes())
    }

    /// Scrolls the focused session's local view: positive = up into the scrollback.
    pub fn scroll_focused(&mut self, delta: i32) {
        if let Some(id) = self.focused {
            self.drop_hover_of(id);
        }
        if let Some(e) = self.focused_engine() {
            e.scroll_display(delta);
        }
    }

    /// Returns the focused session's view to the live screen.
    pub fn scroll_focused_to_bottom(&mut self) {
        if let Some(id) = self.focused {
            self.drop_hover_of(id);
        }
        if let Some(e) = self.focused_engine() {
            e.scroll_to_bottom();
        }
    }

    /// Rows of the focused session's screen, for half-page scrolling.
    pub fn focused_rows(&self) -> Option<u16> {
        let s = self.sessions.get(&self.focused?)?;
        s.engine.as_ref().map(|e| e.size().1)
    }

    fn focused_engine(&mut self) -> Option<&mut AlacrittyEngine> {
        let id = self.focused?;
        self.sessions.get_mut(&id)?.engine.as_mut()
    }

    /// Visible text of the focused session, one line per row, trailing spaces and empty
    /// trailing rows removed.
    pub fn focused_text(&self) -> Option<String> {
        let s = self.sessions.get(&self.focused?)?;
        let grid = s.engine.as_ref()?.grid(&Theme::menel());
        let mut text = (0..grid.rows)
            .map(|r| grid.row_text(r))
            .collect::<Vec<_>>()
            .join("\n");
        text.truncate(text.trim_end().len());
        Some(text)
    }

    // ----- view model ------------------------------------------------------------------------

    /// Dot, chip label and agent kind of a session: its root agent's, else the session's own
    /// state.
    fn dot_status_agent(&self, s: &Sess) -> (Dot, String, Option<String>) {
        let root = self
            .agents
            .values()
            .find(|a| a.session == s.info.id && a.parent.is_none());
        match root {
            Some(a) => (
                agent_dot(a.state),
                agent_status(a.state).into(),
                Some(a.kind.0.clone()),
            ),
            None => {
                let dot = if is_active(s.info.state) {
                    Dot::Shell
                } else {
                    Dot::Ended
                };
                (dot, session_status(s.info.state), None)
            }
        }
    }

    /// Share of the whole machine's CPU for `cpu_pct` (percent of one core).
    fn cpu_share(&self, cpu_pct: f32) -> f32 {
        cpu_pct / (100.0 * self.cores.max(1) as f32)
    }

    /// Records one sample of MENEL's own processes (UI plus host): summed accumulated CPU
    /// milliseconds and resident bytes, taken at `at`. The usage shows up in the view model from
    /// the second sample on.
    pub fn set_overhead(&mut self, cpu_ms: u64, rss_bytes: u64, at: Instant) {
        let o = &mut self.overhead;
        match o.prev {
            Some((prev_ms, prev_at)) => {
                let dt = at.saturating_duration_since(prev_at);
                if let Some(pct) = cpu_percent(prev_ms, cpu_ms, dt) {
                    o.usage = Some((pct, rss_bytes));
                    o.prev = Some((cpu_ms, at));
                }
            }
            None => o.prev = Some((cpu_ms, at)),
        }
    }

    /// Pid of `menel-host`, once it has said hello.
    pub fn host_pid(&self) -> Option<u32> {
        self.host_pid
    }

    /// Builds the view model for one frame. Takes `&mut self` because grid snapshots are cached
    /// per session and rebuilt only when the engine reports changes.
    pub fn view_model(&mut self, now: Instant) -> ViewModel {
        let wall_ms = now_ms();
        // Lists may have shrunk since the last frame.
        self.sidebar_scroll = self
            .sidebar_scroll
            .min(self.sessions.len().saturating_sub(1));
        self.attention_scroll = self
            .attention_scroll
            .min(self.attention.len().saturating_sub(1));
        if self.search_stale {
            self.run_search(true);
        }
        let focused = self.focused;
        if let Some(s) = focused.and_then(|f| self.sessions.get_mut(&f)) {
            s.bell = false;
        }
        let tree = self.current_tree();
        let visible = tree.as_ref().map(layout::leaves).unwrap_or_default();
        let tab_bar = self.tab_bar(&visible);

        let sessions: Vec<SessionRow> = self
            .sidebar_order()
            .into_iter()
            .filter_map(|(id, depth)| Some((self.sessions.get(&id)?, depth)))
            .map(|(s, depth)| {
                let (dot, status, agent) = self.dot_status_agent(s);
                SessionRow {
                    depth,
                    parent: self.parent_in_group(s),
                    status,
                    cpu_history: s.cpu_history.iter().copied().collect(),
                    id: s.info.id,
                    group: s.info.group.clone().unwrap_or_default(),
                    name: s.info.name.clone(),
                    kind_label: kind_label(&s.info.kind),
                    dot,
                    agent,
                    cpu_pct: s.cpu_pct,
                    rss_bytes: s.rss,
                    focused: focused == Some(s.info.id),
                    visible: visible.contains(&s.info.id),
                    attention: self
                        .attention
                        .values()
                        .filter(|i| i.session == s.info.id)
                        .count() as u32,
                    bell: s.bell,
                }
            })
            .collect();

        let projects = self.project_views(&sessions);

        let mut panes = Vec::new();
        for id in &visible {
            let Some(s) = self.sessions.get(id) else {
                continue;
            };
            let (dot, status, agent) = self.dot_status_agent(s);
            let group = s.info.group.as_deref().unwrap_or_default();
            let name = s.info.name.as_str();
            let title = session_label(group, name);
            let project = s
                .info
                .group
                .as_ref()
                .map(|g| (g.clone(), self.project_color(g)));
            let program_title = s
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty() && *t != name && *t != s.info.name)
                .map(str::to_owned);
            panes.push((*id, title, project, program_title, dot, status, agent));
        }
        let panes = panes
            .into_iter()
            .map(|(id, title, project, program_title, dot, status, agent)| {
                let (kind, cpu_pct, rss_bytes) = self
                    .sessions
                    .get(&id)
                    .map(|s| (kind_label(&s.info.kind), s.cpu_pct, s.rss))
                    .unwrap_or_default();
                let folder = self.sessions.get(&id).and_then(|s| {
                    let cwd = s.info.cwd.as_deref()?;
                    Some(display_folder(cwd, &s.info.kind, self.home.as_deref()))
                });
                let note = self
                    .sessions
                    .get(&id)
                    .map(|s| pane_note(s.info.state, self.restart_enabled))
                    .unwrap_or_default();
                let grid = self.sessions.get_mut(&id).and_then(|s| {
                    if let Some(e) = s.engine.as_mut()
                        && (e.take_dirty() || s.cache.is_none())
                    {
                        s.cache = Some(Arc::new(e.grid(&Theme::menel())));
                    }
                    s.cache.clone()
                });
                let grid = match (grid, self.selection) {
                    (Some(g), Some(sel)) if sel.session == id => {
                        Some(Arc::new(highlight(&g, &sel)))
                    }
                    (g, _) => g,
                };
                let grid = match (grid, self.search.as_ref()) {
                    (Some(g), Some(search)) if search.session() == id => {
                        let mut painted = (*g).clone();
                        search.paint(&mut painted);
                        Some(Arc::new(painted))
                    }
                    (g, _) => g,
                };
                let grid = match (grid, self.hover_link.as_ref()) {
                    (Some(g), Some((hid, link))) if *hid == id => {
                        let mut painted = (*g).clone();
                        links::paint(link, &mut painted);
                        Some(Arc::new(painted))
                    }
                    (g, _) => g,
                };
                let flash = self
                    .sessions
                    .get(&id)
                    .is_some_and(|s| s.flash_until.is_some_and(|t| t > now));
                PaneView {
                    kind_label: kind,
                    agent,
                    folder,
                    cpu_pct,
                    rss_bytes,
                    session: id,
                    title,
                    project,
                    program_title,
                    dot,
                    status,
                    grid,
                    note,
                    focused: focused == Some(id),
                    flash,
                    git: self.git_chip(id),
                }
            })
            .collect();

        let mut items: Vec<_> = self.attention.values().collect();
        items.sort_by_key(|i| (i.ts_ms, i.id));
        let attention = items
            .into_iter()
            .map(|i| AttentionRow {
                id: i.id,
                session: i.session,
                kind: i.kind,
                title: self.sessions.get(&i.session).map_or_else(
                    || format!("session {}", i.session.0),
                    |s| s.info.name.clone(),
                ),
                text: i.text.clone(),
                age: age_label(wall_ms.saturating_sub(i.ts_ms)),
            })
            .collect();

        let mut resources: Vec<ResourceRow> = self
            .sessions
            .values()
            .filter(|s| s.cpu_pct.is_some() || s.rss.is_some())
            .map(|s| ResourceRow {
                cpu_share: self.cpu_share(s.cpu_pct.unwrap_or(0.0)),
                label: s.info.name.clone(),
                cpu_pct: s.cpu_pct.unwrap_or(0.0),
                rss_bytes: s.rss.unwrap_or(0),
            })
            .collect();
        resources.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct));
        let total_pct: f32 = resources.iter().map(|r| r.cpu_pct).sum();
        let total = ResourceRow {
            cpu_share: self.cpu_share(total_pct),
            label: "Total".into(),
            cpu_pct: total_pct,
            rss_bytes: resources.iter().map(|r| r.rss_bytes).sum(),
        };
        let overhead = self.overhead.usage.map(|(cpu_pct, rss_bytes)| ResourceRow {
            cpu_share: self.cpu_share(cpu_pct),
            label: "MENEL".into(),
            cpu_pct,
            rss_bytes,
        });

        let banner = self
            .banner
            .as_ref()
            .filter(|(_, at)| now.saturating_duration_since(*at) < BANNER_TTL)
            .map(|(t, _)| t.clone());

        ViewModel {
            overhead,
            title: self
                .workspace
                .as_ref()
                .map_or_else(String::new, |w| w.name.clone()),
            host: self.host.clone(),
            layout: tree,
            tab_bar,
            projects,
            sessions,
            panes,
            attention,
            resources,
            total,
            banner,
            show_right_panel: self.show_right_panel,
            sidebar_scroll: self.sidebar_scroll,
            attention_scroll: self.attention_scroll,
            // The palette belongs to the app, which fills this in before drawing.
            palette: None,
            search: self.search.as_ref().map(Search::view),
            // The app fills this in, like the palette.
            update: UpdateView::default(),
            // Both belong to the app, which owns the mouse drag and the picker.
            drop_preview: None,
            tab_insert: None,
            picker: None,
            shell_menu: None,
            // The workspace editor belongs to the app, like the palette.
            settings: None,
        }
    }

    /// The tab bar of the active project; `visible` are the tabs in its layout.
    fn tab_bar(&self, visible: &[SessionId]) -> Option<TabBarView> {
        let project = self.active_project()?;
        let l = self.layouts.get(&project).cloned().unwrap_or_default();
        let grouped = !project.is_empty();
        let depths: BTreeMap<SessionId, u8> = self.sidebar_order().into_iter().collect();
        let tabs = self
            .project_tabs(&project)
            .into_iter()
            .filter_map(|id| {
                let s = self.sessions.get(&id)?;
                Some(TabView {
                    id,
                    name: s.info.name.clone(),
                    dot: self.dot_status_agent(s).0,
                    depth: depths.get(&id).copied().unwrap_or(0),
                    hidden: !visible.contains(&id),
                    focused: self.focused == Some(id),
                })
            })
            .collect();
        Some(TabBarView {
            monogram: monogram(&project),
            color: grouped.then(|| self.project_color(&project)),
            project,
            tabs,
            preset: l.preset,
            custom: l.custom,
        })
    }

    /// Sidebar blocks for `rows`, which are in [`State::sidebar_order`].
    fn project_views(&self, rows: &[SessionRow]) -> Vec<ProjectView> {
        const SUMMARY_ORDER: [Dot; 6] = [
            Dot::Working,
            Dot::Waiting,
            Dot::Failed,
            Dot::Done,
            Dot::Idle,
            Dot::Starting,
        ];
        let mut views: Vec<ProjectView> = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            if i == 0 || rows[i - 1].group != row.group {
                let grouped = !row.group.is_empty();
                views.push(ProjectView {
                    name: row.group.clone(),
                    monogram: monogram(&row.group),
                    color: grouped.then(|| self.project_color(&row.group)),
                    collapsed: grouped && self.collapsed.contains(&row.group),
                    tabs: 0,
                    summary: Vec::new(),
                    active: false,
                    branch: grouped.then(|| self.git_chip(row.id)).flatten(),
                    branch_session: grouped.then_some(row.id),
                    declared: grouped && self.has_declared_in(&row.group),
                });
            }
            let view = views.last_mut().expect("a block was just pushed");
            view.tabs += 1;
            view.active |= row.focused;
            if let Some(count) = view.summary.iter_mut().find(|(d, _)| *d == row.dot) {
                count.1 += 1;
            } else if SUMMARY_ORDER.contains(&row.dot) {
                view.summary.push((row.dot, 1));
            }
        }
        for view in &mut views {
            view.summary
                .sort_by_key(|(d, _)| SUMMARY_ORDER.iter().position(|o| o == d));
        }
        views
    }

    /// The earliest end of a bell flash still on screen at `now`, so the app wakes up then to
    /// draw the frame without it.
    pub fn flash_deadline(&self, now: Instant) -> Option<Instant> {
        self.sessions
            .values()
            .filter_map(|s| s.flash_until)
            .filter(|t| *t > now)
            .min()
    }

    /// Whether something on screen changes with time alone (banner, attention ages).
    pub fn needs_tick(&self, now: Instant) -> bool {
        !self.attention.is_empty()
            || self.flash_deadline(now).is_some()
            || self
                .banner
                .as_ref()
                .is_some_and(|(_, at)| now.saturating_duration_since(*at) < BANNER_TTL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_ipc::msg::{AgentKind, AttentionKind, Confidence, ErrorCode, Metrics};

    fn info(id: u64, name: &str) -> SessionInfo {
        SessionInfo {
            id: SessionId(id),
            name: name.into(),
            kind: SessionKind::Native,
            state: SessionState::Running,
            size: Size { cols: 80, rows: 24 },
            created_ms: id,
            pid: None,
            last_seq: 0,
            cwd: None,
            group: None,
            parent: None,
            declared: false,
            color: None,
        }
    }

    fn ginfo(id: u64, name: &str, group: Option<&str>) -> SessionInfo {
        SessionInfo {
            group: group.map(str::to_owned),
            ..info(id, name)
        }
    }

    fn child(id: u64, name: &str, group: &str, parent: u64) -> SessionInfo {
        SessionInfo {
            parent: Some(SessionId(parent)),
            ..ginfo(id, name, Some(group))
        }
    }

    fn sid(n: u64) -> SessionId {
        SessionId(n)
    }

    fn wsl() -> SessionKind {
        SessionKind::Wsl {
            distro: "Ubuntu".into(),
        }
    }

    #[test]
    fn wsl_folders_fold_any_linux_home_into_a_tilde() {
        let f = |p: &str| display_folder(p, &wsl(), Some(r"C:\Users\dev"));
        assert_eq!(f("/home/ramosmg/src/api"), "~/src/api");
        assert_eq!(f("/home/ramosmg"), "~");
        assert_eq!(f("/home/ramosmg/"), "~");
        assert_eq!(f("/root"), "~");
        assert_eq!(f("/root/x"), "~/x");
        assert_eq!(f("/home"), "/home");
        assert_eq!(f("/srv/data"), "/srv/data");
        assert_eq!(f("/"), "/");
    }

    #[test]
    fn native_folders_fold_the_home_at_a_component_boundary() {
        let win = |p: &str| display_folder(p, &SessionKind::Native, Some(r"C:\Users\dev"));
        assert_eq!(win(r"C:\Users\dev"), "~");
        assert_eq!(win(r"C:\Users\dev\src"), r"~\src");
        assert_eq!(win("c:/users/DEV/src"), "~/src");
        assert_eq!(win(r"C:\Users\developer\src"), r"C:\Users\developer\src");
        assert_eq!(win(r"D:\Users\dev"), r"D:\Users\dev");
        let unix = |p: &str| display_folder(p, &SessionKind::Native, Some("/home/u"));
        assert_eq!(unix("/home/u/x"), "~/x");
        assert_eq!(unix("/home/U/x"), "/home/U/x");
        assert_eq!(unix("/home/ux"), "/home/ux");
        assert_eq!(
            display_folder("/home/u/x", &SessionKind::Native, None),
            "/home/u/x"
        );
    }

    #[test]
    fn deep_folders_keep_the_last_three_components() {
        let n = SessionKind::Native;
        assert_eq!(display_folder("/home/u/a/b/c", &wsl(), None), "~/a/b/c");
        assert_eq!(display_folder("/home/u/a/b/c/d/e", &wsl(), None), "…/c/d/e");
        assert_eq!(display_folder(r"C:\a\b\c\d", &n, None), r"…\b\c\d");
        assert_eq!(display_folder(r"C:\a\b\c", &n, None), r"C:\a\b\c");
        assert_eq!(display_folder("/a/b/c/d", &n, None), "…/b/c/d");
    }

    #[test]
    fn trailing_separators_go_but_a_bare_root_stays() {
        let n = SessionKind::Native;
        assert_eq!(display_folder("/srv/x/", &n, None), "/srv/x");
        assert_eq!(display_folder(r"C:\src\", &n, None), r"C:\src");
        assert_eq!(display_folder(r"C:\", &n, None), r"C:\");
        assert_eq!(display_folder("/", &n, None), "/");
    }

    fn focused_with(kind: SessionKind, state: SessionState, cwd: Option<&str>) -> State {
        let mut st = State::new();
        let mut i = info(1, "s1");
        i.kind = kind;
        i.state = state;
        i.cwd = cwd.map(str::to_owned);
        st.apply(HostMsg::Sessions(vec![i]));
        st.focused = Some(sid(1));
        st.set_home(Some(r"C:\Users\dev".into()));
        st
    }

    #[test]
    fn here_follows_the_focused_session() {
        let run = SessionState::Running;
        let st = focused_with(wsl(), run, Some("/home/u/src"));
        assert_eq!(
            st.here("powershell", None, "windows"),
            Some(Here {
                shell: "wsl:Ubuntu".into(),
                cwd: Some("/home/u/src".into()),
                shown: Some("~/src".into()),
                group: None
            })
        );
        let st = focused_with(SessionKind::Native, run, Some(r"C:\Users\dev\x"));
        assert_eq!(
            st.here("pwsh", None, "windows"),
            Some(Here {
                shell: "pwsh".into(),
                cwd: Some(r"C:\Users\dev\x".into()),
                shown: Some(r"~\x".into()),
                group: None
            })
        );
        // A WSL default cannot open a native folder: fall back to the platform shell.
        assert_eq!(
            st.here("wsl", None, "windows").map(|h| h.shell),
            Some("powershell".into())
        );
        assert_eq!(
            st.here("wsl", Some("/bin/zsh"), "linux").map(|h| h.shell),
            Some("/bin/zsh".into())
        );
    }

    #[test]
    fn here_without_a_folder_keeps_the_group() {
        let mut st = focused_with(SessionKind::Native, SessionState::Running, None);
        st.sessions.get_mut(&sid(1)).unwrap().info.group = Some("api".into());
        let here = st.here("pwsh", None, "windows").unwrap();
        assert_eq!(
            (here.shell.as_str(), here.cwd, here.shown, here.group),
            ("pwsh", None, None, Some("api".to_owned()))
        );
        let st = focused_with(
            SessionKind::Native,
            SessionState::Exited(Some(0)),
            Some(r"C:\x"),
        );
        let here = st.here("pwsh", None, "windows").unwrap();
        assert_eq!((here.cwd, here.shown), (None, None));
        assert_eq!(State::new().here("pwsh", None, "windows"), None);
    }

    #[test]
    fn here_in_prefers_the_focused_then_the_newest_active_tab_of_the_group() {
        let mut st = State::new();
        let mut a1 = ginfo(1, "a1", Some("a"));
        a1.cwd = Some("/one".into());
        let mut a2 = ginfo(2, "a2", Some("a"));
        a2.cwd = Some("/two".into());
        let mut a3 = ginfo(3, "a3", Some("a"));
        a3.cwd = Some("/three".into());
        a3.state = SessionState::Killed;
        let mut b4 = ginfo(4, "b4", Some("b"));
        b4.cwd = Some("/four".into());
        st.apply(HostMsg::Sessions(vec![a1, a2, a3, b4]));
        st.focus(sid(4));
        let cwd = |st: &State, g: &str| st.here_in(g, "bash", None, "linux").cwd;
        assert_eq!(cwd(&st, "a").as_deref(), Some("/two"));
        assert_eq!(cwd(&st, "b").as_deref(), Some("/four"));
        st.focus(sid(1));
        assert_eq!(cwd(&st, "a").as_deref(), Some("/one"));
        let empty = st.here_in("none", "bash", None, "linux");
        assert_eq!(
            empty,
            Here {
                shell: "bash".into(),
                cwd: None,
                shown: None,
                group: Some("none".into())
            }
        );
    }

    #[test]
    fn another_shell_keeps_only_a_folder_it_can_open() {
        let distros = Distros::new(
            vec!["Ubuntu".into(), "Debian".into()],
            Some("Ubuntu".into()),
        );
        let cwd = |from: &str, cwd: &str, to: &str| {
            let here = Here {
                shell: from.into(),
                cwd: Some(cwd.into()),
                shown: Some(cwd.into()),
                group: Some("api".into()),
            };
            let there = here.with_shell(to, &distros, "windows");
            assert_eq!(there.shell, to);
            assert_eq!(there.group.as_deref(), Some("api"));
            assert_eq!(there.cwd, there.shown);
            there.cwd
        };
        assert_eq!(cwd("powershell", r"C:\x", "wsl").as_deref(), Some(r"C:\x"));
        assert_eq!(
            cwd("wsl:Ubuntu", "/home/u", "wsl").as_deref(),
            Some("/home/u")
        );
        assert_eq!(cwd("wsl:Debian", "/home/u", "wsl"), None);
        assert_eq!(
            cwd("wsl:Debian", "/mnt/c/x", "wsl").as_deref(),
            Some("/mnt/c/x")
        );
        assert_eq!(cwd("wsl", "/home/u", "powershell"), None);
    }

    #[test]
    fn pane_folder_comes_from_the_reported_cwd() {
        let mut st = focused_with(wsl(), SessionState::Running, None);
        assert_eq!(st.view_model(Instant::now()).panes[0].folder, None);
        st.apply(HostMsg::SessionCwd {
            session: sid(1),
            cwd: "/home/u/src/api".into(),
        });
        let vm = st.view_model(Instant::now());
        assert_eq!(vm.panes[0].folder.as_deref(), Some("~/src/api"));
    }

    #[test]
    fn absolute_paths_reach_the_spec_unchanged() {
        let mut st = State::new();
        let w = st.new_session_spec(
            "windows",
            "wsl:Ubuntu",
            Some("/home/u/src/api"),
            None,
            None,
            Some(r"C:\Users\dev"),
        );
        assert_eq!(w.cwd.as_deref(), Some("/home/u/src/api"));
        let n = st.new_session_spec(
            "windows",
            "powershell",
            Some(r"C:\Users\dev\src"),
            None,
            None,
            Some(r"C:\Users\dev"),
        );
        assert_eq!(n.cwd.as_deref(), Some(r"C:\Users\dev\src"));
        let n = st.new_session_spec("windows", "powershell", Some("C:/src"), None, None, None);
        assert_eq!(n.cwd.as_deref(), Some("C:/src"));
    }

    fn with_sessions(n: u64) -> State {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(
            (1..=n).map(|i| info(i, &format!("s{i}"))).collect(),
        ));
        st.set_preset(Preset::Focus);
        st
    }

    fn snapshot(session: u64, seq: u64, text: &str) -> HostMsg {
        HostMsg::Snapshot {
            session: sid(session),
            seq,
            size: Size { cols: 80, rows: 24 },
            vt: text.as_bytes().to_vec(),
        }
    }

    fn output(session: u64, seq: u64, text: &str) -> HostMsg {
        HostMsg::Output {
            session: sid(session),
            seq,
            bytes: text.as_bytes().to_vec(),
        }
    }

    fn row0(st: &State, id: u64) -> String {
        let e = st.sessions[&sid(id)].engine.as_ref().expect("engine");
        e.grid(&Theme::menel()).row_text(0)
    }

    #[test]
    fn sessions_focus_and_attach_the_focused() {
        let mut st = with_sessions(3);
        assert_eq!(st.focused, Some(sid(1)));
        assert_eq!(
            st.sync_attachments(),
            vec![ClientMsg::Attach {
                session: sid(1),
                from_seq: None
            }]
        );
        // Nothing new to do the second time.
        assert!(st.sync_attachments().is_empty());
    }

    #[test]
    fn snapshot_then_contiguous_output_reaches_the_grid() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        assert!(st.apply(snapshot(1, 5, "hello")).is_empty());
        assert!(st.apply(output(1, 6, " world")).is_empty());
        assert_eq!(row0(&st, 1), "hello world");
        assert_eq!(st.sessions[&sid(1)].last_seq, Some(6));
    }

    #[test]
    fn output_gap_requests_a_new_snapshot() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        st.apply(snapshot(1, 5, "hi"));
        let out = st.apply(output(1, 8, "x"));
        assert_eq!(
            out,
            vec![ClientMsg::Attach {
                session: sid(1),
                from_seq: None
            }]
        );
        assert!(st.sessions[&sid(1)].engine.is_none());
        // Output while waiting for the snapshot is ignored, not another gap.
        assert!(st.apply(output(1, 9, "y")).is_empty());
        st.apply(snapshot(1, 9, "fresh"));
        assert_eq!(row0(&st, 1), "fresh");
    }

    #[test]
    fn duplicate_output_is_ignored() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        st.apply(snapshot(1, 5, "ab"));
        st.apply(output(1, 6, "cd"));
        assert!(st.apply(output(1, 6, "cd")).is_empty());
        assert!(st.apply(output(1, 5, "zz")).is_empty());
        assert_eq!(row0(&st, 1), "abcd");
    }

    #[test]
    fn title_events_update_the_title() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        st.apply(snapshot(1, 1, "\x1b]2;my title\x07"));
        assert_eq!(st.sessions[&sid(1)].title.as_deref(), Some("my title"));
    }

    #[test]
    fn pane_keeps_the_session_name_and_shows_the_program_title_apart() {
        let mut st = State::new();
        st.apply(HostMsg::SessionCreated(ginfo(
            1,
            "main",
            Some("acl-financiero"),
        )));
        st.focus(sid(1));
        st.sync_attachments();
        let pane = |st: &mut State| st.view_model(Instant::now()).panes[0].clone();
        assert_eq!(pane(&mut st).title, "acl-financiero › main");
        assert_eq!(pane(&mut st).program_title, None);

        st.apply(snapshot(1, 1, "\x1b]2;Saludo y conversación\x07"));
        let p = pane(&mut st);
        assert_eq!(p.title, "acl-financiero › main");
        assert_eq!(p.program_title.as_deref(), Some("Saludo y conversación"));

        // A title that only repeats the session name, or is blank, adds nothing.
        st.apply(output(1, 2, "\x1b]2;main\x07"));
        assert_eq!(pane(&mut st).program_title, None);
        st.apply(output(1, 3, "\x1b]2;  \x07"));
        assert_eq!(pane(&mut st).program_title, None);
    }

    fn group_state(sessions: Vec<SessionInfo>) -> State {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(sessions));
        st
    }

    fn two_projects() -> State {
        group_state(vec![
            ginfo(1, "a1", Some("a")),
            ginfo(2, "a2", Some("a")),
            ginfo(3, "b1", Some("b")),
            ginfo(4, "b2", Some("b")),
            ginfo(5, "b3", Some("b")),
        ])
    }

    fn created(st: &mut State, info: SessionInfo) {
        st.apply(HostMsg::SessionCreated(info));
    }

    /// A custom layout of `ids` side by side for the active project.
    fn make_custom(st: &mut State, ids: &[u64]) {
        let leaves: Vec<_> = ids.iter().map(|i| Node::Leaf(sid(*i))).collect();
        st.set_custom_tree(
            layout::normalize(Node::Split {
                axis: layout::Axis::Row,
                weights: vec![1.0; leaves.len()],
                children: leaves,
            })
            .unwrap(),
        );
    }

    #[test]
    fn visible_only_holds_the_active_projects_tabs() {
        let mut st = two_projects();
        assert_eq!(st.visible(), vec![sid(1), sid(2)]);
        assert!(st.focus(sid(4)));
        assert_eq!(st.visible(), vec![sid(3), sid(4), sid(5)]);
    }

    #[test]
    fn each_project_keeps_its_own_preset() {
        let mut st = two_projects();
        st.set_preset(Preset::Columns);
        st.focus(sid(3));
        assert_eq!(st.layouts.get("a").map(|l| l.preset), Some(Preset::Columns));
        st.set_preset(Preset::Focus);
        assert_eq!(st.visible(), vec![sid(3)]);
        st.focus(sid(1));
        assert_eq!(
            st.view_model(Instant::now()).tab_bar.unwrap().preset,
            Preset::Columns
        );
        st.focus(sid(5));
        assert_eq!(st.visible(), vec![sid(5)]);
    }

    #[test]
    fn a_preset_with_more_tabs_than_the_cap_keeps_the_focused_one() {
        let mut st = with_sessions(8);
        st.set_preset(Preset::Columns);
        assert_eq!(st.visible().len(), MAX_PANES);
        st.focus(sid(8));
        let v = st.visible();
        assert_eq!(v.len(), MAX_PANES);
        assert!(v.contains(&sid(8)));
    }

    #[test]
    fn cycle_preset_resets_a_custom_layout() {
        let mut st = with_sessions(3);
        st.set_preset(Preset::Grid);
        make_custom(&mut st, &[1, 3]);
        assert_eq!(st.visible(), vec![sid(1), sid(3)]);
        st.cycle_preset();
        let l = st.layouts.get("").unwrap();
        assert_eq!(
            (l.preset, l.custom, l.root.clone()),
            (Preset::Focus, false, None)
        );
        assert_eq!(st.visible(), vec![sid(1)]);
    }

    #[test]
    fn focusing_a_hidden_tab_replaces_the_focused_pane() {
        let mut st = with_sessions(4);
        st.set_preset(Preset::Grid);
        make_custom(&mut st, &[1, 2]);
        assert!(st.focus(sid(2)));
        assert!(st.focus(sid(4)));
        assert_eq!(st.visible(), vec![sid(1), sid(4)]);
        let vm = st.view_model(Instant::now());
        let hidden: Vec<_> = vm
            .tab_bar
            .unwrap()
            .tabs
            .iter()
            .filter(|t| t.hidden)
            .map(|t| t.id)
            .collect();
        assert_eq!(hidden, vec![sid(2), sid(3)]);
    }

    #[test]
    fn a_new_tab_here_lands_below_its_source() {
        let mut st = with_sessions(2);
        make_custom(&mut st, &[1, 2]);
        st.focus(sid(1));
        st.new_session_spec("linux", "sh", None, Some("n"), None, None);
        created(&mut st, info(3, "n"));
        assert_eq!(st.focused, Some(sid(3)));
        assert_eq!(st.visible(), vec![sid(1), sid(3), sid(2)]);
        let Some(Node::Split { axis, children, .. }) = st.current_tree() else {
            panic!("a split")
        };
        assert_eq!(axis, layout::Axis::Row);
        assert!(matches!(
            &children[0],
            Node::Split {
                axis: layout::Axis::Column,
                ..
            }
        ));
        assert_eq!(st.pending_place, None);
    }

    #[test]
    fn a_sub_agent_lands_below_its_parent_and_other_tabs_stay_hidden() {
        let mut st = group_state(vec![ginfo(1, "p", Some("g")), ginfo(2, "q", Some("g"))]);
        st.set_preset(Preset::Grid);
        make_custom(&mut st, &[1, 2]);
        created(&mut st, child(3, "sub", "g", 2));
        assert_eq!(st.visible(), vec![sid(1), sid(2), sid(3)]);
        created(&mut st, ginfo(4, "other", Some("g")));
        assert_eq!(st.visible(), vec![sid(1), sid(2), sid(3)]);
        assert!(st.project_tabs("g").contains(&sid(4)));
    }

    /// `portal-main` (1) alone, and `terminal-session` (2) with `api` (3) and `web` (4).
    fn two_trees() -> State {
        let mut st = group_state(vec![
            ginfo(1, "portal-main", Some("g")),
            ginfo(2, "terminal-session", Some("g")),
            child(3, "api", "g", 2),
            child(4, "web", "g", 2),
        ]);
        st.set_preset(Preset::MainStack);
        st
    }

    #[test]
    fn main_stack_shows_the_focused_tree_with_its_root_as_the_main_pane() {
        let mut st = two_trees();
        for focused in [2, 3, 4] {
            st.focus(sid(focused));
            assert_eq!(st.visible(), [2, 3, 4].map(sid), "focus on {focused}");
            let Some(Node::Split { children, .. }) = st.current_tree() else {
                panic!("main and stack")
            };
            assert_eq!(children[0], Node::Leaf(sid(2)));
        }
    }

    #[test]
    fn main_stack_shows_a_root_without_children_alone() {
        let mut st = two_trees();
        st.focus(sid(4));
        st.focus(sid(1));
        assert_eq!(st.current_tree(), Some(Node::Leaf(sid(1))));
    }

    #[test]
    fn main_stack_counts_grandchildren_and_moves_with_the_focus() {
        let mut st = two_trees();
        created(&mut st, child(5, "api-tests", "g", 3));
        st.focus(sid(1));
        assert_eq!(st.visible(), vec![sid(1)]);
        st.focus(sid(5));
        assert_eq!(st.visible(), [2, 3, 5, 4].map(sid));
    }

    #[test]
    fn main_stack_children_of_a_closed_root_are_trees_of_their_own() {
        let mut st = two_trees();
        st.focus(sid(3));
        st.apply(HostMsg::SessionRemoved { session: sid(2) });
        st.focus(sid(3));
        assert_eq!(st.current_tree(), Some(Node::Leaf(sid(3))));
    }

    #[test]
    fn main_stack_keeps_the_focused_tab_when_the_tree_has_more_than_six() {
        let mut sessions = vec![ginfo(1, "other", Some("g")), ginfo(2, "root", Some("g"))];
        sessions.extend((3..=9).map(|i| child(i, &format!("c{i}"), "g", 2)));
        let mut st = group_state(sessions);
        st.set_preset(Preset::MainStack);
        st.focus(sid(9));
        let shown = st.visible();
        assert_eq!(shown.len(), MAX_PANES);
        assert_eq!(shown[0], sid(2));
        assert!(shown.contains(&sid(9)) && !shown.contains(&sid(1)));
    }

    #[test]
    fn other_presets_still_show_every_tree() {
        let mut st = two_trees();
        st.focus(sid(3));
        for preset in [Preset::Columns, Preset::Grid] {
            st.set_preset(preset);
            assert_eq!(st.visible(), [1, 2, 3, 4].map(sid), "{preset:?}");
        }
    }

    fn custom_layout(st: &State) -> bool {
        st.layouts.values().any(|l| l.custom)
    }

    #[test]
    fn a_split_opens_the_new_tab_on_the_chosen_side_and_makes_the_layout_custom() {
        for (side, order, nested) in [
            (Side::Left, [3, 1, 2], false),
            (Side::Right, [1, 3, 2], false),
            (Side::Up, [3, 1, 2], true),
            (Side::Down, [1, 3, 2], true),
        ] {
            let mut st = with_sessions(2);
            st.set_preset(Preset::Columns);
            assert!(!custom_layout(&st));
            st.focus(sid(1));
            st.new_session_spec("linux", "sh", None, Some("n"), None, None);
            st.split_pending(side);
            assert!(custom_layout(&st), "{side:?}");
            created(&mut st, info(3, "n"));
            assert_eq!(st.focused, Some(sid(3)));
            assert_eq!(st.visible(), order.map(sid).to_vec(), "{side:?}");
            let Some(Node::Split { children, .. }) = st.current_tree() else {
                panic!("a split")
            };
            let column = |n: &Node| {
                matches!(
                    n,
                    Node::Split {
                        axis: layout::Axis::Column,
                        ..
                    }
                )
            };
            assert_eq!(column(&children[0]), nested, "{side:?}");
        }
    }

    #[test]
    fn a_split_without_a_pending_session_changes_nothing() {
        let mut st = with_sessions(2);
        st.set_preset(Preset::Columns);
        st.split_pending(Side::Left);
        assert!(!custom_layout(&st));
    }

    #[test]
    fn docking_on_an_edge_moves_the_pane_and_the_centre_swaps_two() {
        let mut st = with_sessions(4);
        st.set_preset(Preset::Grid);
        assert!(st.dock(sid(4), sid(1), DropZone::Edge(Side::Left)));
        assert!(custom_layout(&st));
        assert_eq!(st.visible(), vec![sid(4), sid(1), sid(2), sid(3)]);
        assert_eq!(st.focused, Some(sid(4)));
        assert!(st.dock(sid(2), sid(3), DropZone::Centre));
        assert_eq!(st.visible(), vec![sid(4), sid(1), sid(3), sid(2)]);
        assert_eq!(st.focused, Some(sid(2)));
    }

    #[test]
    fn a_hidden_tab_dropped_on_an_edge_joins_the_layout() {
        let mut st = with_sessions(3);
        make_custom(&mut st, &[1, 2]);
        assert!(st.dock(sid(3), sid(1), DropZone::Edge(Side::Right)));
        assert_eq!(st.visible(), vec![sid(1), sid(3), sid(2)]);
        assert_eq!(st.focused, Some(sid(3)));
    }

    #[test]
    fn a_hidden_tab_dropped_on_the_centre_takes_the_place() {
        let mut st = with_sessions(3);
        make_custom(&mut st, &[1, 2]);
        assert!(st.dock(sid(3), sid(2), DropZone::Centre));
        assert_eq!(st.visible(), vec![sid(1), sid(3)]);
    }

    #[test]
    fn docking_refuses_what_would_break_the_layout_limits() {
        let mut st = with_sessions(7);
        st.set_preset(Preset::Columns);
        assert_eq!(st.visible().len(), MAX_PANES);
        assert!(!st.dock(sid(7), sid(1), DropZone::Edge(Side::Left)));
        assert!(!custom_layout(&st));
        assert!(!st.dock(sid(1), sid(1), DropZone::Centre));
        assert!(!st.dock(sid(1), sid(99), DropZone::Centre));

        let mut small = with_sessions(3);
        make_custom(&mut small, &[1, 2]);
        let area = Rect {
            x: 0.0,
            y: 0.0,
            w: 200.0,
            h: 100.0,
        };
        small.set_layout_area(area, 8.0, (90.0, 50.0));
        assert!(!small.dock(sid(3), sid(1), DropZone::Edge(Side::Right)));
        assert_eq!(small.visible(), vec![sid(1), sid(2)]);
        assert!(small.dock(sid(3), sid(1), DropZone::Centre));
    }

    #[test]
    fn saved_layouts_are_restored_with_the_first_session_list() {
        use crate::layout_store::SavedNode;
        let leaf = |id, name: &str| SavedNode::Leaf {
            id,
            name: name.into(),
        };
        let custom = SavedLayout {
            preset: Preset::Grid,
            custom: true,
            root: Some(SavedNode::Split {
                axis: layout::Axis::Row,
                weights: vec![0.7, 0.3],
                children: vec![leaf(40, "p"), leaf(41, "q")],
            }),
            order: Vec::new(),
        };
        let mut file = SavedFile::default();
        file.projects.insert("g".into(), custom.clone());
        file.projects.insert("later".into(), custom.clone());
        let mut st = State::new();
        st.set_saved_layouts(file);
        assert_eq!(st.layouts_snapshot().projects.len(), 2);

        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "q", Some("g")),
            ginfo(2, "p", Some("g")),
            ginfo(3, "z", Some("g")),
        ]));
        let l = st.layouts.get("g").unwrap();
        assert!(l.custom);
        assert_eq!(
            layout::leaves(l.root.as_ref().unwrap()),
            vec![sid(2), sid(1)]
        );
        assert_eq!(st.layouts_changed(), 0);

        let snap = st.layouts_snapshot();
        assert!(snap.projects["g"].custom);
        assert_eq!(snap.projects["later"], custom);

        let mut again = State::new();
        again.apply(HostMsg::Sessions(vec![ginfo(1, "q", Some("g"))]));
        again.set_saved_layouts(snap);
        again.apply(HostMsg::Sessions(vec![ginfo(1, "q", Some("g"))]));
        assert!(again.layouts.contains_key("g"));
    }

    #[test]
    fn every_layout_change_moves_the_counter() {
        let mut st = with_sessions(3);
        let n0 = st.layouts_changed();
        st.set_preset(Preset::Columns);
        let n1 = st.layouts_changed();
        assert!(n1 > n0);
        st.cycle_preset();
        let n2 = st.layouts_changed();
        assert!(n2 > n1);
        st.set_custom_tree(Node::Leaf(sid(1)));
        let n3 = st.layouts_changed();
        assert!(n3 > n2);
        st.apply(HostMsg::SessionRemoved { session: sid(3) });
        assert!(st.layouts_changed() > n3);
    }

    #[test]
    fn removing_a_session_removes_its_leaf_and_an_empty_tree_goes_back_to_the_preset() {
        let mut st = with_sessions(3);
        st.set_preset(Preset::Grid);
        make_custom(&mut st, &[1, 2]);
        st.apply(HostMsg::SessionRemoved { session: sid(2) });
        assert_eq!(st.visible(), vec![sid(1)]);
        assert!(st.layouts.get("").unwrap().custom);
        st.apply(HostMsg::SessionRemoved { session: sid(1) });
        let l = st.layouts.get("").unwrap();
        assert!(!l.custom && l.root.is_none());
        assert_eq!(st.visible(), vec![sid(3)]);
    }

    #[test]
    fn the_tab_bar_marks_hidden_and_focused_tabs() {
        let mut st = group_state(vec![
            ginfo(1, "a", Some("g")),
            child(2, "sub", "g", 1),
            ginfo(3, "c", Some("g")),
        ]);
        assert!(st.view_model(Instant::now()).tab_bar.is_some());
        st.set_preset(Preset::Focus);
        st.focus(sid(3));
        let bar = st.view_model(Instant::now()).tab_bar.unwrap();
        assert_eq!((bar.project.as_str(), bar.monogram.as_str()), ("g", "G"));
        assert!(bar.color.is_some() && !bar.custom);
        let rows: Vec<_> = bar
            .tabs
            .iter()
            .map(|t| (t.id, t.depth, t.hidden, t.focused))
            .collect();
        assert_eq!(
            rows,
            vec![
                (sid(1), 0, true, false),
                (sid(2), 1, true, false),
                (sid(3), 0, false, true),
            ]
        );
        let ungrouped = with_sessions(1).view_model(Instant::now()).tab_bar.unwrap();
        assert!(ungrouped.project.is_empty() && ungrouped.color.is_none());
        assert!(State::new().view_model(Instant::now()).tab_bar.is_none());
    }

    #[test]
    fn a_preset_drops_panes_that_do_not_fit_the_area() {
        let mut st = with_sessions(4);
        st.set_preset(Preset::Columns);
        let area = Rect {
            x: 0.0,
            y: 0.0,
            w: 320.0,
            h: 400.0,
        };
        st.set_layout_area(area, 4.0, (100.0, 50.0));
        assert_eq!(st.visible().len(), 3);
    }

    #[test]
    fn changing_focus_detaches_the_old_and_attaches_the_new() {
        let mut st = with_sessions(2);
        st.sync_attachments();
        st.apply(snapshot(1, 1, "a"));
        assert!(st.focus(sid(2)));
        let out = st.sync_attachments();
        assert_eq!(
            out,
            vec![
                ClientMsg::Attach {
                    session: sid(2),
                    from_seq: None
                },
                ClientMsg::Detach { session: sid(1) },
            ]
        );
        let s1 = &st.sessions[&sid(1)];
        assert!(s1.engine.is_none() && s1.last_seq.is_none() && !s1.attached);
        assert_eq!(st.take_forgotten(), vec![1]);
    }

    #[test]
    fn removing_the_focused_session_moves_the_focus() {
        let mut st = with_sessions(3);
        st.focus(sid(2));
        st.apply(HostMsg::SessionRemoved { session: sid(2) });
        assert_eq!(st.focused, Some(sid(3)));
        st.apply(HostMsg::SessionRemoved { session: sid(3) });
        assert_eq!(st.focused, Some(sid(1)));
        st.apply(HostMsg::SessionRemoved { session: sid(1) });
        assert_eq!(st.focused, None);
        assert!(st.visible().is_empty());
    }

    fn three_and_two() -> State {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "a1", Some("a")),
            ginfo(2, "a2", Some("a")),
            ginfo(3, "a3", Some("a")),
            ginfo(4, "b1", Some("b")),
            ginfo(5, "b2", Some("b")),
        ]));
        st
    }

    #[test]
    fn closing_the_focused_tab_stays_in_its_project() {
        let mut st = three_and_two();
        st.focus(sid(2));
        st.apply(HostMsg::SessionRemoved { session: sid(2) });
        assert_eq!(st.focused, Some(sid(3)));
        st.apply(HostMsg::SessionRemoved { session: sid(3) });
        assert_eq!(st.focused, Some(sid(1)));
        st.apply(HostMsg::SessionRemoved { session: sid(1) });
        assert_eq!(st.focused, Some(sid(4)));
    }

    #[test]
    fn the_next_tab_follows_the_sidebar_order_not_the_ids() {
        let mut st = three_and_two();
        st.focus(sid(3));
        st.move_tab(sid(3), Some(sid(1)));
        st.apply(HostMsg::SessionRemoved { session: sid(3) });
        assert_eq!(st.focused, Some(sid(1)));
    }

    #[test]
    fn closing_a_focused_parent_focuses_its_child() {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "p", Some("a")),
            ginfo(2, "other", Some("b")),
            ginfo(3, "tab", Some("a")),
            child(4, "sub", "a", 1),
        ]));
        st.focus(sid(1));
        st.apply(HostMsg::SessionRemoved { session: sid(1) });
        assert_eq!(st.focused, Some(sid(4)));
    }

    #[test]
    fn ungrouped_sessions_keep_the_focus_among_themselves() {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            info(1, "s1"),
            ginfo(2, "g", Some("a")),
            info(3, "s3"),
            ginfo(4, "g2", Some("a")),
        ]));
        st.focus(sid(1));
        st.apply(HostMsg::SessionRemoved { session: sid(1) });
        assert_eq!(st.focused, Some(sid(3)));
    }

    #[test]
    fn closing_an_unfocused_tab_keeps_the_focus() {
        let mut st = three_and_two();
        st.focus(sid(2));
        st.apply(HostMsg::SessionRemoved { session: sid(3) });
        st.apply(HostMsg::SessionRemoved { session: sid(4) });
        assert_eq!(st.focused, Some(sid(2)));
    }

    #[test]
    fn a_session_list_without_the_focused_tab_stays_in_its_project() {
        let mut st = three_and_two();
        st.focus(sid(2));
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "a1", Some("a")),
            ginfo(4, "b1", Some("b")),
            ginfo(5, "b2", Some("b")),
        ]));
        assert_eq!(st.focused, Some(sid(1)));
    }

    #[test]
    fn created_session_takes_focus_only_when_asked_for() {
        let mut st = with_sessions(1);
        st.apply(HostMsg::SessionCreated(info(2, "other")));
        assert_eq!(st.focused, Some(sid(1)));
        let spec = st.new_session_spec("linux", "/bin/zsh", None, None, None, None);
        assert_eq!(spec.name, "shell-1");
        assert_eq!(spec.program, "/bin/zsh");
        assert_eq!(
            spec.size,
            Size {
                cols: 120,
                rows: 32
            }
        );
        st.apply(HostMsg::SessionCreated(info(3, "shell-1")));
        assert_eq!(st.focused, Some(sid(3)));
        assert_eq!(
            st.new_session_spec("linux", "sh", None, None, None, None)
                .name,
            "shell-2"
        );
    }

    #[test]
    fn resize_visible_resizes_engine_and_host_once() {
        let mut st = with_sessions(2);
        st.sync_attachments();
        st.apply(snapshot(1, 1, "a"));
        let big = Size {
            cols: 100,
            rows: 30,
        };
        let out = st.resize_visible(&[(sid(1), big), (sid(2), big)]);
        assert_eq!(
            out,
            vec![ClientMsg::Resize {
                session: sid(1),
                size: big
            }]
        );
        let e = st.sessions[&sid(1)].engine.as_ref().unwrap();
        assert_eq!(e.size(), (100, 30));
        assert!(st.resize_visible(&[(sid(1), big)]).is_empty());
    }

    #[test]
    fn frozen_resizes_are_only_recorded_and_the_next_pass_sends_the_changed_panes() {
        let mut st = with_sessions(2);
        st.set_preset(Preset::Columns);
        st.sync_attachments();
        st.apply(snapshot(1, 1, "a"));
        let wide = Size {
            cols: 100,
            rows: 30,
        };
        let narrow = Size { cols: 60, rows: 30 };
        assert_eq!(
            st.resize_visible(&[(sid(1), wide), (sid(2), wide)]).len(),
            2
        );

        st.set_resize_frozen(true);
        assert!(
            st.resize_visible(&[(sid(1), narrow), (sid(2), wide)])
                .is_empty()
        );
        let e = st.sessions[&sid(1)].engine.as_ref().unwrap();
        assert_eq!(e.size(), (100, 30));

        st.set_resize_frozen(false);
        assert!(st.resize_visible(&[]).is_empty());
        let out = st.resize_visible(&[(sid(1), narrow), (sid(2), wide)]);
        assert_eq!(
            out,
            vec![ClientMsg::Resize {
                session: sid(1),
                size: narrow
            }]
        );
        let e = st.sessions[&sid(1)].engine.as_ref().unwrap();
        assert_eq!(e.size(), (60, 30));
    }

    #[test]
    fn snapshot_is_resized_to_the_layout_size() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        let want = Size { cols: 90, rows: 20 };
        st.resize_visible(&[(sid(1), want)]);
        st.apply(snapshot(1, 1, "a"));
        let e = st.sessions[&sid(1)].engine.as_ref().unwrap();
        assert_eq!(e.size(), (90, 20));
    }

    #[test]
    fn cpu_percent_from_two_samples() {
        let mut st = with_sessions(1);
        let t0 = Instant::now();
        let m = |cpu_ms| {
            HostMsg::Metrics(Metrics {
                scope: MetricsScope::Session(sid(1)),
                cpu_ms,
                rss_bytes: 4096,
                io_read_bytes: None,
                io_write_bytes: None,
                procs: 1,
            })
        };
        st.apply_at(m(1000), t0);
        assert_eq!(st.sessions[&sid(1)].cpu_pct, None);
        st.apply_at(m(1500), t0 + Duration::from_secs(1));
        let pct = st.sessions[&sid(1)].cpu_pct.unwrap();
        assert!((pct - 50.0).abs() < 0.01, "{pct}");
        assert_eq!(st.sessions[&sid(1)].rss, Some(4096));
    }

    fn agent(id: u64, session: u64, state: AgentState) -> AgentInfo {
        AgentInfo {
            id: AgentId(id),
            session: sid(session),
            kind: AgentKind("claude".into()),
            pid: 1,
            parent: None,
            state,
            confidence: Confidence::High,
        }
    }

    fn item(id: u64, session: u64, ts_ms: u64) -> AttentionItem {
        AttentionItem {
            id: AttentionId(id),
            kind: AttentionKind::WaitingForInput,
            session: sid(session),
            agent: None,
            text: "needs you".into(),
            ts_ms,
        }
    }

    #[test]
    fn view_model_rows_dots_and_attention_order() {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "api", Some("ws")),
            info(2, "plain"),
            ginfo(3, "web", Some("ws")),
        ]));
        st.set_preset(Preset::Focus);
        st.apply(HostMsg::Agents(vec![agent(1, 1, AgentState::Idle)]));
        st.apply(HostMsg::AgentState {
            agent: AgentId(1),
            state: AgentState::WaitingForInput,
            confidence: Confidence::High,
        });
        st.apply(HostMsg::Attention(item(7, 3, 2000)));
        st.apply(HostMsg::Attention(item(8, 1, 1000)));
        st.sync_attachments();
        let vm = st.view_model(Instant::now());

        let rows: Vec<_> = vm
            .sessions
            .iter()
            .map(|r| (r.group.as_str(), r.name.as_str(), r.id.0))
            .collect();
        assert_eq!(
            rows,
            vec![("ws", "api", 1), ("ws", "web", 3), ("", "plain", 2)]
        );
        let api = vm.sessions.iter().find(|r| r.id == sid(1)).unwrap();
        assert_eq!(api.dot, Dot::Waiting);
        assert_eq!(api.agent.as_deref(), Some("claude"));
        assert_eq!(api.status, "Waiting");
        assert!(api.focused && api.visible);
        assert_eq!(api.attention, 1);
        let plain = vm.sessions.iter().find(|r| r.id == sid(2)).unwrap();
        assert_eq!(plain.dot, Dot::Shell);
        assert!(plain.agent.is_none());

        let order: Vec<_> = vm.attention.iter().map(|a| a.id.0).collect();
        assert_eq!(order, vec![8, 7]);
        assert_eq!(vm.panes.len(), 1);
        assert_eq!(vm.panes[0].session, sid(1));
        assert_eq!(vm.panes[0].title, "ws › api");
        assert_eq!(vm.panes[0].status, "Waiting");
        assert_eq!(vm.panes[0].agent.as_deref(), Some("claude"));
        assert_eq!(vm.panes[0].kind_label, "native");
        assert!(vm.panes[0].grid.is_none());
        assert_eq!(st.oldest_attention(), Some(AttentionId(8)));
    }

    #[test]
    fn ended_sessions_get_the_ended_dot_and_status() {
        let mut st = with_sessions(1);
        st.apply(HostMsg::SessionState {
            session: sid(1),
            state: SessionState::Exited(Some(2)),
        });
        let vm = st.view_model(Instant::now());
        assert_eq!(vm.sessions[0].dot, Dot::Ended);
        assert_eq!(vm.panes[0].status, "Exited 2");
        assert_eq!(vm.sessions[0].status, "Exited 2");
    }

    #[test]
    fn grid_arc_is_cached_until_the_engine_changes() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        st.apply(snapshot(1, 1, "a"));
        let now = Instant::now();
        let g1 = st.view_model(now).panes[0].grid.clone().unwrap();
        let g2 = st.view_model(now).panes[0].grid.clone().unwrap();
        assert!(Arc::ptr_eq(&g1, &g2));
        st.apply(output(1, 2, "b"));
        let g3 = st.view_model(now).panes[0].grid.clone().unwrap();
        assert!(!Arc::ptr_eq(&g1, &g3));
        assert_eq!(g3.row_text(0), "ab");
    }

    #[test]
    fn errors_show_a_banner_that_expires() {
        let mut st = State::new();
        let t0 = Instant::now();
        st.apply_at(
            HostMsg::Error {
                code: ErrorCode::BadRequest,
                message: "nope".into(),
            },
            t0,
        );
        assert_eq!(st.view_model(t0).banner.as_deref(), Some("nope"));
        assert_eq!(st.view_model(t0 + Duration::from_secs(6)).banner, None);
    }

    #[test]
    fn sidebar_scroll_clamps_and_reports_changes() {
        let mut st = with_sessions(5);
        assert!(!st.scroll_sidebar(1), "already at the top");
        assert!(st.scroll_sidebar(-2));
        assert_eq!(st.view_model(Instant::now()).sidebar_scroll, 2);
        assert!(st.scroll_sidebar(-100));
        assert_eq!(st.view_model(Instant::now()).sidebar_scroll, 4);
        assert!(!st.scroll_sidebar(-1), "already at the last row");
        assert!(st.scroll_sidebar(1));
        assert_eq!(st.view_model(Instant::now()).sidebar_scroll, 3);
        assert!(st.scroll_sidebar(100));
        assert_eq!(st.view_model(Instant::now()).sidebar_scroll, 0);
    }

    #[test]
    fn attention_scroll_clamps_and_follows_the_list() {
        let mut st = with_sessions(3);
        assert!(!st.scroll_attention(-1), "empty list");
        for i in 1..=4 {
            st.apply(HostMsg::Attention(item(i, 1, i * 1000)));
        }
        assert!(st.scroll_attention(-100));
        assert_eq!(st.view_model(Instant::now()).attention_scroll, 3);
        assert!(!st.scroll_attention(-1));
        // The list shrinks below the offset.
        st.apply(HostMsg::AttentionResolved { id: AttentionId(3) });
        st.apply(HostMsg::AttentionResolved { id: AttentionId(4) });
        let vm = st.view_model(Instant::now());
        assert_eq!(vm.attention.len(), 2);
        assert_eq!(vm.attention_scroll, 1);
    }

    #[test]
    fn sidebar_offset_follows_sessions_that_disappear() {
        let mut st = with_sessions(5);
        st.scroll_sidebar(-4);
        st.apply(HostMsg::SessionRemoved { session: sid(5) });
        st.apply(HostMsg::SessionRemoved { session: sid(4) });
        assert_eq!(st.view_model(Instant::now()).sidebar_scroll, 2);
    }

    #[test]
    fn focusing_a_session_above_the_offset_scrolls_it_into_view() {
        let mut st = with_sessions(6);
        st.scroll_sidebar(-4);
        assert!(st.focus(sid(2)));
        assert_eq!(st.view_model(Instant::now()).sidebar_scroll, 1);
        // Focusing one below the offset leaves it alone.
        assert!(st.focus(sid(6)));
        assert_eq!(st.view_model(Instant::now()).sidebar_scroll, 1);
    }

    #[test]
    fn focus_next_wraps_and_toggles_work() {
        let mut st = with_sessions(3);
        st.focus_next(-1);
        assert_eq!(st.focused, Some(sid(3)));
        st.focus_next(1);
        assert_eq!(st.focused, Some(sid(1)));
        // Main + stack: three roots without children, so the focused one alone (ADR-0022).
        st.cycle_preset();
        assert_eq!(st.visible(), vec![sid(1)]);
        st.cycle_preset();
        assert_eq!(st.visible().len(), 3);
        st.toggle_right_panel();
        assert!(!st.show_right_panel);
        assert_eq!(
            st.close_focused(),
            Some(ClientMsg::Kill { session: sid(1) })
        );
    }

    #[test]
    fn focus_next_stays_inside_the_focused_workspace() {
        let mut st = with_sessions(5);
        for (id, g) in [(1, "api"), (2, "web"), (3, "api"), (4, "web")] {
            st.sessions.get_mut(&sid(id)).unwrap().info.group = Some(g.into());
        }
        assert_eq!(st.focused, Some(sid(1)));
        st.focus_next(1);
        assert_eq!(st.focused, Some(sid(3)));
        st.focus_next(1);
        assert_eq!(st.focused, Some(sid(1)));
        st.focus_next(-1);
        assert_eq!(st.focused, Some(sid(3)));
        // The only ungrouped session has nowhere to go.
        assert!(st.focus(sid(5)));
        st.focus_next(1);
        assert_eq!(st.focused, Some(sid(5)));
    }

    fn set_state(st: &mut State, id: u64, state: SessionState) {
        st.apply(HostMsg::SessionState {
            session: sid(id),
            state,
        });
    }

    #[test]
    fn pane_note_says_what_happened_to_the_session() {
        let rm = "Ctrl+Shift+W removes it";
        let cases = [
            (SessionState::Booting, "Attaching…".to_string()),
            (SessionState::Running, "Attaching…".to_string()),
            (
                SessionState::Exited(Some(3)),
                format!("Session ended (exit code 3) · {rm}"),
            ),
            (SessionState::Exited(None), format!("Session ended · {rm}")),
            (SessionState::Killed, format!("Session killed · {rm}")),
            (
                SessionState::Lost,
                format!(
                    "Session lost (WSL stopped or the host restarted); its screen is gone · {rm}"
                ),
            ),
        ];
        for (state, note) in cases {
            let mut st = with_sessions(1);
            set_state(&mut st, 1, state);
            let vm = st.view_model(Instant::now());
            assert_eq!(vm.panes[0].note, note, "{state:?}");
        }
    }

    #[test]
    fn typing_into_a_finished_session_explains_why_nothing_happens() {
        let rm = "Ctrl+Shift+W removes it";
        let cases = [
            (SessionState::Running, None),
            (
                SessionState::Exited(Some(0)),
                Some(format!("Session ended (exit code 0) · {rm}")),
            ),
            (SessionState::Killed, Some(format!("Session killed · {rm}"))),
            (
                SessionState::Lost,
                Some(format!(
                    "Session lost (WSL stopped or the host restarted); the host log says why · {rm}"
                )),
            ),
        ];
        for (state, note) in cases {
            let mut st = with_sessions(1);
            set_state(&mut st, 1, state);
            assert_eq!(st.focused_ended_note(), note, "{state:?}");
        }
        assert_eq!(State::new().focused_ended_note(), None);
    }

    #[test]
    fn close_focused_kills_running_and_forgets_finished() {
        let cases = [
            (SessionState::Booting, true),
            (SessionState::Running, true),
            (SessionState::Exited(Some(0)), false),
            (SessionState::Exited(None), false),
            (SessionState::Killed, false),
            (SessionState::Lost, false),
        ];
        for (state, active) in cases {
            let mut st = with_sessions(1);
            set_state(&mut st, 1, state);
            assert_eq!(st.focused_is_active(), active, "{state:?}");
            let want = if active {
                ClientMsg::Kill { session: sid(1) }
            } else {
                ClientMsg::Forget { session: sid(1) }
            };
            assert_eq!(st.close_focused(), Some(want), "{state:?}");
        }
    }

    #[test]
    fn close_focused_is_none_without_focus() {
        let st = State::new();
        assert!(!st.focused_is_active());
        assert_eq!(st.close_focused(), None);
    }

    #[test]
    fn new_sessions_take_the_lowest_free_shell_name() {
        let mut st = State::new();
        assert_eq!(
            st.new_session_spec("linux", "sh", None, None, None, None)
                .name,
            "shell-1"
        );
        st.apply(HostMsg::SessionCreated(info(1, "shell-1")));
        assert_eq!(
            st.new_session_spec("linux", "sh", None, None, None, None)
                .name,
            "shell-2"
        );
        st.apply(HostMsg::SessionCreated(info(2, "shell-2")));
        st.apply(HostMsg::SessionRemoved { session: sid(1) });
        assert_eq!(
            st.new_session_spec("linux", "sh", None, None, None, None)
                .name,
            "shell-1"
        );
        assert_eq!(st.pending_focus, Some((None, "shell-1".to_owned())));
    }

    #[test]
    fn workspace_session_names_do_not_block_plain_shell_names() {
        let mut st = State::new();
        st.apply(HostMsg::SessionCreated(ginfo(1, "shell-1", Some("ws"))));
        assert_eq!(
            st.new_session_spec("linux", "sh", None, None, None, None)
                .name,
            "shell-1"
        );
    }

    #[test]
    fn new_session_names_are_free_within_their_group() {
        let mut st = State::new();
        st.apply(HostMsg::SessionCreated(info(1, "shell-1")));
        st.apply(HostMsg::SessionCreated(ginfo(2, "api", Some("b"))));
        let spec = st.new_session_spec("linux", "sh", None, None, Some("a"), None);
        assert_eq!(
            (spec.name.as_str(), spec.group.as_deref()),
            ("shell-1", Some("a"))
        );
        let spec = st.new_session_spec("linux", "sh", None, Some("api"), Some("a"), None);
        assert_eq!(spec.name, "api");
        let spec = st.new_session_spec("linux", "sh", None, Some("api"), Some("b"), None);
        assert_eq!(spec.name, "api-2");
        assert_eq!(
            st.pending_focus,
            Some((Some("b".to_owned()), "api-2".to_owned()))
        );
    }

    #[test]
    fn pending_focus_needs_the_same_group() {
        let mut st = State::new();
        st.apply(HostMsg::SessionCreated(info(1, "other")));
        st.new_session_spec("linux", "sh", None, None, Some("a"), None);
        st.apply(HostMsg::SessionCreated(info(2, "shell-1")));
        assert_eq!(st.focused, Some(sid(1)));
        st.apply(HostMsg::SessionCreated(ginfo(3, "shell-1", Some("b"))));
        assert_eq!(st.focused, Some(sid(1)));
        st.apply(HostMsg::SessionCreated(ginfo(4, "shell-1", Some("a"))));
        assert_eq!(st.focused, Some(sid(4)));
        assert_eq!(st.pending_focus, None);
    }

    #[test]
    fn a_new_native_session_starts_in_the_user_home() {
        let mut st = State::new();
        let spec = st.new_session_spec(
            "windows",
            "powershell",
            None,
            None,
            None,
            Some(r"C:\Users\dev"),
        );
        assert_eq!(spec.kind, SessionKind::Native);
        assert_eq!(spec.cwd.as_deref(), Some(r"C:\Users\dev"));
        // Without a home there is nothing better than what the app inherited.
        assert_eq!(
            st.new_session_spec("windows", "powershell", None, None, None, None)
                .cwd,
            None
        );
        assert_eq!(
            st.new_session_spec("windows", "powershell", None, None, None, Some(""))
                .cwd,
            None
        );
        // A WSL session starts in the guest's own home, not in a Windows path.
        let wsl = st.new_session_spec("linux", "wsl", None, None, None, Some(r"C:\Users\dev"));
        assert!(matches!(wsl.kind, SessionKind::Wsl { .. }));
        assert_eq!(wsl.cwd, None);
        // A blank folder is the same as none.
        let blank = st.new_session_spec(
            "windows",
            "powershell",
            Some("  "),
            None,
            None,
            Some("C:\\h"),
        );
        assert_eq!(blank.cwd.as_deref(), Some("C:\\h"));
    }

    #[test]
    fn a_wanted_name_gets_a_numeric_suffix_when_taken() {
        let mut st = State::new();
        let name = |st: &mut State| {
            st.new_session_spec("linux", "sh", None, Some("api"), None, None)
                .name
        };
        assert_eq!(name(&mut st), "api");
        st.apply(HostMsg::SessionCreated(info(1, "api")));
        assert_eq!(name(&mut st), "api-2");
        st.apply(HostMsg::SessionCreated(info(2, "api-2")));
        assert_eq!(name(&mut st), "api-3");
        assert_eq!(st.pending_focus, Some((None, "api-3".to_owned())));
    }

    #[test]
    fn native_folders_expand_the_home_and_join_relative_paths() {
        let mut st = State::new();
        let home = Some(r"C:\Users\dev");
        let mut cwd = |c: &str| {
            st.new_session_spec("windows", "powershell", Some(c), None, None, home)
                .cwd
        };
        assert_eq!(cwd("~").as_deref(), Some(r"C:\Users\dev"));
        assert_eq!(cwd("~/code").as_deref(), Some(r"C:\Users\dev\code"));
        assert_eq!(cwd(r"~\code").as_deref(), Some(r"C:\Users\dev\code"));
        assert_eq!(cwd(r"code\api").as_deref(), Some(r"C:\Users\dev\code\api"));
        assert_eq!(cwd(r"D:\work").as_deref(), Some(r"D:\work"));
        let unix = st.new_session_spec("linux", "sh", Some("~/x"), None, None, Some("/home/u"));
        assert_eq!(unix.cwd.as_deref(), Some("/home/u/x"));
        // Without a home the folder is used as typed.
        let bare = st.new_session_spec("linux", "sh", Some("~/x"), None, None, None);
        assert_eq!(bare.cwd.as_deref(), Some("~/x"));
    }

    #[test]
    fn wsl_folders_convert_windows_paths_and_anchor_relative_ones_at_home() {
        let mut st = State::new();
        let mut cwd = |c: &str| {
            st.new_session_spec("windows", "wsl", Some(c), None, None, Some(r"C:\Users\dev"))
                .cwd
        };
        assert_eq!(
            cwd(r"C:\Users\dev\code").as_deref(),
            Some("/mnt/c/Users/dev/code")
        );
        assert_eq!(cwd("code/api").as_deref(), Some("~/code/api"));
        assert_eq!(cwd("~/code").as_deref(), Some("~/code"));
        assert_eq!(cwd("/srv/app").as_deref(), Some("/srv/app"));
    }

    #[test]
    fn open_attention_focuses_and_acks() {
        let mut st = with_sessions(2);
        st.apply(HostMsg::Attention(item(4, 2, 10)));
        let out = st.open_attention(AttentionId(4));
        assert_eq!(st.focused, Some(sid(2)));
        assert_eq!(out, vec![ClientMsg::AckAttention { id: AttentionId(4) }]);
    }

    #[test]
    fn focused_text_and_age_labels() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        st.apply(snapshot(1, 1, "one\r\ntwo"));
        assert_eq!(st.focused_text().as_deref(), Some("one\ntwo"));
        assert_eq!(age_label(12_000), "12s");
        assert_eq!(age_label(180_000), "3m");
        assert_eq!(age_label(3_700_000), "1h");
    }

    #[test]
    fn disconnect_clears_attachment_flags() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        st.on_disconnected("gone".into());
        assert!(!st.sessions[&sid(1)].attached);
        assert_eq!(
            st.sync_attachments(),
            vec![ClientMsg::Attach {
                session: sid(1),
                from_seq: None
            }]
        );
    }
    fn selected_state() -> State {
        let mut st = with_sessions(1);
        st.sync_attachments();
        st.apply(snapshot(1, 1, "hello world"));
        st
    }

    #[test]
    fn selection_changes_cell_backgrounds_in_the_pane_snapshot() {
        let mut st = selected_state();
        let now = Instant::now();
        let plain = st.view_model(now).panes[0].grid.clone().unwrap();
        st.selection_press(sid(1), 6, 0, 1);
        assert!(st.selection.is_none(), "a plain press selects nothing yet");
        assert!(!st.selection_drag(6, 0), "no movement, no selection");
        assert!(st.selection_drag(10, 0));
        st.selection_release();
        let g = st.view_model(now).panes[0].grid.clone().unwrap();
        let sel_bg = Theme::menel().selection;
        assert_eq!(g.cells[5].bg, plain.cells[5].bg);
        for c in 6..=10 {
            assert_eq!(g.cells[c].bg, sel_bg, "col {c}");
            assert_eq!(g.cells[c].ch, plain.cells[c].ch);
        }
        assert_eq!(g.cells[11].bg, plain.cells[11].bg);
        assert_eq!(st.selected_text().as_deref(), Some("world"));
        // The cached grid itself is untouched.
        st.clear_selection();
        let again = st.view_model(now).panes[0].grid.clone().unwrap();
        assert_eq!(again.cells[6].bg, plain.cells[6].bg);
    }

    #[test]
    fn double_and_triple_click_select_word_and_line() {
        let mut st = selected_state();
        st.selection_press(sid(1), 2, 0, 2);
        assert_eq!(st.selected_text().as_deref(), Some("hello"));
        st.selection_press(sid(1), 2, 0, 3);
        assert_eq!(st.selected_text().as_deref(), Some("hello world"));
        // A plain press clears it.
        st.selection_press(sid(1), 2, 0, 1);
        assert_eq!(st.selected_text(), None);
    }

    #[test]
    fn output_focus_change_and_typing_clear_the_selection() {
        let mut st = selected_state();
        st.selection_press(sid(1), 0, 0, 2);
        assert!(st.selection.is_some());
        st.apply(output(1, 2, "!"));
        assert!(st.selection.is_none());

        let mut st = with_sessions(2);
        st.sync_attachments();
        st.apply(snapshot(1, 1, "abc"));
        st.selection_press(sid(1), 0, 0, 3);
        assert!(st.focus(sid(2)));
        assert!(st.selection.is_none());

        let mut st = selected_state();
        st.selection_press(sid(1), 0, 0, 3);
        st.clear_selection();
        assert!(st.selection.is_none());
    }

    #[test]
    fn output_keeps_a_selection_made_while_scrolled() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        let mut text = String::new();
        for i in 0..60 {
            text.push_str(&format!("line{i}\r\n"));
        }
        st.apply(snapshot(1, 1, &text));
        st.scroll_session(sid(1), 5);
        let _ = st.view_model(Instant::now());
        st.selection_press(sid(1), 0, 0, 3);
        assert!(st.selection.is_some());
        st.apply(output(1, 2, "x"));
        assert!(st.selection.is_some());
    }

    #[test]
    fn copy_covers_scrollback_and_ignores_the_view_offset() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        let mut text = String::new();
        for i in 0..60 {
            text.push_str(&format!("line{i:02}\r\n"));
        }
        st.apply(snapshot(1, 1, &text));
        // 24 rows: the cursor sits on line 23 (blank), "line59" on line 22, "line37" on line 0.
        st.scroll_session(sid(1), 30);
        let _ = st.view_model(Instant::now());
        // From a scrollback line (-3 = "line34") to a screen line (1 = "line38").
        st.selection = Some(Selection {
            session: sid(1),
            anchor: (0, -3),
            head: (5, 1),
        });
        let all = "line34\nline35\nline36\nline37\nline38";
        assert_eq!(st.selected_text().as_deref(), Some(all));
        st.scroll_session(sid(1), -30);
        let _ = st.view_model(Instant::now());
        assert_eq!(st.selected_text().as_deref(), Some(all));
    }

    #[test]
    fn workspace_sets_the_title_and_focuses_its_first_session() {
        let mut st = State::new();
        st.set_workspace("demo".into(), Some("api".into()));
        assert_eq!(st.view_model(Instant::now()).title, "demo");
        st.apply(HostMsg::Sessions(vec![
            info(1, "other"),
            ginfo(2, "web", Some("demo")),
        ]));
        assert_eq!(st.focused, Some(sid(1)));
        // The spawned first session arrives and takes the focus once.
        st.apply(HostMsg::SessionCreated(ginfo(3, "api", Some("demo"))));
        assert_eq!(st.focused, Some(sid(3)));
        st.focus(sid(1));
        st.apply(HostMsg::SessionCreated(ginfo(4, "api", Some("demo"))));
        assert_eq!(st.focused, Some(sid(1)));
    }

    #[test]
    fn workspace_focuses_an_existing_live_session() {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            info(1, "other"),
            info(2, "api"),
            ginfo(3, "api", Some("demo")),
        ]));
        st.set_workspace("demo".into(), Some("api".into()));
        assert_eq!(st.focused, Some(sid(3)));
    }

    #[test]
    fn session_renamed_updates_the_name() {
        let mut st = with_sessions(2);
        st.apply(HostMsg::SessionRenamed {
            session: sid(2),
            name: "build".into(),
        });
        assert_eq!(st.sessions[&sid(2)].info.name, "build");
        st.apply(HostMsg::SessionRenamed {
            session: sid(9),
            name: "ghost".into(),
        });
        assert_eq!(st.sessions.len(), 2);
    }

    #[test]
    fn session_updated_replaces_the_stored_info() {
        let mut st = with_sessions(2);
        let mut updated = st.sessions[&sid(2)].info.clone();
        updated.group = Some("demo".into());
        updated.declared = true;
        st.apply(HostMsg::SessionUpdated(updated));
        assert_eq!(st.sessions[&sid(2)].info.group.as_deref(), Some("demo"));
        assert!(st.sessions[&sid(2)].info.declared);
        st.apply(HostMsg::SessionUpdated(info(7, "new")));
        assert_eq!(st.sessions.len(), 3);
    }

    #[test]
    fn rename_focused_checks_before_asking_the_host() {
        let mut st = State::new();
        assert_eq!(
            st.rename_focused("x"),
            Err("No session to rename".to_string())
        );
        st.apply(HostMsg::Sessions(vec![
            info(1, "s1"),
            info(2, "s2"),
            {
                let mut i = ginfo(3, "api", Some("demo"));
                i.declared = true;
                i
            },
            ginfo(4, "s1", Some("demo")),
        ]));
        assert_eq!(
            st.rename_focused(" fresh "),
            Ok(Some(ClientMsg::Rename {
                session: sid(1),
                name: "fresh".into()
            }))
        );
        assert_eq!(st.rename_focused("s1"), Ok(None));
        assert_eq!(st.rename_focused(" s1 "), Ok(None));
        assert_eq!(
            st.rename_focused("s2"),
            Err("Name already in use".to_string())
        );
        assert!(st.rename_focused("a/b").is_err());
        assert!(st.rename_focused("  ").is_err());
        st.focus(sid(3));
        assert_eq!(
            st.rename_focused("x"),
            Err("Workspace sessions keep the name from menel.toml".to_string())
        );
        // Names only clash within a group.
        st.focus(sid(4));
        assert_eq!(
            st.rename_focused("s2"),
            Ok(Some(ClientMsg::Rename {
                session: sid(4),
                name: "s2".into()
            }))
        );
    }

    fn counter(st: &mut State) -> String {
        st.view_model(Instant::now())
            .search
            .expect("search")
            .counter
    }

    #[test]
    fn search_needs_an_engine_to_open() {
        let mut st = with_sessions(1);
        assert!(!st.toggle_search());
        assert!(!st.search_open());
        st.sync_attachments();
        st.apply(snapshot(1, 1, "x"));
        assert!(st.toggle_search());
        assert!(st.search_open());
        assert!(!st.toggle_search());
        assert!(!st.search_open());
    }

    #[test]
    fn search_finds_and_paints_matches() {
        let mut st = selected_state();
        st.apply(output(1, 2, "\r\nhello again"));
        assert!(st.toggle_search());
        st.search_insert("hello");
        assert_eq!(counter(&mut st), "2/2");
        let vm = st.view_model(Instant::now());
        let g = vm.panes[0].grid.clone().unwrap();
        let cols = usize::from(g.cols);
        assert_eq!(g.cells[0].bg, search::MATCH_BG);
        assert_eq!(g.cells[4].bg, search::MATCH_BG);
        assert_ne!(g.cells[5].bg, search::MATCH_BG);
        assert_eq!(g.cells[cols].bg, search::CURRENT_BG);
        st.search_key(&Key::Up, Mods::default());
        let g = st.view_model(Instant::now()).panes[0].grid.clone().unwrap();
        assert_eq!(g.cells[0].bg, search::CURRENT_BG);
        assert_eq!(g.cells[cols].bg, search::MATCH_BG);
        st.search_key(&Key::Escape, Mods::default());
        assert!(!st.search_open());
        assert!(st.view_model(Instant::now()).search.is_none());
    }

    #[test]
    fn new_output_makes_the_next_frame_search_again() {
        let mut st = selected_state();
        st.toggle_search();
        st.search_insert("hello");
        assert_eq!(counter(&mut st), "1/1");
        st.apply(output(1, 2, "\r\nhello"));
        assert_eq!(counter(&mut st), "1/2");
        assert_eq!(counter(&mut st), "1/2");
    }

    #[test]
    fn search_closes_when_the_focus_moves() {
        let mut st = with_sessions(2);
        st.sync_attachments();
        st.apply(snapshot(1, 1, "hello"));
        assert!(st.toggle_search());
        st.focus(sid(2));
        assert!(!st.search_open());
    }

    #[test]
    fn search_closes_when_its_session_loses_the_engine() {
        let mut st = selected_state();
        assert!(st.toggle_search());
        // A gap in the sequence drops the engine.
        st.apply(output(1, 5, "x"));
        assert!(!st.search_open());
    }

    #[test]
    fn a_match_in_the_scrollback_scrolls_the_view() {
        let mut st = with_sessions(1);
        st.sync_attachments();
        let mut vt = String::from("needle\r\n");
        for i in 0..40 {
            vt.push_str(&format!("line {i}\r\n"));
        }
        st.apply(snapshot(1, 1, &vt));
        assert_eq!(st.session_display_offset(sid(1)), 0);
        st.toggle_search();
        st.search_insert("needle");
        assert_eq!(counter(&mut st), "1/1");
        assert!(st.session_display_offset(sid(1)) > 0);
    }

    fn attached(n: u64) -> State {
        let mut st = with_sessions(n);
        st.sync_attachments();
        st
    }

    fn rings(st: &mut State, id: u64, at: Instant) {
        st.apply_at(HostMsg::Bell { session: sid(id) }, at);
    }

    #[test]
    fn bell_on_the_visible_focused_session_flashes_without_a_mark() {
        let mut st = attached(2);
        let at = Instant::now();
        rings(&mut st, 1, at);
        let vm = st.view_model(at);
        assert!(vm.panes[0].flash);
        assert!(vm.sessions.iter().all(|s| !s.bell));
    }

    #[test]
    fn bell_on_a_background_session_marks_without_a_flash() {
        let mut st = attached(2);
        let at = Instant::now();
        rings(&mut st, 2, at);
        let vm = st.view_model(at);
        assert!(vm.panes.iter().all(|p| !p.flash));
        assert!(!vm.sessions[0].bell);
        assert!(vm.sessions[1].bell);
        assert_eq!(st.flash_deadline(at), None);
        // Focusing it clears the mark, whatever gave it the focus.
        st.focus(sid(2));
        let vm = st.view_model(at);
        assert!(vm.sessions.iter().all(|s| !s.bell));
        assert!(!st.sessions[&sid(2)].bell);
    }

    #[test]
    fn bell_on_a_visible_unfocused_pane_flashes_and_marks() {
        let mut st = attached(2);
        st.set_preset(Preset::Grid);
        let at = Instant::now();
        rings(&mut st, 2, at);
        let vm = st.view_model(at);
        assert!(vm.panes[1].flash);
        assert!(vm.sessions[1].bell);
    }

    #[test]
    fn bell_of_an_unknown_session_is_ignored() {
        let mut st = attached(1);
        let at = Instant::now();
        rings(&mut st, 9, at);
        assert!(!st.needs_tick(at));
    }

    #[test]
    fn flash_ends_after_bell_flash_and_keeps_the_tick_alive_until_then() {
        let mut st = attached(1);
        let at = Instant::now();
        assert!(!st.needs_tick(at));
        rings(&mut st, 1, at);
        let before = at + BELL_FLASH - Duration::from_millis(1);
        assert!(st.needs_tick(before));
        assert!(st.view_model(before).panes[0].flash);
        let end = at + BELL_FLASH;
        assert!(!st.needs_tick(end));
        assert!(!st.view_model(end).panes[0].flash);
    }

    #[test]
    fn flash_deadline_is_the_earliest_flash_still_on_screen() {
        let mut st = attached(2);
        st.set_preset(Preset::Grid);
        let at = Instant::now();
        assert_eq!(st.flash_deadline(at), None);
        rings(&mut st, 2, at + Duration::from_millis(50));
        rings(&mut st, 1, at);
        assert_eq!(st.flash_deadline(at), Some(at + BELL_FLASH));
        let later = at + BELL_FLASH;
        assert_eq!(
            st.flash_deadline(later),
            Some(at + Duration::from_millis(50) + BELL_FLASH)
        );
        assert_eq!(st.flash_deadline(at + Duration::from_secs(1)), None);
    }

    const OSC52: &str = "\x1b]52;c;aG9sYQ==\x07";

    #[test]
    fn osc52_in_output_is_taken_once() {
        let mut st = attached(1);
        st.apply(snapshot(1, 1, "x"));
        st.apply(output(1, 2, OSC52));
        assert_eq!(st.take_clipboard(), vec![(sid(1), "hola".to_string())]);
        assert!(st.take_clipboard().is_empty());
    }

    #[test]
    fn osc52_inside_a_snapshot_is_not_kept() {
        let mut st = attached(1);
        st.apply(snapshot(1, 1, OSC52));
        assert!(st.take_clipboard().is_empty());
    }

    const URL: &str = "https://example.com";

    fn link_state() -> State {
        let mut st = attached(1);
        // The URL is on absolute line 0; the newlines leave it on row 0.
        st.apply(snapshot(1, 1, &format!("{URL}\r\n\r\n\r\n")));
        st
    }

    #[test]
    fn link_at_honours_the_display_offset() {
        let mut st = attached(1);
        // 30 line feeds on a 24-row screen push the URL 7 lines into the scrollback (line -7).
        st.apply(snapshot(1, 1, &format!("{URL}{}", "\n".repeat(30))));
        assert!(st.link_at(sid(1), 3, 0).is_none());
        st.scroll_session(sid(1), 7);
        assert_eq!(st.session_display_offset(sid(1)), 7);
        assert_eq!(st.link_at(sid(1), 3, 0).map(|l| l.uri), Some(URL.into()));
        assert_eq!(st.link_at(sid(1), 3, 1), None);
        assert_eq!(st.link_at(sid(1), 3, 7), None);
    }

    #[test]
    fn link_at_without_an_engine_is_none() {
        let st = attached(1);
        assert!(st.link_at(sid(1), 0, 0).is_none());
        assert!(st.link_at(sid(7), 0, 0).is_none());
    }

    fn a_link() -> Link {
        Link {
            uri: URL.into(),
            start: (0, 0),
            end: (18, 0),
        }
    }

    #[test]
    fn set_hover_link_reports_changes_and_paints_the_link() {
        let mut st = link_state();
        assert!(!st.set_hover_link(None));
        assert!(st.set_hover_link(Some((sid(1), a_link()))));
        assert!(!st.set_hover_link(Some((sid(1), a_link()))));
        let vm = st.view_model(Instant::now());
        let grid = vm.panes[0].grid.as_ref().expect("grid");
        assert_eq!(grid.cells[0].fg, links::LINK_FG);
        assert!(grid.cells[0].flags.has(menel_core::CellFlags::UNDERLINE));
        assert!(st.set_hover_link(None));
    }

    #[test]
    fn hovered_link_is_dropped_by_output_and_by_scrolling() {
        let mut st = link_state();
        st.set_hover_link(Some((sid(1), a_link())));
        st.apply(output(1, 2, "x"));
        assert!(st.hover_link.is_none());

        st.set_hover_link(Some((sid(1), a_link())));
        st.scroll_focused(1);
        assert!(st.hover_link.is_none());

        st.set_hover_link(Some((sid(1), a_link())));
        st.scroll_session(sid(1), 1);
        assert!(st.hover_link.is_none());

        st.set_hover_link(Some((sid(1), a_link())));
        st.scroll_focused_to_bottom();
        assert!(st.hover_link.is_none());
    }

    #[test]
    fn hovered_link_is_dropped_when_its_session_goes() {
        let mut st = link_state();
        st.set_hover_link(Some((sid(1), a_link())));
        st.apply(HostMsg::SessionRemoved { session: sid(1) });
        assert!(st.hover_link.is_none());
    }

    fn metrics(session: u64, cpu_ms: u64) -> HostMsg {
        HostMsg::Metrics(Metrics {
            scope: MetricsScope::Session(sid(session)),
            cpu_ms,
            rss_bytes: 1 << 20,
            io_read_bytes: None,
            io_write_bytes: None,
            procs: 1,
        })
    }

    #[test]
    fn status_labels_cover_agents_shell_and_ended_sessions() {
        let mut st = with_sessions(5);
        st.apply(HostMsg::Agents(vec![agent(1, 1, AgentState::Working)]));
        for (id, state) in [
            (3, SessionState::Exited(None)),
            (4, SessionState::Killed),
            (5, SessionState::Lost),
        ] {
            st.apply(HostMsg::SessionState {
                session: sid(id),
                state,
            });
        }
        let vm = st.view_model(Instant::now());
        let status = |id: u64| {
            let r = vm.sessions.iter().find(|r| r.id == sid(id)).unwrap();
            (r.status.as_str(), r.dot)
        };
        assert_eq!(status(1), ("Working", Dot::Working));
        assert_eq!(status(2), ("Shell", Dot::Shell));
        assert_eq!(status(3), ("Exited", Dot::Ended));
        assert_eq!(status(4), ("Killed", Dot::Ended));
        assert_eq!(status(5), ("Lost", Dot::Ended));

        let states = [
            (AgentState::Starting, "Starting"),
            (AgentState::Working, "Working"),
            (AgentState::WaitingForInput, "Waiting"),
            (AgentState::Idle, "Idle"),
            (AgentState::Done, "Done"),
            (AgentState::Failed, "Failed"),
        ];
        for (state, label) in states {
            assert_eq!(agent_status(state), label);
        }
        assert_eq!(session_status(SessionState::Exited(Some(0))), "Exited 0");
    }

    #[test]
    fn agent_is_the_kind_only_and_nested_agents_do_not_count() {
        let mut st = with_sessions(1);
        let mut child = agent(2, 1, AgentState::Failed);
        child.parent = Some(AgentId(1));
        st.apply(HostMsg::Agents(vec![agent(1, 1, AgentState::Idle), child]));
        let vm = st.view_model(Instant::now());
        assert_eq!(vm.sessions[0].agent.as_deref(), Some("claude"));
        assert_eq!(vm.sessions[0].status, "Idle");
        assert_eq!(vm.panes[0].agent.as_deref(), Some("claude"));
    }

    #[test]
    fn cpu_history_is_capped_and_ordered_oldest_first() {
        let mut st = with_sessions(1);
        let t0 = Instant::now();
        st.apply_at(metrics(1, 0), t0);
        for i in 1..=(CPU_HISTORY as u64 + 6) {
            st.apply_at(metrics(1, i * 100 * i), t0 + Duration::from_secs(i));
        }
        let vm = st.view_model(Instant::now());
        let h = &vm.sessions[0].cpu_history;
        assert_eq!(h.len(), CPU_HISTORY);
        assert!(h.windows(2).all(|w| w[0] < w[1]), "{h:?}");
        assert_eq!(h.last().copied(), vm.sessions[0].cpu_pct);
    }

    #[test]
    fn cpu_share_divides_by_the_core_count() {
        let mut st = with_sessions(1);
        st.cores = 4;
        let t0 = Instant::now();
        st.apply_at(metrics(1, 0), t0);
        st.apply_at(metrics(1, 2000), t0 + Duration::from_secs(1));
        let vm = st.view_model(Instant::now());
        assert!((vm.resources[0].cpu_pct - 200.0).abs() < 0.01);
        assert!((vm.resources[0].cpu_share - 0.5).abs() < 1e-4);
        assert!((vm.total.cpu_share - 0.5).abs() < 1e-4);
        st.cores = 0;
        assert!(st.cpu_share(100.0).is_finite());
    }

    #[test]
    fn overhead_needs_two_samples_then_reports_the_delta() {
        let mut st = State::new();
        st.cores = 2;
        assert!(st.view_model(Instant::now()).overhead.is_none());
        let t0 = Instant::now();
        st.set_overhead(1000, 50 << 20, t0);
        assert!(st.view_model(Instant::now()).overhead.is_none());
        st.set_overhead(1100, 70 << 20, t0 + Duration::from_secs(2));
        let o = st.view_model(Instant::now()).overhead.unwrap();
        assert_eq!(o.label, "MENEL");
        assert!((o.cpu_pct - 5.0).abs() < 0.01, "{}", o.cpu_pct);
        assert!((o.cpu_share - 0.025).abs() < 1e-4);
        assert_eq!(o.rss_bytes, 70 << 20);
    }

    #[test]
    fn hello_records_the_host_pid() {
        let mut st = State::new();
        assert_eq!(st.host_pid(), None);
        st.apply(HostMsg::Hello {
            version: 1,
            host_pid: 4242,
            features: vec![],
        });
        assert_eq!(st.host_pid(), Some(4242));
    }

    #[test]
    fn title_is_empty_without_a_workspace() {
        let mut st = State::new();
        assert_eq!(st.view_model(Instant::now()).title, "");
    }

    fn order(st: &State) -> Vec<(u64, u8)> {
        st.sidebar_order()
            .into_iter()
            .map(|(id, d)| (id.0, d))
            .collect()
    }

    #[test]
    fn sidebar_order_sorts_projects_and_nests_children() {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            info(1, "loose"),
            ginfo(2, "b-tab", Some("beta")),
            ginfo(3, "a-tab", Some("alpha")),
            child(4, "sub", "alpha", 3),
            ginfo(5, "a-tab2", Some("alpha")),
            child(6, "subsub", "alpha", 4),
            child(7, "deep", "alpha", 6),
            child(8, "sub2", "alpha", 3),
        ]));
        assert_eq!(
            order(&st),
            [
                (3, 0),
                (4, 1),
                (6, 2),
                (7, 2),
                (8, 1),
                (5, 0),
                (2, 0),
                (1, 0)
            ]
        );
        let ids: Vec<u64> = st.ordered_ids().into_iter().map(|i| i.0).collect();
        assert_eq!(ids, [3, 4, 6, 7, 8, 5, 2, 1]);
    }

    fn tab_state() -> State {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "a", Some("g")),
            ginfo(2, "b", Some("g")),
            ginfo(3, "c", Some("g")),
            child(4, "sub", "g", 1),
            ginfo(5, "other", Some("h")),
        ]));
        st.focus(sid(1));
        st
    }

    fn tabs_of(st: &State, project: &str) -> Vec<u64> {
        st.project_tabs(project).into_iter().map(|i| i.0).collect()
    }

    #[test]
    fn move_tab_puts_a_tab_before_another_or_last() {
        let mut st = tab_state();
        assert_eq!(tabs_of(&st, "g"), [1, 4, 2, 3]);
        st.move_tab(sid(3), Some(sid(1)));
        assert_eq!(tabs_of(&st, "g"), [3, 1, 4, 2]);
        st.move_tab(sid(3), None);
        assert_eq!(tabs_of(&st, "g"), [1, 4, 2, 3]);
        st.move_tab(sid(1), None);
        assert_eq!(tabs_of(&st, "g"), [2, 3, 1, 4]);
        st.move_tab(sid(1), Some(sid(3)));
        assert_eq!(tabs_of(&st, "g"), [2, 1, 4, 3]);
    }

    #[test]
    fn a_sub_agent_moves_with_its_parent_and_a_child_target_means_its_parent() {
        let mut st = tab_state();
        st.move_tab(sid(4), Some(sid(2)));
        assert_eq!(tabs_of(&st, "g"), [1, 4, 2, 3]);
        st.move_tab(sid(3), Some(sid(4)));
        assert_eq!(tabs_of(&st, "g"), [3, 1, 4, 2]);
        assert_eq!(st.top_level_of(sid(4)), Some(sid(1)));
        assert_eq!(st.top_level_of(sid(2)), Some(sid(2)));
        assert_eq!(st.top_level_of(sid(99)), None);
    }

    #[test]
    fn move_tab_ignores_no_ops_and_other_projects() {
        let mut st = tab_state();
        let n = st.layouts_changed();
        st.move_tab(sid(1), Some(sid(2)));
        st.move_tab(sid(3), None);
        st.move_tab(sid(5), None);
        st.move_tab(sid(1), Some(sid(5)));
        st.move_tab(sid(99), None);
        assert_eq!(st.layouts_changed(), n);
        assert_eq!(tabs_of(&st, "g"), [1, 4, 2, 3]);
        assert_eq!(tabs_of(&st, "h"), [5]);
        st.move_tab(sid(3), Some(sid(1)));
        assert!(st.layouts_changed() > n);
    }

    #[test]
    fn the_sidebar_the_tab_bar_and_the_presets_follow_the_tab_order() {
        let mut st = tab_state();
        st.set_preset(Preset::Columns);
        st.move_tab(sid(3), Some(sid(1)));
        let ids: Vec<u64> = st.ordered_ids().into_iter().map(|i| i.0).collect();
        assert_eq!(ids, [3, 1, 4, 2, 5]);
        let bar: Vec<u64> = st
            .view_model(Instant::now())
            .tab_bar
            .unwrap()
            .tabs
            .iter()
            .map(|t| t.id.0)
            .collect();
        assert_eq!(bar, [3, 1, 4, 2]);
        let leaves: Vec<u64> = st.visible().into_iter().map(|i| i.0).collect();
        assert_eq!(leaves, [3, 1, 4, 2]);
    }

    #[test]
    fn a_removed_session_leaves_the_tab_order() {
        let mut st = tab_state();
        st.move_tab(sid(3), Some(sid(1)));
        st.apply(HostMsg::SessionRemoved { session: sid(3) });
        assert_eq!(tabs_of(&st, "g"), [1, 4, 2]);
        let saved = st.layouts_snapshot();
        assert!(saved.projects["g"].order.iter().all(|t| t.id != 3));
    }

    #[test]
    fn the_tab_order_survives_a_restart_by_name() {
        let mut st = tab_state();
        st.move_tab(sid(3), Some(sid(1)));
        let snap = st.layouts_snapshot();
        let mut again = State::new();
        again.set_saved_layouts(snap);
        again.apply(HostMsg::Sessions(vec![
            ginfo(11, "a", Some("g")),
            ginfo(12, "b", Some("g")),
            ginfo(13, "c", Some("g")),
        ]));
        assert_eq!(tabs_of(&again, "g"), [13, 11, 12]);
    }

    #[test]
    fn a_parent_from_another_group_or_unknown_is_top_level() {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "p", Some("a")),
            child(2, "x", "b", 1),
            child(3, "y", "b", 99),
        ]));
        assert_eq!(order(&st), [(1, 0), (2, 0), (3, 0)]);
        let vm = st.view_model(Instant::now());
        assert!(vm.sessions.iter().all(|r| r.parent.is_none()));
    }

    #[test]
    fn removing_a_parent_makes_its_children_top_level() {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "p", Some("a")),
            child(2, "c", "a", 1),
        ]));
        assert_eq!(order(&st), [(1, 0), (2, 1)]);
        st.apply(HostMsg::SessionRemoved { session: sid(1) });
        assert_eq!(st.sessions[&sid(2)].info.parent, None);
        assert_eq!(order(&st), [(2, 0)]);
    }

    #[test]
    fn project_color_uses_the_oldest_explicit_colour() {
        let mut st = State::new();
        let mut a = ginfo(1, "a", Some("p"));
        let mut b = ginfo(2, "b", Some("p"));
        let mut c = ginfo(3, "c", Some("p"));
        b.color = Some(ProjectColor::Lime);
        c.color = Some(ProjectColor::Orchid);
        st.apply(HostMsg::Sessions(vec![a.clone(), c, b]));
        assert_eq!(st.project_color("p"), ProjectColor::Lime);
        a.color = Some(ProjectColor::Lilac);
        st.apply(HostMsg::SessionCreated(a));
        assert_eq!(st.project_color("p"), ProjectColor::Lilac);
        assert_eq!(st.project_color("q"), ProjectColor::for_group("q"));
    }

    #[test]
    fn toggling_a_project_collapses_it_without_moving_the_focus() {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "a", Some("p")),
            ginfo(2, "b", Some("q")),
            info(3, "loose"),
        ]));
        st.focus(sid(1));
        st.toggle_group("p");
        let vm = st.view_model(Instant::now());
        let names: Vec<_> = vm
            .projects
            .iter()
            .map(|p| (p.name.as_str(), p.collapsed))
            .collect();
        assert_eq!(names, [("p", true), ("q", false), ("", false)]);
        assert_eq!(vm.sessions.len(), 3);
        assert_eq!(st.focused, Some(sid(1)));
        st.toggle_group("p");
        assert!(
            st.view_model(Instant::now())
                .projects
                .iter()
                .all(|p| !p.collapsed)
        );
    }

    #[test]
    fn project_views_summarise_their_tabs() {
        let mut st = State::new();
        let mut done = ginfo(2, "b", Some("acl-fin"));
        done.state = SessionState::Exited(Some(0));
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "a", Some("acl-fin")),
            done,
            info(3, "loose"),
        ]));
        st.focus(sid(1));
        let vm = st.view_model(Instant::now());
        let p = &vm.projects[0];
        assert_eq!((p.name.as_str(), p.monogram.as_str()), ("acl-fin", "AF"));
        assert_eq!(p.color, Some(ProjectColor::for_group("acl-fin")));
        assert_eq!((p.tabs, p.active), (2, true));
        let last = &vm.projects[1];
        assert_eq!(
            (last.name.as_str(), last.color, last.tabs, last.active),
            ("", None, 1, false)
        );
        assert_eq!(
            vm.panes[0].project.as_ref().map(|(g, _)| g.as_str()),
            Some("acl-fin")
        );
        assert_eq!(vm.sessions[0].group, "acl-fin");
    }

    #[test]
    fn project_summary_counts_by_status_in_order() {
        let mut st = State::new();
        st.apply(HostMsg::Sessions(vec![
            ginfo(1, "a", Some("p")),
            ginfo(2, "b", Some("p")),
            ginfo(3, "c", Some("p")),
        ]));
        for (id, state) in [
            (1, AgentState::WaitingForInput),
            (2, AgentState::Working),
            (3, AgentState::WaitingForInput),
        ] {
            st.agents.insert(AgentId(id), agent(id, id, state));
        }
        let vm = st.view_model(Instant::now());
        assert_eq!(
            vm.projects[0].summary,
            [(Dot::Working, 1), (Dot::Waiting, 2)]
        );
    }

    fn git_info(branch: Option<&str>, changed: u32, ahead: u32, behind: u32) -> GitInfo {
        GitInfo {
            root: "/src/api".into(),
            branch: branch.map(str::to_owned),
            head: "a1b2c3d".into(),
            upstream: None,
            ahead,
            behind,
            changed,
            linked: false,
        }
    }

    fn with_git(mut st: State) -> State {
        st.set_git_enabled(true);
        st
    }

    fn asked(out: &[ClientMsg]) -> Vec<u64> {
        out.iter()
            .map(|m| match m {
                ClientMsg::GitStatus { session } => session.0,
                other => panic!("not a git request: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn git_is_asked_for_the_visible_panes_and_each_projects_first_tab() {
        let mut st = with_git(two_projects());
        let out = st.git_requests(Instant::now(), true);
        // Project `a` is shown (1, 2); `b` contributes its first tab, 3, for the sidebar.
        assert_eq!(asked(&out), [1, 2, 3]);
    }

    #[test]
    fn git_is_asked_once_until_the_poll_interval_passes() {
        let mut st = with_git(with_sessions(1));
        let t0 = Instant::now();
        assert_eq!(asked(&st.git_requests(t0, true)), [1]);
        assert!(
            st.git_requests(t0 + Duration::from_secs(4), true)
                .is_empty()
        );
        assert_eq!(
            asked(&st.git_requests(t0 + Duration::from_secs(5), true)),
            [1]
        );
        assert!(
            st.git_requests(t0 + Duration::from_secs(9), true)
                .is_empty()
        );
    }

    #[test]
    fn a_new_folder_is_asked_at_once() {
        let mut st = with_git(with_sessions(1));
        let t0 = Instant::now();
        st.git_requests(t0, true);
        st.apply(HostMsg::SessionCwd {
            session: sid(1),
            cwd: "/src/other".into(),
        });
        assert_eq!(
            asked(&st.git_requests(t0 + Duration::from_secs(1), true)),
            [1]
        );
    }

    #[test]
    fn an_unfocused_window_asks_only_what_was_never_asked() {
        let mut st = with_git(with_sessions(2));
        let t0 = Instant::now();
        assert_eq!(asked(&st.git_requests(t0, false)), [1]);
        let later = t0 + Duration::from_secs(60);
        assert!(st.git_requests(later, false).is_empty());
        assert_eq!(st.git_deadline(false), None);
        assert!(st.git_deadline(true).is_some());
        st.git_refresh_all();
        assert_eq!(asked(&st.git_requests(later, true)), [1]);
    }

    #[test]
    fn git_is_never_asked_without_the_feature() {
        let mut st = with_sessions(1);
        assert!(st.git_requests(Instant::now(), true).is_empty());
        st.apply(HostMsg::Hello {
            version: 4,
            host_pid: 1,
            features: vec![],
        });
        assert!(st.git_requests(Instant::now(), true).is_empty());
        assert_eq!(st.git_deadline(true), None);
    }

    #[test]
    fn finished_sessions_are_not_asked() {
        let mut st = with_git(with_sessions(2));
        st.set_preset(Preset::Columns);
        set_state(&mut st, 1, SessionState::Exited(Some(0)));
        set_state(&mut st, 2, SessionState::Lost);
        assert!(st.git_requests(Instant::now(), true).is_empty());
        assert_eq!(st.git_deadline(true), None);
    }

    #[test]
    fn the_deadline_is_the_next_poll() {
        let mut st = with_git(with_sessions(1));
        assert_eq!(st.git_deadline(true), None);
        let t0 = Instant::now();
        st.git_requests(t0, true);
        assert_eq!(st.git_deadline(true), Some(t0 + GIT_POLL));
    }

    #[test]
    fn the_answer_builds_the_chip_of_the_pane_and_the_sidebar_block() {
        let mut st = with_git(group_state(vec![
            ginfo(1, "a", Some("p")),
            ginfo(2, "b", Some("p")),
        ]));
        assert_eq!(st.view_model(Instant::now()).panes[0].git, None);
        let status = |session, info| HostMsg::GitStatus { session, info };
        st.apply(status(sid(1), Some(git_info(Some("develop"), 3, 1, 2))));
        let vm = st.view_model(Instant::now());
        let chip = GitChip {
            label: "develop".into(),
            changed: 3,
            ahead: 1,
            behind: 2,
        };
        assert_eq!(vm.panes[0].git.as_ref(), Some(&chip));
        assert_eq!(vm.projects[0].branch.as_ref(), Some(&chip));
        assert_eq!(vm.panes[1].git, None);

        st.apply(status(sid(1), Some(git_info(None, 0, 0, 0))));
        let vm = st.view_model(Instant::now());
        assert_eq!(
            vm.panes[0].git.as_ref().map(|g| g.label.as_str()),
            Some("a1b2c3d")
        );

        st.apply(status(sid(1), None));
        assert_eq!(st.view_model(Instant::now()).panes[0].git, None);
    }

    #[test]
    fn the_sidebar_shows_the_first_top_level_tab_and_never_the_ungrouped_block() {
        let mut st = with_git(group_state(vec![
            ginfo(1, "a", Some("p")),
            child(2, "sub", "p", 1),
            ginfo(3, "loose", None),
        ]));
        for id in [2, 3] {
            st.apply(HostMsg::GitStatus {
                session: sid(id),
                info: Some(git_info(Some("sub-branch"), 0, 0, 0)),
            });
        }
        let vm = st.view_model(Instant::now());
        assert!(vm.projects.iter().all(|p| p.branch.is_none()));
        st.apply(HostMsg::GitStatus {
            session: sid(1),
            info: Some(git_info(Some("main"), 0, 0, 0)),
        });
        let vm = st.view_model(Instant::now());
        let branch = |name: &str| {
            vm.projects
                .iter()
                .find(|p| p.name == name)
                .and_then(|p| p.branch.as_ref())
                .map(|b| b.label.clone())
        };
        assert_eq!(branch("p").as_deref(), Some("main"));
        assert_eq!(branch(""), None);
    }

    #[test]
    fn a_host_without_git_clears_everything_and_stays_silent() {
        let mut st = State::new();
        let hello = |features: Vec<String>| HostMsg::Hello {
            version: 4,
            host_pid: 7,
            features,
        };
        st.apply(hello(vec![FEATURE_GIT.into()]));
        st.apply(HostMsg::Sessions(vec![ginfo(1, "a", Some("p"))]));
        assert_eq!(asked(&st.git_requests(Instant::now(), true)), [1]);
        st.apply(HostMsg::GitStatus {
            session: sid(1),
            info: Some(git_info(Some("main"), 1, 0, 0)),
        });
        let vm = st.view_model(Instant::now());
        assert!(vm.panes[0].git.is_some() && vm.projects[0].branch.is_some());

        st.apply(hello(vec![]));
        let vm = st.view_model(Instant::now());
        assert!(vm.panes[0].git.is_none() && vm.projects[0].branch.is_none());
        assert!(st.git_requests(Instant::now(), true).is_empty());
        // A late answer from the old host is not kept.
        st.apply(HostMsg::GitStatus {
            session: sid(1),
            info: Some(git_info(Some("main"), 1, 0, 0)),
        });
        assert!(st.view_model(Instant::now()).panes[0].git.is_none());
    }

    #[test]
    fn a_reconnect_to_a_host_with_git_asks_again() {
        let mut st = with_git(with_sessions(1));
        let t0 = Instant::now();
        st.git_requests(t0, true);
        st.apply(HostMsg::GitStatus {
            session: sid(1),
            info: Some(git_info(Some("main"), 0, 0, 0)),
        });
        st.set_git_enabled(true);
        assert!(st.view_model(t0).panes[0].git.is_none());
        assert_eq!(asked(&st.git_requests(t0, true)), [1]);
    }

    fn git_state(cwds: &[(u64, &str, &str)]) -> State {
        let mut st = with_git(with_sessions(cwds.len() as u64));
        for (id, root, branch) in cwds {
            let mut info = git_info(Some(branch), 0, 0, 0);
            info.root = (*root).into();
            st.apply(HostMsg::GitStatus {
                session: sid(*id),
                info: Some(info),
            });
        }
        st
    }

    #[test]
    fn branch_answers_are_kept_per_session_and_reported_once() {
        let mut st = with_git(with_sessions(2));
        let answer = |remote: &str| HostMsg::GitBranches {
            session: sid(1),
            local: Vec::new(),
            remote: vec![remote.into()],
            worktrees: Vec::new(),
        };
        st.apply(answer("origin/a"));
        st.apply(answer("origin/b"));
        assert_eq!(
            st.take_git_events(),
            [GitEvent::Branches(sid(1)), GitEvent::Branches(sid(1))]
        );
        assert!(st.take_git_events().is_empty());
        assert_eq!(st.git_branches(sid(1)).unwrap().remote, ["origin/b"]);
        assert!(st.git_branches(sid(2)).is_none());
        st.set_git_enabled(true);
        assert!(st.git_branches(sid(1)).is_none());
    }

    #[test]
    fn a_host_without_git_keeps_no_branch_answers() {
        let mut st = with_sessions(1);
        st.apply(HostMsg::GitBranches {
            session: sid(1),
            local: Vec::new(),
            remote: Vec::new(),
            worktrees: Vec::new(),
        });
        assert!(st.git_branches(sid(1)).is_none());
        assert!(st.take_git_events().is_empty());
    }

    #[test]
    fn git_done_is_queued_for_the_app_in_order() {
        let mut st = with_git(with_sessions(1));
        let err = GitError {
            kind: menel_ipc::msg::GitErrorKind::NotFound,
            message: "no such branch".into(),
        };
        st.apply(HostMsg::GitDone {
            session: sid(1),
            result: Ok("Switched".into()),
        });
        st.apply(HostMsg::GitDone {
            session: sid(1),
            result: Err(err.clone()),
        });
        assert_eq!(
            st.take_git_events(),
            [
                GitEvent::Done(sid(1), Ok("Switched".into())),
                GitEvent::Done(sid(1), Err(err)),
            ]
        );
    }

    #[test]
    fn the_switcher_needs_git_info_and_the_feature() {
        let mut st = with_git(with_sessions(2));
        assert!(st.switcher_seed(sid(1)).is_none(), "no answer yet");
        assert!(!st.focused_has_git());
        st.apply(HostMsg::GitStatus {
            session: sid(1),
            info: Some(git_info(Some("develop"), 2, 0, 0)),
        });
        let seed = st.switcher_seed(sid(1)).unwrap();
        assert_eq!(
            (seed.root.as_str(), seed.chip.label.as_str()),
            ("/src/api", "develop")
        );
        assert!(st.switcher_seed(sid(2)).is_none());
        assert!(st.switcher_seed(sid(9)).is_none());
        assert_eq!(st.focused, Some(sid(1)));
        assert!(st.focused_has_git());
        st.set_git_enabled(false);
        assert!(st.switcher_seed(sid(1)).is_none());
        assert!(!st.focused_has_git());
    }

    #[test]
    fn only_working_or_waiting_agents_of_the_same_repository_count_as_busy() {
        let mut st = git_state(&[
            (1, "/src/api", "main"),
            (2, "/src/api/", "main"),
            (3, "/src/web", "main"),
            (4, "/src/api", "main"),
        ]);
        st.agents
            .insert(AgentId(1), agent(1, 1, AgentState::Working));
        st.agents
            .insert(AgentId(2), agent(2, 2, AgentState::WaitingForInput));
        st.agents
            .insert(AgentId(3), agent(3, 3, AgentState::Working));
        st.agents.insert(AgentId(4), agent(4, 4, AgentState::Idle));
        let busy = st.busy_agents(sid(1));
        assert_eq!(
            busy,
            [
                BusyAgent {
                    kind: "claude".into(),
                    session: "s1".into(),
                    waiting: false
                },
                BusyAgent {
                    kind: "claude".into(),
                    session: "s2".into(),
                    waiting: true
                },
            ]
        );
        assert_eq!(st.busy_agents(sid(3)).len(), 1);
        for state in [
            AgentState::Idle,
            AgentState::Done,
            AgentState::Failed,
            AgentState::Starting,
        ] {
            st.agents.insert(AgentId(1), agent(1, 1, state));
            st.agents.insert(AgentId(2), agent(2, 2, state));
        }
        assert!(st.busy_agents(sid(1)).is_empty());
        assert!(st.busy_agents(sid(9)).is_empty());
    }

    #[test]
    fn busy_agents_use_the_session_label_and_need_git_info() {
        let mut st = with_git(group_state(vec![ginfo(1, "main", Some("api"))]));
        st.agents
            .insert(AgentId(1), agent(1, 1, AgentState::Working));
        assert!(st.busy_agents(sid(1)).is_empty(), "no Git info yet");
        st.apply(HostMsg::GitStatus {
            session: sid(1),
            info: Some(git_info(Some("main"), 0, 0, 0)),
        });
        assert_eq!(st.busy_agents(sid(1))[0].session, "api › main");
    }

    #[test]
    fn here_for_follows_any_session_not_only_the_focused_one() {
        let mut st = State::new();
        let mut a = ginfo(1, "a", Some("api"));
        a.cwd = Some("/home/u/api".into());
        let mut b = ginfo(2, "b", Some("web"));
        b.kind = wsl();
        b.cwd = Some("/home/u/web".into());
        st.apply(HostMsg::Sessions(vec![a, b]));
        st.focused = Some(sid(1));
        let here = st.here_for(sid(2), "bash", None, "linux").unwrap();
        assert_eq!(here.shell, "wsl:Ubuntu");
        assert_eq!(here.cwd.as_deref(), Some("/home/u/web"));
        assert_eq!(here.group.as_deref(), Some("web"));
        assert!(st.here_for(sid(9), "bash", None, "linux").is_none());
    }

    fn with_restart(st: &mut State) {
        st.apply(HostMsg::Hello {
            version: 4,
            host_pid: 1,
            features: vec![FEATURE_RESTART.into()],
        });
    }

    #[test]
    fn the_sidebar_toggles_between_full_and_compact() {
        let mut st = State::new();
        assert!(!st.sidebar_compact);
        st.toggle_sidebar();
        assert!(st.sidebar_compact);
        st.toggle_sidebar();
        assert!(!st.sidebar_compact);
    }

    #[test]
    fn features_from_the_client_handshake_enable_restart() {
        let mut st = with_sessions(1);
        set_state(&mut st, 1, SessionState::Lost);
        assert!(st.restart_focused().is_none() && st.restart_lost().is_empty());

        st.set_host_features(&[FEATURE_RESTART.to_string()]);
        st.focused = Some(sid(1));
        assert!(st.restart_focused().is_some());
        assert_eq!(st.restart_lost().len(), 1);

        st.set_host_features(&[]);
        assert!(st.restart_focused().is_none() && st.restart_lost().is_empty());
    }

    /// What the host sends when `new` restarts `old`.
    fn restarted(st: &mut State, old: u64, new: SessionInfo) {
        let new_id = new.id;
        st.apply(HostMsg::SessionCreated(new));
        st.apply(HostMsg::SessionReplaced {
            old: sid(old),
            new: new_id,
        });
        st.apply(HostMsg::SessionRemoved { session: sid(old) });
    }

    #[test]
    fn a_restarted_session_takes_the_old_ones_pane_tab_and_focus() {
        let mut st = tab_state();
        make_custom(&mut st, &[1, 2, 3]);
        st.move_tab(sid(3), Some(sid(1)));
        st.focus(sid(2));
        set_state(&mut st, 2, SessionState::Lost);
        restarted(&mut st, 2, ginfo(9, "b", Some("g")));
        assert_eq!(st.visible(), vec![sid(1), sid(9), sid(3)]);
        assert_eq!(tabs_of(&st, "g"), [3, 1, 4, 9]);
        assert_eq!(st.focused, Some(sid(9)));
        assert!(!st.sessions.contains_key(&sid(2)));
    }

    #[test]
    fn a_restarted_parent_keeps_its_children() {
        let mut st = tab_state();
        set_state(&mut st, 1, SessionState::Exited(Some(0)));
        restarted(&mut st, 1, ginfo(9, "a", Some("g")));
        assert_eq!(st.sessions[&sid(4)].info.parent, Some(sid(9)));
        assert_eq!(tabs_of(&st, "g")[..2], [9, 4]);
    }

    #[test]
    fn a_replacement_for_an_unknown_session_changes_nothing() {
        let mut st = tab_state();
        st.apply(HostMsg::SessionReplaced {
            old: sid(77),
            new: sid(2),
        });
        assert_eq!(tabs_of(&st, "g"), [1, 4, 2, 3]);
        assert_eq!(st.focused, Some(sid(1)));
    }

    #[test]
    fn enter_restarts_a_finished_session_only_when_the_host_can() {
        let mut st = with_sessions(1);
        set_state(&mut st, 1, SessionState::Lost);
        assert_eq!(st.restart_focused(), None, "no feature, no restart");
        assert!(st.restart_lost().is_empty());
        assert!(!st.focused_ended_note().unwrap().contains("Enter"));
        with_restart(&mut st);
        assert_eq!(
            st.restart_focused(),
            Some(ClientMsg::Restart { session: sid(1) })
        );
        assert_eq!(
            st.focused_ended_note().unwrap(),
            "Session lost (WSL stopped or the host restarted); the host log says why · \
             Enter restarts it · Ctrl+Shift+W removes it"
        );
        set_state(&mut st, 1, SessionState::Running);
        assert_eq!(
            st.restart_focused(),
            None,
            "a running session is not restarted"
        );
    }

    #[test]
    fn restart_lost_covers_only_lost_sessions() {
        let mut st = with_sessions(3);
        with_restart(&mut st);
        set_state(&mut st, 1, SessionState::Lost);
        set_state(&mut st, 2, SessionState::Exited(Some(1)));
        set_state(&mut st, 3, SessionState::Lost);
        assert_eq!(
            st.restart_lost(),
            [
                ClientMsg::Restart { session: sid(1) },
                ClientMsg::Restart { session: sid(3) }
            ]
        );
        let vm = st.view_model(Instant::now());
        assert!(
            vm.panes
                .iter()
                .any(|p| p.note.contains("Enter restarts it"))
        );
    }
}
