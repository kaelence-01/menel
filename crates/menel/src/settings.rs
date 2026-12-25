//! Model of the Settings tab (ADR-0017): which section is shown, the workspaces listed in its
//! list, the workspace form being edited and the question before unsaved changes are dropped.
//!
//! The tab has no session. The app owns it next to the terminals, draws it instead of the panes
//! while it is focused, and feeds the form's file work through `editor_io` as before.

use std::path::{Path, PathBuf};

use menel_ipc::msg::{ProjectColor, SessionInfo, SessionState};

use crate::config_edit::{ConfigDoc, Saved};
use crate::delete;
use crate::editor::{Editor, Place};
use crate::editor_io::Known;
use crate::general::GeneralForm;
use crate::shells::Distros;
use crate::view::FormLayout;
use crate::view::vm::{
    DeleteSwitch, DeleteView, GeneralState, SettingsView, TomlPanel, TreeDrag, TreeZone,
    UpdateView, UpdatesFocus, UpdatesView, WorkspaceRow, WorkspacesView,
};

pub use crate::view::vm::SettingsSection as Section;

/// What the unsaved-changes question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Discard {
    /// Closing the Settings tab.
    Close,
    /// Opening another workspace over the draft.
    Replace,
}

/// A workspace of the tree.
struct Entry {
    name: String,
    color: Option<ProjectColor>,
    path: PathBuf,
}

/// What opening another workspace over the form does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Nothing is lost: open it.
    Now,
    /// The draft has unsaved changes: the question is open, the app keeps what to open.
    Asked,
    /// A save is under way.
    Busy,
}

/// A session card being dragged.
#[derive(Debug, Clone, Copy)]
struct Drag {
    session: usize,
    over: Option<(usize, TreeZone)>,
    /// The pointer moved since the press: a release is a drop, not a click.
    moved: bool,
}

/// How a drag ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dragged {
    /// The session moved.
    Dropped,
    /// The pointer never moved: the press was a click on the row.
    Click(usize),
    Nothing,
}

/// The part of a tree row of height 1 that `frac` (0 at the top) falls in: the top and bottom
/// quarters put a dragged row before or after it, the middle half makes it a child.
pub fn zone_at(frac: f32) -> TreeZone {
    if frac < 0.25 {
        TreeZone::Before
    } else if frac > 0.75 {
        TreeZone::After
    } else {
        TreeZone::Into
    }
}

#[derive(Debug)]
pub struct Settings {
    /// The tab has the focus: it is drawn instead of the panes and takes the input.
    focused: bool,
    section: Section,
    known: Vec<Known>,
    editor: Option<Editor>,
    discard: Option<Discard>,
    delete: Option<delete::Ask>,
    /// The file a worker is deleting: its form takes no input, so no save writes it back.
    deleting: Option<PathBuf>,
    /// First line of the TOML panel shown.
    toml_scroll: usize,
    /// The panel must bring the selected session's block into view before the next frame.
    reveal: bool,
    /// First block of the form's body shown.
    form_scroll: usize,
    /// The form must bring the focused field into view before the next frame.
    form_reveal: bool,
    /// The control of the Updates section that has the keyboard focus.
    updates_focus: Option<UpdatesFocus>,
    /// Why the last write of `[updates] check` failed.
    updates_error: Option<String>,
    general: Option<GeneralForm>,
    /// Why the General form could not open.
    general_error: Option<String>,
    distros: Distros,
    general_scroll: usize,
    /// On a narrow window the centre column shows the TOML instead of the form. Kept while the tab
    /// is open.
    centre_toml: bool,
    drag: Option<Drag>,
}

impl Settings {
    pub fn new(section: Section) -> Self {
        Self {
            focused: true,
            section,
            known: Vec::new(),
            editor: None,
            discard: None,
            delete: None,
            deleting: None,
            toml_scroll: 0,
            reveal: true,
            form_scroll: 0,
            form_reveal: true,
            updates_focus: None,
            updates_error: None,
            general: None,
            general_error: None,
            distros: Distros::default(),
            general_scroll: 0,
            centre_toml: false,
            drag: None,
        }
    }

    pub fn general(&self) -> Option<&GeneralForm> {
        self.general.as_ref()
    }

    pub fn general_mut(&mut self) -> Option<&mut GeneralForm> {
        self.general.as_mut()
    }

    /// Takes the result of opening `config.toml`. A form that is open and has unsaved edits is
    /// kept; a failure shows its message until the next try.
    pub fn set_general(&mut self, opened: Result<GeneralForm, String>) {
        match opened {
            Ok(mut form) => {
                form.set_distros(self.distros.clone());
                self.general = Some(form);
                self.general_error = None;
                self.general_scroll = 0;
            }
            Err(e) => {
                self.general = None;
                self.general_error = Some(e);
            }
        }
    }

    pub fn set_distros(&mut self, distros: Distros) {
        if let Some(g) = self.general.as_mut() {
            g.set_distros(distros.clone());
        }
        self.distros = distros;
    }

    pub fn centre_toml(&self) -> bool {
        self.centre_toml
    }

    pub fn set_centre_toml(&mut self, toml: bool) {
        self.centre_toml = toml;
    }

    // ----- dragging a session card ------------------------------------------------------------

    pub fn begin_drag(&mut self, session: usize) {
        self.drag = Some(Drag {
            session,
            over: None,
            moved: false,
        });
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The pointer moved over `row`, a session index with how far down its card it is (0 to 1),
    /// or over no card. A drop that would make a cycle shows no target.
    pub fn drag_over(&mut self, row: Option<(usize, f32)>) {
        let Some(d) = self.drag.as_mut() else {
            return;
        };
        d.moved = true;
        let allowed = |to: usize| {
            self.editor
                .as_ref()
                .is_some_and(|e| e.can_drop(d.session, to))
        };
        d.over = row
            .filter(|(to, _)| allowed(*to))
            .map(|(to, frac)| (to, zone_at(frac)));
    }

    /// Esc: drops nothing. True when a drag was under way.
    pub fn cancel_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// The release: moves the session onto the target, if there is one.
    pub fn finish_drag(&mut self) -> Dragged {
        let Some(d) = self.drag.take() else {
            return Dragged::Nothing;
        };
        match d.over {
            Some((to, zone)) => {
                let place = match zone {
                    TreeZone::Into => Place::Into,
                    TreeZone::Before => Place::Before,
                    TreeZone::After => Place::After,
                };
                let moved = self
                    .editor
                    .as_mut()
                    .is_some_and(|e| e.move_to(d.session, to, place));
                self.follow_selection();
                if moved {
                    Dragged::Dropped
                } else {
                    Dragged::Nothing
                }
            }
            None if !d.moved => Dragged::Click(d.session),
            None => Dragged::Nothing,
        }
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn focus(&mut self) {
        self.focused = true;
    }

    /// Gives the focus back to the terminals; the draft stays. True when it had the focus.
    pub fn leave(&mut self) -> bool {
        self.close_dropdown();
        std::mem::replace(&mut self.focused, false)
    }

    /// True when the tab may close now. Otherwise it asked about the unsaved changes, or a save
    /// is under way and it stays.
    pub fn request_close(&mut self) -> bool {
        self.close_dropdown();
        self.delete = None;
        if self.is_saving() || self.is_deleting() {
            return false;
        }
        if self.is_dirty() || self.general.as_ref().is_some_and(GeneralForm::is_dirty) {
            self.discard = Some(Discard::Close);
            return false;
        }
        true
    }

    pub fn request_open(&mut self) -> Route {
        self.delete = None;
        if self.is_saving() || self.is_deleting() {
            Route::Busy
        } else if self.is_dirty() {
            self.discard = Some(Discard::Replace);
            Route::Asked
        } else {
            Route::Now
        }
    }

    pub fn set_section(&mut self, section: Section) {
        if section != self.section {
            self.delete = None;
        }
        self.section = section;
        self.close_dropdown();
    }

    /// Closes the open list of a select, in either form. False when none was open.
    pub fn close_dropdown(&mut self) -> bool {
        let editor = self.editor.as_mut().filter(|e| e.dropdown_open());
        let general = self.general.as_mut().filter(|g| g.dropdown_open());
        let open = editor.is_some() || general.is_some();
        if let Some(e) = editor {
            e.close_dropdown();
        }
        if let Some(g) = general {
            g.close_dropdown();
        }
        open
    }

    pub fn section(&self) -> Section {
        self.section
    }

    /// The Updates section as drawn: `base` carries what the app knows; the focus and the
    /// error are this tab's.
    pub fn updates_view(&self, mut base: UpdatesView) -> UpdatesView {
        base.focus = self.updates_focus;
        base.error = self.updates_error.clone();
        base
    }

    pub fn updates_focus(&self) -> Option<UpdatesFocus> {
        self.updates_focus
    }

    pub fn set_updates_error(&mut self, error: Option<String>) {
        self.updates_error = error;
    }

    /// Moves the focus to the next (`delta` 1) or previous (-1) of `controls`, wrapping.
    pub fn move_updates_focus(&mut self, controls: &[UpdatesFocus], delta: isize) {
        if controls.is_empty() {
            self.updates_focus = None;
            return;
        }
        let n = controls.len() as isize;
        let at = self
            .updates_focus
            .and_then(|f| controls.iter().position(|c| *c == f));
        let next = match at {
            Some(i) => (i as isize + delta).rem_euclid(n),
            None if delta < 0 => n - 1,
            None => 0,
        };
        self.updates_focus = Some(controls[next as usize]);
    }

    pub fn set_known(&mut self, known: Vec<Known>) {
        self.known = known;
    }

    pub fn editor(&self) -> Option<&Editor> {
        self.editor.as_ref()
    }

    pub fn editor_mut(&mut self) -> Option<&mut Editor> {
        self.editor.as_mut()
    }

    pub fn set_editor(&mut self, editor: Option<Editor>) {
        self.editor = editor;
        self.delete = None;
        self.toml_scroll = 0;
        self.reveal = true;
        self.form_scroll = 0;
        self.form_reveal = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::is_dirty)
    }

    pub fn is_saving(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::is_saving)
    }

    pub fn asking(&self) -> Option<Discard> {
        self.discard
    }

    /// Closes the question and says what it was about.
    pub fn answer(&mut self) -> Option<Discard> {
        self.discard.take()
    }

    /// Opens the delete confirmation for the workspace of the form; `home` is the folder of
    /// workspaces. Does nothing while the form has no file to delete.
    pub fn ask_delete(&mut self, os: &str, home: Option<&Path>) {
        let Some(ed) = self.editor.as_ref().filter(|e| e.can_delete()) else {
            return;
        };
        if self.discard.is_some() || self.deleting.is_some() {
            return;
        }
        let in_home = delete::in_home(os, ed.path(), home);
        self.delete = Some(delete::Ask::new(
            ed.path().to_path_buf(),
            ed.saved_name().to_owned(),
            in_home,
        ));
        self.close_dropdown();
    }

    pub fn asking_delete(&self) -> Option<&delete::Ask> {
        self.delete.as_ref()
    }

    pub fn toggle_delete(&mut self, which: DeleteSwitch) {
        if let Some(a) = self.delete.as_mut() {
            match which {
                DeleteSwitch::File => a.delete_file = !a.delete_file,
                DeleteSwitch::Sessions => a.stop_sessions = !a.stop_sessions,
            }
        }
    }

    pub fn cancel_delete(&mut self) {
        self.delete = None;
    }

    /// Closes the confirmation with "Delete": what the worker has to do.
    pub fn confirm_delete(&mut self) -> Option<delete::Ask> {
        let ask = self.delete.take()?;
        self.deleting = Some(ask.path.clone());
        Some(ask)
    }

    /// The form's file is being deleted.
    pub fn is_deleting(&self) -> bool {
        self.deleting.is_some()
    }

    /// The worker answered. On success the file leaves the tree, and its form closes; returns
    /// whether it did.
    pub fn finish_delete(&mut self, done: &delete::Done) -> bool {
        self.deleting = None;
        if done.result.is_err() {
            return false;
        }
        let path = &done.ask.path;
        self.known.retain(|k| k.path != *path);
        let open = self.editor.as_ref().is_some_and(|e| e.path() == path);
        if open {
            self.set_editor(None);
        }
        open
    }

    /// The workspaces of the tree: the known ones, then the open one when it has no file in the
    /// list yet (a new workspace).
    fn entries(&self) -> Vec<Entry> {
        let mut out: Vec<Entry> = self
            .known
            .iter()
            .map(|k| Entry {
                name: k.name.clone(),
                color: k.color,
                path: k.path.clone(),
            })
            .collect();
        if let Some(ed) = &self.editor
            && !out.iter().any(|e| e.path == ed.path())
        {
            out.push(Entry {
                name: String::new(),
                color: None,
                path: ed.path().to_path_buf(),
            });
        }
        out
    }

    /// The file of the workspace at `row` of the tree.
    pub fn row_path(&self, row: usize) -> Option<PathBuf> {
        self.entries().into_iter().nth(row).map(|e| e.path)
    }

    /// Moves the TOML panel by `lines`, down when positive, within the text. The panel stops
    /// following the selected session until the selection changes.
    pub fn scroll_toml(&mut self, lines: isize) {
        if self.section == Section::General {
            let total = self
                .general
                .as_ref()
                .map_or(0, |g| g.toml().lines().count());
            let to = self.general_scroll as isize + lines;
            self.general_scroll = to.clamp(0, total.saturating_sub(1) as isize) as usize;
            return;
        }
        let total = self
            .editor
            .as_ref()
            .map_or(0, |e| e.toml().0.lines().count());
        let to = self.toml_scroll as isize + lines;
        self.toml_scroll = to.clamp(0, total.saturating_sub(1) as isize) as usize;
        self.reveal = false;
    }

    /// Asks the panel to show the selected session's block, and the form the focused field, after
    /// the next change of selection, focus or text.
    pub fn follow_selection(&mut self) {
        self.reveal = true;
        self.form_reveal = true;
    }

    /// Moves the form by `blocks`, down when positive. It stops following the focus until the
    /// next change.
    pub fn scroll_form(&mut self, blocks: isize) {
        self.form_scroll = self.form_scroll.saturating_add_signed(blocks);
        self.form_reveal = false;
    }

    /// Settles the form's offset for the next frame, laid out as `layout`: inside its range and,
    /// while it follows the focus, showing it. A drag keeps what is under the pointer.
    pub(crate) fn settle_form(&mut self, layout: &FormLayout) -> usize {
        self.form_scroll = if self.form_reveal && self.drag.is_none() {
            layout.reveal(self.form_scroll)
        } else {
            layout.clamp(self.form_scroll)
        };
        self.form_scroll
    }

    /// Scrolls the panel, when it is following the selection, so the selected session's block
    /// starts in view; `visible` is how many lines the panel shows.
    pub fn reveal_selection(&mut self, visible: usize) {
        if !self.reveal {
            return;
        }
        let Some(ed) = &self.editor else {
            return;
        };
        let mark = ed
            .selected_session()
            .and_then(|name| session_block_lines(ed.toml().0, name));
        let Some((start, end)) = mark else {
            self.toml_scroll = 0;
            return;
        };
        let visible = visible.max(1);
        if start < self.toml_scroll || end >= self.toml_scroll + visible {
            self.toml_scroll = start.saturating_sub(1);
        }
    }

    /// What the view draws. `infos` are the host's sessions; `color_of` gives the colour a
    /// project would have in the sidebar, for the workspaces whose file sets none.
    pub fn view(
        &self,
        focused: bool,
        infos: &[SessionInfo],
        update_available: bool,
        color_of: &dyn Fn(&str) -> ProjectColor,
    ) -> SettingsView {
        let entries = self.entries();
        let open = self
            .editor
            .as_ref()
            .and_then(|ed| entries.iter().position(|e| e.path == ed.path()));
        let running_names = |group: &str| declared_running(infos, group);
        let editor = self.editor.as_ref().map(|ed| {
            let running = running_names(ed.opened_name());
            ed.view(&running)
        });
        let rows = entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let (name, color, group) = match (&editor, open == Some(i)) {
                    (Some(ev), true) => (
                        ev.project.name.clone(),
                        ev.project.colour,
                        self.editor.as_ref().map_or("", Editor::opened_name),
                    ),
                    _ => (e.name.clone(), e.color, e.name.as_str()),
                };
                WorkspaceRow {
                    color: color.unwrap_or_else(|| color_of(&name)),
                    running: running_in(infos, group),
                    name,
                }
            })
            .collect();
        let toml = match &editor {
            Some(ev) => TomlPanel {
                file: file_name(self.editor.as_ref().map_or(Path::new(""), Editor::path)),
                text: ev.toml.clone(),
                scroll: self.toml_scroll,
                mark: self
                    .editor
                    .as_ref()
                    .and_then(Editor::selected_session)
                    .and_then(|name| session_block_lines(&ev.toml, name)),
                error_line: ev.toml_error_line,
                stale: ev.toml_stale,
            },
            None => TomlPanel {
                file: String::new(),
                text: String::new(),
                scroll: 0,
                mark: None,
                error_line: None,
                stale: false,
            },
        };
        SettingsView {
            focused,
            section: self.section,
            update_available,
            discard: self.discard.is_some(),
            delete: self.delete.as_ref().map(|a| {
                let running = running_in(infos, &a.name);
                DeleteView {
                    name: a.name.clone(),
                    file_note: a.file_note(std::env::consts::OS),
                    unsaved: self.is_dirty(),
                    delete_file: (!a.in_home).then_some(a.delete_file),
                    stop_sessions: (running > 0).then_some((running, a.stop_sessions)),
                }
            }),
            workspaces: WorkspacesView {
                rows,
                open,
                scroll: self.form_scroll,
                editor,
                toml,
            },
            updates: UpdatesView::default(),
            general: match &self.general {
                Some(g) => GeneralState::Ready(Box::new(g.view(self.general_scroll))),
                None => GeneralState::Failed(
                    self.general_error
                        .clone()
                        .unwrap_or_else(|| "Loading…".to_owned()),
                ),
            },
            centre_toml: self.centre_toml,
            drag: self.drag.filter(|d| d.moved).map(|d| TreeDrag {
                session: d.session,
                target: d.over,
            }),
        }
    }
}

/// Names of the booting or running host sessions, for the update popover.
pub fn running_names(infos: &[SessionInfo]) -> Vec<String> {
    infos
        .iter()
        .filter(|i| is_running(i))
        .map(|i| i.name.clone())
        .collect()
}

/// Writes `[updates] check` into the config file at `path` without touching anything else. When
/// the file changed under us it is read again and the write retried once.
pub fn write_check_updates(path: &Path, on: bool) -> Result<(), String> {
    let (mut doc, mut general) = ConfigDoc::open(path)?;
    general.check_updates = on;
    if doc.save(&general, false)? == Saved::Written {
        return Ok(());
    }
    let mut general = doc.reload()?;
    general.check_updates = on;
    match doc.save(&general, false)? {
        Saved::Written => Ok(()),
        Saved::Conflict => Err(format!(
            "{} keeps changing; try again",
            path.file_name().map_or_else(
                || "config.toml".to_owned(),
                |n| n.to_string_lossy().into_owned()
            )
        )),
    }
}

/// The controls of the Updates section that take the keyboard, in Tab order. The update button
/// only exists while a release waits or a failed install can be retried.
pub fn updates_controls(update: &UpdateView) -> Vec<UpdatesFocus> {
    use crate::view::vm::UpdateState;
    let mut controls = vec![UpdatesFocus::CheckNow, UpdatesFocus::Switch];
    if matches!(
        update.state,
        UpdateState::Available { .. } | UpdateState::Failed { .. }
    ) {
        controls.push(UpdatesFocus::UpdateNow);
    }
    controls.push(UpdatesFocus::Notes);
    controls
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn is_running(info: &SessionInfo) -> bool {
    matches!(info.state, SessionState::Booting | SessionState::Running)
}

/// Booting or running host sessions whose project is `group`.
pub fn running_in(infos: &[SessionInfo], group: &str) -> usize {
    infos
        .iter()
        .filter(|i| i.group.as_deref() == Some(group) && is_running(i))
        .count()
}

/// Names of the declared sessions of `group` that are booting or running.
pub fn declared_running(infos: &[SessionInfo], group: &str) -> Vec<String> {
    infos
        .iter()
        .filter(|i| i.declared && i.group.as_deref() == Some(group) && is_running(i))
        .map(|i| i.name.clone())
        .collect()
}

/// The first and last line (from 0, inclusive) of the `[[session]]` block named `name`: from its
/// header to the line before the next table header, without the blank and comment lines that
/// introduce that next table. `None` when no block has that name.
pub fn session_block_lines(text: &str, name: &str) -> Option<(usize, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let headers: Vec<usize> = (0..lines.len()).filter(|&i| is_header(lines[i])).collect();
    for (n, &start) in headers.iter().enumerate() {
        if code_of(lines[start]) != "[[session]]" {
            continue;
        }
        let next = headers.get(n + 1).copied().unwrap_or(lines.len());
        if !lines[start + 1..next]
            .iter()
            .any(|l| name_value(l) == Some(name))
        {
            continue;
        }
        let mut end = next - 1;
        while end > start && {
            let t = lines[end].trim();
            t.is_empty() || t.starts_with('#')
        } {
            end -= 1;
        }
        return Some((start, end));
    }
    None
}

/// A line that opens a `[table]` or `[[array of tables]]`.
fn is_header(line: &str) -> bool {
    let t = code_of(line);
    t.starts_with('[') && t.ends_with(']') && !t.contains('=')
}

/// The line without its trailing comment and whitespace. A `#` inside a string is rare on a header
/// or a `name` line and is not treated specially.
fn code_of(line: &str) -> &str {
    line.split('#').next().unwrap_or("").trim()
}

/// The value of a `name = "…"` line.
fn name_value(line: &str) -> Option<&str> {
    let rest = code_of(line).strip_prefix("name")?.trim_start();
    let value = rest.strip_prefix('=')?.trim();
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    value[1..].strip_suffix(quote)
}

#[cfg(test)]
mod tests {
    use menel_ipc::msg::{SessionKind, Size};

    use super::*;
    use crate::view::vm::SettingsSection;

    const TEXT: &str = r#"# echo workspace
[workspace]
name = "echo"

# The agent
[[session]]
name = "tyt"
agent = "claude"

# Backend
[[session]]
name = "api"   # the api
parent = "tyt"
env = { A = "1" }

[[session]]
name = "worker"
command = ["cargo", "watch"]
"#;

    fn info(name: &str, group: Option<&str>, state: SessionState, declared: bool) -> SessionInfo {
        SessionInfo {
            id: menel_ipc::msg::SessionId(1),
            name: name.into(),
            kind: SessionKind::Native,
            state,
            size: Size { cols: 80, rows: 24 },
            created_ms: 0,
            pid: None,
            last_seq: 0,
            cwd: None,
            group: group.map(str::to_owned),
            parent: None,
            declared,
            color: None,
        }
    }

    #[test]
    fn the_first_block_runs_to_the_comment_of_the_next() {
        // Lines from 0: the header is line 5 and `agent` line 7; line 8 is blank and line 9 a
        // comment that belongs to the next block.
        assert_eq!(session_block_lines(TEXT, "tyt"), Some((5, 7)));
    }

    #[test]
    fn a_middle_block_is_found_by_its_name_key_even_with_a_comment() {
        assert_eq!(session_block_lines(TEXT, "api"), Some((10, 13)));
    }

    #[test]
    fn the_last_block_ends_at_the_last_line() {
        assert_eq!(session_block_lines(TEXT, "worker"), Some((15, 17)));
    }

    #[test]
    fn an_unknown_name_and_the_workspace_name_are_not_blocks() {
        assert_eq!(session_block_lines(TEXT, "nope"), None);
        assert_eq!(session_block_lines(TEXT, "echo"), None);
        assert_eq!(session_block_lines("", "tyt"), None);
    }

    #[test]
    fn a_block_may_be_followed_by_another_kind_of_table() {
        let text = "[[session]]\nname = \"a\"\n\n[attention]\nnotify = true\n";
        assert_eq!(session_block_lines(text, "a"), Some((0, 1)));
    }

    #[test]
    fn single_quoted_names_match_too() {
        assert_eq!(
            session_block_lines("[[session]]\nname = 'a'\n", "a"),
            Some((0, 1))
        );
    }

    #[test]
    fn counts_include_booting_and_running_sessions_of_the_group_only() {
        let infos = [
            info("a", Some("echo"), SessionState::Running, true),
            info("b", Some("echo"), SessionState::Booting, false),
            info("c", Some("echo"), SessionState::Lost, true),
            info("d", Some("other"), SessionState::Running, true),
            info("e", None, SessionState::Running, false),
        ];
        assert_eq!(running_in(&infos, "echo"), 2);
        assert_eq!(running_in(&infos, "none"), 0);
        assert_eq!(declared_running(&infos, "echo"), ["a"]);
    }

    fn known(name: &str, path: &str) -> Known {
        Known {
            name: name.into(),
            path: PathBuf::from(path),
            color: None,
        }
    }

    fn colour(_: &str) -> ProjectColor {
        ProjectColor::Lime
    }

    #[test]
    fn the_tree_lists_every_known_workspace_with_its_running_count() {
        let mut s = Settings::new(Section::Workspaces);
        s.set_known(vec![
            known("echo", "/h/echo.toml"),
            known("web", "/h/web.toml"),
        ]);
        let infos = [info("a", Some("echo"), SessionState::Running, true)];
        let v = s.view(true, &infos, false, &colour);
        let rows: Vec<(&str, usize)> = v
            .workspaces
            .rows
            .iter()
            .map(|r| (r.name.as_str(), r.running))
            .collect();
        assert_eq!(rows, [("echo", 1), ("web", 0)]);
        assert_eq!(v.workspaces.open, None);
        assert_eq!(s.row_path(1), Some(PathBuf::from("/h/web.toml")));
        assert_eq!(s.row_path(2), None);
    }

    #[test]
    fn a_new_workspace_is_listed_after_the_known_ones_and_open() {
        let mut s = Settings::new(Section::Workspaces);
        s.set_known(vec![known("echo", "/h/echo.toml")]);
        open_new(&mut s);
        let v = s.view(true, &[], false, &colour);
        assert_eq!(v.workspaces.rows.len(), 2);
        assert_eq!(v.workspaces.open, Some(1));
        assert_eq!(v.workspaces.rows[1].name, "new");
        assert!(!v.workspaces.toml.text.is_empty(), "the TOML is rendered");
    }

    fn open_new(s: &mut Settings) {
        let mut ed = Editor::loading(PathBuf::from("/h/new.toml"));
        let (doc, draft) =
            menel_workspace::Document::create_at(Path::new("/h/new.toml"), "new", None);
        ed.opened(doc, draft, false);
        s.set_editor(Some(ed));
    }

    fn dirty() -> Settings {
        let mut s = Settings::new(Section::Workspaces);
        open_new(&mut s);
        s.editor_mut().unwrap().insert_text("x");
        assert!(s.is_dirty());
        s
    }

    #[test]
    fn deleting_is_asked_only_for_a_file_and_closes_its_form_on_success() {
        let mut s = Settings::new(Section::Workspaces);
        open_new(&mut s);
        s.ask_delete("linux", Some(Path::new("/h")));
        assert!(s.asking_delete().is_none(), "a new workspace has no file");

        let (dir, mut s) = tree_settings();
        let path = dir.join("tree.toml");
        s.ask_delete("linux", Some(&dir));
        let ask = s.asking_delete().unwrap();
        assert!(ask.in_home && ask.stop_sessions && !ask.delete_file);
        let v = s.view(true, &[], false, &colour).delete.unwrap();
        assert_eq!(
            (v.delete_file, v.stop_sessions, v.unsaved),
            (None, None, false)
        );
        s.cancel_delete();

        s.ask_delete("linux", Some(Path::new("/elsewhere")));
        s.toggle_delete(DeleteSwitch::File);
        let name = s.asking_delete().unwrap().name.clone();
        let infos = [info("a", Some(&name), SessionState::Running, true)];
        let v = s.view(true, &infos, false, &colour).delete.unwrap();
        assert_eq!(v.delete_file, Some(true));
        assert_eq!(v.stop_sessions, Some((1, true)));

        let ask = s.confirm_delete().unwrap();
        assert!(s.is_deleting() && !s.request_close());
        assert_eq!(s.request_open(), Route::Busy);
        let mut done = delete::Done {
            ask,
            result: Err("no".into()),
        };
        assert!(!s.finish_delete(&done));
        assert!(
            s.editor().is_some() && !s.is_deleting(),
            "a failure keeps it"
        );
        done.result = Ok(());
        s.set_known(vec![known("tree", &path.display().to_string())]);
        assert!(s.finish_delete(&done));
        assert!(s.editor().is_none());
        assert_eq!(s.row_path(0), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_tab_has_the_focus_and_leaving_keeps_the_draft() {
        let mut s = dirty();
        assert!(s.is_focused());
        assert!(s.leave(), "it had the focus");
        assert!(!s.leave());
        assert!(!s.view(false, &[], false, &colour).focused);
        assert!(
            s.is_dirty(),
            "the draft stays while the terminals are shown"
        );
        s.focus();
        assert!(s.is_focused());
        assert_eq!(s.editor().unwrap().view(&[]).name, "newx");
    }

    #[test]
    fn closing_a_clean_tab_is_allowed_and_a_dirty_one_asks() {
        let mut clean = Settings::new(Section::Workspaces);
        open_new(&mut clean);
        assert!(clean.request_close());
        let mut s = dirty();
        assert!(!s.request_close());
        assert_eq!(s.asking(), Some(Discard::Close));
        assert!(s.view(true, &[], false, &colour).discard);
        assert_eq!(s.answer(), Some(Discard::Close));
        assert_eq!(s.answer(), None);
    }

    #[test]
    fn opening_a_second_workspace_over_a_dirty_draft_asks_first() {
        let mut clean = Settings::new(Section::Workspaces);
        assert_eq!(clean.request_open(), Route::Now);
        open_new(&mut clean);
        assert_eq!(clean.request_open(), Route::Now);
        let mut s = dirty();
        assert_eq!(s.request_open(), Route::Asked);
        assert_eq!(s.asking(), Some(Discard::Replace));
    }

    #[test]
    fn a_save_in_flight_blocks_closing_and_opening() {
        let mut s = Settings::new(Section::Workspaces);
        open_new(&mut s);
        let ed = s.editor_mut().unwrap();
        ed.insert_text("x");
        let crate::editor::Effect::Save(_job) = ed.key(
            &crate::input::Key::Char("s".into()),
            crate::input::Mods {
                ctrl: true,
                alt: false,
                shift: false,
            },
        ) else {
            panic!("expected a save");
        };
        assert!(s.is_saving());
        assert!(!s.request_close());
        assert_eq!(s.asking(), None);
        assert_eq!(s.request_open(), Route::Busy);
    }

    #[test]
    fn sections_switch_and_start_on_the_one_asked() {
        let mut s = Settings::new(Section::Updates);
        assert_eq!(
            s.view(false, &[], false, &colour).section,
            SettingsSection::Updates
        );
        s.set_section(Section::General);
        assert_eq!(s.view(false, &[], true, &colour).section, Section::General);
        assert!(s.view(false, &[], true, &colour).update_available);
    }

    #[test]
    fn scrolling_stays_inside_the_text() {
        let mut s = Settings::new(Section::Workspaces);
        open_new(&mut s);
        let total = s.editor().unwrap().toml().0.lines().count();
        let scroll = |s: &Settings| s.view(true, &[], false, &colour).workspaces.toml.scroll;
        s.scroll_toml(-5);
        assert_eq!(scroll(&s), 0);
        s.scroll_toml(1000);
        assert_eq!(scroll(&s), total - 1);
    }

    fn temp_config(name: &str, text: Option<&str>) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("menel-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        if let Some(text) = text {
            std::fs::write(&path, text).unwrap();
        }
        path
    }

    #[test]
    fn the_switch_writes_check_through_the_config_doc_and_keeps_comments() {
        let path = temp_config("write", Some("# mine\nfont_size = 15\n"));
        write_check_updates(&path, false).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# mine"));
        assert!(!crate::config::parse(&text).unwrap().0.check_updates);
        write_check_updates(&path, true).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(crate::config::parse(&text).unwrap().0.check_updates);
        assert!(text.contains("# mine"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_switch_creates_a_missing_file() {
        let path = temp_config("missing", None);
        write_check_updates(&path, false).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!crate::config::parse(&text).unwrap().0.check_updates);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_broken_config_is_reported_and_left_alone() {
        let path = temp_config("broken", Some("font_size = [\n"));
        assert!(write_check_updates(&path, false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "font_size = [\n");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn tab_moves_through_the_updates_controls_and_wraps() {
        use crate::view::vm::UpdateState;
        let mut update = UpdateView::default();
        assert_eq!(
            updates_controls(&update),
            [
                UpdatesFocus::CheckNow,
                UpdatesFocus::Switch,
                UpdatesFocus::Notes
            ]
        );
        update.state = UpdateState::Available {
            version: "0.2.3".into(),
            restarts_host: false,
        };
        let controls = updates_controls(&update);
        assert_eq!(controls.len(), 4);
        let mut s = Settings::new(Section::Updates);
        assert_eq!(s.updates_focus(), None);
        s.move_updates_focus(&controls, 1);
        assert_eq!(s.updates_focus(), Some(UpdatesFocus::CheckNow));
        s.move_updates_focus(&controls, -1);
        assert_eq!(s.updates_focus(), Some(UpdatesFocus::Notes));
        s.move_updates_focus(&controls, 1);
        assert_eq!(s.updates_focus(), Some(UpdatesFocus::CheckNow));
        let v = s.updates_view(UpdatesView::default());
        assert_eq!(v.focus, Some(UpdatesFocus::CheckNow));
    }

    #[test]
    fn running_names_skip_ended_sessions() {
        let infos = [
            info("a", None, SessionState::Running, false),
            info("b", None, SessionState::Booting, false),
        ];
        assert_eq!(running_names(&infos), ["a", "b"]);
    }

    const TREE: &str = "[workspace]\nname = \"tree\"\n\n[[session]]\nname = \"root\"\n\n[[session]]\nname = \"kid\"\nparent = \"root\"\n\n[[session]]\nname = \"other\"\n";

    fn tree_settings() -> (PathBuf, Settings) {
        // Tests run in parallel: each call needs its own folder, or one test removes another's file.
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("menel-settings-tree-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tree.toml");
        std::fs::write(&path, TREE).unwrap();
        let (doc, draft, _) = menel_workspace::Document::open(&path).unwrap();
        let mut ed = Editor::loading(path.clone());
        ed.opened(doc, draft, true);
        let mut s = Settings::new(Section::Workspaces);
        s.set_editor(Some(ed));
        (dir, s)
    }

    #[test]
    fn a_row_is_split_in_quarters_and_a_middle() {
        use crate::view::vm::TreeZone;
        assert_eq!(zone_at(0.0), TreeZone::Before);
        assert_eq!(zone_at(0.24), TreeZone::Before);
        assert_eq!(zone_at(0.25), TreeZone::Into);
        assert_eq!(zone_at(0.5), TreeZone::Into);
        assert_eq!(zone_at(0.75), TreeZone::Into);
        assert_eq!(zone_at(0.76), TreeZone::After);
        assert_eq!(zone_at(1.0), TreeZone::After);
    }

    #[test]
    fn a_drag_shows_a_target_except_over_itself_and_its_descendants() {
        use crate::view::vm::TreeZone;
        let (dir, mut s) = tree_settings();
        s.begin_drag(0);
        s.drag_over(Some((1, 0.5)));
        assert_eq!(s.view(true, &[], false, &colour).drag.unwrap().target, None);
        s.drag_over(Some((0, 0.5)));
        assert_eq!(s.view(true, &[], false, &colour).drag.unwrap().target, None);
        s.drag_over(Some((2, 0.1)));
        let d = s.view(true, &[], false, &colour).drag.unwrap();
        assert_eq!((d.session, d.target), (0, Some((2, TreeZone::Before))));
        s.drag_over(Some((2, 0.5)));
        assert_eq!(
            s.view(true, &[], false, &colour).drag.unwrap().target,
            Some((2, TreeZone::Into))
        );
        s.drag_over(None);
        assert_eq!(s.view(true, &[], false, &colour).drag.unwrap().target, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dropping_moves_the_session_and_escape_leaves_everything_as_it_was() {
        let (dir, mut s) = tree_settings();
        let parents = |s: &Settings| -> Vec<Option<String>> {
            let ed = s.editor().unwrap();
            let v = ed.view(&[]);
            v.sessions.iter().map(|x| Some(x.name.clone())).collect()
        };
        let before = parents(&s);
        s.begin_drag(2);
        s.drag_over(Some((0, 0.5)));
        assert!(s.cancel_drag());
        assert!(!s.is_dragging() && !s.cancel_drag());
        assert_eq!(s.finish_drag(), Dragged::Nothing);
        assert!(!s.is_dirty());
        assert_eq!(parents(&s), before);

        s.begin_drag(2);
        s.drag_over(Some((0, 0.5)));
        assert_eq!(s.finish_drag(), Dragged::Dropped);
        assert!(s.is_dirty());
        assert!(s.editor().unwrap().toml().0.contains("parent = \"root\""));
        assert_eq!(s.editor().unwrap().selected_session(), Some("other"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_press_on_the_handle_without_moving_is_a_click_on_the_row() {
        let (dir, mut s) = tree_settings();
        s.begin_drag(1);
        assert_eq!(s.finish_drag(), Dragged::Click(1));
        s.begin_drag(1);
        s.drag_over(None);
        assert_eq!(s.finish_drag(), Dragged::Nothing, "moved, but over no row");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_narrow_choice_is_kept_and_dirty_general_asks_before_closing() {
        let mut s = Settings::new(Section::General);
        assert!(!s.view(true, &[], false, &colour).centre_toml);
        s.set_centre_toml(true);
        assert!(s.view(true, &[], false, &colour).centre_toml);

        let dir = std::env::temp_dir().join(format!("menel-settings-gen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let general = crate::config_edit::General {
            font_family: None,
            font_size: None,
            shell: None,
            warn_multiline: true,
            copy_on_select: true,
            check_updates: true,
            editor_command: None,
            title_bar: None,
        };
        let form = GeneralForm::open(&dir.join("config.toml"), general, None, "sh".into());
        s.set_general(form);
        assert!(matches!(
            s.view(true, &[], false, &colour).general,
            GeneralState::Ready(_)
        ));
        assert!(s.request_close(), "clean");
        s.general_mut().unwrap().insert_text("x");
        assert!(!s.request_close(), "unsaved edits ask first");
        assert_eq!(s.asking(), Some(Discard::Close));
        s.set_general(Err("broken".into()));
        assert!(matches!(
            s.view(true, &[], false, &colour).general,
            GeneralState::Failed(m) if m == "broken"
        ));
        let _ = std::fs::remove_dir_all(dir);
    }
}
