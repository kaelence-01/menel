//! Command palette (Ctrl+Shift+P): every app action in one filterable list, so nothing needs a
//! memorised shortcut. Pure state and key handling; `view::palette` draws it and the app runs the
//! chosen [`Action`].

use std::path::PathBuf;

use crate::config::Profile;
use crate::folder_picker::{FolderPicker, ListRequest, PickFor};
use crate::folders::Place;
use crate::input::{Key, Mods};
use crate::keys::{self, Shortcut};
use crate::settings::Section;
use crate::shells::Distros;
use crate::state::Here;
use crate::switcher::{Branches, Seed, Switcher};
use crate::view::vm::{FolderHit, PaletteItem, PaletteView};
use crate::workspace;
use menel_ipc::msg::{GitError, SessionId};

/// What the app must do once an item is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// The same as pressing the shortcut.
    Shortcut(Shortcut),
    NewSession {
        shell: String,
        cwd: Option<String>,
        name: Option<String>,
        group: Option<String>,
    },
    ReloadConfig,
    CheckUpdates,
    InstallUpdate,
    Rename {
        name: String,
    },
    Paste {
        text: String,
    },
    OpenSwitcher,
    GitSwitch {
        session: SessionId,
        branch: String,
        forced: bool,
    },
    GitWorktree {
        session: SessionId,
        branch: String,
    },
    OpenWorktreeTab {
        session: SessionId,
        path: String,
    },
    Notify(String),
    OpenSettings(Section),
    EditWorkspace,
    OpenWorkspaceFile {
        path: PathBuf,
    },
    OpenWorkspaceDir {
        dir: String,
        /// The default shell of the workspace; `None` takes the focused tab's.
        shell: Option<String>,
    },
    /// The app builds the folder picker for `PickFor` and answers with [`Palette::open_folder`].
    PickFolder(PickFor),
    /// The app lists a folder on a worker thread; the answer goes to [`Palette::set_listing`].
    ListFolder(ListRequest),
    SetWorkspaceRoot(Place),
    SetSessionFolder(Place),
    NewWorkspace {
        name: String,
    },
    SaveAsWorkspace,
    SaveAsNamed {
        name: String,
    },
    AddToWorkspace,
    AddToWorkspaceFile {
        path: PathBuf,
    },
    /// "Delete workspace…": lists the known workspaces.
    PickWorkspaceToDelete,
    /// Asks to confirm the deletion of the workspace at `path`.
    DeleteWorkspace {
        path: PathBuf,
    },
    /// `Restart` of every lost session (ADR-0018).
    RestartLost,
}

/// Result of a key press or click while the palette is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Close,
    Run(Action),
    Request(Action),
}

/// One command in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub label: String,
    pub hint: String,
    pub what: EntryKind,
}

/// What choosing an entry does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    Run(Action),
    AskFolder { shell: String },
    AskWorkspaceFolder,
    AskWorkspaceName,
}

/// A known workspace in the list of "Edit workspace…".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownItem {
    pub name: String,
    pub path: PathBuf,
}

fn entry(label: &str, hint: &str, what: EntryKind) -> Entry {
    Entry {
        label: label.to_owned(),
        hint: hint.to_owned(),
        what,
    }
}

fn shortcut_entry(label: &str, hint: &str, shortcut: Shortcut) -> Entry {
    entry(label, hint, EntryKind::Run(Action::Shortcut(shortcut)))
}

/// The command list for this machine. `default_shell` is the resolved default `shell` value;
/// `os` is `std::env::consts::OS`. `here` is the focused session's shell, folder and project and
/// adds "New tab here". `git` says the focused session has Git info and adds "Switch branch…".
pub fn entries(
    default_shell: &str,
    profiles: &[Profile],
    os: &str,
    here: Option<Here>,
    git: bool,
) -> Vec<Entry> {
    let mut list = vec![entry(
        "New session",
        "",
        EntryKind::Run(Action::NewSession {
            shell: default_shell.to_owned(),
            cwd: None,
            name: None,
            group: None,
        }),
    )];
    if let Some(here) = here {
        let action = Action::NewSession {
            shell: here.shell,
            cwd: here.cwd,
            name: None,
            group: here.group,
        };
        list.push(entry(
            "New tab here",
            "Ctrl+Shift+T",
            EntryKind::Run(action),
        ));
    }
    if git {
        list.push(entry(
            "Switch branch…",
            "",
            EntryKind::Run(Action::OpenSwitcher),
        ));
    }
    if os == "windows" {
        for (label, shell) in [
            ("New session: WSL", "wsl"),
            ("New session: PowerShell", "powershell"),
            ("New session: PowerShell 7", "pwsh"),
            ("New session: Command Prompt", "cmd"),
        ] {
            let action = Action::NewSession {
                shell: shell.to_owned(),
                cwd: None,
                name: None,
                group: None,
            };
            list.push(entry(label, "", EntryKind::Run(action)));
        }
    }
    for profile in profiles {
        let action = Action::NewSession {
            shell: profile
                .shell
                .clone()
                .unwrap_or_else(|| default_shell.to_owned()),
            cwd: profile.cwd.clone(),
            name: Some(profile.name.clone()),
            group: None,
        };
        list.push(entry(
            &format!("Profile: {}", profile.name),
            profile.cwd.as_deref().unwrap_or(""),
            EntryKind::Run(action),
        ));
    }
    list.push(entry(
        "New session in folder…",
        "",
        EntryKind::AskFolder {
            shell: default_shell.to_owned(),
        },
    ));
    for (label, section) in [
        ("Settings", None),
        ("Settings: Workspaces", Some(Section::Workspaces)),
        ("Settings: Updates", Some(Section::Updates)),
        ("Settings: General", Some(Section::General)),
    ] {
        let action = Action::OpenSettings(section.unwrap_or(Section::Workspaces));
        let hint = if section.is_none() { "Ctrl+," } else { "" };
        list.push(entry(label, hint, EntryKind::Run(action)));
    }
    list.push(entry(
        "Edit workspace…",
        "",
        EntryKind::Run(Action::EditWorkspace),
    ));
    list.push(entry(
        "Delete workspace…",
        "",
        EntryKind::Run(Action::PickWorkspaceToDelete),
    ));
    list.push(entry("New workspace…", "", EntryKind::AskWorkspaceName));
    list.push(entry(
        "New workspace in folder…",
        "",
        EntryKind::AskWorkspaceFolder,
    ));
    list.push(entry(
        "Save as workspace…",
        "",
        EntryKind::Run(Action::SaveAsWorkspace),
    ));
    list.push(entry(
        "Add to workspace…",
        "",
        EntryKind::Run(Action::AddToWorkspace),
    ));
    list.extend([
        shortcut_entry("Next session", "Ctrl+Tab", Shortcut::NextSession),
        shortcut_entry("Previous session", "Ctrl+Shift+Tab", Shortcut::PrevSession),
        shortcut_entry("Split pane", "Ctrl+Shift+D", Shortcut::Split),
        shortcut_entry("Next layout preset", "Ctrl+Shift+G", Shortcut::CyclePreset),
        shortcut_entry(
            "Show or hide the side panel",
            "Ctrl+Shift+B",
            Shortcut::ToggleRightPanel,
        ),
        shortcut_entry(
            "Show the full or the compact sidebar",
            "Ctrl+Shift+E",
            Shortcut::ToggleSidebar,
        ),
        shortcut_entry(
            "Open the oldest attention item",
            "Ctrl+Shift+A",
            Shortcut::OpenAttention,
        ),
        shortcut_entry("Copy", "Ctrl+Shift+C", Shortcut::Copy),
        shortcut_entry("Paste", "Ctrl+Shift+V", Shortcut::Paste),
        shortcut_entry("Find in scrollback", "Ctrl+Shift+F", Shortcut::Find),
        shortcut_entry("Zoom in", "Ctrl+=", Shortcut::ZoomIn),
        shortcut_entry("Zoom out", "Ctrl+-", Shortcut::ZoomOut),
        shortcut_entry("Reset zoom", "Ctrl+0", Shortcut::ZoomReset),
        shortcut_entry("Rename session…", "Ctrl+Shift+R", Shortcut::Rename),
        shortcut_entry("Close session", "Ctrl+Shift+W", Shortcut::KillFocused),
        entry("Reload config", "", EntryKind::Run(Action::ReloadConfig)),
        entry(
            "Check for updates",
            "",
            EntryKind::Run(Action::CheckUpdates),
        ),
        entry("Update MENEL", "", EntryKind::Run(Action::InstallUpdate)),
    ]);
    list
}

/// Replaces "New session: WSL" with one entry per distro, as it opens one of them. It stays while
/// the distros are not known.
pub fn name_distros(list: &mut Vec<Entry>, distros: &Distros) {
    let Some(at) = list.iter().position(|e| e.label == "New session: WSL") else {
        return;
    };
    if distros.names.is_empty() {
        return;
    }
    let entries = distros.names.iter().map(|d| {
        let action = Action::NewSession {
            shell: format!("wsl:{d}"),
            cwd: None,
            name: None,
            group: None,
        };
        let hint = if distros.is_default(d) {
            "default distro"
        } else {
            ""
        };
        entry(
            &format!("New session: WSL {d}"),
            hint,
            EntryKind::Run(action),
        )
    });
    list.splice(at..=at, entries);
}

/// "Restart lost sessions", first in the list, for `lost` sessions; the app adds it while there
/// are any and the host can restart them.
pub fn restart_lost_entry(lost: usize) -> Entry {
    let hint = match lost {
        1 => "1 session".to_owned(),
        n => format!("{n} sessions"),
    };
    entry(
        "Restart lost sessions",
        &hint,
        EntryKind::Run(Action::RestartLost),
    )
}

/// What choosing a row of the list of workspaces does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    Edit,
    Add,
    Delete,
}

#[derive(Debug, Clone)]
enum Mode {
    Commands,
    Folder(Box<FolderPicker>),
    Workspaces(Option<Vec<KnownItem>>),
    Rename,
    WorkspaceName,
    SaveAsName,
    ConfirmPaste { text: String, lines: usize },
    Switcher(Box<Switcher>),
}

/// Open palette state.
#[derive(Debug, Clone)]
pub struct Palette {
    entries: Vec<Entry>,
    query: String,
    selected: usize,
    mode: Mode,
    pick: Pick,
}

impl Palette {
    pub fn rename(current: &str) -> Self {
        Self {
            entries: Vec::new(),
            query: current.to_owned(),
            selected: 0,
            mode: Mode::Rename,
            pick: Pick::Edit,
        }
    }

    /// The palette opened on a paste confirmation for `text` (`lines` lines), with two items:
    /// `"Paste <lines> lines"` (selected) and `"Cancel"`. Enter or a click on the first runs
    /// `Action::Paste`; on `"Cancel"`, or Esc, it closes. Typing does nothing.
    pub fn confirm_paste(text: String, lines: usize) -> Self {
        Self {
            entries: Vec::new(),
            query: String::new(),
            selected: 0,
            mode: Mode::ConfirmPaste { text, lines },
            pick: Pick::Edit,
        }
    }

    /// The palette opened on the folder picker alone: `Esc` closes it.
    pub fn folder(picker: FolderPicker) -> Self {
        Self {
            entries: Vec::new(),
            query: String::new(),
            selected: 0,
            mode: Mode::Folder(Box::new(picker)),
            pick: Pick::Edit,
        }
    }

    /// Shows the folder picker in this palette. The command list stays behind it, so `Esc`
    /// returns to it, or closes when there is none.
    pub fn open_folder(&mut self, picker: FolderPicker) {
        self.mode = Mode::Folder(Box::new(picker));
        self.query.clear();
        self.selected = 0;
    }

    /// The worker's listing for the open folder picker.
    pub fn set_listing(
        &mut self,
        ticket: u64,
        result: Result<crate::folder_io::Listing, String>,
    ) -> Outcome {
        match &mut self.mode {
            Mode::Folder(fp) => fp.set_listing(ticket, result),
            _ => Outcome::Stay,
        }
    }

    pub fn set_folder_systems(&mut self, systems: Vec<crate::folders::System>) {
        if let Mode::Folder(fp) = &mut self.mode {
            fp.set_systems(systems);
        }
    }

    pub fn add_folder_places(&mut self, places: Vec<Place>) {
        if let Mode::Folder(fp) = &mut self.mode {
            fp.add_places(places);
        }
    }

    /// A click on a control of the folder picker.
    pub fn folder_hit(&mut self, hit: &FolderHit) -> Outcome {
        match &mut self.mode {
            Mode::Folder(fp) => fp.hit(hit),
            _ => Outcome::Stay,
        }
    }

    /// The palette opened on the branch switcher of `seed`'s session, loading until
    /// [`Palette::set_branches`].
    pub fn switcher(seed: Seed) -> Self {
        Self {
            entries: Vec::new(),
            query: String::new(),
            selected: 0,
            mode: Mode::Switcher(Box::new(Switcher::new(seed))),
            pick: Pick::Edit,
        }
    }

    /// The palette opened on the list of known workspaces, loading until
    /// [`Palette::set_workspaces`].
    pub fn workspaces() -> Self {
        Self {
            entries: Vec::new(),
            query: String::new(),
            selected: 0,
            mode: Mode::Workspaces(None),
            pick: Pick::Edit,
        }
    }

    /// Like [`Palette::workspaces`], for "Add to workspace…": a row runs
    /// `Action::AddToWorkspaceFile`, and there is no folder row.
    pub fn workspaces_to_add() -> Self {
        Self {
            pick: Pick::Add,
            ..Self::workspaces()
        }
    }

    /// Like [`Palette::workspaces`], for "Delete workspace…": a row runs
    /// `Action::DeleteWorkspace`, and there is no folder row.
    pub fn workspaces_to_delete() -> Self {
        Self {
            pick: Pick::Delete,
            ..Self::workspaces()
        }
    }

    /// The palette opened on the name prompt of "New workspace…". Enter runs
    /// `Action::NewWorkspace`, Esc closes.
    pub fn workspace_name() -> Self {
        Self {
            entries: Vec::new(),
            query: String::new(),
            selected: 0,
            mode: Mode::WorkspaceName,
            pick: Pick::Edit,
        }
    }

    /// The palette opened on the name prompt of "Save as workspace…", with `suggested` as the
    /// query. Enter runs `Action::SaveAsNamed`, Esc closes.
    pub fn save_as_name(suggested: &str) -> Self {
        Self {
            entries: Vec::new(),
            query: suggested.to_owned(),
            selected: 0,
            mode: Mode::SaveAsName,
            pick: Pick::Edit,
        }
    }

    /// True while the palette shows the list of workspaces and waits for it.
    pub fn waits_for_workspaces(&self) -> bool {
        matches!(self.mode, Mode::Workspaces(None))
    }

    /// Gives the waiting list of workspaces its items.
    pub fn set_workspaces(&mut self, items: Vec<KnownItem>) {
        if let Mode::Workspaces(slot @ None) = &mut self.mode {
            *slot = Some(items);
            self.selected = 0;
        }
    }

    /// Gives the open switcher of `session` the host's list of branches.
    pub fn set_branches(&mut self, session: SessionId, branches: Branches) {
        if let Mode::Switcher(sw) = &mut self.mode
            && sw.session() == session
        {
            sw.set_branches(branches);
        }
    }

    /// Holds the switch the switcher just asked for until the user confirms; `text` names the
    /// agents working in the folder.
    pub fn confirm_switch(&mut self, text: String) {
        if let Mode::Switcher(sw) = &mut self.mode {
            sw.confirm(text);
        }
    }

    /// Hands the host's `GitDone` to the switcher that waits for it. `None` when none does.
    pub fn git_done(
        &mut self,
        session: SessionId,
        result: &Result<String, GitError>,
    ) -> Option<Outcome> {
        match &mut self.mode {
            Mode::Switcher(sw) => sw.done(session, result),
            _ => None,
        }
    }

    /// A click on the "Open as tab" button of switcher row `index`.
    pub fn click_action(&mut self, index: usize) -> Outcome {
        match &mut self.mode {
            Mode::Switcher(sw) => sw.click_tab(index),
            _ => Outcome::Stay,
        }
    }

    pub fn new(entries: Vec<Entry>) -> Self {
        Self {
            entries,
            query: String::new(),
            selected: 0,
            mode: Mode::Commands,
            pick: Pick::Edit,
        }
    }

    /// Handles a key press. Text keys (no Ctrl, no Alt) edit the query.
    pub fn key(&mut self, key: &Key, mods: Mods) -> Outcome {
        if keys::shortcut(key, mods) == Some(Shortcut::Palette) {
            return Outcome::Close;
        }
        if let Mode::Switcher(sw) = &mut self.mode {
            return sw.key(key, mods);
        }
        if let Mode::Folder(fp) = &mut self.mode {
            if !matches!(key, Key::Escape) {
                return fp.key(key, mods);
            }
            if self.entries.is_empty() {
                return Outcome::Close;
            }
            self.back_to_commands();
            return Outcome::Stay;
        }
        match key {
            Key::Escape => match self.mode {
                Mode::Folder(_)
                | Mode::Commands
                | Mode::Rename
                | Mode::ConfirmPaste { .. }
                | Mode::Switcher(_)
                | Mode::SaveAsName
                | Mode::Workspaces(_) => Outcome::Close,
                Mode::WorkspaceName if self.entries.is_empty() => Outcome::Close,
                Mode::WorkspaceName => {
                    self.back_to_commands();
                    Outcome::Stay
                }
            },
            Key::Enter => match &self.mode {
                Mode::Commands => self.choose(self.selected_index()),
                Mode::Rename => {
                    let name = self.query.trim();
                    if name.is_empty() {
                        return Outcome::Stay;
                    }
                    Outcome::Run(Action::Rename {
                        name: name.to_owned(),
                    })
                }
                Mode::WorkspaceName | Mode::SaveAsName => {
                    let name = self.query.trim();
                    if name.is_empty() {
                        return Outcome::Stay;
                    }
                    if !workspace::valid_name(name) {
                        return Outcome::Request(Action::Notify(
                            "Workspace names use a-z, 0-9, . _ - (up to 32), starting with a letter or digit"
                                .to_owned(),
                        ));
                    }
                    let name = name.to_owned();
                    Outcome::Run(if matches!(self.mode, Mode::SaveAsName) {
                        Action::SaveAsNamed { name }
                    } else {
                        Action::NewWorkspace { name }
                    })
                }
                Mode::ConfirmPaste { .. } => self.choose_paste(self.selected),
                Mode::Switcher(_) => Outcome::Stay,
                Mode::Workspaces(_) => self.choose_workspace(self.selected),
                Mode::Folder(_) => Outcome::Stay,
            },
            Key::Up => self.step(false),
            Key::Down => self.step(true),
            Key::Backspace | Key::Char(_)
                if matches!(self.mode, Mode::ConfirmPaste { .. } | Mode::Workspaces(_)) =>
            {
                Outcome::Stay
            }
            Key::Backspace => {
                self.query.pop();
                self.selected = 0;
                Outcome::Stay
            }
            Key::Char(s) if !mods.ctrl && !mods.alt => {
                self.query.push_str(s);
                self.selected = 0;
                Outcome::Stay
            }
            _ => Outcome::Stay,
        }
    }

    /// Appends committed text (IME, paste) to the query. The folder picker may ask for a folder.
    pub fn insert_text(&mut self, text: &str) -> Outcome {
        match &mut self.mode {
            Mode::ConfirmPaste { .. } | Mode::Workspaces(_) => return Outcome::Stay,
            Mode::Switcher(sw) => {
                sw.insert_text(text);
                return Outcome::Stay;
            }
            Mode::Folder(fp) => return fp.insert_text(text),
            _ => {}
        }
        self.query.extend(text.chars().filter(|c| !c.is_control()));
        self.selected = 0;
        Outcome::Stay
    }

    /// A click on item `index` of the last [`Palette::view`].
    pub fn click(&mut self, index: usize) -> Outcome {
        match &mut self.mode {
            Mode::Commands => self.choose(Some(index)),
            Mode::ConfirmPaste { .. } => self.choose_paste(index),
            Mode::Switcher(sw) => sw.click(index),
            Mode::Workspaces(_) => self.choose_workspace(index),
            Mode::Folder(fp) => fp.click(index),
            Mode::Rename | Mode::WorkspaceName | Mode::SaveAsName => Outcome::Stay,
        }
    }

    pub fn view(&self) -> PaletteView {
        match &self.mode {
            Mode::Switcher(sw) => PaletteView {
                prompt: String::new(),
                query: String::new(),
                placeholder: String::new(),
                items: Vec::new(),
                selected: None,
                switcher: Some(sw.view()),
                folder: None,
            },
            Mode::Commands => {
                let items: Vec<PaletteItem> = self
                    .matching()
                    .into_iter()
                    .map(|i| PaletteItem {
                        label: self.entries[i].label.clone(),
                        hint: self.entries[i].hint.clone(),
                    })
                    .collect();
                let selected = (!items.is_empty()).then(|| self.selected.min(items.len() - 1));
                PaletteView {
                    prompt: "Commands".to_owned(),
                    query: self.query.clone(),
                    placeholder: "Type to filter".to_owned(),
                    items,
                    selected,
                    switcher: None,
                    folder: None,
                }
            }
            Mode::Rename => PaletteView {
                prompt: "Rename".to_owned(),
                query: self.query.clone(),
                placeholder: "Type a new name · Enter renames · Esc cancels".to_owned(),
                items: Vec::new(),
                selected: None,
                switcher: None,
                folder: None,
            },
            Mode::WorkspaceName => PaletteView {
                prompt: "Name".to_owned(),
                query: self.query.clone(),
                placeholder: "Type a workspace name · Enter opens the editor on a new file in your workspaces folder · Esc goes back".to_owned(),
                items: Vec::new(),
                selected: None,
                switcher: None,
                folder: None,
            },
            Mode::SaveAsName => PaletteView {
                prompt: "Name".to_owned(),
                query: self.query.clone(),
                placeholder: "Type a workspace name · Enter opens the editor with the open sessions · Esc closes".to_owned(),
                items: Vec::new(),
                selected: None,
                switcher: None,
                folder: None,
            },
            Mode::ConfirmPaste { lines, .. } => PaletteView {
                prompt: "Paste".to_owned(),
                query: String::new(),
                placeholder: "The shell runs each line · Enter pastes · Esc cancels".to_owned(),
                items: vec![
                    PaletteItem {
                        label: if *lines == 1 {
                            "Paste 1 line".to_owned()
                        } else {
                            format!("Paste {lines} lines")
                        },
                        hint: "Enter".to_owned(),
                    },
                    PaletteItem {
                        label: "Cancel".to_owned(),
                        hint: "Esc".to_owned(),
                    },
                ],
                selected: Some(self.selected.min(1)),
                switcher: None,
                folder: None,
            },
            Mode::Folder(fp) => PaletteView {
                prompt: "Folder".to_owned(),
                query: String::new(),
                placeholder: String::new(),
                items: Vec::new(),
                selected: None,
                switcher: None,
                folder: Some(fp.view()),
            },
            Mode::Workspaces(known) => {
                let items: Vec<PaletteItem> = match known {
                    None => vec![PaletteItem {
                        label: "Loading…".to_owned(),
                        hint: String::new(),
                    }],
                    Some(known) => known
                        .iter()
                        .map(|k| PaletteItem {
                            label: k.name.clone(),
                            hint: k.path.display().to_string(),
                        })
                        .chain((self.pick == Pick::Edit).then(|| PaletteItem {
                            label: "Open workspace in folder…".to_owned(),
                            hint: String::new(),
                        }))
                        .collect(),
                };
                let selected = known
                    .is_some()
                    .then(|| self.selected.min(items.len().saturating_sub(1)));
                PaletteView {
                    prompt: "Workspaces".to_owned(),
                    query: String::new(),
                    placeholder: match self.pick {
                        Pick::Edit => "Enter opens the menel.toml · Esc closes",
                        Pick::Add => "Enter adds the tab to the workspace · Esc closes",
                        Pick::Delete => "Enter asks before deleting the workspace · Esc closes",
                    }
                    .to_owned(),
                    items,
                    selected,
                    switcher: None,
                    folder: None,
                }
            }
        }
    }

    fn back_to_commands(&mut self) {
        self.mode = Mode::Commands;
        self.query.clear();
        self.selected = 0;
    }

    /// Indices into `entries` of the entries whose label contains every query word.
    fn matching(&self) -> Vec<usize> {
        let query = self.query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        (0..self.entries.len())
            .filter(|&i| {
                let label = self.entries[i].label.to_lowercase();
                words.iter().all(|w| label.contains(w))
            })
            .collect()
    }

    /// The selected position within the matches, `None` when nothing matches.
    fn selected_index(&self) -> Option<usize> {
        let len = self.matching().len();
        (len > 0).then(|| self.selected.min(len - 1))
    }

    fn step(&mut self, down: bool) -> Outcome {
        if matches!(self.mode, Mode::ConfirmPaste { .. }) {
            self.selected = 1 - self.selected.min(1);
            return Outcome::Stay;
        }
        if let Mode::Workspaces(Some(known)) = &self.mode {
            let len = (known.len() + usize::from(self.pick == Pick::Edit)).max(1);
            let current = self.selected.min(len - 1);
            self.selected = if down {
                (current + 1) % len
            } else {
                (current + len - 1) % len
            };
            return Outcome::Stay;
        }
        if let (Mode::Commands, Some(current)) = (&self.mode, self.selected_index()) {
            let len = self.matching().len();
            self.selected = if down {
                (current + 1) % len
            } else {
                (current + len - 1) % len
            };
        }
        Outcome::Stay
    }

    /// Item 0 pastes, any other closes.
    fn choose_paste(&self, index: usize) -> Outcome {
        match &self.mode {
            Mode::ConfirmPaste { text, .. } if index == 0 => {
                Outcome::Run(Action::Paste { text: text.clone() })
            }
            _ => Outcome::Close,
        }
    }

    /// Row `index` of the workspace list: a known workspace opens, the last row asks for a folder.
    fn choose_workspace(&mut self, index: usize) -> Outcome {
        let Mode::Workspaces(Some(known)) = &self.mode else {
            return Outcome::Stay;
        };
        if let Some(item) = known.get(index) {
            let path = item.path.clone();
            return Outcome::Run(match self.pick {
                Pick::Edit => Action::OpenWorkspaceFile { path },
                Pick::Add => Action::AddToWorkspaceFile { path },
                Pick::Delete => Action::DeleteWorkspace { path },
            });
        }
        if self.pick != Pick::Edit {
            return Outcome::Stay;
        }
        Outcome::Request(Action::PickFolder(PickFor::Workspace))
    }

    /// Chooses the item at `position` of the current matches.
    fn choose(&mut self, position: Option<usize>) -> Outcome {
        let Some(index) = position.and_then(|p| self.matching().get(p).copied()) else {
            return Outcome::Stay;
        };
        match self.entries[index].what.clone() {
            EntryKind::Run(action) => Outcome::Run(action),
            EntryKind::AskFolder { shell } => {
                Outcome::Request(Action::PickFolder(PickFor::Session { shell }))
            }
            EntryKind::AskWorkspaceName => {
                self.mode = Mode::WorkspaceName;
                self.query.clear();
                self.selected = 0;
                Outcome::Stay
            }
            EntryKind::AskWorkspaceFolder => {
                Outcome::Request(Action::PickFolder(PickFor::Workspace))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::System;

    const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
    };

    fn labels(p: &Palette) -> Vec<String> {
        p.view().items.into_iter().map(|i| i.label).collect()
    }

    #[test]
    fn the_distros_take_the_place_of_plain_wsl() {
        let mut list = entries("wsl", &[], "windows", None, false);
        let names = ["Ubuntu", "Ubuntu-26.04"].map(str::to_owned).to_vec();
        name_distros(&mut list, &Distros::new(names, Some("Ubuntu".into())));
        let rows: Vec<_> = list[1..4]
            .iter()
            .map(|e| (e.label.as_str(), e.hint.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("New session: WSL Ubuntu", "default distro"),
                ("New session: WSL Ubuntu-26.04", ""),
                ("New session: PowerShell", "")
            ]
        );
        assert!(matches!(
            &list[2].what,
            EntryKind::Run(Action::NewSession { shell, .. }) if shell == "wsl:Ubuntu-26.04"
        ));
    }

    #[test]
    fn plain_wsl_stays_while_the_distros_are_not_known() {
        let mut list = entries("wsl", &[], "windows", None, false);
        name_distros(&mut list, &Distros::default());
        assert_eq!(list[1].label, "New session: WSL");
    }

    fn type_text(p: &mut Palette, text: &str) {
        for c in text.chars() {
            p.key(&Key::Char(c.to_string()), NONE);
        }
    }

    fn palette() -> Palette {
        Palette::new(entries("wsl", &[], "windows", None, false))
    }

    #[test]
    fn windows_and_linux_lists() {
        let win = entries("wsl", &[], "windows", None, false);
        let lin = entries("bash", &[], "linux", None, false);
        assert_eq!(win.len(), 34);
        assert_eq!(lin.len(), 30);
        assert_eq!(win[0].label, "New session");
        assert_eq!(win[0].hint, "");
        assert_eq!(win[1].label, "New session: WSL");
        assert_eq!(win[4].label, "New session: Command Prompt");
        assert_eq!(win[5].label, "New session in folder…");
        assert_eq!(lin[1].label, "New session in folder…");
        assert_eq!(lin[lin.len() - 3].label, "Reload config");
        assert_eq!(lin[lin.len() - 2].label, "Check for updates");
        assert_eq!(lin.last().unwrap().label, "Update MENEL");
        assert_eq!(
            win[2].what,
            EntryKind::Run(Action::NewSession {
                shell: "powershell".into(),
                cwd: None,
                name: None,
                group: None
            })
        );
    }

    #[test]
    fn switch_branch_is_listed_only_with_git_info() {
        let with = entries("bash", &[], "linux", None, true);
        let without = entries("bash", &[], "linux", None, false);
        let entry = with.iter().find(|e| e.label == "Switch branch…").unwrap();
        assert_eq!(entry.what, EntryKind::Run(Action::OpenSwitcher));
        assert!(without.iter().all(|e| e.label != "Switch branch…"));
        assert_eq!(without.len() + 1, with.len());
    }

    fn seed() -> Seed {
        Seed {
            session: SessionId(4),
            root: "/src/api".into(),
            chip: crate::view::vm::GitChip {
                label: "main".into(),
                changed: 0,
                ahead: 0,
                behind: 0,
            },
            kind: menel_ipc::msg::SessionKind::Native,
            home: None,
        }
    }

    fn branches() -> Branches {
        Branches {
            local: vec![
                menel_ipc::msg::GitBranch {
                    name: "main".into(),
                    current: true,
                    worktree: None,
                },
                menel_ipc::msg::GitBranch {
                    name: "fix".into(),
                    current: false,
                    worktree: None,
                },
            ],
            remote: Vec::new(),
            worktrees: Vec::new(),
        }
    }

    #[test]
    fn the_switcher_is_a_palette_mode_that_loads_then_lists() {
        let mut p = Palette::switcher(seed());
        let v = p.view();
        assert_eq!(v.items.len(), 0);
        let sw = v.switcher.expect("switcher view");
        assert_eq!(
            (sw.repo.as_str(), sw.body),
            ("api", crate::view::vm::SwitcherBody::Loading)
        );
        p.set_branches(SessionId(9), branches());
        assert_eq!(
            p.view().switcher.unwrap().body,
            crate::view::vm::SwitcherBody::Loading,
            "an answer for another session is ignored"
        );
        p.set_branches(SessionId(4), branches());
        assert!(matches!(
            p.view().switcher.unwrap().body,
            crate::view::vm::SwitcherBody::List { .. }
        ));
    }

    #[test]
    fn switcher_keys_reach_the_switcher() {
        let mut p = Palette::switcher(seed());
        p.set_branches(SessionId(4), branches());
        p.insert_text("fi");
        assert_eq!(p.view().switcher.unwrap().query, "fi");
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Request(Action::GitSwitch {
                session: SessionId(4),
                branch: "fix".into(),
                forced: false
            })
        );
        assert_eq!(p.key(&Key::Escape, NONE), Outcome::Close);
        let mut p = Palette::switcher(seed());
        let shortcut = Mods {
            ctrl: true,
            shift: true,
            alt: false,
        };
        assert_eq!(p.key(&Key::Char("p".into()), shortcut), Outcome::Close);
    }

    #[test]
    fn git_done_only_reaches_a_switcher_that_waits() {
        let ok = Ok("done".to_owned());
        assert_eq!(palette().git_done(SessionId(4), &ok), None);
        let mut p = Palette::switcher(seed());
        p.set_branches(SessionId(4), branches());
        assert_eq!(p.git_done(SessionId(4), &ok), None);
        p.key(&Key::Enter, NONE);
        assert_eq!(
            p.git_done(SessionId(4), &ok),
            Some(Outcome::Run(Action::Notify("done".into())))
        );
    }

    #[test]
    fn the_open_as_tab_button_reaches_the_switcher() {
        let mut p = Palette::switcher(seed());
        p.set_branches(SessionId(4), branches());
        assert!(matches!(
            p.click_action(2),
            Outcome::Request(Action::GitWorktree { .. })
        ));
        assert_eq!(palette().click_action(0), Outcome::Stay);
    }

    #[test]
    fn new_tab_here_follows_the_focused_tab() {
        let here = Here {
            shell: "wsl:Ubuntu".to_owned(),
            cwd: Some("/home/u/src".to_owned()),
            shown: Some("~/src".to_owned()),
            group: Some("api".to_owned()),
        };
        let list = entries("bash", &[], "linux", Some(here), false);
        assert_eq!(list[0].label, "New session");
        assert_eq!(list[1].label, "New tab here");
        assert_eq!(list[1].hint, "Ctrl+Shift+T");
        assert_eq!(list[0].hint, "");
        assert_eq!(
            list[1].what,
            EntryKind::Run(Action::NewSession {
                shell: "wsl:Ubuntu".into(),
                cwd: Some("/home/u/src".into()),
                name: None,
                group: Some("api".into())
            })
        );
        let without = entries("bash", &[], "linux", None, false);
        assert!(without.iter().all(|e| e.label != "New tab here"));
        assert_eq!(without.len() + 1, list.len());
    }

    #[test]
    fn profiles_map_to_sessions() {
        let profiles = [
            Profile {
                name: "api".into(),
                shell: None,
                cwd: Some("~/api".into()),
            },
            Profile {
                name: "ops".into(),
                shell: Some("pwsh".into()),
                cwd: None,
            },
        ];
        let list = entries("bash", &profiles, "linux", None, false);
        assert_eq!(list[1].label, "Profile: api");
        assert_eq!(list[1].hint, "~/api");
        assert_eq!(
            list[1].what,
            EntryKind::Run(Action::NewSession {
                shell: "bash".into(),
                cwd: Some("~/api".into()),
                name: Some("api".into()),
                group: None
            })
        );
        assert_eq!(list[2].hint, "");
        assert_eq!(
            list[2].what,
            EntryKind::Run(Action::NewSession {
                shell: "pwsh".into(),
                cwd: None,
                name: Some("ops".into()),
                group: None
            })
        );
    }

    #[test]
    fn split_pane_is_listed_with_its_shortcut() {
        let mut p = palette();
        type_text(&mut p, "split");
        assert_eq!(labels(&p), ["Split pane"]);
        assert_eq!(p.view().items[0].hint, "Ctrl+Shift+D");
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::Shortcut(Shortcut::Split))
        );
    }

    #[test]
    fn filters_by_words_ignoring_case() {
        let mut p = palette();
        assert_eq!(p.view().items.len(), 34);
        type_text(&mut p, "ZOOM");
        assert_eq!(labels(&p), ["Zoom in", "Zoom out", "Reset zoom"]);
        type_text(&mut p, " rE");
        assert_eq!(labels(&p), ["Reset zoom"]);
        let mut p = palette();
        type_text(&mut p, "session power");
        assert_eq!(
            labels(&p),
            ["New session: PowerShell", "New session: PowerShell 7"]
        );
        type_text(&mut p, "zzz");
        assert!(p.view().items.is_empty());
        assert_eq!(p.view().selected, None);
    }

    #[test]
    fn selection_wraps() {
        let mut p = palette();
        assert_eq!(p.view().selected, Some(0));
        assert_eq!(p.key(&Key::Up, NONE), Outcome::Stay);
        assert_eq!(p.view().selected, Some(33));
        p.key(&Key::Down, NONE);
        assert_eq!(p.view().selected, Some(0));
        p.key(&Key::Down, NONE);
        assert_eq!(p.view().selected, Some(1));
    }

    #[test]
    fn enter_runs_shortcut_entry() {
        let mut p = palette();
        type_text(&mut p, "paste");
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::Shortcut(Shortcut::Paste))
        );
        let mut p = palette();
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::NewSession {
                shell: "wsl".into(),
                cwd: None,
                name: None,
                group: None
            })
        );
        type_text(&mut p, "nothing matches");
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Stay);
    }

    fn seed_of(os: &str, system: System) -> crate::folder_picker::Seed {
        crate::folder_picker::Seed {
            purpose: PickFor::Workspace,
            systems: Vec::new(),
            system,
            dir: None,
            fixed: false,
            native_shell: "bash".into(),
            places: Vec::new(),
            os: os.to_owned(),
        }
    }

    fn picker(os: &str, system: System) -> FolderPicker {
        FolderPicker::new(seed_of(os, system)).0
    }

    fn listed(dir: &str, names: &[&str]) -> crate::folder_io::Listing {
        crate::folder_io::Listing {
            place: Place {
                system: System::Native,
                dir: dir.to_owned(),
            },
            home: Some("/home/dev".to_owned()),
            folders: names
                .iter()
                .map(|n| crate::folder_io::Folder {
                    name: (*n).to_owned(),
                    workspace: false,
                })
                .collect(),
        }
    }

    /// The palette with the command list, over a picker whose first listing is `/home/dev`.
    fn folder_palette(with_commands: bool) -> Palette {
        let mut p = if with_commands {
            palette()
        } else {
            Palette::workspaces()
        };
        let (mut fp, req) = FolderPicker::new(seed_of("linux", System::Native));
        let _ = fp.set_listing(req.ticket, Ok(listed("/home/dev", &["api", "web"])));
        p.open_folder(fp);
        p
    }

    #[test]
    fn folder_flow() {
        let mut p = palette();
        type_text(&mut p, "in folder");
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Request(Action::PickFolder(PickFor::Session {
                shell: "wsl".into()
            }))
        );
        assert_eq!(p.view().prompt, "Commands", "the app opens the picker");
        p.open_folder(picker("linux", System::Native));
        let v = p.view();
        assert_eq!(v.prompt, "Folder");
        assert!(v.items.is_empty() && v.selected.is_none());
        assert!(v.folder.is_some());
        assert_eq!(p.key(&Key::Escape, NONE), Outcome::Stay);
        let v = p.view();
        assert_eq!((v.prompt.as_str(), v.query.as_str()), ("Commands", ""));
        assert!(v.folder.is_none());
        assert_eq!(p.key(&Key::Escape, NONE), Outcome::Close);
    }

    #[test]
    fn a_picker_opened_alone_closes_with_escape() {
        let mut p = Palette::folder(picker("linux", System::Native));
        assert_eq!(p.view().prompt, "Folder");
        assert_eq!(p.key(&Key::Escape, NONE), Outcome::Close);
    }

    #[test]
    fn the_picker_gets_keys_text_clicks_and_listings() {
        let mut p = folder_palette(true);
        assert_eq!(p.insert_text("we"), Outcome::Stay);
        let v = p.view().folder.unwrap();
        assert_eq!(v.query, "we");
        assert_eq!(v.rows.len(), 1);
        p.key(&Key::Backspace, NONE);
        p.key(&Key::Backspace, NONE);
        assert_eq!(p.view().folder.unwrap().rows.len(), 3);
        assert!(matches!(
            p.click(2),
            Outcome::Request(Action::ListFolder(r)) if r.dir.as_deref() == Some("/home/dev/web")
        ));
        assert!(matches!(
            p.folder_hit(&FolderHit::Crumb(1)),
            Outcome::Request(Action::ListFolder(_))
        ));
        assert_eq!(
            p.set_listing(0, Ok(listed("/", &[]))),
            Outcome::Stay,
            "no such ticket"
        );
    }

    #[test]
    fn the_picker_chooses_with_ctrl_enter() {
        let mut p = folder_palette(true);
        let ctrl = Mods { ctrl: true, ..NONE };
        assert_eq!(
            p.key(&Key::Enter, ctrl),
            Outcome::Run(Action::OpenWorkspaceDir {
                dir: "/home/dev".into(),
                shell: None
            })
        );
        assert_eq!(
            p.folder_hit(&FolderHit::Use),
            Outcome::Run(Action::OpenWorkspaceDir {
                dir: "/home/dev".into(),
                shell: None
            })
        );
    }

    #[test]
    fn the_other_modes_ignore_the_picker_calls() {
        let mut p = palette();
        assert_eq!(p.folder_hit(&FolderHit::Use), Outcome::Stay);
        assert_eq!(p.set_listing(1, Ok(listed("/", &[]))), Outcome::Stay);
        p.set_folder_systems(Vec::new());
        p.add_folder_places(Vec::new());
        assert!(p.view().folder.is_none());
    }

    #[test]
    fn find_and_rename_entries_are_listed() {
        let mut p = palette();
        type_text(&mut p, "find");
        assert_eq!(labels(&p), ["Find in scrollback"]);
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::Shortcut(Shortcut::Find))
        );
        let mut p = palette();
        type_text(&mut p, "rename");
        assert_eq!(labels(&p), ["Rename session…"]);
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::Shortcut(Shortcut::Rename))
        );
    }

    #[test]
    fn rename_prompt_edits_the_current_name() {
        let mut p = Palette::rename("shell-1");
        let v = p.view();
        assert_eq!((v.prompt.as_str(), v.query.as_str()), ("Rename", "shell-1"));
        assert_eq!(
            v.placeholder,
            "Type a new name · Enter renames · Esc cancels"
        );
        assert!(v.items.is_empty() && v.selected.is_none());
        p.key(&Key::Backspace, NONE);
        type_text(&mut p, "A");
        p.insert_text(" b ");
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::Rename {
                name: "shell-A b".into()
            })
        );
    }

    #[test]
    fn rename_blank_stays_and_escape_closes() {
        let mut p = Palette::rename("x");
        p.key(&Key::Backspace, NONE);
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Stay);
        p.insert_text("   ");
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Stay);
        assert_eq!(p.key(&Key::Escape, NONE), Outcome::Close);
    }

    #[test]
    fn rename_ignores_navigation_and_clicks() {
        let mut p = Palette::rename("abc");
        assert_eq!(p.key(&Key::Up, NONE), Outcome::Stay);
        assert_eq!(p.key(&Key::Down, NONE), Outcome::Stay);
        assert_eq!(p.click(0), Outcome::Stay);
        assert_eq!(p.view().query, "abc");
    }

    #[test]
    fn backspace_removes_a_char() {
        let mut p = palette();
        type_text(&mut p, "zoé");
        p.key(&Key::Down, NONE);
        assert_eq!(p.key(&Key::Backspace, NONE), Outcome::Stay);
        assert_eq!(p.view().query, "zo");
        assert_eq!(p.view().selected, Some(0));
        p.key(&Key::Backspace, NONE);
        p.key(&Key::Backspace, NONE);
        assert_eq!(p.key(&Key::Backspace, NONE), Outcome::Stay);
        assert_eq!(p.view().query, "");
    }

    #[test]
    fn click_in_and_out_of_range() {
        let mut p = palette();
        type_text(&mut p, "zoom");
        assert_eq!(
            p.click(1),
            Outcome::Run(Action::Shortcut(Shortcut::ZoomOut))
        );
        assert_eq!(p.click(3), Outcome::Stay);
    }

    #[test]
    fn ctrl_shift_p_closes() {
        let mut p = palette();
        let mods = Mods {
            ctrl: true,
            alt: false,
            shift: true,
        };
        assert_eq!(p.key(&Key::Char("P".into()), mods), Outcome::Close);
        // Ctrl+<letter> does not edit the query.
        let ctrl = Mods { ctrl: true, ..NONE };
        assert_eq!(p.key(&Key::Char("x".into()), ctrl), Outcome::Stay);
        assert_eq!(p.view().query, "");
    }

    fn paste_palette(lines: usize) -> Palette {
        Palette::confirm_paste("a\nb\n".to_owned(), lines)
    }

    fn pasted() -> Outcome {
        Outcome::Run(Action::Paste {
            text: "a\nb\n".into(),
        })
    }

    #[test]
    fn confirm_paste_view() {
        let v = paste_palette(3).view();
        assert_eq!((v.prompt.as_str(), v.query.as_str()), ("Paste", ""));
        assert_eq!(
            v.placeholder,
            "The shell runs each line · Enter pastes · Esc cancels"
        );
        let items: Vec<(&str, &str)> = v
            .items
            .iter()
            .map(|i| (i.label.as_str(), i.hint.as_str()))
            .collect();
        assert_eq!(items, [("Paste 3 lines", "Enter"), ("Cancel", "Esc")]);
        assert_eq!(v.selected, Some(0));
        assert_eq!(paste_palette(1).view().items[0].label, "Paste 1 line");
    }

    #[test]
    fn confirm_paste_enter_and_escape() {
        assert_eq!(paste_palette(2).key(&Key::Enter, NONE), pasted());
        assert_eq!(paste_palette(2).key(&Key::Escape, NONE), Outcome::Close);
        let mut p = paste_palette(2);
        assert_eq!(p.key(&Key::Down, NONE), Outcome::Stay);
        assert_eq!(p.view().selected, Some(1));
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Close);
    }

    #[test]
    fn confirm_paste_selection_wraps() {
        let mut p = paste_palette(2);
        p.key(&Key::Up, NONE);
        assert_eq!(p.view().selected, Some(1));
        p.key(&Key::Up, NONE);
        assert_eq!(p.view().selected, Some(0));
        p.key(&Key::Down, NONE);
        p.key(&Key::Down, NONE);
        assert_eq!(p.view().selected, Some(0));
        assert_eq!(p.key(&Key::Enter, NONE), pasted());
    }

    #[test]
    fn confirm_paste_ignores_typing() {
        let mut p = paste_palette(2);
        assert_eq!(p.key(&Key::Char("x".into()), NONE), Outcome::Stay);
        assert_eq!(p.key(&Key::Backspace, NONE), Outcome::Stay);
        p.insert_text("abc");
        let v = p.view();
        assert_eq!(v.query, "");
        assert_eq!((v.items.len(), v.selected), (2, Some(0)));
        assert_eq!(p.key(&Key::Enter, NONE), pasted());
    }

    #[test]
    fn confirm_paste_clicks() {
        assert_eq!(paste_palette(2).click(0), pasted());
        assert_eq!(paste_palette(2).click(1), Outcome::Close);
    }

    #[test]
    fn confirm_paste_palette_shortcut_closes() {
        let mods = Mods {
            ctrl: true,
            alt: false,
            shift: true,
        };
        assert_eq!(
            paste_palette(2).key(&Key::Char("P".into()), mods),
            Outcome::Close
        );
    }

    #[test]
    fn insert_text_drops_control_chars() {
        let mut p = palette();
        p.key(&Key::Down, NONE);
        p.insert_text("zo\r\n\tom\u{1b}");
        assert_eq!(p.view().query, "zoom");
        assert_eq!(p.view().selected, Some(0));
    }
    #[test]
    fn settings_entries_open_each_section() {
        let list = entries("bash", &[], "linux", None, false);
        let find = |label: &str| list.iter().find(|e| e.label == label).unwrap();
        assert_eq!(find("Settings").hint, "Ctrl+,");
        assert_eq!(
            find("Settings").what,
            EntryKind::Run(Action::OpenSettings(Section::Workspaces))
        );
        for (label, section) in [
            ("Settings: Workspaces", Section::Workspaces),
            ("Settings: Updates", Section::Updates),
            ("Settings: General", Section::General),
        ] {
            assert_eq!(
                find(label).what,
                EntryKind::Run(Action::OpenSettings(section))
            );
        }
    }

    #[test]
    fn the_new_workspace_prompt_opened_directly_closes_on_escape() {
        let mut p = Palette::workspace_name();
        assert_eq!(p.key(&Key::Escape, NONE), Outcome::Close);
        let mut p = Palette::workspace_name();
        type_text(&mut p, "echo");
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::NewWorkspace {
                name: "echo".into()
            })
        );
    }

    #[test]
    fn workspace_entries_are_listed() {
        let list = entries("bash", &[], "linux", None, false);
        let edit = list.iter().find(|e| e.label == "Edit workspace…").unwrap();
        assert_eq!(edit.what, EntryKind::Run(Action::EditWorkspace));
        let new = list
            .iter()
            .find(|e| e.label == "New workspace in folder…")
            .unwrap();
        assert_eq!(new.what, EntryKind::AskWorkspaceFolder);
    }

    #[test]
    fn delete_workspace_lists_the_workspaces_and_runs_its_own_action() {
        let list = entries("bash", &[], "linux", None, false);
        let delete = list
            .iter()
            .find(|e| e.label == "Delete workspace…")
            .unwrap();
        assert_eq!(delete.what, EntryKind::Run(Action::PickWorkspaceToDelete));
        let mut p = Palette::workspaces_to_delete();
        p.set_workspaces(vec![KnownItem {
            name: "echo".into(),
            path: PathBuf::from("/w/echo.toml"),
        }]);
        assert_eq!(p.view().items.len(), 1, "no folder row");
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::DeleteWorkspace {
                path: PathBuf::from("/w/echo.toml")
            })
        );
    }

    #[test]
    fn new_workspace_asks_for_a_folder_and_opens_it() {
        let mut p = palette();
        type_text(&mut p, "new workspace in");
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Request(Action::PickFolder(PickFor::Workspace))
        );
        p.open_folder(picker("linux", System::Native));
        assert_eq!(p.view().prompt, "Folder");
        assert_eq!(p.key(&Key::Escape, NONE), Outcome::Stay);
        assert_eq!(p.view().prompt, "Commands");
    }

    #[test]
    fn new_workspace_asks_only_for_a_valid_name() {
        let mut p = palette();
        type_text(&mut p, "new workspace…");
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Stay);
        assert_eq!(p.view().prompt, "Name");
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Stay, "blank stays");
        p.insert_text("Bad Name");
        assert!(matches!(
            p.key(&Key::Enter, NONE),
            Outcome::Request(Action::Notify(_))
        ));
        assert_eq!(p.view().prompt, "Name", "the prompt stays open");
        for _ in 0.."Bad Name".len() {
            p.key(&Key::Backspace, NONE);
        }
        p.insert_text(" echo ");
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::NewWorkspace {
                name: "echo".into()
            })
        );
        let mut back = palette();
        type_text(&mut back, "new workspace…");
        back.key(&Key::Enter, NONE);
        assert_eq!(back.key(&Key::Escape, NONE), Outcome::Stay);
        assert_eq!(back.view().prompt, "Commands");
    }

    #[test]
    fn the_save_and_add_entries_are_listed() {
        let list = entries("bash", &[], "linux", None, false);
        let save = list
            .iter()
            .find(|e| e.label == "Save as workspace…")
            .unwrap();
        assert_eq!(save.what, EntryKind::Run(Action::SaveAsWorkspace));
        let add = list
            .iter()
            .find(|e| e.label == "Add to workspace…")
            .unwrap();
        assert_eq!(add.what, EntryKind::Run(Action::AddToWorkspace));
    }

    #[test]
    fn save_as_asks_for_a_valid_name_starting_from_the_suggestion() {
        let mut p = Palette::save_as_name("echo");
        let v = p.view();
        assert_eq!((v.prompt.as_str(), v.query.as_str()), ("Name", "echo"));
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::SaveAsNamed {
                name: "echo".into()
            })
        );
        p.insert_text(" Bad");
        assert!(matches!(
            p.key(&Key::Enter, NONE),
            Outcome::Request(Action::Notify(_))
        ));
        assert_eq!(p.key(&Key::Escape, NONE), Outcome::Close);
    }

    #[test]
    fn adding_to_a_workspace_lists_the_known_ones_without_a_folder_row() {
        let mut p = Palette::workspaces_to_add();
        assert!(p.waits_for_workspaces());
        p.set_workspaces(known());
        assert_eq!(labels(&p), ["acl", "shop"]);
        p.key(&Key::Down, NONE);
        p.key(&Key::Down, NONE);
        assert_eq!(p.view().selected, Some(0), "two rows, so it wraps");
        p.key(&Key::Down, NONE);
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::AddToWorkspaceFile {
                path: PathBuf::from("/w/shop/menel.toml")
            })
        );
        let mut empty = Palette::workspaces_to_add();
        empty.set_workspaces(Vec::new());
        assert!(labels(&empty).is_empty());
        assert_eq!(empty.key(&Key::Enter, NONE), Outcome::Stay);
    }

    fn known() -> Vec<KnownItem> {
        ["acl", "shop"]
            .into_iter()
            .map(|n| KnownItem {
                name: n.into(),
                path: PathBuf::from(format!("/w/{n}/menel.toml")),
            })
            .collect()
    }

    #[test]
    fn the_workspace_list_loads_then_lists_known_files_and_a_folder_row() {
        let mut p = Palette::workspaces();
        assert!(p.waits_for_workspaces());
        let v = p.view();
        assert_eq!(v.items[0].label, "Loading…");
        assert_eq!(v.selected, None);
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Stay);
        p.set_workspaces(known());
        assert!(!p.waits_for_workspaces());
        let v = p.view();
        assert_eq!(v.prompt, "Workspaces");
        let labels: Vec<_> = v.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["acl", "shop", "Open workspace in folder…"]);
        assert_eq!(
            v.items[0].hint,
            PathBuf::from("/w/acl/menel.toml").display().to_string()
        );
        assert_eq!(v.selected, Some(0));
    }

    #[test]
    fn choosing_a_known_workspace_opens_its_file() {
        let mut p = Palette::workspaces();
        p.set_workspaces(known());
        p.key(&Key::Down, NONE);
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::OpenWorkspaceFile {
                path: PathBuf::from("/w/shop/menel.toml")
            })
        );
        assert_eq!(
            p.click(0),
            Outcome::Run(Action::OpenWorkspaceFile {
                path: PathBuf::from("/w/acl/menel.toml")
            })
        );
    }

    #[test]
    fn the_last_workspace_row_asks_for_a_folder() {
        let mut p = Palette::workspaces();
        p.set_workspaces(known());
        p.key(&Key::Up, NONE);
        assert_eq!(p.view().selected, Some(2));
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Request(Action::PickFolder(PickFor::Workspace))
        );
        let mut again = Palette::workspaces();
        again.set_workspaces(known());
        assert!(matches!(
            again.click(2),
            Outcome::Request(Action::PickFolder(PickFor::Workspace))
        ));
        p.open_folder(picker("linux", System::Native));
        assert_eq!(p.view().prompt, "Folder");
        assert_eq!(
            p.key(&Key::Escape, NONE),
            Outcome::Close,
            "no command list behind it"
        );
    }

    #[test]
    fn an_empty_workspace_list_still_offers_the_folder() {
        let mut p = Palette::workspaces();
        p.set_workspaces(Vec::new());
        assert_eq!(labels(&p), ["Open workspace in folder…"]);
        assert_eq!(p.key(&Key::Escape, NONE), Outcome::Close);
        let mut late = palette();
        late.set_workspaces(known());
        assert_eq!(
            late.view().prompt,
            "Commands",
            "only a waiting list takes items"
        );
    }
}
