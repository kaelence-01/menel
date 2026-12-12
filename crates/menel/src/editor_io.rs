//! The file and process work of the workspace editor (ADR-0015). Every function here blocks, on
//! files that may sit behind `\\wsl.localhost\…` or on `wsl.exe`, so the app only calls them from
//! worker threads and turns their results into events.

use std::path::{Path, PathBuf};

use menel_workspace::{Document, Draft, Saved, Workspace, WorkspaceError};

use crate::config;
use crate::editor::{ReloadJob, SaveJob};

/// A document opened or created, with its draft. `exists` is false for a new workspace.
#[derive(Debug)]
pub struct Opened {
    pub doc: Document,
    pub draft: Draft,
    pub exists: bool,
}

/// A known workspace and its name; a file that does not parse is named after its folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    pub path: PathBuf,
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

/// Reads the known workspaces' names and forgets the files that are gone.
pub fn load_known(os: &str) -> KnownList {
    let mut list = KnownList::default();
    for path in config::load_known_workspaces(os) {
        if !path.is_file() {
            if let Err(e) = config::forget_workspace(os, &path) {
                eprintln!("menel: cannot forget the workspace: {e}");
            }
            list.dropped.push(path);
            continue;
        }
        let name = match Workspace::load(&path) {
            Ok((ws, _)) => ws.name,
            Err(_) => path
                .parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        list.items.push(Known { name, path });
    }
    list
}

/// Opens the `menel.toml` at `path`.
pub fn open_file(remember: Remember<'_>, path: &Path) -> Result<Opened, String> {
    let path = absolute(path);
    let (doc, draft, _) = Document::open(&path).map_err(|e| format!("menel.toml: {e}"))?;
    remember(&path);
    Ok(Opened {
        doc,
        draft,
        exists: true,
    })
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
    Ok(Opened {
        doc,
        draft,
        exists: false,
    })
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
