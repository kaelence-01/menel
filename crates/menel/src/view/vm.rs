//! View model: everything the chrome and the panes need to draw one frame (ADR-0004).
//!
//! Contract owned by the TL: the app core builds a [`ViewModel`] from its state every time it
//! redraws, and [`super::build`] turns it into a `menel_render::Frame` plus hit regions. Neither
//! side reaches into the other's state.

use std::sync::Arc;

use menel_ipc::msg::{AttentionId, AttentionKind, GitInfo, ProjectColor, SessionId};
use menel_render::{GridSnapshot, Rect};

use crate::layout;

/// Connection to `menel-host`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostStatus {
    /// Connected and receiving events.
    Connected,
    /// Starting or reconnecting.
    Connecting,
    /// Not connected; the text says why.
    Disconnected(String),
}

/// Status dot of a session or pane: the agent state if an agent runs in it, else the session's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    /// Agent starting.
    Starting,
    /// Agent working.
    Working,
    /// Agent waiting for the user (approval, question).
    Waiting,
    /// Agent idle.
    Idle,
    /// Agent finished successfully.
    Done,
    /// Agent or session failed.
    Failed,
    /// A running session without an agent.
    Shell,
    /// The session ended (exited, killed or lost).
    Ended,
}

/// One session in the sidebar.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionRow {
    /// Session id.
    pub id: SessionId,
    /// `SessionInfo::group`: the project; empty when ungrouped.
    pub group: String,
    /// The tab's name, without the project.
    pub name: String,
    /// Indent level in the sidebar tree: 0 for a tab, 1 for its sub-agents, at most 2.
    pub depth: u8,
    /// The session that started this one, when it is a row of the same project.
    pub parent: Option<SessionId>,
    /// `"native"` or `"wsl:<distro>"` (`"wsl"` for the default distro).
    pub kind_label: String,
    /// Status dot.
    pub dot: Dot,
    /// The status chip's label: `"Working"`, `"Waiting"`, `"Exited 101"`, `"Shell"`, ...
    pub status: String,
    /// The agent's kind (`"claude"`) when an agent runs in the session.
    pub agent: Option<String>,
    /// CPU usage of the session's process tree, percent of one core.
    pub cpu_pct: Option<f32>,
    /// Recent `cpu_pct` samples, oldest first, at most [`CPU_HISTORY`].
    pub cpu_history: Vec<f32>,
    /// Resident memory of the session's process tree.
    pub rss_bytes: Option<u64>,
    /// The session has keyboard focus.
    pub focused: bool,
    /// The session is shown in the centre area.
    pub visible: bool,
    /// Open attention items for this session.
    pub attention: u32,
    /// The program rang the bell while the session did not have the focus; cleared when it
    /// gets the focus.
    pub bell: bool,
}

/// One project block of the sidebar: the sessions that share a group.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectView {
    /// Group name; empty for the ungrouped block.
    pub name: String,
    /// Two-letter monogram, see [`monogram`].
    pub monogram: String,
    /// `None` for the ungrouped block.
    pub color: Option<ProjectColor>,
    pub collapsed: bool,
    /// Number of tabs (sessions) in the block.
    pub tabs: usize,
    /// Counts per status for the summary line, in this order: Working, Waiting, Failed, Done,
    /// Idle, Starting; zero counts omitted.
    pub summary: Vec<(Dot, usize)>,
    /// The block holds the focused session.
    pub active: bool,
    /// Git chip of the project's first top-level tab; `None` for the ungrouped block, outside a
    /// repository and before the first answer.
    pub branch: Option<GitChip>,
    /// The session `branch` belongs to, where a click on the chip opens the switcher.
    pub branch_session: Option<SessionId>,
    /// The project comes from a `menel.toml` (a declared session belongs to it): its header gets
    /// the edit button.
    pub declared: bool,
}

/// What the Git chip of a pane header or project block shows (ADR-0014 §5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitChip {
    /// The branch, or the short commit hash when HEAD is detached.
    pub label: String,
    /// Changed plus untracked files.
    pub changed: u32,
    pub ahead: u32,
    pub behind: u32,
}

impl From<&GitInfo> for GitChip {
    fn from(info: &GitInfo) -> Self {
        Self {
            label: info.branch.clone().unwrap_or_else(|| info.head.clone()),
            changed: info.changed,
            ahead: info.ahead,
            behind: info.behind,
        }
    }
}

/// The project's tab bar above the panes (ADR-0013 §5).
#[derive(Debug, Clone, PartialEq)]
pub struct TabBarView {
    /// Project name; empty for the ungrouped sessions.
    pub project: String,
    pub monogram: String,
    /// `None` for the ungrouped sessions.
    pub color: Option<ProjectColor>,
    /// Every tab of the project in sidebar order.
    pub tabs: Vec<TabView>,
    pub preset: layout::Preset,
    pub custom: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TabView {
    pub id: SessionId,
    pub name: String,
    pub dot: Dot,
    /// 0 for a top-level tab; sub-agents are 1 or more (draw `↳`).
    pub depth: u8,
    /// Not in the layout: detached, drawn dimmed.
    pub hidden: bool,
    pub focused: bool,
}

/// Two-letter badge of a project: the initials of its first two words (split on `-`, `_`, `.` and
/// spaces), else its first two characters, in capitals.
pub fn monogram(name: &str) -> String {
    let mut parts = name.split(['-', '_', '.', ' ']).filter(|p| !p.is_empty());
    let letters: String = match (parts.next(), parts.next()) {
        (Some(a), Some(b)) => a.chars().take(1).chain(b.chars().take(1)).collect(),
        _ => name.trim().chars().take(2).collect(),
    };
    letters.to_uppercase()
}

/// One open attention item.
#[derive(Debug, Clone, PartialEq)]
pub struct AttentionRow {
    /// Item id.
    pub id: AttentionId,
    /// Session concerned.
    pub session: SessionId,
    /// Kind (waiting for input, done, failed, ...).
    pub kind: AttentionKind,
    /// Session name, for the item's title.
    pub title: String,
    /// Detail from the host.
    pub text: String,
    /// Age, already formatted (`"12s"`, `"3m"`, `"1h"`).
    pub age: String,
}

/// One session shown in the centre area.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneView {
    /// Session shown.
    pub session: SessionId,
    /// The session as the sidebar names it, from [`session_label`].
    pub title: String,
    /// Project name and colour; `None` when the session is ungrouped.
    pub project: Option<(String, ProjectColor)>,
    /// Window title set by the program (OSC 0/2), shown after [`PaneView::title`]; `None` when
    /// unset, empty or equal to the session name. Programs such as Claude Code put a summary of
    /// their own work here, which says nothing about which session the pane is.
    pub program_title: Option<String>,
    /// Status dot.
    pub dot: Dot,
    /// The status chip's label, as in [`SessionRow::status`].
    pub status: String,
    /// As [`SessionRow::kind_label`].
    pub kind_label: String,
    /// The agent's kind when an agent runs in the session.
    pub agent: Option<String>,
    /// The session's working directory, shortened for display (`~/src/api`); `None` when the
    /// host does not know it. The header then shows `kind_label`.
    pub folder: Option<String>,
    pub cpu_pct: Option<f32>,
    pub rss_bytes: Option<u64>,
    /// The screen to draw; `None` while the snapshot is on its way (draw a placeholder).
    pub grid: Option<Arc<GridSnapshot>>,
    /// What to draw in the middle of the pane while `grid` is `None`.
    pub note: String,
    /// The pane has keyboard focus.
    pub focused: bool,
    /// Draw the bell flash: the program rang the bell less than [`BELL_FLASH`] ago.
    pub flash: bool,
    /// The session's branch; `None` outside a repository, before the first answer and when the
    /// host lacks the `"git"` feature.
    pub git: Option<GitChip>,
}

/// A session's display name: `group › name`, or just `name` outside a group.
pub fn session_label(group: &str, name: &str) -> String {
    if group.is_empty() {
        name.to_owned()
    } else {
        format!("{group} › {name}")
    }
}

/// Samples kept for a session's CPU sparkline.
pub const CPU_HISTORY: usize = 24;

/// How long a pane shows the bell flash.
pub const BELL_FLASH: std::time::Duration = std::time::Duration::from_millis(150);

/// One line of the resources panel.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceRow {
    /// Label (session name, or `"Total"`).
    pub label: String,
    /// CPU, percent of one core.
    pub cpu_pct: f32,
    /// Resident memory in bytes.
    pub rss_bytes: u64,
    /// Share of the whole machine's CPU (`cpu_pct / (100 × logical cores)`), for the meter.
    pub cpu_share: f32,
}

/// Everything drawn in one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewModel {
    /// Workspace name at the top of the sidebar; empty without a workspace.
    pub title: String,
    /// Host connection.
    pub host: HostStatus,
    /// Split tree of the shown project; `None` without a session.
    pub layout: Option<layout::Node>,
    /// The shown project's tab bar; `None` without a focused session.
    pub tab_bar: Option<TabBarView>,
    /// Sidebar rows in tree order (see `State::sidebar_order`), also those of collapsed projects.
    pub sessions: Vec<SessionRow>,
    /// Sidebar blocks in the order of `sessions`: projects by name, the ungrouped block last.
    pub projects: Vec<ProjectView>,
    /// Panes in the order of [`super::pane_rects`].
    pub panes: Vec<PaneView>,
    /// Open attention items, oldest first.
    pub attention: Vec<AttentionRow>,
    /// Per-session resources, highest CPU first.
    pub resources: Vec<ResourceRow>,
    /// Totals over all sessions.
    pub total: ResourceRow,
    /// MENEL itself (this window and `menel-host`), for the resources panel;
    /// `None` until a CPU % can be computed (the second sample, about 2 s after connecting).
    pub overhead: Option<ResourceRow>,
    /// Transient message for the status line (errors, hints), if any.
    pub banner: Option<String>,
    /// Whether the right panel (attention and resources) is shown.
    pub show_right_panel: bool,
    /// Index of the first session row shown in the sidebar.
    pub sidebar_scroll: usize,
    /// Index of the first attention card shown.
    pub attention_scroll: usize,
    /// The command palette, drawn over everything else while it is open.
    pub palette: Option<PaletteView>,
    /// The scrollback search bar, drawn at the top right of its session's pane.
    pub search: Option<SearchView>,
    /// The version mark at the top of the sidebar and the update dialog.
    pub update: UpdateView,
    /// Where a dragged pane or tab would dock, in physical px: drawn over the panes.
    pub drop_preview: Option<Rect>,
    /// x, in physical px, of the insertion mark drawn in the tab bar while a tab is dragged along
    /// it to reorder.
    pub tab_insert: Option<f32>,
    /// The pane over which the split direction picker is open.
    pub picker: Option<SessionId>,
    /// The open list of shells under the `+` of the sidebar. The app fills it in.
    pub shell_menu: Option<DropdownView>,
    /// The Settings tab (ADR-0017): its tab in the tab bar while it is open, and the centre area
    /// instead of the panes while it is focused.
    pub settings: Option<SettingsView>,
}

/// The version mark next to the wordmark, the update chip in the command line and its popover
/// (ADR-0017 §5). The app fills it in.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdateView {
    /// This build's version without "v", e.g. "0.1.0". Empty: no mark is drawn.
    pub current: String,
    pub state: UpdateState,
    /// The popover is open. Only drawn while there is a chip.
    pub popover: bool,
    /// What the known release brings.
    pub release: Option<ReleaseInfo>,
    /// The user chose to install when MENEL closes (only for a release that restarts the host).
    pub on_close: bool,
    /// Names of the sessions that are booting or running.
    pub sessions: Vec<String>,
    /// The version just installed, while the Installed chip is shown.
    pub installed: Option<String>,
}

/// The parts of a release the update UI shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReleaseInfo {
    /// At most five short lines; empty when the manifest has none.
    pub summary: Vec<String>,
    /// Size of the download in bytes.
    pub size: u64,
}

/// Where the update flow is. Versions are written without "v".
#[derive(Debug, Clone, PartialEq, Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Available {
        version: String,
        /// Installing ends the running sessions because the session host changes too.
        restarts_host: bool,
    },
    /// `fraction` in 0.0..=1.0.
    Downloading {
        version: String,
        fraction: f32,
    },
    Installing {
        version: String,
    },
    Failed {
        version: String,
        message: String,
    },
}

/// The scrollback search bar. The app paints the matches into the pane's grid; the bar only
/// shows the query and the counter. Not drawn when `session` has no pane on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchView {
    pub session: SessionId,
    pub query: String,
    /// `"3/17"`, `"No results"`, or empty while the query is empty.
    pub counter: String,
}

/// The command palette overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteView {
    /// Label before the input: `"Commands"`, or `"Folder"` while asking for a path.
    pub prompt: String,
    pub query: String,
    /// Shown greyed in the input while `query` is empty.
    pub placeholder: String,
    /// The items that match `query`, in order. `Hit::PaletteItem` indexes this list.
    pub items: Vec<PaletteItem>,
    /// Highlighted item; `None` when `items` is empty.
    pub selected: Option<usize>,
    /// The branch switcher; when set it is drawn instead of the prompt, query and `items`.
    pub switcher: Option<SwitcherView>,
    /// The folder picker; when set it is drawn instead of the prompt, query and `items`.
    pub folder: Option<FolderView>,
}

/// The folder picker (ADR-0025), a mode of the palette. `Hit::PaletteItem` indexes `rows`.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderView {
    pub query: String,
    /// The systems to switch between; empty when there is nothing to choose.
    pub systems: Vec<String>,
    pub system: usize,
    /// Shown as a chip instead of the switch, when the system is fixed.
    pub fixed: Option<String>,
    pub crumbs: Vec<String>,
    pub places: Vec<String>,
    pub rows: Vec<FolderRow>,
    pub selected: Option<usize>,
    pub note: Option<FolderNote>,
    /// The folder that would be chosen; empty when there is none.
    pub target: String,
    /// Under `target`: the keys, or that the path was converted.
    pub hint: String,
    /// Label of the primary button.
    pub action: String,
    pub can_use: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderRow {
    pub label: String,
    pub detail: String,
    pub kind: FolderRowKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderRowKind {
    Up,
    Folder,
    Switch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderNote {
    pub text: String,
    pub error: bool,
}

/// A control of the folder picker other than its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderHit {
    System(usize),
    Crumb(usize),
    Place(usize),
    Use,
}

/// The branch and worktree switcher (ADR-0014 §5), a mode of the palette.
#[derive(Debug, Clone, PartialEq)]
pub struct SwitcherView {
    /// Last component of the repository folder.
    pub repo: String,
    /// The session's current branch, drawn as a Git chip next to `repo`.
    pub chip: GitChip,
    pub query: String,
    pub body: SwitcherBody,
}

/// What fills the switcher under its title.
#[derive(Debug, Clone, PartialEq)]
pub enum SwitcherBody {
    /// The host has not answered `GitBranches` yet.
    Loading,
    /// Sections and branches. `selected` indexes `rows`, never a heading; `None` when nothing is
    /// listed.
    List {
        rows: Vec<SwitcherRow>,
        selected: Option<usize>,
    },
    /// A request is in flight.
    Working { text: String },
    /// A confirmation (`error` false) or a refusal (`error` true) with what can be done next.
    /// `Hit::PaletteItem` indexes `items`.
    Notice {
        text: String,
        error: bool,
        items: Vec<PaletteItem>,
        selected: usize,
    },
}

/// One line of the switcher's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitcherRow {
    /// A section title: Local, Remote or Worktrees.
    Heading(String),
    Branch {
        label: String,
        /// Greyed after the label: the worktree path that holds the branch, or a short hash.
        detail: String,
        /// The branch (or worktree) the session is on: drawn with a CYAN dot.
        marked: bool,
        /// Show the "Open as tab" button when the row is selected (`Hit::PaletteAction`).
        open_tab: bool,
    },
}

/// A field or control of the workspace editor (ADR-0015) that can take the keyboard focus, in no
/// particular order: `editor::Editor` decides the reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorField {
    Name,
    Colour,
    Root,
    DefaultShell,
    DefaultShellOther,
    SessionList,
    AddSession,
    RemoveSession,
    MoveUp,
    MoveDown,
    SessionName,
    SessionParent,
    SessionShell,
    SessionShellOther,
    SessionFolder,
    SessionRuns,
    SessionAgent,
    SessionAgentOther,
    SessionCommand,
    EnvKey(usize),
    EnvValue(usize),
    EnvRemove(usize),
    AddVariable,
    Reload,
    Overwrite,
}

/// What a click on a region of the workspace editor does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorHit {
    /// Focus the field. A select also opens or closes its list (the colour moves to its next
    /// value) and a button acts.
    Field(EditorField),
    /// Set the project colour (`None` is Auto).
    Colour(Option<ProjectColor>),
    /// Select the session at this index of the list.
    Session(usize),
    /// Select the workspace itself: the form shows its project fields.
    Header,
    /// Choose this option of the open select's list.
    Option(usize),
    /// Focus the Root or Folder field and open the folder picker for it.
    Browse(EditorField),
    /// Select session `.0`, then act as `Field(.1)`.
    SessionField(usize, EditorField),
    /// Select session `.0`, then open the folder picker for its folder.
    SessionBrowse(usize),
    Save,
    SaveAndStart,
    /// "Restart now": restart the selected running session with its saved declaration.
    RestartSelected,
    /// "Restart changed (N)": restart every running session whose declaration changed.
    RestartChanged,
}

/// The value of a select: the label of the chosen option and, for "Other…", the text typed next
/// to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceView {
    pub label: String,
    pub other: Option<String>,
    pub error: bool,
}

/// One session of the editor's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionItem {
    pub name: String,
    /// Levels below the root in the session tree (0 for a root).
    pub depth: u8,
    /// A declared session of this name is running in the host.
    pub running: bool,
    pub error: bool,
    pub shell: ChoiceView,
    pub folder: String,
    /// What the empty folder field says: `root`, or `Inherit from <parent>`.
    pub folder_hint: String,
    pub opens: OpensIn,
}

/// Where a session will start, as a note under its folder (ADR-0025 §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpensIn {
    pub text: String,
    /// The shell cannot start in that folder.
    pub bad: bool,
}

/// The selected session's fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionForm {
    pub name: String,
    pub name_error: bool,
    /// The parent select: `— (root)` or the parent's name.
    pub parent: ChoiceView,
    pub shell: ChoiceView,
    pub folder: String,
    /// What the empty folder field says: `root`, or `Inherit from <parent>`.
    pub folder_hint: String,
    /// `"Shell"`, `"Agent"` or `"Command"`.
    pub runs: String,
    /// The agent select, when the session runs an agent.
    pub agent: Option<ChoiceView>,
    /// The command line, when the session runs a command.
    pub command: Option<String>,
    pub command_error: bool,
    pub env: Vec<(String, String)>,
    pub can_move_up: bool,
    pub can_move_down: bool,
}

/// The project part of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectForm {
    pub name: String,
    pub name_error: bool,
    pub colour: Option<ProjectColor>,
    pub root: String,
    pub shell: ChoiceView,
    /// Said when the sessions are in more than one system; `None` otherwise.
    pub mixed: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Error,
    Warning,
    Saved,
    Unsaved,
    Busy,
}

/// The line at the bottom of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    pub text: String,
    pub kind: StatusKind,
}

/// The form of the selected workspace (ADR-0015), drawn in the centre column of the Settings
/// tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorView {
    /// While the file loads, the sheet shows this instead of the form.
    pub loading: Option<String>,
    /// The workspace's name as typed.
    pub name: String,
    pub path: String,
    /// The note about the keys the form keeps but does not edit; empty when there are none.
    pub kept: String,
    pub focus: EditorField,
    /// Caret of the focused text field, in characters.
    pub caret: usize,
    pub project: ProjectForm,
    pub sessions: Vec<SessionItem>,
    /// The workspace's own row is selected, not a session: the form shows `project`.
    pub header: bool,
    /// The workspace has a file: its form offers "Delete workspace…".
    pub can_delete: bool,
    pub selected: Option<usize>,
    pub detail: Option<SessionForm>,
    pub status: StatusLine,
    /// "N running sessions keep their old settings until restarted."; empty when none do.
    pub note: String,
    /// The selected session is running with an older declaration: the note offers "Restart now".
    pub restart_selected: bool,
    /// Running sessions whose saved declaration differs from what they were started with.
    pub restart_changed: usize,
    /// The file changed on disk: the status line offers Reload and Overwrite.
    pub conflict: bool,
    /// Saving is in progress: the form takes no input.
    pub saving: bool,
    /// The file as the draft would write it; the last text that rendered while the draft is
    /// invalid.
    pub toml: String,
    /// The line of `toml` an error is about, when the message names one.
    pub toml_error_line: Option<usize>,
    /// The draft does not render: `toml` is the last text that did.
    pub toml_stale: bool,
    /// The error that stops saving, when its field is on the form shown.
    pub problem: Option<FieldProblem>,
    /// The open list of the focused select.
    pub dropdown: Option<DropdownView>,
}

/// An error of the form in plain words, drawn under `field`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldProblem {
    pub field: EditorField,
    pub text: String,
}

/// The open list of a select, under the focused one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropdownView {
    pub options: Vec<String>,
    /// The option the keyboard is on.
    pub highlighted: usize,
    /// The select's value.
    pub current: usize,
}

/// A part of the Settings tab, chosen with the segmented control at the top of its left column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Workspaces,
    Updates,
    General,
}

impl SettingsSection {
    pub const ALL: [Self; 3] = [Self::Workspaces, Self::Updates, Self::General];

    pub fn label(self) -> &'static str {
        match self {
            Self::Workspaces => "Workspaces",
            Self::Updates => "Updates",
            Self::General => "General",
        }
    }
}

/// What a click on a control of the Settings tab outside the workspace form does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsHit {
    Section(SettingsSection),
    /// "Check now" of the Updates section.
    CheckNow,
    /// The `[updates] check` switch.
    ToggleCheck,
    /// "All release notes": the GitHub Releases page.
    AllNotes,
    /// Open the workspace at this index of [`WorkspacesView::rows`].
    Workspace(usize),
    NewWorkspace,
    SaveOpenTabs,
    /// "Open in pane ↗" of the TOML column: the file of the section in a new session.
    OpenInPane,
    /// The handle of the card of this session: a press starts a drag.
    TreeHandle(usize),
    /// On a narrow window: show the TOML (true) or the form (false) in the centre column.
    ShowToml(bool),
    /// A control of the General form.
    General(GeneralField),
    /// Choose this option of the open shell list of the General form.
    GeneralOption(usize),
    /// "Save" of the General form.
    GeneralSave,
    /// The "Discard" button of the unsaved-changes question.
    Discard,
    /// The "Keep editing" button of the unsaved-changes question.
    KeepEditing,
    /// "Delete workspace…" of the workspace form.
    DeleteWorkspace,
    DeleteToggle(DeleteSwitch),
    ConfirmDelete,
    CancelDelete,
}

/// A switch of the delete confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteSwitch {
    File,
    Sessions,
}

/// The confirmation before a workspace is deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteView {
    pub name: String,
    pub file_note: String,
    /// The form has unsaved changes.
    pub unsaved: bool,
    /// "Also delete menel.toml"; `None` when the file goes to the trash anyway.
    pub delete_file: Option<bool>,
    /// How many sessions run and whether they are stopped; `None` when none does.
    pub stop_sessions: Option<(usize, bool)>,
}

/// A workspace of the tree in the Settings tab's left column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRow {
    pub name: String,
    pub color: ProjectColor,
    /// Booting or running host sessions of the workspace's project.
    pub running: usize,
}

/// The right column: the file as it would be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TomlPanel {
    /// The file's name.
    pub file: String,
    pub text: String,
    /// First line shown.
    pub scroll: usize,
    /// First and last line of the selected session's block, inclusive.
    pub mark: Option<(usize, usize)>,
    pub error_line: Option<usize>,
    /// `text` is the last version that was valid, not what the form holds now.
    pub stale: bool,
}

/// A control of the General form that can take the keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeneralField {
    FontFamily,
    FontSize,
    Shell,
    ShellOther,
    TitleBar,
    WarnMultiline,
    CopyOnSelect,
    CheckUpdates,
    EditorCommand,
    Reload,
    Overwrite,
}

/// Which fields of the General form only apply after a restart of MENEL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RestartFields {
    pub font_family: bool,
    pub font_size: bool,
    pub shell: bool,
    pub title_bar: bool,
}

/// The General form (ADR-0017 §4) and its TOML.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneralView {
    pub path: String,
    pub focus: GeneralField,
    pub caret: usize,
    pub font_family: String,
    /// The size as typed.
    pub font_size: String,
    pub size_error: bool,
    pub shell: ChoiceView,
    pub warn_multiline: bool,
    pub copy_on_select: bool,
    pub check_updates: bool,
    pub editor_command: String,
    /// What the empty editor field says: the command MENEL would use.
    pub editor_hint: String,
    /// The title bar select: Integrated or Native (ADR-0020).
    pub title_bar: ChoiceView,
    pub restart: RestartFields,
    pub status: StatusLine,
    /// The file changed on disk while the form has unsaved edits.
    pub conflict: bool,
    pub toml: TomlPanel,
    /// The open list of the shell select.
    pub dropdown: Option<DropdownView>,
}

/// The General section: its form, or why there is none.
#[derive(Debug, Clone, PartialEq)]
pub enum GeneralState {
    Failed(String),
    Ready(Box<GeneralView>),
}

/// Where a dragged session would land: the part of the card under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeZone {
    Into,
    Before,
    After,
}

/// A drag of a session card in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeDrag {
    /// Index of the dragged session in [`EditorView::sessions`].
    pub session: usize,
    /// Where it would drop: a session index and the part of its card. `None` over no valid row.
    pub target: Option<(usize, TreeZone)>,
}

/// The Workspaces section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspacesView {
    pub rows: Vec<WorkspaceRow>,
    /// The row of `rows` that is open, with its form in the centre.
    pub open: Option<usize>,
    /// First block of the form's body shown.
    pub scroll: usize,
    pub editor: Option<EditorView>,
    pub toml: TomlPanel,
}

/// A control of the Updates section that takes the keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatesFocus {
    CheckNow,
    Switch,
    UpdateNow,
    Notes,
}

/// The Updates section.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdatesView {
    pub update: UpdateView,
    /// Whole minutes since the last check answered; `None` before the first one.
    pub checked_minutes: Option<u64>,
    /// `[updates] check`.
    pub check_enabled: bool,
    pub focus: Option<UpdatesFocus>,
    /// Why `config.toml` could not be written.
    pub error: Option<String>,
}

/// The Settings tab.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsView {
    /// The tab has the focus: it fills the layout area.
    pub focused: bool,
    pub section: SettingsSection,
    /// A release is available: a CYAN dot on the Updates segment.
    pub update_available: bool,
    /// The unsaved-changes question is open.
    pub discard: bool,
    pub delete: Option<DeleteView>,
    pub workspaces: WorkspacesView,
    pub updates: UpdatesView,
    pub general: GeneralState,
    /// On a narrow window the centre column shows the TOML instead of the form.
    pub centre_toml: bool,
    pub drag: Option<TreeDrag>,
}

/// One line of the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    pub label: String,
    /// Right-aligned and greyed: the shortcut (`"Ctrl+Shift+T"`) or a detail. May be empty.
    pub hint: String,
}

/// What a click on a region does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// Focus this session (sidebar row).
    Session(SessionId),
    /// Focus this pane (click inside a pane).
    Pane(SessionId),
    /// The `+` of the sidebar: open the list of shells, or a session where there is no choice.
    NewSession,
    /// An option of that list, by position.
    NewSessionShell(usize),
    /// Collapse or expand the project block of this group.
    ToggleProject(String),
    /// New tab in this group (the `+` of its block); empty for the ungrouped block.
    NewTabIn(String),
    /// Focus this tab of the project tab bar.
    Tab(SessionId),
    /// Close this tab of the project tab bar.
    CloseTab(SessionId),
    /// Apply this preset to the shown project.
    Preset(layout::Preset),
    /// An arrow of the split picker: open the new tab on this side of the focused pane.
    SplitTo(layout::Side),
    /// Show or hide the right panel.
    ToggleRightPanel,
    /// Switch the sidebar between full and compact (ADR-0021).
    ToggleSidebar,
    /// Open the item: focus its session and acknowledge it.
    AttentionOpen(AttentionId),
    /// Acknowledge the item without opening it.
    AttentionDismiss(AttentionId),
    /// Run the palette item at this index of `PaletteView::items`.
    PaletteItem(usize),
    /// The *Run a command* button at the foot of the sidebar: open the palette.
    OpenPalette,
    /// The "Open as tab" button of the switcher row at this index of `SwitcherBody::List::rows`.
    PaletteAction(usize),
    /// A click outside the palette box: close the palette.
    PaletteDismiss,
    /// A control of the folder picker.
    Folder(FolderHit),
    /// A Git chip: open the branch switcher of this session.
    GitChip(SessionId),
    /// The `⋯` button of a declared project's header: edit its `menel.toml`.
    EditWorkspace(String),
    /// A control of the workspace form in the Settings tab.
    Editor(EditorHit),
    /// A control of the Settings tab outside the form.
    Settings(SettingsHit),
    /// The Settings tab of the tab bar: focus it.
    SettingsTab,
    /// The `×` of the Settings tab.
    CloseSettings,
    /// Click on the version mark: open Settings › Updates.
    VersionMark,
    /// The update chip in the command line: open or close its popover.
    UpdateChip,
    /// The card of the popover: swallows clicks so they do not close it.
    UpdatePopover,
    /// Update, Update now or Retry.
    UpdateConfirm,
    /// Later, or a click outside the popover.
    UpdateLater,
    /// On close: install when the window closes.
    UpdateOnClose,
    /// Details or What's new: open Settings › Updates.
    UpdateDetails,
    /// The link to the release notes of the known release.
    UpdateNotes,
    /// A caption button of the integrated title bar (ADR-0020).
    Caption(CaptionKind),
    /// Free space of the integrated title bar: it moves the window. On Windows the system does
    /// it from the caption regions; elsewhere the app starts the drag.
    TitleDrag,
}

/// A caption button the integrated title bar draws (Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptionKind {
    Minimize,
    /// Maximise, or restore when the window is maximised.
    Maximize,
    Close,
}

/// The window's title bar as the view lays it out (ADR-0020).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleBarView {
    /// The top row spans the window and replaces the system's title bar.
    pub integrated: bool,
    /// Draw minimise, maximise and close (Windows).
    pub buttons: bool,
    /// Logical px left free at the left for the macOS traffic lights.
    pub leading_inset: f32,
    /// The maximise button shows restore.
    pub maximized: bool,
    /// No buttons and no drag space.
    pub fullscreen: bool,
    /// The caption button under the pointer.
    pub hover: Option<CaptionKind>,
}

impl TitleBarView {
    /// The system draws the title bar; MENEL's layout is unchanged.
    pub const NATIVE: Self = Self {
        integrated: false,
        buttons: false,
        leading_inset: 0.0,
        maximized: false,
        fullscreen: false,
        hover: None,
    };
}

/// A clickable area of the last frame.
#[derive(Debug, Clone, PartialEq)]
pub struct HitRegion {
    /// Area in physical pixels.
    pub rect: Rect,
    /// Action.
    pub hit: Hit,
}

/// Sizes the view needs, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewConfig {
    /// Window scale factor (1.0, 1.25, 1.5, 2.0 ...). Chrome sizes are logical px × scale.
    pub scale: f32,
    /// Terminal font size in physical pixels.
    pub term_font_px: f32,
    /// Terminal cell `(width, height)` for `term_font_px` (from `Renderer::cell_size`).
    pub cell: (f32, f32),
    pub title_bar: TitleBarView,
    /// The sidebar is the compact rail (ADR-0021).
    pub sidebar_compact: bool,
}

#[cfg(test)]
mod tests {
    use super::monogram;

    #[test]
    fn monogram_takes_word_initials_or_the_first_two_letters() {
        assert_eq!(monogram("acl-financiero"), "AF");
        assert_eq!(monogram("my_cool.app"), "MC");
        assert_eq!(monogram("two words"), "TW");
        assert_eq!(monogram("menel"), "ME");
        assert_eq!(monogram("x"), "X");
        assert_eq!(monogram(""), "");
    }
}
