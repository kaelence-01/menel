//! `menel --workspace`: loads a `menel.toml` and works out which sessions the UI must spawn.
//!
//! Pure apart from reading the file in [`prepare`]; the app sends the resulting `Spawn`
//! messages. The logic mirrors `menel-cli up` (not imported from it).

use std::path::Path;

use menel_ipc::msg::{SessionInfo, SessionSpec};
use menel_workspace::{Action, Workspace, plan};

/// What to do once the host's session list is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Workspace name (header title).
    pub name: String,
    /// Name of the first declared session inside the workspace; it takes the focus.
    pub first: Option<String>,
    /// Sessions to spawn (the ones not running yet).
    pub specs: Vec<SessionSpec>,
    /// Non-fatal notes from the loader.
    pub warnings: Vec<String>,
}

/// Specs of the declared sessions that are not Booting or Running in `existing`.
pub fn spawns_for(
    ws: &Workspace,
    existing: &[SessionInfo],
    os: &str,
    default_shell: &str,
) -> Vec<SessionSpec> {
    plan(&ws.sessions(os, default_shell), existing)
        .into_iter()
        .filter_map(|item| match item.action {
            Action::Spawn(spec) => Some(spec),
            Action::Running(_) => None,
        })
        .collect()
}

/// Loads the workspace at `path` (a directory or a `menel.toml`) and plans it against
/// `existing`. The error text is ready for the banner.
pub fn prepare(
    path: &Path,
    existing: &[SessionInfo],
    os: &str,
    env_shell: Option<&str>,
) -> Result<Launch, String> {
    let file = Workspace::find(path).map_err(|e| format!("menel.toml: {e}"))?;
    let (ws, warnings) = Workspace::load(&file).map_err(|e| format!("menel.toml: {e}"))?;
    Ok(launch_of(&ws, warnings, existing, os, env_shell))
}

/// The launch of an already loaded workspace: what [`prepare`] does after reading the file. The
/// editor loads the file on a worker thread and calls this on the UI thread.
pub fn launch_of(
    ws: &Workspace,
    warnings: Vec<String>,
    existing: &[SessionInfo],
    os: &str,
    env_shell: Option<&str>,
) -> Launch {
    let shell = menel_workspace::default_shell_for(os, env_shell);
    let first = ws.sessions(os, &shell).first().map(|d| d.name.clone());
    Launch {
        name: ws.name.clone(),
        first,
        specs: spawns_for(ws, existing, os, &shell),
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_ipc::msg::{SessionId, SessionKind, SessionState, Size};

    fn ws() -> Workspace {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "menel-ws-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("menel.toml");
        std::fs::write(
            &file,
            "[workspace]\nname = \"demo\"\n\n[[session]]\nname = \"api\"\n\n[[session]]\nname = \"web\"\n",
        )
        .unwrap();
        let (ws, _) = Workspace::load(&file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        ws
    }

    fn info(id: u64, name: &str, state: SessionState) -> SessionInfo {
        SessionInfo {
            id: SessionId(id),
            name: name.into(),
            kind: SessionKind::Native,
            state,
            size: Size { cols: 80, rows: 24 },
            created_ms: id,
            pid: None,
            last_seq: 0,
            cwd: None,
            group: None,
            parent: None,
            declared: false,
            color: None,
        }
    }

    /// A declared session of project `group`, as `menel-cli up` spawns it.
    fn declared(id: u64, group: &str, name: &str, state: SessionState) -> SessionInfo {
        SessionInfo {
            group: Some(group.into()),
            declared: true,
            ..info(id, name, state)
        }
    }

    fn names(v: &[SessionSpec]) -> Vec<&str> {
        v.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn absent_sessions_are_spawned_in_declared_order() {
        let specs = spawns_for(&ws(), &[], "linux", "sh");
        assert_eq!(names(&specs), ["api", "web"]);
    }

    #[test]
    fn running_sessions_are_not_spawned() {
        let existing = [
            declared(1, "demo", "api", SessionState::Running),
            declared(2, "demo", "web", SessionState::Booting),
            declared(3, "other", "x", SessionState::Running),
        ];
        assert!(spawns_for(&ws(), &existing, "linux", "sh").is_empty());
    }

    #[test]
    fn finished_and_lost_sessions_are_spawned_again() {
        let existing = [
            declared(1, "demo", "api", SessionState::Exited(Some(0))),
            declared(2, "demo", "web", SessionState::Lost),
        ];
        assert_eq!(
            names(&spawns_for(&ws(), &existing, "linux", "sh")),
            ["api", "web"]
        );
        let mixed = [
            declared(1, "demo", "api", SessionState::Killed),
            declared(2, "demo", "web", SessionState::Running),
        ];
        assert_eq!(names(&spawns_for(&ws(), &mixed, "linux", "sh")), ["api"]);
    }

    #[test]
    fn prepare_reports_missing_files_for_the_banner() {
        let e = prepare(Path::new("/nonexistent/menel-dir"), &[], "linux", None).unwrap_err();
        assert!(e.starts_with("menel.toml: "), "{e}");
    }
}
