//! Model of the Settings › General form (ADR-0017 §4): the UI settings of `config.toml`, edited
//! through [`ConfigDoc`] so only the keys the user changed are written.
//!
//! `config.toml` is small and local to the machine that runs MENEL, so its reads and writes run
//! on the UI thread, as the Updates switch already does; workspace files, which may sit behind
//! `\\wsl.localhost`, go through worker threads (`editor_io`).

use std::path::{Path, PathBuf};

use menel_window::TitleBar;

use crate::config::{self, DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::config_edit::{ConfigDoc, General, Saved};
use crate::dropdown::{self, Dropdown, Step};
use crate::editor::{
    DEFAULT_LABEL, OTHER_LABEL, TextOp, apply_text, choice_of, is_other, shell_choices, slot_of,
    step, value_at,
};
use crate::follow::{self, Follow};
use crate::input::{Key, Mods};
use crate::open_pane::is_wsl_shell;
use crate::shells::Distros;
use crate::view::vm::{
    ChoiceView, GeneralField, GeneralView, RestartFields, StatusKind, StatusLine, TomlPanel,
};

/// What a key or a click did that the app must act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// The file was written: the app applies the settings it can apply at once.
    Written,
}

/// What a look at the file on disk did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polled {
    Nothing,
    /// The form took the file's new content.
    Reloaded,
    /// The file changed under unsaved edits.
    Conflict,
}

#[derive(Debug)]
pub struct GeneralForm {
    doc: ConfigDoc,
    path: PathBuf,
    /// The file exists: a first save creates it.
    exists: bool,
    saved: General,
    draft: General,
    /// The font size as typed; it becomes `draft.font_size` while it is valid.
    size_text: String,
    /// What the running app uses, to tell the settings that wait for a restart.
    running: General,
    /// `$EDITOR`, for the placeholder of the editor command.
    env_editor: Option<String>,
    /// The shell a session gets when the form sets none.
    app_shell: String,
    focus: GeneralField,
    caret: usize,
    memo: String,
    distros: Distros,
    conflict: bool,
    io_error: Option<String>,
    toml: String,
    toml_error: Option<String>,
    /// The open list of the focused select: the shell or the title bar.
    dropdown: Option<Dropdown>,
}

fn size_text_of(size: Option<f32>) -> String {
    match size {
        None => String::new(),
        Some(s) if s.fract() == 0.0 => format!("{s:.0}"),
        Some(s) => s.to_string(),
    }
}

/// The frame a `title_bar` setting gives: an absent key is the platform default.
fn effective(t: Option<TitleBar>) -> TitleBar {
    t.unwrap_or_else(TitleBar::platform_default)
}

const TITLE_BARS: [TitleBar; 2] = [TitleBar::Integrated, TitleBar::Native];

fn title_bar_label(t: TitleBar) -> &'static str {
    match t {
        TitleBar::Integrated => "Integrated",
        TitleBar::Native => "Native",
    }
}

fn clean(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

fn is_text(f: GeneralField) -> bool {
    use GeneralField::*;
    matches!(f, FontFamily | FontSize | ShellOther | EditorCommand)
}

fn is_switch(f: GeneralField) -> bool {
    use GeneralField::*;
    matches!(f, WarnMultiline | CopyOnSelect | CheckUpdates)
}

/// The font size typed in the form: empty is "not set", otherwise a number inside the range.
pub fn parse_size(text: &str) -> Result<Option<f32>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let size: f32 = t
        .parse()
        .map_err(|_| "Font size must be a number".to_owned())?;
    if !(MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&size) {
        return Err(format!(
            "Font size {t} is out of range ({MIN_FONT_SIZE} to {MAX_FONT_SIZE})"
        ));
    }
    Ok(Some(size))
}

impl GeneralForm {
    /// Opens `path` (a missing file gives the defaults). `running` is what the app was started
    /// with; `app_shell` the shell it gives a session that sets none.
    pub fn open(
        path: &Path,
        running: General,
        env_editor: Option<String>,
        app_shell: String,
    ) -> Result<Self, String> {
        let (doc, general) = ConfigDoc::open(path)?;
        let mut form = Self {
            doc,
            path: path.to_path_buf(),
            exists: path.is_file(),
            size_text: size_text_of(general.font_size),
            saved: general.clone(),
            draft: general,
            running,
            env_editor,
            app_shell,
            focus: GeneralField::FontFamily,
            caret: 0,
            memo: String::new(),
            distros: Distros::default(),
            conflict: false,
            io_error: None,
            toml: String::new(),
            toml_error: None,
            dropdown: None,
        };
        form.recheck();
        form.set_focus(GeneralField::FontFamily);
        Ok(form)
    }

    pub fn toml(&self) -> &str {
        &self.toml
    }

    pub fn saved(&self) -> &General {
        &self.saved
    }

    pub fn set_distros(&mut self, distros: Distros) {
        self.distros = distros;
        self.dropdown = None;
    }

    /// The shell list is open: a click anywhere else only closes it.
    pub fn dropdown_open(&self) -> bool {
        self.dropdown.is_some()
    }

    pub fn close_dropdown(&mut self) {
        self.dropdown = None;
    }

    pub fn is_dirty(&self) -> bool {
        self.draft != self.saved || self.size_text != size_text_of(self.saved.font_size)
    }

    // ----- checking ---------------------------------------------------------------------------

    fn problem(&self) -> Option<String> {
        parse_size(&self.size_text)
            .err()
            .or_else(|| self.toml_error.clone())
    }

    fn recheck(&mut self) {
        if let Ok(size) = parse_size(&self.size_text) {
            self.draft.font_size = size;
        }
        match self.doc.render(&self.draft) {
            Ok(text) => {
                self.toml = text;
                self.toml_error = None;
            }
            Err(e) => self.toml_error = Some(e),
        }
    }

    /// The settings that only apply after a restart of MENEL, judged by the draft.
    pub fn restart_fields(&self) -> RestartFields {
        let (d, r) = (&self.draft, &self.running);
        RestartFields {
            font_family: clean(&d.font_family) != clean(&r.font_family),
            font_size: d.font_size.unwrap_or(DEFAULT_FONT_SIZE)
                != r.font_size.unwrap_or(DEFAULT_FONT_SIZE),
            shell: clean(&d.shell) != clean(&r.shell),
            title_bar: effective(d.title_bar) != effective(r.title_bar),
        }
    }

    // ----- saving and following the file ------------------------------------------------------

    /// Writes the form; a file that changed on disk becomes a conflict instead.
    pub fn save(&mut self, overwrite: bool) -> Outcome {
        if self.problem().is_some() {
            return Outcome::None;
        }
        match self.doc.save(&self.draft, overwrite) {
            Ok(Saved::Written) => {
                self.saved = self.draft.clone();
                self.exists = true;
                self.conflict = false;
                self.io_error = None;
                self.recheck();
                Outcome::Written
            }
            Ok(Saved::Conflict) => {
                self.conflict = true;
                self.set_focus(GeneralField::Reload);
                Outcome::None
            }
            Err(e) => {
                self.io_error = Some(e);
                Outcome::None
            }
        }
    }

    /// Reads the file again: the form is the file's content.
    pub fn reload(&mut self) {
        self.dropdown = None;
        match self.doc.reload() {
            Ok(general) => {
                self.size_text = size_text_of(general.font_size);
                self.saved = general.clone();
                self.draft = general;
                self.exists = self.path.is_file();
                self.conflict = false;
                self.io_error = None;
                self.recheck();
                if matches!(self.focus, GeneralField::Reload | GeneralField::Overwrite) {
                    self.set_focus(GeneralField::FontFamily);
                }
            }
            Err(e) => self.io_error = Some(e),
        }
    }

    /// Looks at the file once. A clean form takes its new content; one with unsaved edits asks.
    pub fn poll(&mut self) -> Polled {
        let changed = self.doc.changed_on_disk();
        match follow::decide(changed, self.is_dirty(), false) {
            Follow::Nothing => Polled::Nothing,
            Follow::Reload => {
                self.reload();
                Polled::Reloaded
            }
            Follow::Conflict if self.conflict => Polled::Nothing,
            Follow::Conflict => {
                self.conflict = true;
                Polled::Conflict
            }
        }
    }

    /// Another part of the window wrote `[updates] check`: the document is read again and the
    /// switch follows, whatever else is being edited.
    pub fn sync_check(&mut self, on: bool) {
        let dirty = self.is_dirty();
        let draft = self.draft.clone();
        let size_text = self.size_text.clone();
        self.reload();
        if dirty {
            self.draft = General {
                check_updates: on,
                ..draft
            };
            self.size_text = size_text;
            self.recheck();
        }
    }

    // ----- input ------------------------------------------------------------------------------

    fn order(&self) -> Vec<GeneralField> {
        use GeneralField::*;
        let mut v = vec![FontFamily, FontSize, Shell];
        if is_other(self.draft.shell.as_deref(), &shell_choices(&self.distros)) {
            v.push(ShellOther);
        }
        v.push(TitleBar);
        v.extend([WarnMultiline, CopyOnSelect, CheckUpdates, EditorCommand]);
        if self.conflict {
            v.extend([Reload, Overwrite]);
        }
        v
    }

    fn set_focus(&mut self, f: GeneralField) {
        self.focus = f;
        self.caret = self.text(f).map_or(0, |t| t.chars().count());
        self.dropdown = None;
    }

    fn move_focus(&mut self, step: isize) {
        let order = self.order();
        let next = match order.iter().position(|f| *f == self.focus) {
            Some(i) => (i as isize + step).rem_euclid(order.len() as isize) as usize,
            None => 0,
        };
        self.set_focus(order[next]);
    }

    fn text(&self, f: GeneralField) -> Option<String> {
        Some(match f {
            GeneralField::FontFamily => self.draft.font_family.clone().unwrap_or_default(),
            GeneralField::FontSize => self.size_text.clone(),
            GeneralField::ShellOther => self.draft.shell.clone().unwrap_or_default(),
            GeneralField::EditorCommand => self.draft.editor_command.clone().unwrap_or_default(),
            _ => return None,
        })
    }

    fn set_text(&mut self, f: GeneralField, t: String) {
        let some = |t: String| (!t.is_empty()).then_some(t);
        match f {
            GeneralField::FontFamily => self.draft.font_family = some(t),
            GeneralField::FontSize => self.size_text = t,
            GeneralField::ShellOther => self.draft.shell = Some(t),
            GeneralField::EditorCommand => self.draft.editor_command = some(t),
            _ => {}
        }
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
            self.io_error = None;
            self.recheck();
        }
    }

    pub fn insert_text(&mut self, text: &str) {
        if !is_text(self.focus) {
            return;
        }
        let line = text.lines().next().unwrap_or("");
        let line: String = line.chars().filter(|c| !c.is_control()).collect();
        self.edit(TextOp::Insert(&line));
    }

    pub fn key(&mut self, key: &Key, mods: Mods) -> Outcome {
        if let Some(d) = self.dropdown.as_mut() {
            match d.key(key) {
                Step::Stay => {}
                Step::Pick(i) => self.pick(i),
                Step::Close => self.dropdown = None,
            }
            return Outcome::None;
        }
        if mods.ctrl && !mods.alt {
            match key {
                Key::Char(s) if s.eq_ignore_ascii_case("s") && !mods.shift => {
                    return self.save(false);
                }
                Key::Enter => return self.save(false),
                _ => {}
            }
        }
        let f = self.focus;
        if matches!(key, Key::Tab) && !mods.ctrl && !mods.alt {
            self.move_focus(if mods.shift { -1 } else { 1 });
        } else if is_text(f) {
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
        } else if f == GeneralField::Shell {
            match key {
                Key::Left => self.cycle_shell(-1),
                Key::Right => self.cycle_shell(1),
                k if dropdown::opens(k) => self.open_dropdown(),
                _ => {}
            }
        } else if f == GeneralField::TitleBar {
            match key {
                Key::Left => self.cycle_title_bar(-1),
                Key::Right => self.cycle_title_bar(1),
                k if dropdown::opens(k) => self.open_dropdown(),
                _ => {}
            }
        } else if is_switch(f) || matches!(f, GeneralField::Reload | GeneralField::Overwrite) {
            let pressed = match key {
                Key::Enter => true,
                Key::Char(s) => s == " " && !mods.ctrl && !mods.alt,
                _ => false,
            };
            if pressed {
                return self.press(f);
            }
        }
        Outcome::None
    }

    pub fn click(&mut self, f: GeneralField) -> Outcome {
        let was_open = self.dropdown.is_some() && self.focus == f;
        self.set_focus(f);
        if matches!(f, GeneralField::Shell | GeneralField::TitleBar) {
            if !was_open {
                self.open_dropdown();
            }
            Outcome::None
        } else {
            self.press(f)
        }
    }

    fn press(&mut self, f: GeneralField) -> Outcome {
        match f {
            GeneralField::WarnMultiline => self.draft.warn_multiline ^= true,
            GeneralField::CopyOnSelect => self.draft.copy_on_select ^= true,
            GeneralField::CheckUpdates => self.draft.check_updates ^= true,
            GeneralField::Reload => {
                self.reload();
                return Outcome::None;
            }
            GeneralField::Overwrite => return self.save(true),
            _ => return Outcome::None,
        }
        self.io_error = None;
        self.recheck();
        Outcome::None
    }

    /// Chooses option `i` of the open shell list.
    pub fn click_option(&mut self, i: usize) {
        if self.dropdown.is_some() {
            self.pick(i);
        }
    }

    fn open_dropdown(&mut self) {
        if self.focus == GeneralField::TitleBar {
            let options = TITLE_BARS
                .iter()
                .map(|t| title_bar_label(*t).to_owned())
                .collect();
            let current = TITLE_BARS
                .iter()
                .position(|t| *t == effective(self.draft.title_bar))
                .unwrap_or(0);
            self.dropdown = Some(Dropdown::new(options, current));
            return;
        }
        let items = shell_choices(&self.distros);
        let options = std::iter::once(DEFAULT_LABEL.to_owned())
            .chain(items.iter().map(|(_, l)| l.clone()))
            .chain(std::iter::once(OTHER_LABEL.to_owned()))
            .collect();
        let current = slot_of(self.draft.shell.as_deref(), &items, true);
        self.dropdown = Some(Dropdown::new(options, current));
    }

    /// Chooses option `i` of the open list and closes it, stepping there with `cycle_shell` so
    /// "Other…" keeps its remembered text.
    fn pick(&mut self, i: usize) {
        let Some(d) = self.dropdown.take() else {
            return;
        };
        if i >= d.options.len() || i == d.current {
            return;
        }
        if self.focus == GeneralField::TitleBar {
            self.set_title_bar(TITLE_BARS[i]);
        } else {
            self.cycle_shell(i as i32 - d.current as i32);
        }
    }

    fn cycle_title_bar(&mut self, dir: i32) {
        let at = TITLE_BARS
            .iter()
            .position(|t| *t == effective(self.draft.title_bar))
            .unwrap_or(0);
        self.set_title_bar(TITLE_BARS[step(at, TITLE_BARS.len(), dir)]);
    }

    /// Choosing the platform default while the file has no key keeps the key absent, so the file
    /// is not written for a value it already implies.
    fn set_title_bar(&mut self, t: TitleBar) {
        let implied = self.saved.title_bar.is_none() && t == TitleBar::platform_default();
        self.draft.title_bar = (!implied).then_some(t);
        self.io_error = None;
        self.recheck();
    }

    fn cycle_shell(&mut self, dir: i32) {
        let items = shell_choices(&self.distros);
        let n = items.len() + 2;
        let current = self.draft.shell.clone();
        let at = slot_of(current.as_deref(), &items, true);
        if at == n - 1
            && let Some(text) = current.as_deref().filter(|t| !t.is_empty())
        {
            self.memo = text.to_owned();
        }
        self.draft.shell = value_at(step(at, n, dir), &items, true, &self.memo);
        self.io_error = None;
        self.recheck();
        self.fix_focus();
    }

    fn fix_focus(&mut self) {
        if !self.order().contains(&self.focus) {
            self.set_focus(GeneralField::Shell);
        }
    }

    // ----- drawing ----------------------------------------------------------------------------

    fn status(&self) -> StatusLine {
        let line = |text: String, kind| StatusLine { text, kind };
        if let Some(e) = self.problem() {
            return line(e, StatusKind::Error);
        }
        if self.conflict {
            let file = self.path.file_name().map_or_else(
                || "config.toml".to_owned(),
                |n| n.to_string_lossy().into_owned(),
            );
            return line(format!("{file} changed on disk."), StatusKind::Warning);
        }
        if let Some(e) = &self.io_error {
            return line(e.clone(), StatusKind::Error);
        }
        if self.is_dirty() || !self.exists {
            line("Not saved".into(), StatusKind::Unsaved)
        } else {
            line("Saved".into(), StatusKind::Saved)
        }
    }

    /// What the view draws. `scroll` and `error_line` belong to the TOML panel.
    pub fn view(&self, scroll: usize) -> GeneralView {
        let items = shell_choices(&self.distros);
        let effective_shell = clean(&self.draft.shell).unwrap_or(&self.app_shell);
        let hint = config::editor_command_for(
            None,
            self.env_editor.as_deref(),
            is_wsl_shell(effective_shell),
            std::env::consts::OS,
        );
        GeneralView {
            path: self.path.display().to_string(),
            focus: self.focus,
            caret: self.caret,
            font_family: self.draft.font_family.clone().unwrap_or_default(),
            font_size: self.size_text.clone(),
            size_error: parse_size(&self.size_text).is_err(),
            shell: choice_of(self.draft.shell.as_deref(), &items, true, false),
            warn_multiline: self.draft.warn_multiline,
            copy_on_select: self.draft.copy_on_select,
            check_updates: self.draft.check_updates,
            editor_command: self.draft.editor_command.clone().unwrap_or_default(),
            editor_hint: hint,
            title_bar: ChoiceView {
                label: title_bar_label(effective(self.draft.title_bar)).into(),
                other: None,
                error: false,
            },
            restart: self.restart_fields(),
            status: self.status(),
            conflict: self.conflict,
            toml: TomlPanel {
                file: self
                    .path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                text: self.toml.clone(),
                scroll,
                mark: None,
                error_line: None,
                stale: false,
            },
            dropdown: self.dropdown.as_ref().map(Dropdown::view),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Mods = Mods {
        ctrl: true,
        alt: false,
        shift: false,
    };
    const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
    };

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("menel-general-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn running() -> General {
        General {
            font_family: None,
            font_size: Some(14.0),
            shell: None,
            warn_multiline: true,
            copy_on_select: true,
            check_updates: true,
            editor_command: None,
            title_bar: None,
        }
    }

    fn form_for(text: Option<&str>, name: &str) -> (Dir, GeneralForm) {
        let d = dir(name);
        let path = d.0.join("config.toml");
        if let Some(t) = text {
            std::fs::write(&path, t).unwrap();
        }
        let f = GeneralForm::open(&path, running(), Some("vim".into()), "pwsh".into()).unwrap();
        (d, f)
    }

    fn typed(f: &mut GeneralForm, text: &str) {
        for c in text.chars() {
            f.key(&Key::Char(c.to_string()), NONE);
        }
    }

    fn go(f: &mut GeneralForm, field: GeneralField) {
        for _ in 0..20 {
            if f.focus == field {
                return;
            }
            f.key(&Key::Tab, NONE);
        }
        panic!("cannot reach {field:?}");
    }

    const SAMPLE: &str = "# mine\n[font]\nfamily = \"Cascadia Mono\"\nsize = 15\n";

    #[test]
    fn a_form_is_clean_until_something_changes() {
        let (_d, mut f) = form_for(Some(SAMPLE), "clean");
        assert!(!f.is_dirty());
        assert_eq!(f.status().text, "Saved");
        go(&mut f, GeneralField::CopyOnSelect);
        f.key(&Key::Char(" ".into()), NONE);
        assert!(f.is_dirty());
        assert_eq!(f.status().text, "Not saved");
        f.key(&Key::Char(" ".into()), NONE);
        assert!(!f.is_dirty());
    }

    #[test]
    fn saving_writes_only_the_changed_keys_and_keeps_comments() {
        let (d, mut f) = form_for(Some(SAMPLE), "save");
        go(&mut f, GeneralField::CopyOnSelect);
        f.key(&Key::Char(" ".into()), NONE);
        go(&mut f, GeneralField::EditorCommand);
        typed(&mut f, "code -w");
        assert!(f.toml().contains("command = \"code -w\""));
        assert_eq!(f.key(&Key::Char("s".into()), CTRL), Outcome::Written);
        let text = std::fs::read_to_string(d.0.join("config.toml")).unwrap();
        assert!(text.starts_with(SAMPLE), "{text}");
        assert!(
            text.contains("[selection]\ncopy_on_select = false\n"),
            "{text}"
        );
        assert!(text.contains("[editor]\ncommand = \"code -w\"\n"), "{text}");
        assert!(!f.is_dirty());
        assert_eq!(f.status().text, "Saved");
    }

    #[test]
    fn a_missing_file_is_created_on_the_first_save() {
        let (d, mut f) = form_for(None, "missing");
        assert!(!f.exists);
        assert_eq!(f.status().text, "Not saved");
        go(&mut f, GeneralField::CheckUpdates);
        f.key(&Key::Enter, NONE);
        assert_eq!(f.save(false), Outcome::Written);
        assert_eq!(
            std::fs::read_to_string(d.0.join("config.toml")).unwrap(),
            "[updates]\ncheck = false\n"
        );
        assert!(f.exists);
    }

    #[test]
    fn the_font_size_is_checked_while_typing_and_blocks_saving() {
        let (d, mut f) = form_for(Some(SAMPLE), "size");
        go(&mut f, GeneralField::FontSize);
        typed(&mut f, "0");
        assert_eq!(f.size_text, "150");
        assert_eq!(f.status().kind, StatusKind::Error);
        assert!(f.status().text.contains("out of range"));
        assert!(f.view(0).size_error);
        assert_eq!(f.save(false), Outcome::None);
        assert_eq!(
            std::fs::read_to_string(d.0.join("config.toml")).unwrap(),
            SAMPLE
        );
        for _ in 0..3 {
            f.key(&Key::Backspace, NONE);
        }
        typed(&mut f, "ab");
        assert_eq!(f.status().text, "Font size must be a number");
        for _ in 0..2 {
            f.key(&Key::Backspace, NONE);
        }
        typed(&mut f, "16");
        assert_eq!(f.status().kind, StatusKind::Unsaved);
        assert_eq!(f.save(false), Outcome::Written);
        assert!(
            std::fs::read_to_string(d.0.join("config.toml"))
                .unwrap()
                .contains("size = 16")
        );
        assert_eq!(parse_size(""), Ok(None));
        assert_eq!(parse_size(" 12.5 "), Ok(Some(12.5)));
    }

    #[test]
    fn settings_that_need_a_restart_are_told_apart_from_the_ones_applied_at_once() {
        let (_d, mut f) = form_for(Some(SAMPLE), "restart");
        // The running app has the default size and no font family: the file already differs.
        let r = f.view(0).restart;
        assert!(r.font_family && r.font_size && !r.shell);
        go(&mut f, GeneralField::Shell);
        f.key(&Key::Right, NONE);
        assert!(f.view(0).restart.shell);
        go(&mut f, GeneralField::WarnMultiline);
        f.key(&Key::Enter, NONE);
        assert!(
            !f.draft.warn_multiline,
            "applied at once on save, no restart note"
        );
    }

    #[test]
    fn the_editor_placeholder_follows_the_shell_and_the_environment() {
        let (_d, mut f) = form_for(None, "hint");
        assert_eq!(f.view(0).editor_hint, "vim");
        f.env_editor = None;
        assert_eq!(
            f.view(0).editor_hint,
            config::editor_command_for(None, None, false, std::env::consts::OS),
            "the app shell is native"
        );
        assert_ne!(
            f.view(0).editor_hint,
            "notepad",
            "a windowed editor leaves the pane empty"
        );
        go(&mut f, GeneralField::Shell);
        f.key(&Key::Right, NONE);
        assert_eq!(f.draft.shell.as_deref(), Some("wsl"));
        assert_eq!(f.view(0).editor_hint, "nano");
    }

    #[test]
    fn the_shell_select_cycles_and_other_gets_a_text_field() {
        let (_d, mut f) = form_for(None, "shell");
        go(&mut f, GeneralField::Shell);
        assert_eq!(f.view(0).shell.label, "Default");
        f.key(&Key::Left, NONE);
        assert_eq!(f.view(0).shell.label, "Other…");
        assert!(f.order().contains(&GeneralField::ShellOther));
        f.key(&Key::Right, NONE);
        assert_eq!(f.view(0).shell.label, "Default");
    }

    #[test]
    fn the_shell_select_opens_a_list_with_the_mouse_and_the_keyboard() {
        let (_d, mut f) = form_for(None, "list");
        f.set_distros(Distros::new(vec!["Ubuntu-24.04".into()], None));
        f.click(GeneralField::Shell);
        assert_eq!(f.draft.shell, None, "opening changes nothing");
        let d = f.view(0).dropdown.unwrap();
        assert_eq!(
            d.options[..3],
            ["Default", "WSL (default: Ubuntu-24.04)", "wsl:Ubuntu-24.04"]
        );
        assert_eq!(d.options.last().map(String::as_str), Some("Other…"));
        assert_eq!(d.current, 0);
        f.click_option(2);
        assert_eq!(f.draft.shell.as_deref(), Some("wsl:Ubuntu-24.04"));
        assert!(!f.dropdown_open());

        f.click(GeneralField::Shell);
        f.click(GeneralField::Shell);
        assert!(!f.dropdown_open(), "a second click closes it");

        f.key(&Key::Enter, NONE);
        f.key(&Key::Up, NONE);
        f.key(&Key::Up, NONE);
        f.key(&Key::Char("s".into()), CTRL);
        assert!(
            f.dropdown_open(),
            "Ctrl+S does not reach the form under the list"
        );
        f.key(&Key::Enter, NONE);
        assert_eq!(f.draft.shell, None);
        f.key(&Key::Char(" ".into()), NONE);
        f.key(&Key::Escape, NONE);
        assert!(!f.dropdown_open());
        assert_eq!(f.draft.shell, None);
    }

    #[test]
    fn a_clean_form_follows_the_file_and_a_dirty_one_asks() {
        let (d, mut f) = form_for(Some(SAMPLE), "follow");
        let path = d.0.join("config.toml");
        assert_eq!(f.poll(), Polled::Nothing);
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&path, "[font]\nsize = 21\n").unwrap();
        assert_eq!(f.poll(), Polled::Reloaded);
        assert_eq!(f.size_text, "21");
        assert!(!f.is_dirty());

        go(&mut f, GeneralField::CopyOnSelect);
        f.key(&Key::Enter, NONE);
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&path, "[font]\nsize = 22\n").unwrap();
        assert_eq!(f.poll(), Polled::Conflict);
        let v = f.view(0);
        assert!(v.conflict && v.status.text == "config.toml changed on disk.");
        assert_eq!(f.poll(), Polled::Nothing, "said once");
        assert_eq!(f.save(false), Outcome::None);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[font]\nsize = 22\n"
        );
        f.click(GeneralField::Overwrite);
        assert!(!f.view(0).conflict);
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("copy_on_select = false")
        );
    }

    #[test]
    fn reload_takes_the_files_content() {
        let (d, mut f) = form_for(Some(SAMPLE), "reload");
        go(&mut f, GeneralField::CopyOnSelect);
        f.key(&Key::Enter, NONE);
        std::fs::write(d.0.join("config.toml"), "[font]\nsize = 9\n").unwrap();
        f.save(false);
        assert!(f.view(0).conflict);
        f.click(GeneralField::Reload);
        assert!(!f.view(0).conflict && !f.is_dirty());
        assert_eq!(f.size_text, "9");
    }

    #[test]
    fn the_updates_switch_keeps_the_form_in_sync_even_with_unsaved_edits() {
        let (d, mut f) = form_for(Some(SAMPLE), "sync");
        go(&mut f, GeneralField::EditorCommand);
        typed(&mut f, "vi");
        crate::settings::write_check_updates(&d.0.join("config.toml"), false).unwrap();
        f.sync_check(false);
        assert!(!f.draft.check_updates && !f.saved.check_updates);
        assert_eq!(f.draft.editor_command.as_deref(), Some("vi"), "edits stay");
        assert!(f.is_dirty());
        assert_eq!(f.save(false), Outcome::Written, "no false conflict");
    }

    #[test]
    fn text_goes_only_to_text_fields() {
        let (_d, mut f) = form_for(None, "paste");
        f.insert_text("Fira Code\nsecond line");
        assert_eq!(f.draft.font_family.as_deref(), Some("Fira Code"));
        go(&mut f, GeneralField::WarnMultiline);
        f.insert_text("x");
        assert_eq!(f.draft.font_family.as_deref(), Some("Fira Code"));
    }

    #[test]
    fn title_bar_select_follows_the_shell_and_opens_with_the_keyboard() {
        let (_d, mut f) = form_for(None, "tb-focus");
        go(&mut f, GeneralField::Shell);
        f.key(&Key::Tab, NONE);
        assert_eq!(f.focus, GeneralField::TitleBar);
        f.key(&Key::Tab, NONE);
        assert_eq!(f.focus, GeneralField::WarnMultiline);

        go(&mut f, GeneralField::TitleBar);
        f.key(&Key::Enter, NONE);
        let list = f.view(0).dropdown.unwrap();
        assert_eq!(list.options, ["Integrated", "Native"]);
        assert_eq!(
            list.current,
            TITLE_BARS
                .iter()
                .position(|t| *t == TitleBar::platform_default())
                .unwrap()
        );
    }

    #[test]
    fn picking_a_title_bar_writes_it_and_the_platform_default_stays_absent() {
        let (_d, mut f) = form_for(None, "tb-pick");
        let default = TitleBar::platform_default();
        let other = if default == TitleBar::Native {
            TitleBar::Integrated
        } else {
            TitleBar::Native
        };
        let slot = |t| TITLE_BARS.iter().position(|x| *x == t).unwrap();

        go(&mut f, GeneralField::TitleBar);
        f.key(&Key::Enter, NONE);
        f.click_option(slot(other));
        assert!(!f.dropdown_open());
        assert_eq!(f.draft.title_bar, Some(other));
        assert!(f.restart_fields().title_bar);
        assert!(
            f.toml()
                .contains(&format!("title_bar = \"{}\"", other.as_str()))
        );

        f.key(&Key::Enter, NONE);
        f.click_option(slot(default));
        assert_eq!(f.draft.title_bar, None);
        assert!(!f.restart_fields().title_bar);
        assert!(!f.is_dirty());
    }

    #[test]
    fn title_bar_arrows_step_and_the_shell_list_still_picks_the_shell() {
        let (_d, mut f) = form_for(None, "tb-arrows");
        go(&mut f, GeneralField::TitleBar);
        let before = f.view(0).title_bar.label;
        f.key(&Key::Right, NONE);
        assert_ne!(f.view(0).title_bar.label, before);
        f.key(&Key::Left, NONE);
        assert_eq!(f.view(0).title_bar.label, before);

        go(&mut f, GeneralField::Shell);
        f.key(&Key::Enter, NONE);
        f.click_option(1);
        assert!(f.draft.shell.is_some());
        assert_eq!(f.draft.title_bar, None);
    }
}
