//! Deleting a workspace (issue #115): what the confirmation asks, the file work behind "Delete"
//! and the sessions it stops afterwards. [`run`] blocks, so the app calls it from a worker thread.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use menel_ipc::msg::{ClientMsg, SessionId, SessionInfo, SessionState};

/// The open confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub path: PathBuf,
    pub name: String,
    pub in_home: bool,
    pub delete_file: bool,
    pub stop_sessions: bool,
}

impl Ask {
    pub fn new(path: PathBuf, name: String, in_home: bool) -> Self {
        Self {
            path,
            name,
            in_home,
            delete_file: false,
            stop_sessions: true,
        }
    }

    pub fn trashes(&self) -> bool {
        self.in_home || self.delete_file
    }

    /// What happens to the file, for the dialog. `os` is `std::env::consts::OS`.
    pub fn file_note(&self, os: &str) -> String {
        if self.trashes() {
            format!("The file goes to the {}.", trash_name(os))
        } else {
            format!("MENEL forgets it. {} stays on disk.", self.path.display())
        }
    }
}

fn trash_name(os: &str) -> &'static str {
    if os == "windows" {
        "Recycle Bin"
    } else {
        "trash"
    }
}

/// True when `path` is a file of the `home` folder of workspaces. Compares the paths as written,
/// without touching the disk; Windows ignores case.
pub fn in_home(os: &str, path: &Path, home: Option<&Path>) -> bool {
    let (Some(parent), Some(home)) = (path.parent(), home) else {
        return false;
    };
    if os != "windows" {
        return parent == home;
    }
    let fold = |p: &Path| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    };
    fold(parent) == fold(home)
}

pub type Trash = fn(&Path) -> io::Result<()>;

/// What [`run`] did: `ask` as confirmed, and why nothing changed when it failed.
#[derive(Debug)]
pub struct Done {
    pub ask: Ask,
    pub result: Result<(), String>,
}

/// Trashes the file when `ask` says so, then takes it off the known workspaces with `forget`. A
/// failure of the first step that writes leaves everything as it was.
pub fn run(os: &str, ask: Ask, trash: Trash, forget: &dyn Fn(&Path) -> io::Result<()>) -> Done {
    let file = ask.path.display();
    let result = if ask.trashes() {
        match trash(&ask.path) {
            // The file is gone, so the list drops it on its next read even if this fails.
            Ok(()) => {
                if let Err(e) = forget(&ask.path) {
                    eprintln!("menel: cannot forget the workspace: {e}");
                }
                Ok(())
            }
            Err(e) => Err(format!(
                "Could not move {file} to the {}: {e}",
                trash_name(os)
            )),
        }
    } else {
        forget(&ask.path).map_err(|e| format!("Could not remove {file} from the list: {e}"))
    };
    Done { ask, result }
}

impl Done {
    pub fn banner(&self) -> String {
        match &self.result {
            Err(e) => e.clone(),
            Ok(()) if self.ask.trashes() => format!("Workspace \"{}\" deleted", self.ask.name),
            Ok(()) => format!("Workspace \"{}\" removed from the list", self.ask.name),
        }
    }

    /// The sessions to stop: none when the delete failed or the switch is off.
    pub fn sessions_to_stop(&self, infos: &[SessionInfo]) -> Vec<SessionId> {
        if self.result.is_err() || !self.ask.stop_sessions {
            return Vec::new();
        }
        infos
            .iter()
            .filter(|i| i.group.as_deref() == Some(self.ask.name.as_str()) && is_active(i))
            .map(|i| i.id)
            .collect()
    }
}

impl Done {
    /// The workspace's sessions that already ended: with the switch on they are forgotten too, so
    /// no tab of the deleted workspace is left behind.
    pub fn ended_sessions(&self, infos: &[SessionInfo]) -> Vec<SessionId> {
        if self.result.is_err() || !self.ask.stop_sessions {
            return Vec::new();
        }
        infos
            .iter()
            .filter(|i| i.group.as_deref() == Some(self.ask.name.as_str()) && !is_active(i))
            .map(|i| i.id)
            .collect()
    }
}

fn is_active(i: &SessionInfo) -> bool {
    matches!(i.state, SessionState::Booting | SessionState::Running)
}

/// Stopped sessions that still have to be forgotten: the host refuses `Forget` while a session
/// runs, so it follows the `Kill` once the session has ended.
#[derive(Debug, Default)]
pub struct Forgets {
    waiting: BTreeSet<SessionId>,
}

impl Forgets {
    pub fn stop(&mut self, sessions: Vec<SessionId>) -> Vec<ClientMsg> {
        sessions
            .into_iter()
            .map(|session| {
                self.waiting.insert(session);
                ClientMsg::Kill { session }
            })
            .collect()
    }

    /// Forgets `sessions` that were already killed by someone else.
    pub fn add(&mut self, sessions: impl IntoIterator<Item = SessionId>) {
        self.waiting.extend(sessions);
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Takes the host's session list and returns the `Forget`s that are now accepted.
    pub fn update(&mut self, infos: &[SessionInfo]) -> Vec<ClientMsg> {
        let mut out = Vec::new();
        self.waiting.retain(|id| {
            let Some(info) = infos.iter().find(|i| i.id == *id) else {
                return false;
            };
            let running = is_active(info);
            if !running {
                out.push(ClientMsg::Forget { session: *id });
            }
            running
        });
        out
    }

    /// Ids mean nothing to another host.
    pub fn clear(&mut self) {
        self.waiting.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use menel_ipc::msg::{SessionKind, Size};

    use super::*;

    fn info(id: u64, group: &str, state: SessionState) -> SessionInfo {
        SessionInfo {
            id: SessionId(id),
            name: format!("s{id}"),
            kind: SessionKind::Native,
            state,
            size: Size { cols: 80, rows: 24 },
            created_ms: 0,
            pid: None,
            last_seq: 0,
            cwd: None,
            group: Some(group.into()),
            parent: None,
            declared: true,
            color: None,
        }
    }

    fn ask(in_home: bool) -> Ask {
        Ask::new(PathBuf::from("/w/echo.toml"), "echo".into(), in_home)
    }

    fn trash_ok(_: &Path) -> io::Result<()> {
        Ok(())
    }

    fn trash_fails(_: &Path) -> io::Result<()> {
        Err(io::Error::other("no trash here"))
    }

    fn trash_never(_: &Path) -> io::Result<()> {
        panic!("the file must stay");
    }

    #[test]
    fn the_home_decides_the_variant_and_the_switches_start_keep_the_file_and_stop() {
        let home = Path::new("/c/menel/workspaces");
        let inside = home.join("echo.toml");
        assert!(in_home("linux", &inside, Some(home)));
        assert!(!in_home(
            "linux",
            Path::new("/w/echo/menel.toml"),
            Some(home)
        ));
        assert!(!in_home("linux", &inside, None));
        let upper = Path::new("/C/Menel/Workspaces/echo.toml");
        assert!(in_home("windows", upper, Some(home)));
        assert!(!in_home("linux", upper, Some(home)));

        let a = ask(false);
        assert!(!a.delete_file && a.stop_sessions && !a.trashes());
        assert!(ask(true).trashes());
    }

    #[test]
    fn the_note_says_what_happens_to_the_file() {
        assert_eq!(
            ask(true).file_note("windows"),
            "The file goes to the Recycle Bin."
        );
        assert_eq!(ask(true).file_note("linux"), "The file goes to the trash.");
        let mut outside = ask(false);
        assert_eq!(
            outside.file_note("linux"),
            "MENEL forgets it. /w/echo.toml stays on disk."
        );
        outside.delete_file = true;
        assert_eq!(outside.file_note("linux"), "The file goes to the trash.");
    }

    #[test]
    fn the_file_is_trashed_before_it_is_forgotten() {
        thread_local!(static STEPS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) });
        fn trash(_: &Path) -> io::Result<()> {
            STEPS.with_borrow_mut(|s| s.push("trash"));
            Ok(())
        }
        let done = run("linux", ask(true), trash, &|_| {
            STEPS.with_borrow_mut(|s| s.push("forget"));
            Ok(())
        });
        assert_eq!(STEPS.take(), ["trash", "forget"]);
        assert_eq!(done.banner(), "Workspace \"echo\" deleted");
    }

    #[test]
    fn a_trash_failure_leaves_the_list_and_the_sessions_alone() {
        let done = run("windows", ask(true), trash_fails, &|_| {
            panic!("the list must stay")
        });
        assert_eq!(
            done.banner(),
            "Could not move /w/echo.toml to the Recycle Bin: no trash here"
        );
        let infos = [info(1, "echo", SessionState::Running)];
        assert!(done.sessions_to_stop(&infos).is_empty());
    }

    #[test]
    fn outside_the_home_the_file_stays_unless_asked() {
        let done = run("linux", ask(false), trash_never, &|_| Ok(()));
        assert_eq!(done.banner(), "Workspace \"echo\" removed from the list");

        let done = run("linux", ask(false), trash_never, &|_| {
            Err(io::Error::other("read-only"))
        });
        assert_eq!(
            done.banner(),
            "Could not remove /w/echo.toml from the list: read-only"
        );

        let mut also = ask(false);
        also.delete_file = true;
        let done = run("linux", also, trash_ok, &|_| Ok(()));
        assert_eq!(done.banner(), "Workspace \"echo\" deleted");
    }

    #[test]
    fn only_the_running_sessions_of_the_workspace_are_killed_and_later_forgotten() {
        let mut infos = vec![
            info(1, "echo", SessionState::Running),
            info(2, "echo", SessionState::Booting),
            info(3, "echo", SessionState::Exited(Some(0))),
            info(4, "other", SessionState::Running),
        ];
        let mut done = Done {
            ask: ask(true),
            result: Ok(()),
        };
        let mut forgets = Forgets::default();
        assert_eq!(
            forgets.stop(done.sessions_to_stop(&infos)),
            [
                ClientMsg::Kill {
                    session: SessionId(1)
                },
                ClientMsg::Kill {
                    session: SessionId(2)
                },
            ]
        );
        assert!(forgets.update(&infos).is_empty(), "still running");
        infos[0].state = SessionState::Exited(Some(1));
        assert_eq!(
            forgets.update(&infos),
            [ClientMsg::Forget {
                session: SessionId(1)
            }]
        );
        infos.remove(1);
        assert!(forgets.update(&infos).is_empty());

        done.ask.stop_sessions = false;
        assert!(done.sessions_to_stop(&infos).is_empty());
    }

    #[test]
    fn ended_sessions_of_the_workspace_are_forgotten_with_the_switch_on() {
        let infos = [
            info(1, "echo", SessionState::Running),
            info(3, "echo", SessionState::Exited(Some(0))),
            info(5, "other", SessionState::Exited(None)),
        ];
        let mut done = Done {
            ask: ask(true),
            result: Ok(()),
        };
        assert_eq!(done.ended_sessions(&infos), [SessionId(3)]);
        let mut forgets = Forgets::default();
        forgets.add(done.ended_sessions(&infos));
        assert_eq!(
            forgets.update(&infos),
            [ClientMsg::Forget {
                session: SessionId(3)
            }]
        );
        done.ask.stop_sessions = false;
        assert!(done.ended_sessions(&infos).is_empty());
        done.ask.stop_sessions = true;
        done.result = Err("no".into());
        assert!(done.ended_sessions(&infos).is_empty());
    }
}
