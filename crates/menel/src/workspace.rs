//! `menel --workspace`: loads a `menel.toml` and works out which sessions the UI must spawn.
//!
//! Pure apart from reading the file in [`prepare`]; the app sends the resulting `Spawn`
//! messages. The logic mirrors `menel-cli up` (not imported from it).

use std::path::Path;

use menel_ipc::msg::{SessionId, SessionInfo, SessionKind, SessionSpec, SessionState};
use menel_workspace::{Action, Draft, DraftSession, Run, Workspace, plan, suggest_name};

use crate::editor::Adoption;

/// What to do once the host's session list is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Workspace name (header title).
    pub name: String,
    /// Name of the first declared session inside the workspace; it takes the focus.
    pub first: Option<String>,
    /// Sessions to spawn now: roots, and children whose parent is already running (their
    /// `parent` is set).
    pub specs: Vec<SessionSpec>,
    /// Sessions to spawn once their parent exists.
    pub pending: PendingChildren,
    /// Non-fatal notes from the loader.
    pub warnings: Vec<String>,
}

/// Specs that wait for a parent session to appear, as `(parent name, spec)`; the group is
/// `spec.group`. The host assigns ids, so a child can only be spawned after the `SessionCreated`
/// of its parent (ADR-0016).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingChildren {
    waiting: Vec<(String, SessionSpec)>,
}

impl PendingChildren {
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    /// Replaces what waits for `group` with `new`: a new launch of a project supersedes the
    /// previous one.
    pub fn replace(&mut self, group: &str, new: PendingChildren) {
        self.waiting
            .retain(|(_, spec)| spec.group.as_deref() != Some(group));
        self.waiting.extend(new.waiting);
    }

    /// The specs that were waiting for `created`, with `parent` set to its id. Ignores sessions
    /// that are not declared or belong to another group.
    pub fn ready(&mut self, created: &SessionInfo) -> Vec<SessionSpec> {
        if !created.declared || created.group.is_none() {
            return Vec::new();
        }
        let (ready, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|(parent, spec)| *parent == created.name && spec.group == created.group);
        self.waiting = waiting;
        ready
            .into_iter()
            .map(|(_, mut spec): (String, SessionSpec)| {
                spec.parent = Some(created.id);
                spec
            })
            .collect()
    }
}

/// The sessions of a plan that are not running, split by whether their parent id is known.
#[derive(Debug, Default)]
pub struct Spawns {
    pub ready: Vec<SessionSpec>,
    pub pending: PendingChildren,
}

/// The declared sessions that are not Booting or Running in `existing`, parents first. A child
/// whose parent is running gets its id now; one whose parent is spawned too waits for it.
pub fn spawns_for(
    ws: &Workspace,
    existing: &[SessionInfo],
    os: &str,
    default_shell: &str,
) -> Spawns {
    let items = plan(&ws.sessions(os, default_shell), existing);
    let running = |name: &str| {
        items.iter().find_map(|i| match &i.action {
            Action::Running(id) if i.name == name => Some(*id),
            _ => None,
        })
    };
    let mut out = Spawns::default();
    for item in &items {
        let Action::Spawn(spec) = &item.action else {
            continue;
        };
        let mut spec = spec.clone();
        match &item.parent {
            None => out.ready.push(spec),
            Some(parent) => match running(parent) {
                Some(id) => {
                    spec.parent = Some(id);
                    out.ready.push(spec);
                }
                None => out.pending.waiting.push((parent.clone(), spec)),
            },
        }
    }
    out
}

/// Whether `name` is a workspace name: `[a-z0-9][a-z0-9._-]{0,31}`.
pub fn valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

/// A draft made from open sessions, and the open session behind each of its sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seed {
    pub draft: Draft,
    pub sources: Vec<Option<SessionId>>,
}

fn is_active(s: &SessionInfo) -> bool {
    matches!(s.state, SessionState::Booting | SessionState::Running)
}

/// The running sessions "Save as workspace…" starts from, by id: the whole project of the
/// focused tab, or for a tab outside any project the tab and everything below it.
pub fn save_as_sources(infos: &[SessionInfo], focused: SessionId) -> Vec<SessionInfo> {
    let Some(top) = infos.iter().find(|s| s.id == focused) else {
        return Vec::new();
    };
    let mut out: Vec<SessionInfo> = match &top.group {
        Some(group) => infos
            .iter()
            .filter(|s| s.group.as_ref() == Some(group) && is_active(s))
            .cloned()
            .collect(),
        None => {
            let mut ids = vec![top.id];
            loop {
                let before = ids.len();
                for s in infos {
                    if !ids.contains(&s.id) && s.parent.is_some_and(|p| ids.contains(&p)) {
                        ids.push(s.id);
                    }
                }
                if ids.len() == before {
                    break;
                }
            }
            infos
                .iter()
                .filter(|s| ids.contains(&s.id) && is_active(s))
                .cloned()
                .collect()
        }
    };
    out.sort_by_key(|s| s.id);
    out
}

/// A valid workspace or session name made from free text (`workspace` when nothing is left).
pub fn valid_from(raw: &str) -> String {
    suggest_name(Path::new(&raw.replace(['/', '\\'], "-")))
}

/// The name "Save as workspace…" proposes for the tab `focused`: its project, else its own name.
pub fn suggested_name(infos: &[SessionInfo], focused: SessionId) -> String {
    infos.iter().find(|s| s.id == focused).map_or_else(
        || "workspace".to_owned(),
        |s| valid_from(s.group.as_deref().unwrap_or(&s.name)),
    )
}

/// `base`, or `base-2`, `base-3`… when `taken` has it; always within 32 characters.
pub fn unique_name(base: &str, taken: &[String]) -> String {
    let mut name = base.to_owned();
    let mut n = 2;
    while taken.contains(&name) {
        let suffix = format!("-{n}");
        let stem: String = base.chars().take(32 - suffix.len()).collect();
        name = format!("{stem}{suffix}");
        n += 1;
    }
    name
}

/// The `shell` that gives a session like `info`: the WSL distro, else the default (the UI does
/// not know which program a native session runs).
fn shell_of(kind: &SessionKind) -> Option<String> {
    match kind {
        SessionKind::Wsl { distro } if distro.is_empty() => Some("wsl".to_owned()),
        SessionKind::Wsl { distro } => Some(format!("wsl:{distro}")),
        SessionKind::Native => None,
    }
}

/// A session of a draft that matches the open session `info`, named `name`. No parent: the
/// caller links it.
pub fn session_draft(info: &SessionInfo, name: String) -> DraftSession {
    DraftSession {
        name,
        shell: shell_of(&info.kind),
        cwd: info.cwd.clone().filter(|c| !c.is_empty()),
        parent: None,
        run: Run::Shell,
        env: Vec::new(),
        origin: None,
    }
}

/// The draft of workspace `name` for `sources`, in their order. Names are made valid and unique;
/// `parent` follows the parent ids among the sources.
pub fn save_as_seed(sources: &[SessionInfo], name: &str) -> Seed {
    let mut sessions: Vec<DraftSession> = Vec::new();
    for info in sources {
        let taken: Vec<String> = sessions.iter().map(|s| s.name.clone()).collect();
        sessions.push(session_draft(
            info,
            unique_name(&valid_from(&info.name), &taken),
        ));
    }
    for (i, info) in sources.iter().enumerate() {
        let parent = info
            .parent
            .and_then(|p| sources.iter().position(|s| s.id == p))
            .filter(|at| *at != i);
        sessions[i].parent = parent.map(|at| sessions[at].name.clone());
    }
    let draft = Draft {
        name: name.to_owned(),
        root: sources
            .first()
            .and_then(|s| s.cwd.clone())
            .filter(|c| !c.is_empty()),
        color: sources.iter().find_map(|s| s.color),
        default_shell: None,
        sessions,
    };
    Seed {
        draft,
        sources: sources.iter().map(|s| Some(s.id)).collect(),
    }
}

/// `infos` with the sessions of `adoption` declared in its group, as the host will report them
/// once it has handled the `Adopt` messages, so that `plan` does not start them again.
pub fn patched_infos(infos: &[SessionInfo], adoption: &Adoption) -> Vec<SessionInfo> {
    infos
        .iter()
        .map(|info| {
            let mut info = info.clone();
            if let Some(item) = adoption.items.iter().find(|i| i.session == info.id) {
                info.group = Some(adoption.group.clone());
                info.name.clone_from(&item.name);
                info.declared = true;
                info.parent = item.parent;
                info.color = adoption.color;
            }
            info
        })
        .collect()
}

impl Launch {
    /// Every session this launch starts, waiting ones included.
    pub fn spawned(&self) -> usize {
        self.specs.len() + self.pending.len()
    }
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
    let Spawns { ready, pending } = spawns_for(ws, existing, os, &shell);
    Launch {
        name: ws.name.clone(),
        first,
        specs: ready,
        pending,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_ipc::msg::{SessionKind, SessionState, Size};

    fn ws() -> Workspace {
        ws_of("[[session]]\nname = \"api\"\n\n[[session]]\nname = \"web\"\n")
    }

    fn ws_of(sessions: &str) -> Workspace {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "menel-ws-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("menel.toml");
        std::fs::write(&file, format!("[workspace]\nname = \"demo\"\n\n{sessions}")).unwrap();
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
        let specs = spawns_for(&ws(), &[], "linux", "sh").ready;
        assert_eq!(names(&specs), ["api", "web"]);
    }

    #[test]
    fn running_sessions_are_not_spawned() {
        let existing = [
            declared(1, "demo", "api", SessionState::Running),
            declared(2, "demo", "web", SessionState::Booting),
            declared(3, "other", "x", SessionState::Running),
        ];
        let s = spawns_for(&ws(), &existing, "linux", "sh");
        assert!(s.ready.is_empty() && s.pending.len() == 0);
    }

    #[test]
    fn finished_and_lost_sessions_are_spawned_again() {
        let existing = [
            declared(1, "demo", "api", SessionState::Exited(Some(0))),
            declared(2, "demo", "web", SessionState::Lost),
        ];
        assert_eq!(
            names(&spawns_for(&ws(), &existing, "linux", "sh").ready),
            ["api", "web"]
        );
        let mixed = [
            declared(1, "demo", "api", SessionState::Killed),
            declared(2, "demo", "web", SessionState::Running),
        ];
        assert_eq!(
            names(&spawns_for(&ws(), &mixed, "linux", "sh").ready),
            ["api"]
        );
    }

    #[test]
    fn prepare_reports_missing_files_for_the_banner() {
        let e = prepare(Path::new("/nonexistent/menel-dir"), &[], "linux", None).unwrap_err();
        assert!(e.starts_with("menel.toml: "), "{e}");
    }

    const TREE: &str = "[[session]]\nname = \"root\"\n\n[[session]]\nname = \"kid\"\nparent = \"root\"\n\n\
                        [[session]]\nname = \"grandkid\"\nparent = \"kid\"\n";

    #[test]
    fn children_wait_for_a_parent_that_is_spawned_too() {
        let s = spawns_for(&ws_of(TREE), &[], "linux", "sh");
        assert_eq!(names(&s.ready), ["root"]);
        assert_eq!(s.pending.len(), 2);
        assert_eq!(s.ready.len() + s.pending.len(), 3);
    }

    #[test]
    fn a_child_of_a_running_parent_is_ready_with_the_parent_id() {
        let existing = [declared(7, "demo", "root", SessionState::Running)];
        let s = spawns_for(&ws_of(TREE), &existing, "linux", "sh");
        assert_eq!(names(&s.ready), ["kid"]);
        assert_eq!(s.ready[0].parent, Some(SessionId(7)));
        assert_eq!(s.pending.len(), 1, "the grandchild waits for the kid");
    }

    #[test]
    fn a_chain_is_released_one_level_at_a_time() {
        let mut p = spawns_for(&ws_of(TREE), &[], "linux", "sh").pending;
        let kid = p.ready(&declared(1, "demo", "root", SessionState::Booting));
        assert_eq!(names(&kid), ["kid"]);
        assert_eq!(kid[0].parent, Some(SessionId(1)));
        assert_eq!(p.len(), 1);
        let grand = p.ready(&declared(2, "demo", "kid", SessionState::Booting));
        assert_eq!(names(&grand), ["grandkid"]);
        assert_eq!(grand[0].parent, Some(SessionId(2)));
        assert_eq!(p.len(), 0);
    }

    #[test]
    fn other_groups_and_undeclared_or_misnamed_sessions_release_nothing() {
        let mut p = spawns_for(&ws_of(TREE), &[], "linux", "sh").pending;
        assert!(
            p.ready(&declared(1, "other", "root", SessionState::Booting))
                .is_empty()
        );
        assert!(p.ready(&info(2, "root", SessionState::Booting)).is_empty());
        let mut ungrouped = info(3, "root", SessionState::Booting);
        ungrouped.declared = true;
        assert!(p.ready(&ungrouped).is_empty());
        assert!(
            p.ready(&declared(4, "demo", "stranger", SessionState::Booting))
                .is_empty()
        );
        assert_eq!(p.len(), 2);
    }

    #[test]
    fn a_new_launch_replaces_the_pending_of_its_group_only() {
        let mut p = spawns_for(&ws_of(TREE), &[], "linux", "sh").pending;
        let fresh = spawns_for(&ws_of(TREE), &[], "linux", "sh").pending;
        p.replace("demo", fresh);
        assert_eq!(p.len(), 2, "replaced, not appended");
        p.replace("demo", PendingChildren::default());
        assert_eq!(p.len(), 0);
        let mut q = spawns_for(&ws_of(TREE), &[], "linux", "sh").pending;
        q.replace("other", PendingChildren::default());
        assert_eq!(q.len(), 2);
    }

    fn open(id: u64, name: &str, group: Option<&str>, parent: Option<u64>) -> SessionInfo {
        SessionInfo {
            group: group.map(str::to_owned),
            parent: parent.map(SessionId),
            cwd: Some(format!("/work/{name}")),
            ..info(id, name, SessionState::Running)
        }
    }

    fn source_ids(v: &[SessionInfo]) -> Vec<u64> {
        v.iter().map(|s| s.id.0).collect()
    }

    #[test]
    fn a_project_saves_every_running_session_of_it() {
        let mut ended = open(3, "old", Some("echo"), None);
        ended.state = SessionState::Exited(Some(0));
        let infos = [
            open(2, "b", Some("echo"), None),
            open(1, "a", Some("echo"), None),
            ended,
            open(4, "x", Some("other"), None),
            open(5, "loose", None, None),
        ];
        assert_eq!(source_ids(&save_as_sources(&infos, SessionId(2))), [1, 2]);
    }

    #[test]
    fn an_ungrouped_tab_saves_itself_and_its_descendants() {
        let infos = [
            open(1, "top", None, None),
            open(2, "kid", None, Some(1)),
            open(3, "grandkid", None, Some(2)),
            open(4, "sibling", None, None),
            open(5, "kid2", None, Some(1)),
        ];
        assert_eq!(
            source_ids(&save_as_sources(&infos, SessionId(1))),
            [1, 2, 3, 5]
        );
        assert_eq!(source_ids(&save_as_sources(&infos, SessionId(2))), [2, 3]);
        assert!(save_as_sources(&infos, SessionId(99)).is_empty());
        let mut ended = infos.clone();
        ended[1].state = SessionState::Lost;
        assert_eq!(
            source_ids(&save_as_sources(&ended, SessionId(1))),
            [1, 3, 5]
        );
    }

    #[test]
    fn the_suggested_name_is_the_project_or_the_tab_made_valid() {
        let infos = [
            open(1, "My Tab/Two", None, None),
            open(2, "api", Some("echo"), None),
        ];
        assert_eq!(suggested_name(&infos, SessionId(1)), "my-tab-two");
        assert_eq!(suggested_name(&infos, SessionId(2)), "echo");
        assert_eq!(suggested_name(&infos, SessionId(9)), "workspace");
    }

    #[test]
    fn unique_names_stay_within_the_length_limit() {
        let taken = vec!["a".to_owned(), "a-2".to_owned()];
        assert_eq!(unique_name("a", &taken), "a-3");
        assert_eq!(unique_name("b", &taken), "b");
        let long = "x".repeat(32);
        let u = unique_name(&long, std::slice::from_ref(&long));
        assert_eq!(u.len(), 32);
        assert!(u.ends_with("-2") && valid_name(&u));
    }

    #[test]
    fn the_seed_has_valid_unique_names_parents_and_folders() {
        let mut wsl = open(3, "Agent", None, Some(1));
        wsl.kind = SessionKind::Wsl {
            distro: "Ubuntu".into(),
        };
        let mut bare = open(4, "Agent", None, Some(9));
        bare.kind = SessionKind::Wsl {
            distro: String::new(),
        };
        bare.cwd = None;
        let mut tinted = open(2, "kid", None, Some(1));
        tinted.color = Some(menel_ipc::msg::ProjectColor::Lime);
        let sources = [open(1, "tyt", None, None), tinted, wsl, bare];
        let seed = save_as_seed(&sources, "echo");
        let d = &seed.draft;
        assert_eq!(
            (d.name.as_str(), d.root.as_deref()),
            ("echo", Some("/work/tyt"))
        );
        assert_eq!(d.color, Some(menel_ipc::msg::ProjectColor::Lime));
        let names: Vec<&str> = d.sessions.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["tyt", "kid", "agent", "agent-2"]);
        let parents: Vec<Option<&str>> = d.sessions.iter().map(|s| s.parent.as_deref()).collect();
        assert_eq!(
            parents,
            [None, Some("tyt"), Some("tyt"), None],
            "an unknown parent id is dropped"
        );
        let shells: Vec<Option<&str>> = d.sessions.iter().map(|s| s.shell.as_deref()).collect();
        assert_eq!(shells, [None, None, Some("wsl:Ubuntu"), Some("wsl")]);
        assert_eq!(d.sessions[2].cwd.as_deref(), Some("/work/Agent"));
        assert_eq!(d.sessions[3].cwd, None);
        assert!(
            d.sessions
                .iter()
                .all(|s| s.run == Run::Shell && s.env.is_empty())
        );
        let ids: Vec<Option<u64>> = seed.sources.iter().map(|s| s.map(|s| s.0)).collect();
        assert_eq!(ids, [Some(1), Some(2), Some(3), Some(4)]);
    }

    #[test]
    fn adopted_sessions_are_not_spawned_again_but_the_rest_is() {
        use crate::editor::{AdoptItem, Adoption};
        let ws = ws_of(
            "[[session]]\nname = \"tyt\"\n\n[[session]]\nname = \"api\"\nparent = \"tyt\"\n\n\
             [[session]]\nname = \"fresh\"\nparent = \"api\"\n",
        );
        let open_sessions = [
            open(1, "shell-1", None, None),
            open(2, "build", None, Some(1)),
            open(3, "unrelated", None, None),
        ];
        let adoption = Adoption {
            group: "demo".into(),
            color: None,
            items: vec![
                AdoptItem {
                    session: SessionId(1),
                    name: "tyt".into(),
                    parent: None,
                },
                AdoptItem {
                    session: SessionId(2),
                    name: "api".into(),
                    parent: Some(SessionId(1)),
                },
            ],
        };
        let before = spawns_for(&ws, &open_sessions, "linux", "sh");
        assert_eq!(
            before.ready.len() + before.pending.len(),
            3,
            "duplicates without the patch"
        );
        let patched = patched_infos(&open_sessions, &adoption);
        assert_eq!(patched[0].group.as_deref(), Some("demo"));
        assert!(patched[0].declared && patched[1].declared && !patched[2].declared);
        assert_eq!(patched[1].name, "api");
        assert_eq!(patched[1].parent, Some(SessionId(1)));
        let s = spawns_for(&ws, &patched, "linux", "sh");
        assert_eq!(names(&s.ready), ["fresh"]);
        assert_eq!(
            s.ready[0].parent,
            Some(SessionId(2)),
            "under the adopted parent"
        );
        assert_eq!(s.pending.len(), 0);
    }

    #[test]
    fn workspace_names_follow_the_file_rule() {
        for ok in ["a", "api-2", "x.y_z", &"a".repeat(32)] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", "-a", "A", "a b", "a/b", &"a".repeat(33)] {
            assert!(!valid_name(bad), "{bad}");
        }
    }
}
