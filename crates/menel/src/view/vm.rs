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
    /// MENEL itself (this window and `menel-host`), for the command line and the resources panel;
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
    /// The workspace editor sheet over the centre area, below the palette.
    pub editor: Option<EditorView>,
}

/// The version mark next to the wordmark and the update dialog (ADR-0010). The app fills it in.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdateView {
    /// This build's version without "v", e.g. "0.1.0". Empty: no mark is drawn.
    pub current: String,
    pub state: UpdateState,
    /// The dialog is open. Only drawn in `Available` and `Failed`.
    pub dialog: bool,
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
    /// Focus the field. A select also moves to its next value and a button acts.
    Field(EditorField),
    /// Set the project colour (`None` is Auto).
    Colour(Option<ProjectColor>),
    /// Select the session at this index of the list.
    Session(usize),
    Save,
    SaveAndStart,
    Close,
    /// The "Discard" button of the unsaved-changes question.
    Discard,
    /// The "Keep editing" button of the unsaved-changes question.
    KeepEditing,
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
    /// What the list shows: `name`, behind `↳ ` for a child.
    pub label: String,
    /// A declared session of this name is running in the host.
    pub running: bool,
    pub error: bool,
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

/// The workspace editor sheet (ADR-0015).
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
    pub selected: Option<usize>,
    pub detail: Option<SessionForm>,
    pub status: StatusLine,
    /// "N running sessions keep their old settings until restarted."; empty when none do.
    pub note: String,
    /// The file changed on disk: the status line offers Reload and Overwrite.
    pub conflict: bool,
    /// The unsaved-changes question is open.
    pub confirm_discard: bool,
    /// Saving is in progress: the sheet takes no input.
    pub saving: bool,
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
    /// Start a new shell session.
    NewSession,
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
    /// Open the item: focus its session and acknowledge it.
    AttentionOpen(AttentionId),
    /// Acknowledge the item without opening it.
    AttentionDismiss(AttentionId),
    /// Run the palette item at this index of `PaletteView::items`.
    PaletteItem(usize),
    /// The command line at the bottom of the window: open the palette.
    OpenPalette,
    /// The "Open as tab" button of the switcher row at this index of `SwitcherBody::List::rows`.
    PaletteAction(usize),
    /// A click outside the palette box: close the palette.
    PaletteDismiss,
    /// A Git chip: open the branch switcher of this session.
    GitChip(SessionId),
    /// The `⋯` button of a declared project's header: edit its `menel.toml`.
    EditWorkspace(String),
    /// A control of the workspace editor sheet.
    Editor(EditorHit),
    /// Click on the version mark: open the update dialog.
    UpdateOpen,
    /// The dialog's Update or Retry button.
    UpdateConfirm,
    /// The dialog's Later or Close button, or a click outside its card.
    UpdateLater,
    /// The dialog's link to the release notes.
    UpdateNotes,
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
