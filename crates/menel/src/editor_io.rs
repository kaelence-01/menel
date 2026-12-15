//! The file and process work of the workspace editor (ADR-0015). Every function here blocks, on
//! files that may sit behind `\\wsl.localhost\…` or on `wsl.exe`, so the app only calls them from
//! worker threads and turns their results into events.

use std::path::{Path, PathBuf};

use menel_ipc::msg::{ProjectColor, SessionId};
use menel_workspace::{Document, Draft, DraftSession, Saved, Workspace, WorkspaceError};

use crate::config;
use crate::editor::{ReloadJob, SaveJob};
use crate::workspace::Seed;

/// A document opened or created, with its draft. `exists` is false for a new workspace.
#[derive(Debug)]
pub struct Opened {
    pub doc: Document,
    pub draft: Draft,
    pub exists: bool,
    /// The open session behind each session of `draft`, when it was made from open sessions
    /// ("Save as workspace…"); empty otherwise.
    pub sources: Vec<Option<SessionId>>,
    /// An open session to append to the draft ("Add to workspace…").
    pub added: Option<(DraftSession, SessionId)>,
}

impl Opened {
    fn new(doc: Document, draft: Draft, exists: bool) -> Self {
        Self {
            doc,
            draft,
            exists,
            sources: Vec::new(),
            added: None,
        }
    }
}

/// A known workspace and its name; a file that does not parse is named after its folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    pub path: PathBuf,
    /// `workspace.color`, when the file parses and sets one.
    pub color: Option<ProjectColor>,
}

/// The remembered workspaces that still exist, and the ones that were dropped because their
/// file is gone.
#[derive(Debug, Default)]
pub struct KnownList {
    pub items: Vec<Known>,
    pub dropped: Vec<PathBuf>,
}

/// What a save did, with the loaded workspace when "Save and start" asked for it.
#[derive(Debug)]
pub struct SaveDone {
    pub doc: Document,
    pub result: Result<Saved, WorkspaceError>,
    pub start: bool,
    /// The file as just written, read back for the sessions to spawn.
    pub launch: Option<Result<(Workspace, Vec<String>), String>>,
}

#[derive(Debug)]
pub struct ReloadDone {
    pub doc: Document,
    pub result: Result<Draft, WorkspaceError>,
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Adds `file` to the known workspaces; errors only go to stderr.
pub fn remember(os: &str, file: &Path) {
    if let Err(e) = config::remember_workspace(os, file) {
        eprintln!("menel: cannot remember the workspace: {e}");
    }
}

/// What the workers call for a file they opened or wrote.
pub type Remember<'a> = &'a dyn Fn(&Path);

/// Reads the workspaces to offer: every file of the home folder first, then the known ones
/// outside it. Forgets the known files that are gone.
pub fn load_known(os: &str) -> KnownList {
    let mut list = KnownList::default();
    let mut known = Vec::new();
    for path in config::load_known_workspaces(os) {
        if !path.is_file() {
            if let Err(e) = config::forget_workspace(os, &path) {
                eprintln!("menel: cannot forget the workspace: {e}");
            }
            list.dropped.push(path);
            continue;
        }
        let (name, color) = describe(&path);
        known.push(Known { name, path, color });
    }
    let home_files = menel_workspace::home(os, &|k| std::env::var(k).ok())
        .map(|h| menel_workspace::list_home(&h))
        .unwrap_or_default()
        .into_iter()
        .map(|path| {
            let (name, color) = describe(&path);
            Known { name, path, color }
        })
        .collect();
    list.items = merge_known(home_files, known);
    list
}

/// The workspace's own name. A file that does not parse is named after its folder when it is a
/// `menel.toml`, otherwise after its file stem.
fn describe(path: &Path) -> (String, Option<ProjectColor>) {
    if let Ok((ws, _)) = Workspace::load(path) {
        return (ws.name, ws.color);
    }
    (name_of(path), None)
}

fn name_of(path: &Path) -> String {
    let named = if path
        .file_name()
        .is_some_and(|n| n == menel_workspace::FILE_NAME)
    {
        path.parent().and_then(Path::file_name)
    } else {
        path.file_stem()
    };
    named
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `home` entries first, then the `known` ones that are not the same file as any of them.
pub fn merge_known(home: Vec<Known>, known: Vec<Known>) -> Vec<Known> {
    let same = |a: &Path, b: &Path| a == b || fs_key(a) == fs_key(b);
    let mut out = home;
    let home_len = out.len();
    for k in known {
        if !out[..home_len].iter().any(|h| same(&h.path, &k.path)) {
            out.push(k);
        }
    }
    out
}

/// The canonical path when the file exists, else the absolute one.
fn fs_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| absolute(path))
}

/// Opens the `menel.toml` at `path`.
pub fn open_file(remember: Remember<'_>, path: &Path) -> Result<Opened, String> {
    let path = absolute(path);
    let (doc, draft, _) = Document::open(&path).map_err(|e| format!("menel.toml: {e}"))?;
    remember(&path);
    Ok(Opened::new(doc, draft, true))
}

/// Opens `<dir>/menel.toml`, or starts a new workspace there named after the folder with
/// `shell` as its default. `dir` is as typed: `~` is the user's home.
pub fn open_dir(
    remember: Remember<'_>,
    dir: &str,
    home: Option<&str>,
    shell: &str,
) -> Result<Opened, String> {
    let dir = expand_home(dir, home);
    if !dir.is_dir() {
        return Err(format!("{} is not a folder", dir.display()));
    }
    let dir = absolute(&dir);
    let file = dir.join(menel_workspace::FILE_NAME);
    if file.is_file() {
        return open_file(remember, &file);
    }
    let (doc, draft) = Document::create(&dir, "", Some(shell));
    Ok(Opened::new(doc, draft, false))
}

/// Opens `file` in the home folder, or starts a new workspace there named `name` with `shell` as
/// its default and `root` as its root folder. Nothing is written until the first save, which
/// creates the folder.
pub fn open_home_file(
    remember: Remember<'_>,
    file: &Path,
    name: &str,
    shell: &str,
    root: Option<&str>,
) -> Result<Opened, String> {
    if file.is_file() {
        return open_file(remember, file);
    }
    let (doc, mut draft) = Document::create_at(file, name, Some(shell));
    draft.root = root.map(str::to_owned);
    Ok(Opened::new(doc, draft, false))
}

/// Starts the new workspace at `file` from a draft made of open sessions. An existing file is
/// not replaced: its sessions would be lost, so the user picks another name.
pub fn open_seeded(file: &Path, seed: &Seed) -> Result<Opened, String> {
    if file.exists() {
        return Err(format!(
            "{} already exists: pick another name, or use Add to workspace…",
            file.display()
        ));
    }
    let (doc, _) = Document::create_at(file, &seed.draft.name, None);
    let mut opened = Opened::new(doc, seed.draft.clone(), false);
    opened.sources.clone_from(&seed.sources);
    Ok(opened)
}

fn expand_home(dir: &str, home: Option<&str>) -> PathBuf {
    match (dir.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            Path::new(home).join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(dir),
    }
}

/// Writes the job's draft; after a successful write remembers the file and, for "Save and
/// start", reads it back.
pub fn run_save(remember: Remember<'_>, job: SaveJob) -> SaveDone {
    let SaveJob {
        mut doc,
        draft,
        overwrite,
        start,
    } = job;
    let result = doc.save(&draft, overwrite);
    let mut launch = None;
    if matches!(result, Ok(Saved::Written)) {
        remember(doc.path());
        if start {
            launch = Some(Workspace::load(doc.path()).map_err(|e| format!("menel.toml: {e}")));
        }
    }
    SaveDone {
        doc,
        result,
        start,
        launch,
    }
}

pub fn run_reload(job: ReloadJob) -> ReloadDone {
    let mut doc = job.doc;
    let result = doc.reload().map(|(draft, _)| draft);
    ReloadDone { doc, result }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(name: &str, path: &str) -> Known {
        Known {
            name: name.into(),
            path: PathBuf::from(path),
            color: None,
        }
    }

    #[test]
    fn home_files_come_first_and_known_duplicates_are_dropped() {
        let merged = merge_known(
            vec![k("a", "/h/a.toml"), k("b", "/h/b.toml")],
            vec![
                k("elsewhere", "/w/x/menel.toml"),
                k("a-again", "/h/a.toml"),
                k("other", "/w/y/menel.toml"),
            ],
        );
        let names: Vec<&str> = merged.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "elsewhere", "other"]);
    }

    #[test]
    fn the_same_file_through_a_dot_segment_is_not_listed_twice() {
        let dir = std::env::temp_dir().join(format!("menel-io-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.toml");
        std::fs::write(&file, "").unwrap();
        let alias = dir.join(".").join("a.toml");
        let merged = merge_known(
            vec![Known {
                name: "a".into(),
                path: file,
                color: None,
            }],
            vec![Known {
                name: "dup".into(),
                path: alias,
                color: None,
            }],
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(merged.len(), 1);
    }

    #[test]
    fn a_seeded_workspace_starts_new_and_never_replaces_a_file() {
        let dir = std::env::temp_dir().join(format!("menel-io-seed-{}", std::process::id()));
        let file = dir.join("echo.toml");
        let seed = Seed {
            draft: Draft {
                name: "echo".into(),
                root: Some("/work".into()),
                color: None,
                default_shell: None,
                sessions: vec![DraftSession::new("tyt")],
            },
            sources: vec![Some(SessionId(4))],
        };
        let o = open_seeded(&file, &seed).unwrap();
        assert!(!o.exists && !file.exists());
        assert_eq!(o.draft, seed.draft);
        assert_eq!(o.sources, [Some(SessionId(4))]);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, "").unwrap();
        let err = open_seeded(&file, &seed).unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(err.contains("already exists"), "{err}");
    }

    #[test]
    fn a_new_home_file_opens_as_new_and_its_first_save_creates_the_folder() {
        let dir = std::env::temp_dir().join(format!("menel-io-home-{}", std::process::id()));
        let file = dir.join("workspaces").join("echo.toml");
        let mut o = open_home_file(&|_| {}, &file, "echo", "sh", Some("/work/echo")).unwrap();
        assert!(!o.exists);
        assert!(!file.exists(), "nothing is written before the first save");
        assert_eq!(o.draft.name, "echo");
        assert_eq!(o.doc.path(), file);
        assert_eq!(o.draft.default_shell.as_deref(), Some("sh"));
        assert_eq!(o.draft.root.as_deref(), Some("/work/echo"));
        o.doc.save(&o.draft, false).unwrap();
        assert!(file.is_file());
        let again = open_home_file(&|_| {}, &file, "ignored", "zsh", None).unwrap();
        assert!(again.exists, "an existing file opens as it is");
        assert_eq!(again.draft.name, "echo");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
