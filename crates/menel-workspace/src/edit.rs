//! Editing layer for `menel.toml` (ADR-0015 sections 1 and 2).
//!
//! A [`Document`] keeps the file as a `toml_edit` document so that applying a [`Draft`] changes
//! only what the user changed: comments, key order, formatting and the keys the form does not
//! edit (the M5 keys) survive. Validation is [`Workspace::parse`] itself, run on the text a draft
//! would produce, so a draft is accepted exactly when `load` would accept the file.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use menel_ipc::msg::ProjectColor;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};

use crate::{FILE_NAME, Workspace, WorkspaceError, parent_dir, valid_name};

/// The editable content of a `menel.toml`, as the form shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// `workspace.name`.
    pub name: String,
    /// `workspace.root` as written; `None` when the key is absent.
    pub root: Option<String>,
    /// `workspace.color`; `None` means automatic.
    pub color: Option<ProjectColor>,
    /// `defaults.shell`.
    pub default_shell: Option<String>,
    /// The `[[session]]` tables, in order.
    pub sessions: Vec<DraftSession>,
}

/// One `[[session]]` table of a [`Draft`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftSession {
    /// Session name.
    pub name: String,
    /// `shell`; `None` inherits `defaults.shell`.
    pub shell: Option<String>,
    /// `cwd` as written.
    pub cwd: Option<String>,
    /// `parent`: name of another session of the file; `None` is a root session.
    pub parent: Option<String>,
    /// What the session runs.
    pub run: Run,
    /// Environment variables, in file order.
    pub env: Vec<(String, String)>,
    /// Index of the `[[session]]` table of the opened file this one comes from, `None` for a new
    /// session. A reordered or renamed session with an origin keeps its comments and the keys the
    /// form does not edit.
    pub origin: Option<usize>,
}

impl DraftSession {
    /// A new session running the shell, with nothing else set.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            shell: None,
            cwd: None,
            parent: None,
            run: Run::Shell,
            env: Vec::new(),
            origin: None,
        }
    }
}

/// What a declared session runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Run {
    /// The shell (no `agent`, no `command`).
    Shell,
    /// `agent = "<program>"`.
    Agent(String),
    /// `command = [program, args...]`.
    Command(Vec<String>),
}

/// Result of [`Document::save`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    /// The file was written.
    Written,
    /// The file changed on disk since it was opened or last saved; nothing was written.
    Conflict,
}

/// Modification time and content hash of the file at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    hash: u64,
}

fn stamp_of(path: &Path) -> Option<Stamp> {
    let bytes = std::fs::read(path).ok()?;
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    Some(Stamp {
        modified,
        hash: h.finish(),
    })
}

/// A `menel.toml` opened for editing.
#[derive(Debug)]
pub struct Document {
    doc: DocumentMut,
    path: PathBuf,
    /// `None` while the file does not exist yet.
    stamp: Option<Stamp>,
}

impl Document {
    /// Reads and validates the file at `path` (same rules as [`Workspace::load`]). Returns the
    /// document, the draft that reproduces the file and the load warnings.
    pub fn open(path: &Path) -> Result<(Document, Draft, Vec<String>), WorkspaceError> {
        let (doc, warnings, stamp) = read_validated(path)?;
        let draft = read_draft(&doc);
        Ok((
            Document {
                doc,
                path: path.to_path_buf(),
                stamp,
            },
            draft,
            warnings,
        ))
    }

    /// A new, empty workspace for `<dir>/menel.toml`: named after the folder, with one session
    /// `main` running the shell. Nothing is written until [`Document::save`].
    pub fn create(dir: &Path, name: &str, default_shell: Option<&str>) -> (Document, Draft) {
        let name = if name.is_empty() {
            suggest_name(dir)
        } else {
            name.to_string()
        };
        Self::create_at(&dir.join(FILE_NAME), &name, default_shell)
    }

    /// Like [`Document::create`] for any file path, such as `<home>/<name>.toml` (ADR-0016).
    /// Nothing is written until [`Document::save`], which also creates the missing folders.
    pub fn create_at(file: &Path, name: &str, default_shell: Option<&str>) -> (Document, Draft) {
        let draft = Draft {
            name: name.to_string(),
            root: None,
            color: None,
            default_shell: default_shell.map(str::to_string),
            sessions: vec![DraftSession::new("main")],
        };
        let mut doc = DocumentMut::new();
        let mut ws = Table::new();
        ws.insert("name", Item::Value(Value::from(draft.name.as_str())));
        doc.insert("workspace", Item::Table(ws));
        (
            Document {
                doc,
                path: file.to_path_buf(),
                stamp: None,
            },
            draft,
        )
    }

    /// Path of the file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Keys that are kept in the file but not editable in the form (the M5 keys), named like the
    /// load warnings (`service`, `defaults.budget`, `session.<name>.worktree`).
    pub fn kept_keys(&self) -> Vec<String> {
        let mut out = Vec::new();
        for key in ["service", "attention", "agent_template"] {
            if self.doc.contains_key(key) {
                out.push(key.to_string());
            }
        }
        if let Some(d) = self.doc.get("defaults").and_then(Item::as_table_like) {
            for key in ["worktree", "budget"] {
                if d.contains_key(key) {
                    out.push(format!("defaults.{key}"));
                }
            }
        }
        for s in sessions_of(&self.doc) {
            let name = s.get("name").and_then(Item::as_str).unwrap_or("");
            for key in ["worktree", "budget"] {
                if s.contains_key(key) {
                    out.push(format!("session.{name}.{key}"));
                }
            }
        }
        out
    }

    /// The file text `draft` would produce. Fails with the error `load` would give for that
    /// text; nothing is written.
    pub fn render(&self, draft: &Draft) -> Result<String, WorkspaceError> {
        self.build(draft).map(|(text, _)| text)
    }

    /// The warnings `up` would report for `draft`, or the error that would stop it.
    pub fn check(&self, draft: &Draft) -> Result<Vec<String>, WorkspaceError> {
        self.build(draft).map(|(_, warnings)| warnings)
    }

    /// Writes `draft` over the file: a temporary file in the same folder, then a rename. Unless
    /// `overwrite`, returns [`Saved::Conflict`] without writing when the file's modification time
    /// or content differs from what was seen at open or last save (or it appeared or vanished).
    pub fn save(&mut self, draft: &Draft, overwrite: bool) -> Result<Saved, WorkspaceError> {
        let (text, _) = self.build(draft)?;
        if !overwrite && stamp_of(&self.path) != self.stamp {
            return Ok(Saved::Conflict);
        }
        let io = |e: std::io::Error| WorkspaceError::Io {
            path: self.path.clone(),
            msg: e.to_string(),
        };
        let name = self.path.file_name().map_or_else(
            || FILE_NAME.to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let tmp = self
            .path
            .with_file_name(format!(".{name}.{}.tmp", std::process::id()));
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        std::fs::write(&tmp, &text).map_err(io)?;
        if let Err(e) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(io(e));
        }
        self.doc = text
            .parse()
            .map_err(|e: toml_edit::TomlError| WorkspaceError::Parse {
                path: self.path.clone(),
                msg: e.to_string(),
            })?;
        self.stamp = stamp_of(&self.path);
        Ok(Saved::Written)
    }

    /// Re-reads the file, replacing the document and the stamp. Returns the new draft and
    /// warnings.
    pub fn reload(&mut self) -> Result<(Draft, Vec<String>), WorkspaceError> {
        let (doc, warnings, stamp) = read_validated(&self.path)?;
        let draft = read_draft(&doc);
        self.doc = doc;
        self.stamp = stamp;
        Ok((draft, warnings))
    }

    fn build(&self, draft: &Draft) -> Result<(String, Vec<String>), WorkspaceError> {
        let mut doc = self.doc.clone();
        apply(&mut doc, draft);
        let text = doc.to_string();
        let (_, warnings) = Workspace::parse(&text, &self.path, &parent_dir(&self.path))?;
        Ok((text, warnings))
    }
}

fn read_validated(
    path: &Path,
) -> Result<(DocumentMut, Vec<String>, Option<Stamp>), WorkspaceError> {
    let text = std::fs::read_to_string(path).map_err(|e| WorkspaceError::Io {
        path: path.to_path_buf(),
        msg: e.to_string(),
    })?;
    let stamp = stamp_of(path);
    let (_, warnings) = Workspace::parse(&text, path, &parent_dir(path))?;
    let doc = text
        .parse::<DocumentMut>()
        .map_err(|e| WorkspaceError::Parse {
            path: path.to_path_buf(),
            msg: e.to_string(),
        })?;
    Ok((doc, warnings, stamp))
}

/// A name for a workspace in `dir`: the [`slug`] of the folder name, or `workspace` when it has
/// none.
pub fn suggest_name(dir: &Path) -> String {
    dir.file_name()
        .and_then(|n| slug(&n.to_string_lossy()))
        .unwrap_or_else(|| "workspace".to_string())
}

/// `raw` as a valid name: lowercased, every run of characters outside `[a-z0-9._-]` turned into
/// `-`, leading symbols dropped and at most 32 characters. `None` when nothing is left.
pub fn slug(raw: &str) -> Option<String> {
    let raw = raw.to_lowercase();
    let mut out = String::new();
    for c in raw.chars() {
        let ok = c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-');
        if ok {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_start_matches(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()));
    let name: String = trimmed.chars().take(32).collect();
    let name = name.trim_end_matches(['-', '.', '_']);
    valid_name(name).then(|| name.to_string())
}

// ----- reading -------------------------------------------------------------------------------

fn sessions_of(doc: &DocumentMut) -> Vec<&dyn TableLike> {
    match doc.get("session") {
        Some(Item::ArrayOfTables(a)) => a.iter().map(|t| t as &dyn TableLike).collect(),
        Some(Item::Value(Value::Array(a))) => a
            .iter()
            .filter_map(|v| v.as_inline_table().map(|t| t as &dyn TableLike))
            .collect(),
        _ => Vec::new(),
    }
}

fn str_key(t: &dyn TableLike, key: &str) -> Option<String> {
    t.get(key).and_then(Item::as_str).map(str::to_string)
}

fn env_of(t: &dyn TableLike) -> Vec<(String, String)> {
    t.get("env")
        .and_then(Item::as_table_like)
        .map(|e| {
            e.iter()
                .map(|(k, v)| (k.to_string(), v.as_str().unwrap_or("").to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn read_draft(doc: &DocumentMut) -> Draft {
    let ws = doc.get("workspace").and_then(Item::as_table_like);
    let defaults = doc.get("defaults").and_then(Item::as_table_like);
    let sessions = sessions_of(doc)
        .into_iter()
        .enumerate()
        .map(|(i, s)| {
            let run = if let Some(a) = str_key(s, "agent") {
                Run::Agent(a)
            } else if let Some(c) = s.get("command").and_then(Item::as_array) {
                Run::Command(
                    c.iter()
                        .map(|v| v.as_str().unwrap_or("").to_string())
                        .collect(),
                )
            } else {
                Run::Shell
            };
            DraftSession {
                name: str_key(s, "name").unwrap_or_default(),
                shell: str_key(s, "shell"),
                cwd: str_key(s, "cwd"),
                parent: str_key(s, "parent"),
                run,
                env: env_of(s),
                origin: Some(i),
            }
        })
        .collect();
    Draft {
        name: ws.and_then(|w| str_key(w, "name")).unwrap_or_default(),
        root: ws.and_then(|w| str_key(w, "root")),
        color: ws
            .and_then(|w| str_key(w, "color"))
            .and_then(|c| ProjectColor::from_name(&c)),
        default_shell: defaults.and_then(|d| str_key(d, "shell")),
        sessions,
    }
}

// ----- applying a draft ----------------------------------------------------------------------

fn same_value(old: &Value, new: &Value) -> bool {
    match (old.as_str(), new.as_str()) {
        (Some(a), Some(b)) => a == b,
        (None, None) => match (old.as_array(), new.as_array()) {
            (Some(a), Some(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|(x, y)| x.as_str() == y.as_str())
            }
            _ => false,
        },
        _ => false,
    }
}

/// Sets `key` to `new`, keeping the key's decor and the old value's decor (trailing comment).
fn set_value(t: &mut dyn TableLike, key: &str, mut new: Value) {
    match t.get_mut(key) {
        Some(Item::Value(old)) => {
            if !same_value(old, &new) {
                *new.decor_mut() = old.decor().clone();
                *old = new;
            }
        }
        Some(item) => *item = Item::Value(new),
        None => {
            t.insert(key, Item::Value(new));
        }
    }
}

fn set_opt(t: &mut dyn TableLike, key: &str, value: Option<&str>) -> bool {
    match value {
        Some(v) => {
            set_value(t, key, Value::from(v));
            false
        }
        None => t.remove(key).is_some(),
    }
}

fn set_env(t: &mut dyn TableLike, env: &[(String, String)]) {
    if env.is_empty() {
        t.remove("env");
        return;
    }
    if let Some(existing) = t.get_mut("env").and_then(Item::as_table_like_mut) {
        let current: Vec<(String, Option<&str>)> = existing
            .iter()
            .map(|(k, v)| (k.to_string(), v.as_str()))
            .collect();
        let wanted = env
            .iter()
            .map(|(k, v)| (k.clone(), Some(v.as_str())))
            .collect::<Vec<_>>();
        if current == wanted {
            return;
        }
        let stale: Vec<String> = existing
            .iter()
            .map(|(k, _)| k.to_string())
            .filter(|k| !env.iter().any(|(n, _)| n == k))
            .collect();
        for k in stale {
            existing.remove(&k);
        }
        for (k, v) in env {
            set_value(existing, k, Value::from(v.as_str()));
        }
        return;
    }
    let mut inline = InlineTable::new();
    for (k, v) in env {
        inline.insert(k, Value::from(v.as_str()));
    }
    t.insert("env", Item::Value(Value::InlineTable(inline)));
}

fn set_run(t: &mut dyn TableLike, run: &Run) {
    match run {
        Run::Shell => {
            t.remove("agent");
            t.remove("command");
        }
        Run::Agent(a) => {
            set_value(t, "agent", Value::from(a.as_str()));
            t.remove("command");
        }
        Run::Command(c) => {
            set_value(
                t,
                "command",
                Value::Array(c.iter().map(String::as_str).collect::<Array>()),
            );
            t.remove("agent");
        }
    }
}

fn apply_session(t: &mut Table, s: &DraftSession) {
    set_value(t, "name", Value::from(s.name.as_str()));
    set_opt(t, "parent", s.parent.as_deref());
    set_opt(t, "shell", s.shell.as_deref());
    set_opt(t, "cwd", s.cwd.as_deref());
    set_run(t, &s.run);
    set_env(t, &s.env);
}

/// True when the table has no comment in its header decor.
fn has_comment(t: &Table) -> bool {
    let d = t.decor();
    [d.prefix(), d.suffix()]
        .into_iter()
        .flatten()
        .any(|r| r.as_str().is_none_or(|s| s.contains('#')))
}

fn apply(doc: &mut DocumentMut, draft: &Draft) {
    if let Some(ws) = doc.get_mut("workspace").and_then(Item::as_table_like_mut) {
        set_value(ws, "name", Value::from(draft.name.as_str()));
        set_opt(ws, "root", draft.root.as_deref());
        set_opt(ws, "color", draft.color.map(ProjectColor::name));
    }
    apply_defaults(doc, draft.default_shell.as_deref());
    apply_sessions(doc, &draft.sessions);
}

fn apply_defaults(doc: &mut DocumentMut, shell: Option<&str>) {
    if let Some(shell) = shell {
        if doc.get("defaults").is_none() {
            let mut t = Table::new();
            // Without a position the table would be printed after the sessions.
            let pos = doc
                .get("workspace")
                .and_then(Item::as_table)
                .and_then(Table::position);
            t.set_position(pos);
            doc.insert("defaults", Item::Table(t));
        }
        if let Some(d) = doc.get_mut("defaults").and_then(Item::as_table_like_mut) {
            set_value(d, "shell", Value::from(shell));
        }
        return;
    }
    let removed = doc
        .get_mut("defaults")
        .and_then(Item::as_table_like_mut)
        .is_some_and(|d| d.remove("shell").is_some());
    let empty = removed
        && doc
            .get("defaults")
            .and_then(Item::as_table)
            .is_some_and(|t| t.is_empty() && !has_comment(t));
    if empty {
        doc.remove("defaults");
    }
}

fn apply_sessions(doc: &mut DocumentMut, sessions: &[DraftSession]) {
    if sessions.is_empty() {
        doc.remove("session");
        return;
    }
    if let Some(item) = doc.get_mut("session") {
        if !item.is_array_of_tables() {
            *item = match std::mem::take(item).into_array_of_tables() {
                Ok(a) => Item::ArrayOfTables(a),
                Err(other) => other,
            };
        }
    } else {
        doc.insert("session", Item::ArrayOfTables(ArrayOfTables::new()));
    }
    let Some(aot) = doc
        .get_mut("session")
        .and_then(Item::as_array_of_tables_mut)
    else {
        return;
    };
    let old: Vec<Table> = aot.iter().cloned().collect();
    let slots: Vec<Option<isize>> = old.iter().map(Table::position).collect();
    aot.clear();
    for (i, s) in sessions.iter().enumerate() {
        let mut t = s
            .origin
            .and_then(|o| old.get(o).cloned())
            .unwrap_or_else(Table::new);
        apply_session(&mut t, s);
        // Tables are printed by position: each slot keeps the position of the table that sat
        // there, so a reorder follows the draft and other tables stay where they were.
        t.set_position(slots.get(i).copied().flatten());
        aot.push(t);
    }
}
