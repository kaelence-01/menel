//! Model of the workspace form (ADR-0015): a form over a `menel.toml`, shown in the Settings tab
//! (ADR-0017). Pure state and key handling. `view::editor` draws [`Editor::view`]; the file work
//! (open, reload, save, known workspaces, WSL distros) runs on worker threads in `editor_io`,
//! which the app starts from the [`Effect`]s this model returns and whose answers it feeds back.
//!
//! The model owns the [`Document`] except while a worker has it: a save or reload moves the
//! document into a job and the form takes no input until the answer brings it back.

use std::path::{Path, PathBuf};

use menel_ipc::msg::{ProjectColor, SessionId};
use menel_workspace::{
    Document, Draft, DraftSession, Run, Saved, WorkspaceError, slug, valid_name,
};

use crate::dropdown::{self, Dropdown, Step};
use crate::input::{Key, Mods};
use crate::shells::Distros;
use crate::view::vm::{
    ChoiceView, EditorField, EditorHit, EditorView, FieldProblem, ProjectForm, SessionForm,
    SessionItem, StatusKind, StatusLine,
};
use crate::workspace::unique_name;

const AGENTS: [&str; 2] = ["claude", "codex"];

/// The labels of the Runs select, in the order of [`Run`]'s variants.
const RUNS: [&str; 3] = ["Shell", "Agent", "Command"];
/// The first slot of a select with a default: the value is absent from the file.
pub(crate) const DEFAULT_LABEL: &str = "Default";
/// The last slot of a select with free text: a value typed beside it.
pub(crate) const OTHER_LABEL: &str = "Other…";

/// The shell choices without the distros, in the order of the select; `shell_choices` labels WSL
/// with the default distro.
const WSL: &str = "wsl";
const NATIVE: [(&str, &str); 3] = [
    ("pwsh", "PowerShell 7 (pwsh)"),
    ("powershell", "PowerShell"),
    ("cmd", "Command Prompt"),
];

/// Said while a draft made from open sessions waits to be saved.
const OPEN_NOTE: &str =
    "Environment variables and agents of open sessions are not known: check them.";

/// The parent select's value for a root session.
const ROOT_LABEL: &str = "— (root)";

/// `(value, label)` of each choice of a select; the "Default" and "Other…" slots are implied.
type Items = Vec<(String, String)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Loading,
    Ready,
    Saving,
}

/// What the app must do after a key or a click.
#[derive(Debug)]
pub enum Effect {
    None,
    Save(SaveJob),
    Reload(ReloadJob),
    Restart(RestartScope),
}

/// Which running sessions a restart covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartScope {
    Selected,
    Changed,
}

/// Where a session dropped on another one lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Into,
    Before,
    After,
}

/// A save for a worker thread. `start` asks the app to spawn the missing sessions afterwards.
#[derive(Debug)]
pub struct SaveJob {
    pub doc: Document,
    pub draft: Draft,
    pub overwrite: bool,
    pub start: bool,
}

#[derive(Debug)]
pub struct ReloadJob {
    pub doc: Document,
}

/// What a finished save means for the app.
#[derive(Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Written {
        path: PathBuf,
        start: bool,
        adopt: Adoption,
    },
    Conflict,
    Failed,
}

/// The open sessions a saved workspace takes over (ADR-0016): the app sends one `Adopt` per item,
/// in this order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Adoption {
    pub group: String,
    pub color: Option<ProjectColor>,
    pub items: Vec<AdoptItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdoptItem {
    pub session: SessionId,
    pub name: String,
    pub parent: Option<SessionId>,
}

/// What [`Adoption`] needs from a draft and the open session behind each of its sessions.
pub fn adoption_of(draft: &Draft, sources: &[Option<SessionId>]) -> Adoption {
    let source_of = |name: &str| {
        let at = draft.sessions.iter().position(|s| s.name == name)?;
        sources.get(at).copied().flatten()
    };
    let mut todo: Vec<(&DraftSession, SessionId)> = draft
        .sessions
        .iter()
        .zip(sources)
        .filter_map(|(s, src)| Some((s, (*src)?)))
        .collect();
    let mut items = Vec::new();
    while !todo.is_empty() {
        let waiting: Vec<&str> = todo.iter().map(|(s, _)| s.name.as_str()).collect();
        let (ready, rest): (Vec<_>, Vec<_>) = todo.iter().copied().partition(|(s, _)| {
            s.parent
                .as_deref()
                .is_none_or(|p| !waiting.contains(&p) || p == s.name)
        });
        // A cycle cannot be saved; this only keeps a stuck draft from looping.
        let (ready, rest) = if ready.is_empty() {
            (rest, Vec::new())
        } else {
            (ready, rest)
        };
        items.extend(ready.into_iter().map(|(s, session)| AdoptItem {
            session,
            name: s.name.clone(),
            parent: s.parent.as_deref().and_then(source_of),
        }));
        todo = rest;
    }
    Adoption {
        group: draft.name.clone(),
        color: draft.color,
        items,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Check {
    Ok(Vec<String>),
    Failed(String),
}

/// The fields an error is about, so they can be drawn in the error state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Marks {
    name: bool,
    shell: bool,
    sessions: Vec<SessionMarks>,
    /// The error in plain words and the one field it is shown under. `None` when the error is
    /// not one the form can place, and the footer shows it as the file reports it.
    problem: Option<Problem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Problem {
    /// The session whose form has the field; `None` for the workspace's own fields.
    session: Option<usize>,
    field: EditorField,
    text: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SessionMarks {
    any: bool,
    name: bool,
    parent: bool,
    shell: bool,
    command: bool,
}

/// The workspace editor.
#[derive(Debug)]
pub struct Editor {
    phase: Phase,
    path: PathBuf,
    doc: Option<Document>,
    draft: Draft,
    saved: Draft,
    baseline: Draft,
    restarted: Vec<(String, Draft)>,
    exists: bool,
    kept: Vec<String>,
    check: Check,
    marks: Marks,
    focus: EditorField,
    caret: usize,
    selected: usize,
    header: bool,
    toml: String,
    toml_error_line: Option<usize>,
    /// `toml` is the last text that rendered: the draft does not.
    toml_stale: bool,
    sources: Vec<Option<SessionId>>,
    from_open: bool,
    command_raw: Option<(usize, String)>,
    distros: Distros,
    memo: String,
    conflict: bool,
    conflict_start: bool,
    io_error: Option<String>,
    /// The open list of the focused select.
    dropdown: Option<Dropdown>,
}

fn empty_draft() -> Draft {
    Draft {
        name: String::new(),
        root: None,
        color: None,
        default_shell: None,
        sessions: Vec::new(),
    }
}

impl Editor {
    /// The form while its file loads.
    pub fn loading(path: PathBuf) -> Self {
        Self {
            phase: Phase::Loading,
            path,
            doc: None,
            draft: empty_draft(),
            saved: empty_draft(),
            baseline: empty_draft(),
            restarted: Vec::new(),
            exists: false,
            kept: Vec::new(),
            check: Check::Ok(Vec::new()),
            marks: Marks::default(),
            focus: EditorField::Name,
            caret: 0,
            selected: 0,
            header: true,
            toml: String::new(),
            toml_error_line: None,
            toml_stale: false,
            sources: Vec::new(),
            from_open: false,
            command_raw: None,
            distros: Distros::default(),
            memo: String::new(),
            conflict: false,
            conflict_start: false,
            io_error: None,
            dropdown: None,
        }
    }

    /// The loaded document and its draft. `exists` is false for a workspace that has no file
    /// yet.
    pub fn opened(&mut self, doc: Document, draft: Draft, exists: bool) {
        self.path = doc.path().to_path_buf();
        self.kept = doc.kept_keys();
        self.doc = Some(doc);
        self.saved = draft.clone();
        self.baseline = draft.clone();
        self.restarted.clear();
        self.draft = draft;
        self.exists = exists;
        self.phase = Phase::Ready;
        self.selected = 0;
        self.header = true;
        self.sources = vec![None; self.draft.sessions.len()];
        self.from_open = false;
        self.command_raw = None;
        self.set_focus(EditorField::Name);
        self.recheck();
    }

    /// Marks the opened draft as made from open sessions: `sources[i]` is the one behind session
    /// `i`. Saving then adopts them.
    pub fn set_sources(&mut self, sources: Vec<Option<SessionId>>) {
        if sources.len() == self.draft.sessions.len() {
            self.sources = sources;
            self.from_open = true;
        }
    }

    /// Appends a session made from the open session `source` and selects it. Its name is made
    /// unique among the draft's.
    pub fn add_open_session(&mut self, mut session: DraftSession, source: SessionId) {
        let taken: Vec<String> = self.draft.sessions.iter().map(|s| s.name.clone()).collect();
        session.name = unique_name(&session.name, &taken);
        self.draft.sessions.push(session);
        self.sources.resize(self.draft.sessions.len() - 1, None);
        self.sources.push(Some(source));
        self.from_open = true;
        self.selected = self.draft.sessions.len() - 1;
        self.header = false;
        self.command_raw = None;
        self.changed();
        self.set_focus(EditorField::SessionList);
    }

    /// The WSL distros, for the shell selects.
    pub fn set_distros(&mut self, distros: Distros) {
        self.distros = distros;
        self.changed();
    }

    /// The workspace's name when the form opened: the project the running sessions belong to.
    pub fn opened_name(&self) -> &str {
        &self.baseline.name
    }

    /// The workspace's name in the file on disk.
    pub fn saved_name(&self) -> &str {
        &self.saved.name
    }

    /// There is a file to delete and no load or save is under way.
    pub fn can_delete(&self) -> bool {
        self.exists && self.phase == Phase::Ready
    }

    pub fn is_dirty(&self) -> bool {
        self.draft != self.saved
    }

    pub fn is_saving(&self) -> bool {
        self.phase == Phase::Saving
    }

    /// The file the form edits.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file exists on disk: a new workspace has none until it is first saved.
    pub fn exists(&self) -> bool {
        self.exists
    }

    /// The workspace's default shell as saved, `None` when it sets none.
    pub fn default_shell(&self) -> Option<&str> {
        self.saved.default_shell.as_deref()
    }

    /// The form is ready for input: not loading and not saving.
    pub fn is_ready(&self) -> bool {
        self.phase == Phase::Ready
    }

    /// A select's list is open: a click anywhere else only closes it.
    pub fn dropdown_open(&self) -> bool {
        self.dropdown.is_some()
    }

    pub fn close_dropdown(&mut self) {
        self.dropdown = None;
    }

    /// The session list has the keyboard focus.
    pub fn tree_focused(&self) -> bool {
        self.focus == EditorField::SessionList
    }

    /// The selected session's index, `None` while the workspace row is selected.
    pub fn selected_index(&self) -> Option<usize> {
        (!self.header && self.selected < self.draft.sessions.len()).then_some(self.selected)
    }

    /// The file changed on disk while the draft has unsaved edits: the footer offers Reload and
    /// Overwrite.
    pub fn disk_conflict(&mut self) {
        if self.phase == Phase::Ready && !self.conflict {
            self.conflict = true;
            self.conflict_start = false;
        }
    }

    /// Reads the file again without asking: for a file that changed while the draft is clean.
    pub fn reload_now(&mut self) -> Effect {
        self.reload()
    }

    /// The sessions that were restarted from the form now run the saved declaration.
    pub fn mark_started(&mut self, names: &[String]) {
        for n in names {
            self.restarted.retain(|(r, _)| r != n);
            self.restarted.push((n.clone(), self.saved.clone()));
        }
    }

    /// The selected session's name, `None` while the workspace row is selected.
    pub fn selected_session(&self) -> Option<&str> {
        self.session()
            .filter(|_| !self.header)
            .map(|s| s.name.as_str())
    }

    /// The file as the draft would write it, and the line an error is about.
    pub fn toml(&self) -> (&str, Option<usize>) {
        (&self.toml, self.toml_error_line)
    }

    // ----- input ------------------------------------------------------------------------------

    pub fn key(&mut self, key: &Key, mods: Mods) -> Effect {
        if self.phase != Phase::Ready {
            return Effect::None;
        }
        if let Some(d) = self.dropdown.as_mut() {
            match d.key(key) {
                Step::Stay => {}
                Step::Pick(i) => self.pick(i),
                Step::Close => self.dropdown = None,
            }
            return Effect::None;
        }
        if mods.ctrl && !mods.alt {
            match key {
                Key::Char(s) if s.eq_ignore_ascii_case("s") && !mods.shift => {
                    return self.save(false, false);
                }
                Key::Enter => return self.save(false, true),
                _ => {}
            }
        }
        match key {
            Key::Tab if !mods.ctrl && !mods.alt => self.move_focus(if mods.shift { -1 } else { 1 }),
            _ => return self.field_key(key, mods),
        }
        Effect::None
    }

    /// Committed text (IME, paste) for the focused text field; only its first line is used.
    pub fn insert_text(&mut self, text: &str) {
        if self.phase != Phase::Ready || !is_text(self.focus) {
            return;
        }
        let line = text.lines().next().unwrap_or("");
        let line: String = line.chars().filter(|c| !c.is_control()).collect();
        self.edit(TextOp::Insert(&line));
    }

    pub fn click(&mut self, hit: &EditorHit) -> Effect {
        if self.phase != Phase::Ready {
            return Effect::None;
        }
        match *hit {
            EditorHit::Field(f) => {
                let was_open = self.dropdown.is_some() && self.focus == f;
                self.set_focus(f);
                if f == EditorField::Colour {
                    self.cycle(f, 1);
                    Effect::None
                } else if is_select(f) {
                    if !was_open {
                        self.open_dropdown();
                    }
                    Effect::None
                } else if is_button(f) {
                    self.press(f)
                } else {
                    Effect::None
                }
            }
            EditorHit::Colour(c) => {
                self.draft.color = c;
                self.set_focus(EditorField::Colour);
                self.changed();
                Effect::None
            }
            EditorHit::Session(i) => {
                self.select(i);
                self.set_focus(EditorField::SessionList);
                Effect::None
            }
            EditorHit::Header => {
                self.select_header();
                self.set_focus(EditorField::SessionList);
                Effect::None
            }
            EditorHit::Option(i) => {
                if self.dropdown.is_some() {
                    self.pick(i);
                }
                Effect::None
            }
            EditorHit::Save => self.save(false, false),
            EditorHit::SaveAndStart => self.save(false, true),
            EditorHit::RestartSelected => Effect::Restart(RestartScope::Selected),
            EditorHit::RestartChanged => Effect::Restart(RestartScope::Changed),
        }
    }

    fn field_key(&mut self, key: &Key, mods: Mods) -> Effect {
        let f = self.focus;
        if is_text(f) {
            match key {
                Key::Char(s) if !mods.ctrl && !mods.alt => {
                    let s: String = s.chars().filter(|c| !c.is_control()).collect();
                    self.edit(TextOp::Insert(&s));
                }
                Key::Backspace => self.edit(TextOp::Backspace),
                Key::Delete => self.edit(TextOp::Delete),
                Key::Left => self.edit(TextOp::Left),
                Key::Right => self.edit(TextOp::Right),
                Key::Home => self.edit(TextOp::Home),
                Key::End => self.edit(TextOp::End),
                _ => {}
            }
        } else if is_select(f) {
            match key {
                Key::Left => self.cycle(f, -1),
                Key::Right => self.cycle(f, 1),
                k if f != EditorField::Colour && dropdown::opens(k) => self.open_dropdown(),
                _ => {}
            }
        } else if f == EditorField::SessionList {
            if mods.alt && !mods.ctrl && !mods.shift && matches!(key, Key::Left | Key::Right) {
                if matches!(key, Key::Right) {
                    self.nest_selected();
                } else {
                    self.outdent_selected();
                }
                return Effect::None;
            }
            // The tree rows in order: the workspace, then its sessions.
            let rows = self.draft.sessions.len() + 1;
            let at = if self.header { 0 } else { self.selected + 1 };
            let to = match key {
                Key::Up => at.saturating_sub(1),
                Key::Down => (at + 1).min(rows - 1),
                Key::Home => 0,
                Key::End => rows - 1,
                _ => at,
            };
            if to != at {
                match to {
                    0 => self.select_header(),
                    n => self.select(n - 1),
                }
            }
        } else if is_button(f) {
            let pressed = match key {
                Key::Enter => true,
                Key::Char(s) => s == " " && !mods.ctrl && !mods.alt,
                _ => false,
            };
            if pressed {
                return self.press(f);
            }
        }
        Effect::None
    }

    // ----- focus ------------------------------------------------------------------------------

    /// The focusable fields in reading order.
    fn order(&self) -> Vec<EditorField> {
        use EditorField::*;
        let shells = self.shell_items();
        let mut v = vec![SessionList, AddSession];
        if self.header {
            v.extend([Name, Colour, Root, DefaultShell]);
            if is_other(self.draft.default_shell.as_deref(), &shells) {
                v.push(DefaultShellOther);
            }
        } else if let Some(s) = self.session() {
            v.extend([
                RemoveSession,
                MoveUp,
                MoveDown,
                SessionName,
                SessionParent,
                SessionShell,
            ]);
            if is_other(s.shell.as_deref(), &shells) {
                v.push(SessionShellOther);
            }
            v.extend([SessionFolder, SessionRuns]);
            match &s.run {
                Run::Shell => {}
                Run::Agent(a) => {
                    v.push(SessionAgent);
                    if is_other(Some(a.as_str()), &agent_items()) {
                        v.push(SessionAgentOther);
                    }
                }
                Run::Command(_) => v.push(SessionCommand),
            }
            for i in 0..s.env.len() {
                v.extend([EnvKey(i), EnvValue(i), EnvRemove(i)]);
            }
            v.push(AddVariable);
        }
        if self.conflict {
            v.extend([Reload, Overwrite]);
        }
        v
    }

    fn move_focus(&mut self, step: isize) {
        let order = self.order();
        let at = order.iter().position(|f| *f == self.focus);
        let next = match at {
            Some(i) => (i as isize + step).rem_euclid(order.len() as isize) as usize,
            None => 0,
        };
        self.set_focus(order[next]);
    }

    fn set_focus(&mut self, f: EditorField) {
        self.focus = f;
        self.caret = self.text(f).map_or(0, |t| t.chars().count());
        self.dropdown = None;
    }

    /// Moves the focus to a field that still exists after an edit removed the one it was on.
    fn fix_focus(&mut self) {
        use EditorField::*;
        if self.order().contains(&self.focus) {
            return;
        }
        let to = match self.focus {
            DefaultShellOther => DefaultShell,
            SessionShellOther => SessionShell,
            SessionAgentOther | SessionAgent | SessionCommand => SessionRuns,
            EnvKey(_) | EnvValue(_) | EnvRemove(_) => AddVariable,
            Reload | Overwrite => SessionList,
            _ => SessionList,
        };
        let to = if self.order().contains(&to) { to } else { Name };
        self.set_focus(to);
    }

    // ----- editing ----------------------------------------------------------------------------

    fn session(&self) -> Option<&DraftSession> {
        self.draft.sessions.get(self.selected)
    }

    fn session_mut(&mut self) -> Option<&mut DraftSession> {
        self.draft.sessions.get_mut(self.selected)
    }

    fn select(&mut self, i: usize) {
        if i >= self.draft.sessions.len() {
            return;
        }
        if i != self.selected || self.header {
            self.selected = i;
            self.header = false;
            self.command_raw = None;
            self.fix_focus();
        }
    }

    fn select_header(&mut self) {
        if !self.header {
            self.header = true;
            self.command_raw = None;
            self.fix_focus();
        }
    }

    /// The text of a text field; `None` when `f` is not one or its session is gone.
    fn text(&self, f: EditorField) -> Option<String> {
        use EditorField::*;
        let s = self.session();
        Some(match f {
            Name => self.draft.name.clone(),
            Root => self.draft.root.clone().unwrap_or_default(),
            DefaultShellOther => self.draft.default_shell.clone().unwrap_or_default(),
            SessionName => s?.name.clone(),
            SessionFolder => s?.cwd.clone().unwrap_or_default(),
            SessionShellOther => s?.shell.clone().unwrap_or_default(),
            SessionAgentOther => match &s?.run {
                Run::Agent(a) => a.clone(),
                _ => return None,
            },
            SessionCommand => self.command_text()?,
            EnvKey(i) => s?.env.get(i)?.0.clone(),
            EnvValue(i) => s?.env.get(i)?.1.clone(),
            _ => return None,
        })
    }

    fn command_text(&self) -> Option<String> {
        if let Some((i, raw)) = &self.command_raw
            && *i == self.selected
        {
            return Some(raw.clone());
        }
        match &self.session()?.run {
            Run::Command(argv) => Some(join_command(argv)),
            _ => None,
        }
    }

    fn set_text(&mut self, f: EditorField, t: String) {
        use EditorField::*;
        let nonempty = |t: String| (!t.is_empty()).then_some(t);
        match f {
            Name => self.draft.name = t,
            SessionName => self.rename_selected(t),
            Root => self.draft.root = nonempty(t),
            DefaultShellOther => self.draft.default_shell = Some(t),
            SessionCommand => {
                self.command_raw = Some((self.selected, t.clone()));
                if let Some(s) = self.session_mut() {
                    s.run = Run::Command(split_command(&t));
                }
            }
            _ => {
                let Some(s) = self.session_mut() else {
                    return;
                };
                match f {
                    SessionFolder => s.cwd = nonempty(t),
                    SessionShellOther => s.shell = Some(t),
                    SessionAgentOther => s.run = Run::Agent(t),
                    EnvKey(i) => {
                        if let Some(e) = s.env.get_mut(i) {
                            e.0 = t;
                        }
                    }
                    EnvValue(i) => {
                        if let Some(e) = s.env.get_mut(i) {
                            e.1 = t;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Renames the selected session; its children follow it.
    fn rename_selected(&mut self, new: String) {
        let Some(s) = self.session_mut() else {
            return;
        };
        let old = std::mem::replace(&mut s.name, new.clone());
        if old == new {
            return;
        }
        for other in &mut self.draft.sessions {
            if other.parent.as_deref() == Some(old.as_str()) {
                other.parent = Some(new.clone());
            }
        }
    }

    /// Indices of the sessions below session `of`, at any depth.
    fn descendants(&self, of: usize) -> Vec<usize> {
        let mut names = vec![self.draft.sessions[of].name.as_str()];
        let mut out: Vec<usize> = Vec::new();
        loop {
            let before = out.len();
            for (i, s) in self.draft.sessions.iter().enumerate() {
                if i != of
                    && !out.contains(&i)
                    && s.parent.as_deref().is_some_and(|p| names.contains(&p))
                {
                    out.push(i);
                    names.push(s.name.as_str());
                }
            }
            if out.len() == before {
                return out;
            }
        }
    }

    /// The sessions the selected one may have as its parent: every other session except its own
    /// descendants, which would make a cycle.
    fn parent_choices(&self) -> Vec<String> {
        if self.selected >= self.draft.sessions.len() {
            return Vec::new();
        }
        let below = self.descendants(self.selected);
        self.draft
            .sessions
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != self.selected && !below.contains(i))
            .map(|(_, s)| s.name.clone())
            .collect()
    }

    fn edit(&mut self, op: TextOp<'_>) {
        let f = self.focus;
        let Some(mut text) = self.text(f) else {
            return;
        };
        let mut caret = self.caret.min(text.chars().count());
        let before = text.clone();
        apply_text(op, &mut text, &mut caret);
        self.caret = caret;
        if text != before {
            self.set_text(f, text);
            self.changed();
        }
    }

    /// After any change to the draft: keep the selection and focus valid and check it again. An
    /// open list closes: its options may be stale.
    fn changed(&mut self) {
        self.dropdown = None;
        self.selected = self
            .selected
            .min(self.draft.sessions.len().saturating_sub(1));
        self.header |= self.draft.sessions.is_empty();
        self.io_error = None;
        self.fix_focus();
        self.recheck();
    }

    fn shell_items(&self) -> Items {
        shell_choices(&self.distros)
    }

    fn cycle(&mut self, f: EditorField, dir: i32) {
        use EditorField::*;
        match f {
            Colour => {
                let slots: Vec<Option<ProjectColor>> = std::iter::once(None)
                    .chain(ProjectColor::ALL.into_iter().map(Some))
                    .collect();
                let at = slots
                    .iter()
                    .position(|c| *c == self.draft.color)
                    .unwrap_or(0);
                self.draft.color = slots[step(at, slots.len(), dir)];
            }
            DefaultShell => {
                let items = self.shell_items();
                let next = self.cycle_value(self.draft.default_shell.clone(), &items, true, dir);
                self.draft.default_shell = next;
            }
            SessionShell => {
                let items = self.shell_items();
                let current = self.session().and_then(|s| s.shell.clone());
                let next = self.cycle_value(current, &items, true, dir);
                if let Some(s) = self.session_mut() {
                    s.shell = next;
                }
            }
            SessionParent => {
                let choices = self.parent_choices();
                let current = self.session().and_then(|s| s.parent.clone());
                let at = current
                    .as_ref()
                    .and_then(|p| choices.iter().position(|c| c == p))
                    .map_or(0, |i| i + 1);
                let next = match step(at, choices.len() + 1, dir) {
                    0 => None,
                    n => Some(choices[n - 1].clone()),
                };
                if let Some(s) = self.session_mut() {
                    s.parent = next;
                }
            }
            SessionAgent => {
                let current = match self.session().map(|s| &s.run) {
                    Some(Run::Agent(a)) => Some(a.clone()),
                    _ => return,
                };
                let next = self.cycle_value(current, &agent_items(), false, dir);
                if let Some(s) = self.session_mut() {
                    s.run = Run::Agent(next.unwrap_or_default());
                }
            }
            SessionRuns => {
                let Some(run) = self.session().map(|s| s.run.clone()) else {
                    return;
                };
                let at = match run {
                    Run::Shell => 0,
                    Run::Agent(_) => 1,
                    Run::Command(_) => 2,
                };
                let next = match step(at, 3, dir) {
                    0 => Run::Shell,
                    1 => Run::Agent(AGENTS[0].to_owned()),
                    _ => Run::Command(Vec::new()),
                };
                self.command_raw = None;
                if let Some(s) = self.session_mut() {
                    s.run = next;
                }
            }
            _ => return,
        }
        self.changed();
    }

    /// The value after moving `dir` slots from `current` in a select with `items`, the "Other…"
    /// slot last. Leaving "Other…" remembers its text; coming back to it restores it.
    fn cycle_value(
        &mut self,
        current: Option<String>,
        items: &Items,
        has_default: bool,
        dir: i32,
    ) -> Option<String> {
        let n = items.len() + usize::from(has_default) + 1;
        let at = slot_of(current.as_deref(), items, has_default);
        if at == n - 1
            && let Some(text) = current.as_deref().filter(|t| !t.is_empty())
        {
            self.memo = text.to_owned();
        }
        value_at(step(at, n, dir), items, has_default, &self.memo)
    }

    /// The labels of select `f`'s options in the order `cycle` steps through them, and the
    /// position of its value. `None` for a field that is not a select with a list.
    fn options(&self, f: EditorField) -> Option<(Vec<String>, usize)> {
        use EditorField::*;
        let with_slots = |first: Option<String>, items: &Items, value: Option<&str>| {
            let labels: Vec<String> = first
                .into_iter()
                .chain(items.iter().map(|(_, l)| l.clone()))
                .chain(std::iter::once(OTHER_LABEL.to_owned()))
                .collect();
            (labels, slot_of(value, items, true))
        };
        match f {
            DefaultShell => Some(with_slots(
                Some(DEFAULT_LABEL.to_owned()),
                &self.shell_items(),
                self.draft.default_shell.as_deref(),
            )),
            SessionShell => {
                let s = self.session()?;
                let first = match &s.parent {
                    Some(p) => format!("Inherit from {p}"),
                    None => DEFAULT_LABEL.to_owned(),
                };
                Some(with_slots(
                    Some(first),
                    &self.shell_items(),
                    s.shell.as_deref(),
                ))
            }
            SessionParent => {
                let choices = self.parent_choices();
                let current = self
                    .session()?
                    .parent
                    .as_ref()
                    .and_then(|p| choices.iter().position(|c| c == p))
                    .map_or(0, |i| i + 1);
                let labels = std::iter::once(ROOT_LABEL.to_owned())
                    .chain(choices)
                    .collect();
                Some((labels, current))
            }
            SessionRuns => {
                let at = match self.session()?.run {
                    Run::Shell => 0,
                    Run::Agent(_) => 1,
                    Run::Command(_) => 2,
                };
                Some((RUNS.iter().map(|r| (*r).to_owned()).collect(), at))
            }
            SessionAgent => {
                let Run::Agent(a) = &self.session()?.run else {
                    return None;
                };
                let items = agent_items();
                let labels = items
                    .iter()
                    .map(|(_, l)| l.clone())
                    .chain(std::iter::once(OTHER_LABEL.to_owned()))
                    .collect();
                Some((labels, slot_of(Some(a), &items, false)))
            }
            _ => None,
        }
    }

    fn open_dropdown(&mut self) {
        if let Some((options, current)) = self.options(self.focus) {
            self.dropdown = Some(Dropdown::new(options, current));
        }
    }

    /// Chooses option `i` of the open list and closes it. Steps there with `cycle`, so "Other…"
    /// keeps its remembered text; choosing the current option changes nothing.
    fn pick(&mut self, i: usize) {
        let Some(d) = self.dropdown.take() else {
            return;
        };
        if i < d.options.len() && i != d.current {
            self.cycle(self.focus, i as i32 - d.current as i32);
        }
    }

    fn press(&mut self, f: EditorField) -> Effect {
        use EditorField::*;
        match f {
            AddSession => self.add_session(),
            RemoveSession => self.remove_session(),
            MoveUp => self.move_session(-1),
            MoveDown => self.move_session(1),
            AddVariable => self.add_variable(),
            EnvRemove(i) => self.remove_variable(i),
            Reload => return self.reload(),
            Overwrite => return self.save(true, self.conflict_start),
            _ => {}
        }
        Effect::None
    }

    fn add_session(&mut self) {
        let mut name = "session".to_owned();
        let mut n = 2;
        while self.draft.sessions.iter().any(|s| s.name == name) {
            name = format!("session-{n}");
            n += 1;
        }
        self.draft.sessions.push(DraftSession::new(&name));
        self.sources.resize(self.draft.sessions.len(), None);
        self.selected = self.draft.sessions.len() - 1;
        self.header = false;
        self.command_raw = None;
        self.changed();
        self.set_focus(EditorField::SessionName);
    }

    fn remove_session(&mut self) {
        if self.selected < self.draft.sessions.len() {
            let gone = self.draft.sessions.remove(self.selected);
            if self.selected < self.sources.len() {
                self.sources.remove(self.selected);
            }
            for child in &mut self.draft.sessions {
                if child.parent.as_deref() == Some(gone.name.as_str()) {
                    child.parent = gone.parent.clone();
                }
            }
            self.command_raw = None;
        }
        self.changed();
        self.set_focus(EditorField::SessionList);
    }

    fn move_session(&mut self, dir: isize) {
        let to = self.selected as isize + dir;
        if to < 0 || to as usize >= self.draft.sessions.len() {
            return;
        }
        self.draft.sessions.swap(self.selected, to as usize);
        if self.sources.len() == self.draft.sessions.len() {
            self.sources.swap(self.selected, to as usize);
        }
        self.selected = to as usize;
        self.command_raw = None;
        self.changed();
    }

    /// Whether session `from` may be dropped on session `onto`: never on itself or on one of its
    /// descendants, which would make a cycle.
    pub fn can_drop(&self, from: usize, onto: usize) -> bool {
        let n = self.draft.sessions.len();
        from < n && onto < n && from != onto && !self.descendants(from).contains(&onto)
    }

    /// Moves session `from` and everything below it. [`Place::Into`] makes it a child of `onto`,
    /// after the rest of `onto`'s subtree; the others put it next to `onto` with `onto`'s parent.
    /// The sessions keep their relative order and the open-session sources follow them. The moved
    /// session becomes the selected one. False, and nothing changes, when the drop is refused.
    pub fn move_to(&mut self, from: usize, onto: usize, place: Place) -> bool {
        if !self.can_drop(from, onto) {
            return false;
        }
        self.sources.resize(self.draft.sessions.len(), None);
        let name = self.draft.sessions[from].name.clone();
        let onto_name = self.draft.sessions[onto].name.clone();
        let parent = match place {
            Place::Into => Some(onto_name.clone()),
            Place::Before | Place::After => self.draft.sessions[onto].parent.clone(),
        };
        let mut block = self.descendants(from);
        block.push(from);
        block.sort_unstable();
        let mut moved = Vec::new();
        for &i in block.iter().rev() {
            moved.push((self.draft.sessions.remove(i), self.sources.remove(i)));
        }
        moved.reverse();
        let at_onto = self
            .draft
            .sessions
            .iter()
            .position(|s| s.name == onto_name)
            .unwrap_or(0);
        let at = match place {
            Place::Before => at_onto,
            Place::Into | Place::After => {
                self.descendants(at_onto)
                    .into_iter()
                    .fold(at_onto, usize::max)
                    + 1
            }
        };
        for (k, (s, src)) in moved.into_iter().enumerate() {
            self.draft.sessions.insert(at + k, s);
            self.sources.insert(at + k, src);
        }
        if let Some(s) = self.draft.sessions.iter_mut().find(|s| s.name == name) {
            s.parent = parent;
        }
        self.selected = self
            .draft
            .sessions
            .iter()
            .position(|s| s.name == name)
            .unwrap_or(0);
        self.header = false;
        self.command_raw = None;
        self.changed();
        true
    }

    /// Alt+→: the selected session becomes a child of the session above it at its level (its
    /// previous sibling). False when it has none.
    pub fn nest_selected(&mut self) -> bool {
        let Some(at) = self.selected_index() else {
            return false;
        };
        let parent = &self.draft.sessions[at].parent;
        let Some(sibling) = self.draft.sessions[..at]
            .iter()
            .rposition(|s| s.parent == *parent)
        else {
            return false;
        };
        self.move_to(at, sibling, Place::Into)
    }

    /// Alt+←: the selected session moves up one level, to sit under its former parent with that
    /// parent's own parent. False for a root.
    pub fn outdent_selected(&mut self) -> bool {
        let Some(at) = self.selected_index() else {
            return false;
        };
        let Some(parent) = self.draft.sessions[at].parent.clone() else {
            return false;
        };
        let Some(above) = self.draft.sessions.iter().position(|s| s.name == parent) else {
            return false;
        };
        self.move_to(at, above, Place::After)
    }

    fn add_variable(&mut self) {
        let Some(s) = self.session_mut() else {
            return;
        };
        s.env.push((String::new(), String::new()));
        let last = s.env.len() - 1;
        self.changed();
        self.set_focus(EditorField::EnvKey(last));
    }

    fn remove_variable(&mut self, i: usize) {
        if let Some(s) = self.session_mut()
            && i < s.env.len()
        {
            s.env.remove(i);
        }
        self.changed();
        self.set_focus(EditorField::AddVariable);
    }

    // ----- checking ---------------------------------------------------------------------------

    /// Checks the draft with the file's own rules, then with the few the form adds (an empty
    /// shell or variable name, a variable set twice).
    fn recheck(&mut self) {
        let Some(doc) = &self.doc else {
            return;
        };
        let (check, marks) = match doc.check(&self.draft) {
            Err(e) => {
                let text = error_text(&e);
                let marks = marks_for(&text, &self.draft);
                (Check::Failed(text), marks)
            }
            Ok(warnings) => match form_error(&self.draft) {
                Some((text, marks)) => (Check::Failed(text), marks),
                None => (Check::Ok(warnings), Marks::default()),
            },
        };
        self.check = check;
        self.marks = marks;
        match doc.render(&self.draft) {
            Ok(text) => {
                self.toml = text;
                self.toml_error_line = None;
                self.toml_stale = false;
            }
            Err(e) => {
                self.toml_error_line = error_line(&error_text(&e));
                self.toml_stale = true;
            }
        }
    }

    // ----- saving -----------------------------------------------------------------------------

    fn save(&mut self, overwrite: bool, start: bool) -> Effect {
        if self.phase != Phase::Ready || matches!(self.check, Check::Failed(_)) {
            return Effect::None;
        }
        let Some(doc) = self.doc.take() else {
            return Effect::None;
        };
        self.phase = Phase::Saving;
        Effect::Save(SaveJob {
            doc,
            draft: self.draft.clone(),
            overwrite,
            start,
        })
    }

    fn reload(&mut self) -> Effect {
        if self.phase != Phase::Ready {
            return Effect::None;
        }
        let Some(doc) = self.doc.take() else {
            return Effect::None;
        };
        self.phase = Phase::Saving;
        Effect::Reload(ReloadJob { doc })
    }

    /// Takes the answer of a [`SaveJob`]. On success the written draft becomes the saved one and
    /// the sessions' origins follow the new file.
    pub fn finish_save(
        &mut self,
        doc: Document,
        result: Result<Saved, WorkspaceError>,
        start: bool,
    ) -> SaveOutcome {
        self.phase = Phase::Ready;
        match result {
            Ok(Saved::Written) => {
                for (i, s) in self.draft.sessions.iter_mut().enumerate() {
                    s.origin = Some(i);
                }
                let adopt = adoption_of(&self.draft, &self.sources);
                self.sources = vec![None; self.draft.sessions.len()];
                self.from_open = false;
                self.saved = self.draft.clone();
                self.exists = true;
                self.conflict = false;
                self.io_error = None;
                self.kept = doc.kept_keys();
                self.path = doc.path().to_path_buf();
                self.doc = Some(doc);
                self.recheck();
                SaveOutcome::Written {
                    path: self.path.clone(),
                    start,
                    adopt,
                }
            }
            Ok(Saved::Conflict) => {
                self.doc = Some(doc);
                self.conflict = true;
                self.conflict_start = start;
                self.set_focus(EditorField::Reload);
                SaveOutcome::Conflict
            }
            Err(e) => {
                self.doc = Some(doc);
                self.io_error = Some(error_text(&e));
                SaveOutcome::Failed
            }
        }
    }

    /// Takes the answer of a [`ReloadJob`]: the file's content replaces the draft.
    pub fn finish_reload(&mut self, doc: Document, result: Result<Draft, WorkspaceError>) {
        self.phase = Phase::Ready;
        self.doc = Some(doc);
        let asked = self.conflict;
        match result {
            Ok(draft) => {
                self.saved = draft.clone();
                self.draft = draft;
                self.exists = true;
                self.conflict = false;
                self.io_error = None;
                self.sources = vec![None; self.draft.sessions.len()];
                self.from_open = false;
                self.command_raw = None;
                self.kept = self
                    .doc
                    .as_ref()
                    .map(Document::kept_keys)
                    .unwrap_or_default();
                self.changed();
                if asked {
                    self.set_focus(EditorField::Name);
                }
            }
            Err(e) => self.io_error = Some(error_text(&e)),
        }
    }

    // ----- drawing ----------------------------------------------------------------------------

    /// Number of running sessions of the project whose saved declaration differs from what they
    /// were started with. `running` are the names of the project's declared sessions that are
    /// booting or running.
    pub fn stale_running(&self, running: &[String]) -> usize {
        self.stale_names(running).len()
    }

    /// The names among `running` that are stale.
    pub fn stale_names(&self, running: &[String]) -> Vec<String> {
        running
            .iter()
            .filter(|n| self.is_stale(n))
            .cloned()
            .collect()
    }

    /// The host does not say what a session was started with. The saved declaration is compared
    /// with the draft as the form first loaded the file, or as it was when the session was last
    /// restarted from here.
    fn is_stale(&self, name: &str) -> bool {
        let old = self
            .restarted
            .iter()
            .find(|(n, _)| n == name)
            .map_or(&self.baseline, |(_, d)| d);
        let new = &self.saved;
        if old.name != new.name || old.root != new.root || old.color != new.color {
            return true;
        }
        let before = old.sessions.iter().find(|s| s.name == name);
        let now = new.sessions.iter().find(|s| s.name == name);
        match (before, now) {
            (_, None) => true,
            (None, Some(_)) => false,
            (Some(a), Some(b)) => {
                let inherits_default = a.shell.is_none() && b.shell.is_none();
                a.shell != b.shell
                    || a.cwd != b.cwd
                    || a.run != b.run
                    || a.env != b.env
                    || (inherits_default && old.default_shell != new.default_shell)
            }
        }
    }

    fn status(&self) -> StatusLine {
        let line = |text: String, kind| StatusLine { text, kind };
        if self.phase == Phase::Saving {
            return line("Saving…".into(), StatusKind::Busy);
        }
        let warnings = match &self.check {
            Check::Failed(text) => return line(self.failure_text(text), StatusKind::Error),
            Check::Ok(w) => w,
        };
        if self.conflict {
            let file = self.path.file_name().map_or_else(
                || "menel.toml".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            );
            return line(format!("{file} changed on disk."), StatusKind::Warning);
        }
        if let Some(e) = &self.io_error {
            return line(e.clone(), StatusKind::Error);
        }
        if !warnings.is_empty() {
            return line(warnings.join("; "), StatusKind::Warning);
        }
        if self.from_open {
            return line(OPEN_NOTE.into(), StatusKind::Warning);
        }
        if self.is_dirty() || !self.exists {
            line("Not saved".into(), StatusKind::Unsaved)
        } else {
            line("Saved".into(), StatusKind::Saved)
        }
    }

    /// The footer's words for an error: a pointer to the field when the form shows its message,
    /// where to look when the field is on another row, or `text` when no field is named.
    fn failure_text(&self, text: &str) -> String {
        let Some(p) = &self.marks.problem else {
            return text.to_owned();
        };
        if self.shown_problem().is_some() {
            return "Fix the field in red to save.".to_owned();
        }
        match p.session.and_then(|i| self.draft.sessions.get(i)) {
            Some(s) => format!("Session \"{}\" needs a fix before saving.", s.name),
            None => "The workspace needs a fix before saving.".to_owned(),
        }
    }

    /// The problem when its field is on the form that shows.
    fn shown_problem(&self) -> Option<&Problem> {
        self.marks.problem.as_ref().filter(|p| match p.session {
            None => self.header,
            Some(i) => !self.header && i == self.selected,
        })
    }

    /// Levels between session `i` and the root of its tree.
    fn depth(&self, i: usize) -> u8 {
        let mut depth = 0;
        let mut at = &self.draft.sessions[i];
        while let Some(parent) = at
            .parent
            .as_deref()
            .and_then(|p| self.draft.sessions.iter().find(|s| s.name == p))
        {
            depth += 1;
            if depth as usize > self.draft.sessions.len() {
                break;
            }
            at = parent;
        }
        depth
    }

    fn kept_note(&self) -> String {
        let mut names: Vec<&str> = Vec::new();
        for key in &self.kept {
            let last = key.rsplit('.').next().unwrap_or(key);
            if !names.contains(&last) {
                names.push(last);
            }
        }
        if names.is_empty() {
            String::new()
        } else {
            format!("Kept, not editable here: {}", names.join(", "))
        }
    }

    fn choice(
        &self,
        value: Option<&str>,
        items: &Items,
        has_default: bool,
        error: bool,
    ) -> ChoiceView {
        choice_of(value, items, has_default, error)
    }

    /// What the view draws. `running` are the names of the project's declared sessions that are
    /// booting or running in the host.
    pub fn view(&self, running: &[String]) -> EditorView {
        let shells = self.shell_items();
        let stale = self.stale_running(running);
        let restart_selected = self
            .selected_session()
            .is_some_and(|n| running.iter().any(|r| r == n) && self.is_stale(n));
        let note = match stale {
            0 => String::new(),
            1 => "1 running session keeps its old settings until restarted.".to_owned(),
            n => format!("{n} running sessions keep their old settings until restarted."),
        };
        let detail = self.session().filter(|_| !self.header).map(|s| {
            let marks = self
                .marks
                .sessions
                .get(self.selected)
                .copied()
                .unwrap_or_default();
            let (agent, command) = match &s.run {
                Run::Shell => (None, None),
                Run::Agent(a) => (
                    Some(self.choice(Some(a), &agent_items(), false, false)),
                    None,
                ),
                Run::Command(_) => (None, self.command_text()),
            };
            let mut shell = self.choice(s.shell.as_deref(), &shells, true, marks.shell);
            let mut folder_hint = "root".to_owned();
            if let Some(parent) = &s.parent {
                let inherit = format!("Inherit from {parent}");
                if s.shell.is_none() {
                    shell.label.clone_from(&inherit);
                }
                folder_hint = inherit;
            }
            SessionForm {
                name: s.name.clone(),
                name_error: marks.name,
                parent: ChoiceView {
                    label: s.parent.clone().unwrap_or_else(|| ROOT_LABEL.to_owned()),
                    other: None,
                    error: marks.parent,
                },
                shell,
                folder_hint,
                folder: s.cwd.clone().unwrap_or_default(),
                runs: match s.run {
                    Run::Shell => RUNS[0],
                    Run::Agent(_) => RUNS[1],
                    Run::Command(_) => RUNS[2],
                }
                .to_owned(),
                agent,
                command,
                command_error: marks.command,
                env: s.env.clone(),
                can_move_up: self.selected > 0,
                can_move_down: self.selected + 1 < self.draft.sessions.len(),
            }
        });
        EditorView {
            loading: (self.phase == Phase::Loading).then(|| "Loading…".to_owned()),
            name: self.draft.name.clone(),
            path: self.path.display().to_string(),
            kept: self.kept_note(),
            focus: self.focus,
            caret: self.caret,
            project: ProjectForm {
                name: self.draft.name.clone(),
                name_error: self.marks.name,
                colour: self.draft.color,
                root: self.draft.root.clone().unwrap_or_default(),
                shell: self.choice(
                    self.draft.default_shell.as_deref(),
                    &shells,
                    true,
                    self.marks.shell,
                ),
            },
            sessions: self
                .draft
                .sessions
                .iter()
                .enumerate()
                .map(|(i, s)| SessionItem {
                    name: s.name.clone(),
                    depth: self.depth(i),
                    running: running.contains(&s.name),
                    error: self.marks.sessions.get(i).is_some_and(|m| m.any),
                })
                .collect(),
            header: self.header,
            can_delete: self.can_delete(),
            selected: (!self.header && !self.draft.sessions.is_empty()).then_some(self.selected),
            detail,
            status: self.status(),
            note,
            restart_selected,
            restart_changed: stale,
            conflict: self.conflict && matches!(self.check, Check::Ok(_)),
            saving: self.phase == Phase::Saving,
            toml: self.toml.clone(),
            toml_error_line: self.toml_error_line,
            toml_stale: self.toml_stale,
            problem: self.shown_problem().map(|p| FieldProblem {
                field: p.field,
                text: p.text.clone(),
            }),
            dropdown: self
                .dropdown
                .as_ref()
                .filter(|_| self.phase == Phase::Ready)
                .map(Dropdown::view),
        }
    }
}

// ----- fields -------------------------------------------------------------------------------

fn is_text(f: EditorField) -> bool {
    use EditorField::*;
    matches!(
        f,
        Name | Root
            | DefaultShellOther
            | SessionName
            | SessionShellOther
            | SessionFolder
            | SessionAgentOther
            | SessionCommand
            | EnvKey(_)
            | EnvValue(_)
    )
}

fn is_select(f: EditorField) -> bool {
    use EditorField::*;
    matches!(
        f,
        Colour | DefaultShell | SessionParent | SessionShell | SessionRuns | SessionAgent
    )
}

fn is_button(f: EditorField) -> bool {
    use EditorField::*;
    matches!(
        f,
        AddSession
            | RemoveSession
            | MoveUp
            | MoveDown
            | AddVariable
            | EnvRemove(_)
            | Reload
            | Overwrite
    )
}

// ----- selects ------------------------------------------------------------------------------

/// What a select shows for `value`: the label of its choice, or "Other…" with the typed text.
pub(crate) fn choice_of(
    value: Option<&str>,
    items: &Items,
    has_default: bool,
    error: bool,
) -> ChoiceView {
    let (label, other) = match value {
        None if has_default => (DEFAULT_LABEL.to_owned(), None),
        None => (String::new(), None),
        Some(v) => match items.iter().find(|(x, _)| x == v) {
            Some((_, label)) => (label.clone(), None),
            None => (OTHER_LABEL.to_owned(), Some(v.to_owned())),
        },
    };
    ChoiceView {
        label,
        other,
        error,
    }
}

/// The shells every shell select offers, without "Default" and "Other…": WSL, the WSL
/// `distros`, then the native ones.
pub(crate) fn shell_choices(distros: &Distros) -> Items {
    let default = distros.default.as_deref();
    let wsl = default.map_or("WSL (default distro)".to_owned(), |d| {
        format!("WSL (default: {d})")
    });
    let mut items: Items = vec![(WSL.to_owned(), wsl)];
    items.extend(
        distros
            .names
            .iter()
            .map(|d| (format!("wsl:{d}"), format!("wsl:{d}"))),
    );
    items.extend(
        NATIVE
            .iter()
            .map(|(v, l)| ((*v).to_owned(), (*l).to_owned())),
    );
    items
}

fn agent_items() -> Items {
    AGENTS
        .iter()
        .map(|a| ((*a).to_owned(), (*a).to_owned()))
        .collect()
}

/// A value that is none of the choices (and is not the absent "Default").
pub(crate) fn is_other(value: Option<&str>, items: &Items) -> bool {
    value.is_some_and(|v| !items.iter().any(|(x, _)| x == v))
}

/// Position of `value` among the slots: "Default" first when there is one, then the items, then
/// "Other…".
pub(crate) fn slot_of(value: Option<&str>, items: &Items, has_default: bool) -> usize {
    let lead = usize::from(has_default);
    match value {
        None => 0,
        Some(v) => items
            .iter()
            .position(|(x, _)| x == v)
            .map_or(items.len() + lead, |p| p + lead),
    }
}

pub(crate) fn value_at(
    slot: usize,
    items: &Items,
    has_default: bool,
    other: &str,
) -> Option<String> {
    let lead = usize::from(has_default);
    if has_default && slot == 0 {
        return None;
    }
    Some(
        items
            .get(slot - lead)
            .map_or_else(|| other.to_owned(), |(v, _)| v.clone()),
    )
}

/// `at` moved `dir` places around `n` slots.
pub(crate) fn step(at: usize, n: usize, dir: i32) -> usize {
    (at as i64 + i64::from(dir)).rem_euclid(n as i64) as usize
}

// ----- text editing -------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextOp<'a> {
    Insert(&'a str),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
}

fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(b, _)| b)
}

/// Applies `op` to `text` with the caret after `caret` characters.
pub(crate) fn apply_text(op: TextOp<'_>, text: &mut String, caret: &mut usize) {
    let len = text.chars().count();
    *caret = (*caret).min(len);
    match op {
        TextOp::Insert(s) => {
            text.insert_str(byte_at(text, *caret), s);
            *caret += s.chars().count();
        }
        TextOp::Backspace if *caret > 0 => {
            let (from, to) = (byte_at(text, *caret - 1), byte_at(text, *caret));
            text.replace_range(from..to, "");
            *caret -= 1;
        }
        TextOp::Delete if *caret < len => {
            let (from, to) = (byte_at(text, *caret), byte_at(text, *caret + 1));
            text.replace_range(from..to, "");
        }
        TextOp::Left => *caret = caret.saturating_sub(1),
        TextOp::Right => *caret = (*caret + 1).min(len),
        TextOp::Home => *caret = 0,
        TextOp::End => *caret = len,
        TextOp::Backspace | TextOp::Delete => {}
    }
}

/// Splits a command line into arguments: spaces separate them, double quotes group, and
/// backslashes before a double quote follow the Windows rules (`\"` is a quote, `\\"` a
/// backslash and a closing quote), so a Windows path survives.
pub fn split_command(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut started) = (false, false);
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                let run = chars[i..].iter().take_while(|c| **c == '\\').count();
                started = true;
                if chars.get(i + run) == Some(&'"') {
                    cur.extend(std::iter::repeat_n('\\', run / 2));
                    if run % 2 == 1 {
                        cur.push('"');
                        i += 1;
                    }
                } else {
                    cur.extend(std::iter::repeat_n('\\', run));
                }
                i += run;
                continue;
            }
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.push(c);
                started = true;
            }
        }
        i += 1;
    }
    if started {
        out.push(cur);
    }
    out
}

/// One argument as [`split_command`] reads it back: quoted when empty or when it holds a space
/// or a quote.
fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c.is_whitespace() || c == '"') {
        return arg.to_owned();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            c => {
                out.extend(std::iter::repeat_n('\\', slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

pub fn join_command(argv: &[String]) -> String {
    argv.iter()
        .map(|a| quote_arg(a))
        .collect::<Vec<_>>()
        .join(" ")
}

// ----- errors -------------------------------------------------------------------------------

/// The message of a workspace error without the file name, which the sheet shows above.
fn error_text(e: &WorkspaceError) -> String {
    match e {
        WorkspaceError::Invalid { msg, .. }
        | WorkspaceError::Parse { msg, .. }
        | WorkspaceError::Io { msg, .. } => msg.trim_end().to_owned(),
        WorkspaceError::NotFound(p) => format!("{}: no menel.toml found", p.display()),
    }
}

/// The line number an error message names (`line 7`), counted from 1 as the message does and
/// returned from 0.
pub fn error_line(msg: &str) -> Option<usize> {
    let at = msg.find("line ")? + "line ".len();
    let digits: String = msg[at..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<usize>().ok()?.checked_sub(1)
}

fn first_backticked(msg: &str) -> Option<&str> {
    let rest = &msg[msg.find('`')? + 1..];
    Some(&rest[..rest.find('`')?])
}

/// The fields a load error names: `workspace.name` for the project name, the quoted session
/// name for a session (every session of that name when it is duplicated).
fn marks_for(msg: &str, draft: &Draft) -> Marks {
    let mut marks = Marks {
        sessions: vec![SessionMarks::default(); draft.sessions.len()],
        ..Marks::default()
    };
    if msg.starts_with("workspace.name") {
        marks.name = true;
        marks.problem = Some(Problem {
            session: None,
            field: EditorField::Name,
            text: name_help(&draft.name),
        });
    } else if let Some(cycle) = msg.strip_prefix("sessions form a cycle: ") {
        for (i, s) in draft.sessions.iter().enumerate() {
            if cycle.split(" → ").any(|n| n == s.name) {
                marks.sessions[i] = SessionMarks {
                    any: true,
                    parent: true,
                    ..SessionMarks::default()
                };
                marks.problem.get_or_insert(Problem {
                    session: Some(i),
                    field: EditorField::SessionParent,
                    text: format!("These sessions are each other's parent: {cycle}."),
                });
            }
        }
    } else if let Some(name) = first_backticked(msg) {
        for (i, s) in draft.sessions.iter().enumerate() {
            if s.name == name {
                let about_parent = about_parent(msg);
                marks.sessions[i] = SessionMarks {
                    any: true,
                    name: msg.contains("session name"),
                    parent: about_parent,
                    shell: false,
                    command: msg.contains("`command`"),
                };
                // A duplicated name lands on its last session: usually the one just added.
                if let Some(problem) = session_problem(msg, s, i) {
                    marks.problem = Some(problem);
                }
            }
        }
    }
    marks
}

/// The field a load error about session `s` (at `i`) is shown under, and the error in plain
/// words.
fn session_problem(msg: &str, s: &DraftSession, i: usize) -> Option<Problem> {
    let (field, text) = if msg.starts_with("duplicate session name") {
        (
            EditorField::SessionName,
            "Another session already has this name.".to_owned(),
        )
    } else if msg.starts_with("session name") {
        (EditorField::SessionName, name_help(&s.name))
    } else if msg.contains("its own parent") {
        (
            EditorField::SessionParent,
            "A session can't be its own parent.".to_owned(),
        )
    } else if msg.contains(": parent `") {
        let parent = s.parent.as_deref().unwrap_or_default();
        (
            EditorField::SessionParent,
            format!("There is no session called \"{parent}\"."),
        )
    } else if msg.contains("`command` is empty") {
        (
            EditorField::SessionCommand,
            "Type the program to run.".to_owned(),
        )
    } else if msg.contains("`agent` is empty") {
        (
            EditorField::SessionAgentOther,
            "Type the agent's program.".to_owned(),
        )
    } else {
        return None;
    };
    Some(Problem {
        session: Some(i),
        field,
        text,
    })
}

/// Why `name` is not a valid name (`[a-z0-9][a-z0-9._-]{0,31}`), with a valid one to try when
/// there is one.
fn name_help(name: &str) -> String {
    if name.is_empty() {
        return "Type a name.".to_owned();
    }
    let rule = if name.len() > 32 {
        "Use 32 characters at most."
    } else if name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
    {
        "Start with a letter or a digit."
    } else {
        "Lowercase letters, digits and . _ - only."
    };
    match slug(name).filter(|s| s != name && valid_name(s)) {
        Some(s) => format!("{rule} Try \"{s}\"."),
        None => rule.to_owned(),
    }
}

fn about_parent(msg: &str) -> bool {
    msg.contains("its own parent") || msg.contains(": parent `")
}

/// The rules the form adds to the file's: an empty shell ("Other…" left blank) and environment
/// variables without a name or set twice.
fn form_error(draft: &Draft) -> Option<(String, Marks)> {
    let mut marks = Marks {
        sessions: vec![SessionMarks::default(); draft.sessions.len()],
        ..Marks::default()
    };
    const EMPTY_SHELL: &str = "Pick a shell or type a program.";
    if draft.default_shell.as_deref() == Some("") {
        marks.shell = true;
        marks.problem = Some(Problem {
            session: None,
            field: EditorField::DefaultShellOther,
            text: EMPTY_SHELL.to_owned(),
        });
        return Some((
            "The default shell is empty. Pick one or type a program.".to_owned(),
            marks,
        ));
    }
    for (i, s) in draft.sessions.iter().enumerate() {
        let unnamed = s.env.iter().position(|(k, _)| k.trim().is_empty());
        let twice = s
            .env
            .iter()
            .enumerate()
            .position(|(n, (k, _))| s.env[..n].iter().any(|(o, _)| o == k));
        let problem = if s.shell.as_deref() == Some("") {
            marks.sessions[i].shell = true;
            Some((
                "the shell is empty. Pick one or type a program".to_owned(),
                EditorField::SessionShellOther,
                EMPTY_SHELL.to_owned(),
            ))
        } else if let Some(n) = unnamed {
            Some((
                "an environment variable has no name".to_owned(),
                EditorField::EnvKey(n),
                "A variable has no name.".to_owned(),
            ))
        } else {
            twice.map(|n| {
                let k = &s.env[n].0;
                (
                    format!("`{k}` is set twice"),
                    EditorField::EnvKey(n),
                    format!("\"{k}\" is set twice."),
                )
            })
        };
        if let Some((problem, field, text)) = problem {
            marks.sessions[i].any = true;
            marks.problem = Some(Problem {
                session: Some(i),
                field,
                text,
            });
            return Some((format!("Session `{}`: {problem}.", s.name), marks));
        }
    }
    None
}

#[cfg(test)]
#[path = "editor_tests.rs"]
mod tests;
