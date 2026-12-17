//! Declarative MENEL workspaces (`menel.toml`).
//!
//! Responsibility: parse and validate the M4 subset of `menel.toml` (ADR-005 section 8), turn the
//! declared sessions into [`SessionSpec`]s (shell, working directory and WSL path resolution)
//! and compare them with the sessions a host reports ([`plan`]). No I/O besides reading the file
//! in [`Workspace::load`], listing the home folder of workspaces ([`list_home`], ADR-0016) and
//! the editing layer ([`Document`], ADR-0015), which rewrites the file
//! keeping the user's comments and formatting; the CLI drives the host.
//!
//! Declared sessions keep their plain name and join the project named after the workspace through
//! `SessionSpec::group` (ADR-0012).
//!
//! OS-specific code: NOT allowed (ADR-006); the operating system is passed in as a string
//! (`std::env::consts::OS`), which keeps every function pure and testable.
#![forbid(unsafe_code)]

mod edit;

pub use edit::{Document, Draft, DraftSession, Run, Saved, slug, suggest_name};

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use menel_ipc::msg::{
    ProjectColor, SessionId, SessionInfo, SessionKind, SessionSpec, SessionState, Size,
    WSL_LOGIN_SHELL,
};
use serde::Deserialize;

/// File name looked up by [`Workspace::find`] in a directory.
pub const FILE_NAME: &str = "menel.toml";

/// Folder next to MENEL's `config.toml` that holds the user's workspaces (ADR-0016).
pub const HOME_DIR: &str = "workspaces";

/// Initial terminal size of declared sessions.
const SIZE: Size = Size {
    cols: 120,
    rows: 32,
};

/// A failure loading a workspace; every variant names the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceError {
    /// No `menel.toml` at the given path.
    NotFound(PathBuf),
    /// The file could not be read.
    Io {
        /// File concerned.
        path: PathBuf,
        /// OS error text.
        msg: String,
    },
    /// Invalid TOML or an unknown/mistyped key (the message carries the line when known).
    Parse {
        /// File concerned.
        path: PathBuf,
        /// Parser message.
        msg: String,
    },
    /// Valid TOML that breaks a workspace rule (names, duplicates, `command` + `agent`, ...).
    Invalid {
        /// File concerned.
        path: PathBuf,
        /// What is wrong.
        msg: String,
    },
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(p) => write!(f, "{}: no {FILE_NAME} found", p.display()),
            Self::Io { path, msg } => write!(f, "{}: {msg}", path.display()),
            Self::Parse { path, msg } => write!(f, "{}: {}", path.display(), msg.trim_end()),
            Self::Invalid { path, msg } => write!(f, "{}: {msg}", path.display()),
        }
    }
}

impl std::error::Error for WorkspaceError {}

// ----- raw (serde) model ---------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    workspace: RawWorkspace,
    defaults: Option<RawDefaults>,
    #[serde(default)]
    session: Vec<RawSession>,
    // Known keys that only M5 implements.
    service: Option<toml::Value>,
    attention: Option<toml::Value>,
    agent_template: Option<toml::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWorkspace {
    name: String,
    root: Option<String>,
    color: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDefaults {
    shell: Option<String>,
    worktree: Option<toml::Value>,
    budget: Option<toml::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSession {
    name: String,
    shell: Option<String>,
    cwd: Option<String>,
    parent: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    command: Option<Vec<String>>,
    agent: Option<String>,
    worktree: Option<toml::Value>,
    budget: Option<toml::Value>,
}

// ----- public model --------------------------------------------------------------------------

/// A session as declared in `menel.toml` (not yet resolved to a [`SessionSpec`]).
#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionDef {
    name: String,
    shell: Option<String>,
    cwd: Option<String>,
    /// Name of the parent session, validated to exist in the same file.
    parent: Option<String>,
    env: Vec<(String, String)>,
    /// Program and arguments replacing the shell (`agent` becomes `[agent]`).
    command: Option<Vec<String>>,
}

/// A validated `menel.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    /// Workspace name (`[a-z0-9][a-z0-9._-]{0,31}`).
    pub name: String,
    /// Workspace root: `workspace.root` as written when absolute-like (`/x`, `~/x`, `C:\x`,
    /// `\\server\x`), else the directory of the file joined with it.
    pub root: PathBuf,
    /// `defaults.shell`, if declared.
    pub default_shell: Option<String>,
    /// `workspace.color`, copied into every declared session.
    pub color: Option<ProjectColor>,
    sessions: Vec<SessionDef>,
}

/// A declared session resolved to what the host needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredSession {
    /// Name inside the workspace; also `spec.name`.
    pub name: String,
    /// Name of the parent session. `spec.parent` stays `None`: spawners set it to the parent's
    /// id once it is known.
    pub parent: Option<String>,
    /// Spawn request with `group` set to the workspace name and `declared` set.
    pub spec: SessionSpec,
}

/// What `up` must do for one declared session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Not running: spawn it.
    Spawn(SessionSpec),
    /// Already booting or running under this id.
    Running(SessionId),
}

/// One row of the plan computed by [`plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanItem {
    /// Session name inside the workspace.
    pub name: String,
    /// Name of the parent session, if any.
    pub parent: Option<String>,
    /// What to do.
    pub action: Action,
}

/// Absolute folder of the file at `path`: what `workspace.root` is joined to.
fn parent_dir(path: &Path) -> PathBuf {
    let base = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    base.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// True when `s` matches `[a-z0-9][a-z0-9._-]{0,31}`.
/// The rule for workspace and session names: `[a-z0-9][a-z0-9._-]{0,31}`.
pub fn valid_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

impl Workspace {
    /// Resolves a CLI path: a file is returned as is, a directory becomes `<dir>/menel.toml`.
    /// Fails with [`WorkspaceError::NotFound`] when the resulting file does not exist.
    pub fn find(dir_or_file: &Path) -> Result<PathBuf, WorkspaceError> {
        let file = if dir_or_file.is_dir() {
            dir_or_file.join(FILE_NAME)
        } else {
            dir_or_file.to_path_buf()
        };
        if file.is_file() {
            Ok(file)
        } else {
            Err(WorkspaceError::NotFound(file))
        }
    }

    /// Resolves what a user typed to a workspace file: an existing path first (as
    /// [`Workspace::find`]), otherwise a workspace name looked up as `<home>/<name>.toml`.
    /// [`WorkspaceError::NotFound`] names the path that was tried last.
    pub fn locate(arg: &str, home: Option<&Path>) -> Result<PathBuf, WorkspaceError> {
        if Path::new(arg).exists() {
            return Self::find(Path::new(arg));
        }
        if valid_name(arg)
            && let Some(home) = home
        {
            let file = home.join(format!("{arg}.toml"));
            return if file.is_file() {
                Ok(file)
            } else {
                Err(WorkspaceError::NotFound(file))
            };
        }
        Err(WorkspaceError::NotFound(PathBuf::from(arg)))
    }

    /// Reads and validates the file at `path`. Returns the workspace and warnings (keys that are
    /// accepted but only implemented in M5).
    pub fn load(path: &Path) -> Result<(Workspace, Vec<String>), WorkspaceError> {
        let text = std::fs::read_to_string(path).map_err(|e| WorkspaceError::Io {
            path: path.to_path_buf(),
            msg: e.to_string(),
        })?;
        Self::parse(&text, path, &parent_dir(path))
    }

    fn parse(
        text: &str,
        path: &Path,
        dir: &Path,
    ) -> Result<(Workspace, Vec<String>), WorkspaceError> {
        let invalid = |msg: String| WorkspaceError::Invalid {
            path: path.to_path_buf(),
            msg,
        };
        let raw: RawFile = toml::from_str(text).map_err(|e| WorkspaceError::Parse {
            path: path.to_path_buf(),
            msg: e.to_string(),
        })?;
        let mut warnings = Vec::new();
        let mut m5 = |key: String, present: bool| {
            if present {
                warnings.push(format!("{key}: not supported until M5; ignored"));
            }
        };
        m5("service".into(), raw.service.is_some());
        m5("attention".into(), raw.attention.is_some());
        m5("agent_template".into(), raw.agent_template.is_some());

        let name = raw.workspace.name;
        if !valid_name(&name) {
            return Err(invalid(format!(
                "workspace.name `{name}` must match [a-z0-9][a-z0-9._-]{{0,31}}"
            )));
        }
        let root = match raw.workspace.root.as_deref() {
            None | Some("" | ".") => dir.to_path_buf(),
            // `Path::join` on Windows keeps the drive of `dir` for `/x`, so a Linux root of a file
            // under `C:\` would become `C:\x` and a WSL session `/mnt/c/x`. `~/x` would be joined
            // as a relative folder.
            Some(r) if is_absolute_like(r) => PathBuf::from(r),
            Some(r) => dir.join(r),
        };
        let color = match raw.workspace.color.as_deref() {
            None => None,
            Some(c) => Some(ProjectColor::from_name(c).ok_or_else(|| {
                let all: Vec<&str> = ProjectColor::ALL.iter().map(|c| c.name()).collect();
                invalid(format!(
                    "workspace.color `{c}` must be one of {}",
                    all.join(", ")
                ))
            })?),
        };
        let mut default_shell = None;
        if let Some(d) = raw.defaults {
            m5("defaults.worktree".into(), d.worktree.is_some());
            m5("defaults.budget".into(), d.budget.is_some());
            default_shell = d.shell;
        }
        let mut sessions: Vec<SessionDef> = Vec::new();
        for s in raw.session {
            if !valid_name(&s.name) {
                return Err(invalid(format!(
                    "session name `{}` must match [a-z0-9][a-z0-9._-]{{0,31}}",
                    s.name
                )));
            }
            if sessions.iter().any(|x| x.name == s.name) {
                return Err(invalid(format!("duplicate session name `{}`", s.name)));
            }
            m5(format!("session.{}.worktree", s.name), s.worktree.is_some());
            m5(format!("session.{}.budget", s.name), s.budget.is_some());
            let command = match (s.command, s.agent) {
                (Some(_), Some(_)) => {
                    return Err(invalid(format!(
                        "session `{}`: `command` and `agent` are mutually exclusive",
                        s.name
                    )));
                }
                (Some(c), None) if c.is_empty() || c[0].is_empty() => {
                    return Err(invalid(format!("session `{}`: `command` is empty", s.name)));
                }
                (Some(c), None) => Some(c),
                (None, Some(a)) if a.is_empty() => {
                    return Err(invalid(format!("session `{}`: `agent` is empty", s.name)));
                }
                (None, Some(a)) => Some(vec![a]),
                (None, None) => None,
            };
            sessions.push(SessionDef {
                name: s.name,
                shell: s.shell,
                cwd: s.cwd,
                parent: s.parent,
                env: s.env.into_iter().collect(),
                command,
            });
        }
        check_parents(&sessions).map_err(invalid)?;
        Ok((
            Workspace {
                name,
                root,
                default_shell,
                color,
                sessions,
            },
            warnings,
        ))
    }

    /// Resolves the declared sessions for operating system `os` (`std::env::consts::OS`).
    /// `default_shell` applies to sessions without `shell` when `defaults.shell` is absent too
    /// (see [`default_shell_for`]). Size is 120x32; each spec carries the workspace as `group`,
    /// `declared` and the workspace colour.
    ///
    /// Parents come before their children; otherwise file order is kept. A session without
    /// `shell` or `cwd` takes the nearest ancestor's own value (the `cwd` as written, resolved
    /// against the child's kind); `command`, `agent` and `env` are never inherited.
    pub fn sessions(&self, os: &str, default_shell: &str) -> Vec<DeclaredSession> {
        self.ordered()
            .into_iter()
            .map(|s| {
                let shell = self
                    .inherited(s, |d| d.shell.as_deref())
                    .or(self.default_shell.as_deref())
                    .unwrap_or(default_shell);
                let (kind, mut program, mut args) = resolve_shell(shell, os);
                if let Some((p, a)) = s.command.as_ref().and_then(|c| c.split_first()) {
                    program = p.clone();
                    args = a.to_vec();
                }
                let cwd = resolve_cwd(&self.root, self.inherited(s, |d| d.cwd.as_deref()), &kind);
                DeclaredSession {
                    name: s.name.clone(),
                    parent: s.parent.clone(),
                    spec: SessionSpec {
                        name: s.name.clone(),
                        kind,
                        program,
                        args,
                        cwd,
                        env: s.env.clone(),
                        size: SIZE,
                        group: Some(self.name.clone()),
                        parent: None,
                        declared: true,
                        color: self.color,
                    },
                }
            })
            .collect()
    }

    fn def(&self, name: &str) -> Option<&SessionDef> {
        self.sessions.iter().find(|d| d.name == name)
    }

    /// `field` of `s`, else of its nearest ancestor that sets it. Terminates because parse
    /// rejects cycles.
    fn inherited<'a>(
        &'a self,
        s: &'a SessionDef,
        field: impl Fn(&'a SessionDef) -> Option<&'a str>,
    ) -> Option<&'a str> {
        let mut cur = s;
        loop {
            if let Some(v) = field(cur) {
                return Some(v);
            }
            cur = self.def(cur.parent.as_deref()?)?;
        }
    }

    /// Stable topological order: file order, but a session waits for its parent.
    fn ordered(&self) -> Vec<&SessionDef> {
        let mut out: Vec<&SessionDef> = Vec::with_capacity(self.sessions.len());
        while out.len() < self.sessions.len() {
            for s in &self.sessions {
                let ready = s
                    .parent
                    .as_ref()
                    .is_none_or(|p| out.iter().any(|o| &o.name == p));
                if ready && !out.iter().any(|o| o.name == s.name) {
                    out.push(s);
                }
            }
        }
        out
    }
}

/// Parent rules: no self parent, parents exist, no cycles.
fn check_parents(sessions: &[SessionDef]) -> Result<(), String> {
    let parent_of = |name: &str| {
        sessions
            .iter()
            .find(|d| d.name == name)
            .and_then(|d| d.parent.as_deref())
    };
    for s in sessions {
        let Some(p) = s.parent.as_deref() else {
            continue;
        };
        if p == s.name {
            return Err(format!("session `{}`: cannot be its own parent", s.name));
        }
        if !sessions.iter().any(|d| d.name == p) {
            return Err(format!(
                "session `{}`: parent `{p}` is not a session of this file",
                s.name
            ));
        }
    }
    for s in sessions {
        let mut chain = vec![s.name.as_str()];
        let mut cur = s.name.as_str();
        while let Some(p) = parent_of(cur) {
            if p == s.name {
                chain.push(p);
                return Err(format!("sessions form a cycle: {}", chain.join(" → ")));
            }
            if chain.contains(&p) {
                break;
            }
            chain.push(p);
            cur = p;
        }
    }
    Ok(())
}

/// The folder for workspaces: `workspaces` next to MENEL's `config.toml`, found with the same
/// rules as the config file (`MENEL_CONFIG`, `%APPDATA%`, `$XDG_CONFIG_HOME`, `$HOME/.config`;
/// empty values count as absent). `None` when no variable gives a location.
pub fn home(os: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let var = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(p) = var("MENEL_CONFIG") {
        return Some(
            Path::new(&p)
                .parent()
                .map(|d| d.join(HOME_DIR))
                .unwrap_or_else(|| PathBuf::from(HOME_DIR)),
        );
    }
    let base = if os == "windows" {
        PathBuf::from(var("APPDATA")?)
    } else if let Some(xdg) = var("XDG_CONFIG_HOME") {
        PathBuf::from(xdg)
    } else {
        PathBuf::from(var("HOME")?).join(".config")
    };
    Some(base.join("menel").join(HOME_DIR))
}

/// The `*.toml` files directly inside `home`, sorted by file name. A missing or unreadable
/// folder gives an empty list.
pub fn list_home(home: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(home) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    files
}

/// Shell used when neither the session nor `defaults.shell` names one: `powershell` on Windows,
/// otherwise the `SHELL` environment value (`env_shell`, read by the caller) or `sh`.
pub fn default_shell_for(os: &str, env_shell: Option<&str>) -> String {
    if os == "windows" {
        "powershell".into()
    } else {
        env_shell
            .filter(|s| !s.is_empty())
            .unwrap_or("sh")
            .to_string()
    }
}

/// Maps a `shell` value to the session kind, program and arguments.
///
/// - `wsl` / `wsl:<Distro>`: a WSL session (empty distro = the default one) running the user's
///   login shell, looked up in the guest's passwd database.
/// - `pwsh`, `powershell`, `cmd`: native Windows shells (`pwsh` has no `.exe` outside Windows).
/// - anything else: a native program, as written, without arguments.
pub fn resolve_shell(shell: &str, os: &str) -> (SessionKind, String, Vec<String>) {
    let wsl = |distro: &str| {
        (
            SessionKind::Wsl {
                distro: distro.to_string(),
            },
            WSL_LOGIN_SHELL.0.to_string(),
            WSL_LOGIN_SHELL.1.map(str::to_string).to_vec(),
        )
    };
    let native = |p: &str| (SessionKind::Native, p.to_string(), Vec::new());
    match shell {
        "wsl" => wsl(""),
        s if s.starts_with("wsl:") => wsl(&s["wsl:".len()..]),
        "pwsh" if os == "windows" => native("pwsh.exe"),
        "pwsh" => native("pwsh"),
        "powershell" => native("powershell.exe"),
        "cmd" => native("cmd.exe"),
        other => native(other),
    }
}

/// True for `/x`, `~`, `~/x`, `\\server\x`, `X:\x` and `X:/x`.
fn is_absolute_like(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with(['/', '~', '\\'])
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'\\' | b'/'))
}

/// Converts a Windows path to the path a WSL guest sees; Linux paths are returned unchanged.
fn to_wsl_path(p: &str) -> String {
    let b = p.as_bytes();
    let is_drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    let is_unc = p.starts_with("\\\\") || p.starts_with("//");
    if !is_drive && !is_unc && !p.contains('\\') {
        return p.to_string();
    }
    let n = p.replace('\\', "/");
    if is_drive {
        let rest = n[2..].trim_start_matches('/');
        let drive = (b[0] as char).to_ascii_lowercase();
        return if rest.is_empty() {
            format!("/mnt/{drive}")
        } else {
            format!("/mnt/{drive}/{rest}")
        };
    }
    if is_unc {
        let mut parts = n.trim_start_matches('/').splitn(2, '/');
        let host = parts.next().unwrap_or("").to_ascii_lowercase();
        let after = parts.next().unwrap_or("");
        if host == "wsl$" || host == "wsl.localhost" {
            // Skip the distribution component.
            let path = after.split_once('/').map_or("", |(_, r)| r);
            return format!("/{}", path.trim_start_matches('/'));
        }
    }
    n
}

/// Working directory of a session: `cwd` as is when absolute-like, relative to `root`
/// otherwise, `root` itself when absent. For WSL sessions Windows paths become guest paths
/// (`C:\a\b` -> `/mnt/c/a/b`, `\\wsl$\Debian\home\x` -> `/home/x`).
pub fn resolve_cwd(root: &Path, cwd: Option<&str>, kind: &SessionKind) -> Option<String> {
    let joined = match cwd.map(str::trim) {
        None | Some("" | ".") => root.to_string_lossy().into_owned(),
        Some(c) if is_absolute_like(c) => c.to_string(),
        Some(c) => root
            .join(c.strip_prefix("./").unwrap_or(c))
            .to_string_lossy()
            .into_owned(),
    };
    Some(match kind {
        // A Linux root joined on Windows gets `\` separators: WSL paths always use `/`.
        SessionKind::Wsl { .. } => to_wsl_path(&joined).replace('\\', "/"),
        SessionKind::Native => joined,
    })
}

/// Compares declared sessions with the host's sessions. A declared session is `Running` when a
/// declared session of the same group and name is `Booting` or `Running` (the lowest id wins);
/// otherwise, including when only finished sessions of that name exist, it must be spawned.
/// Items keep the order of `declared`, so parents stay before their children.
pub fn plan(declared: &[DeclaredSession], existing: &[SessionInfo]) -> Vec<PlanItem> {
    declared
        .iter()
        .map(|d| {
            let live = existing
                .iter()
                .filter(|s| {
                    s.declared
                        && s.group == d.spec.group
                        && s.name == d.name
                        && matches!(s.state, SessionState::Booting | SessionState::Running)
                })
                .map(|s| s.id)
                .min();
            PlanItem {
                name: d.name.clone(),
                parent: d.parent.clone(),
                action: match live {
                    Some(id) => Action::Running(id),
                    None => Action::Spawn(d.spec.clone()),
                },
            }
        })
        .collect()
}

/// Sessions of the project named `workspace`, ordered by id.
pub fn of_workspace<'a>(workspace: &str, all: &'a [SessionInfo]) -> Vec<&'a SessionInfo> {
    let mut v: Vec<&SessionInfo> = all
        .iter()
        .filter(|s| s.group.as_deref() == Some(workspace))
        .collect();
    v.sort_by_key(|s| s.id);
    v
}

#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod tests;
