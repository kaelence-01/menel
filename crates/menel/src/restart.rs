//! Restarting running declared sessions whose declaration changed (ADR-0017 §2): the plan, and the
//! list of restarts that wait for the host. A restart kills the running session, and once the host
//! reports it ended, forgets it and spawns the current declaration. Nothing here runs without a
//! click.

use std::time::{Duration, Instant};

use menel_ipc::msg::{ClientMsg, SessionId, SessionInfo, SessionSpec, SessionState};
use menel_workspace::DeclaredSession;

/// How long a restart waits for the host to end the old session before it is given up.
pub const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    /// The session that was killed.
    old: SessionId,
    name: String,
    group: String,
    spec: SessionSpec,
    /// The parent is restarted too: the child waits for its new session.
    wait_for: Option<String>,
    ended: bool,
    since: Instant,
}

/// Restarts in progress, keyed by the id of the session that was killed.
#[derive(Debug, Default)]
pub struct Restarts {
    items: Vec<Entry>,
}

fn is_active(i: &SessionInfo) -> bool {
    matches!(i.state, SessionState::Booting | SessionState::Running)
}

impl Restarts {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Starts restarting the running declared sessions of `group` called `names`, with the specs
    /// of `declared` (the file as it is now). Returns the sessions to kill. A name that is not
    /// running or not declared any more is skipped. The parent id of a spawned session is its
    /// running parent's; when the parent is restarted too, the child waits for the new one.
    pub fn plan(
        &mut self,
        declared: &[DeclaredSession],
        names: &[String],
        infos: &[SessionInfo],
        group: &str,
        now: Instant,
    ) -> Vec<SessionId> {
        let running = |name: &str| {
            infos
                .iter()
                .filter(|i| {
                    i.declared
                        && i.group.as_deref() == Some(group)
                        && i.name == name
                        && is_active(i)
                })
                .map(|i| i.id)
                .min()
        };
        let mut kills = Vec::new();
        for d in declared {
            let Some(old) = names
                .iter()
                .find(|n| **n == d.name)
                .and_then(|n| running(n))
            else {
                continue;
            };
            if self.items.iter().any(|e| e.old == old) {
                continue;
            }
            let mut spec = d.spec.clone();
            spec.parent = None;
            let mut wait_for = None;
            if let Some(parent) = &d.parent {
                if names.contains(parent) && running(parent).is_some() {
                    wait_for = Some(parent.clone());
                } else {
                    spec.parent = running(parent);
                }
            }
            kills.push(old);
            self.items.push(Entry {
                old,
                name: d.name.clone(),
                group: group.to_owned(),
                spec,
                wait_for,
                ended: false,
                since: now,
            });
        }
        kills
    }

    /// Takes the host's session list: returns the messages for the restarts that can go on, a
    /// `Forget` of each old session and the `Spawn` of its replacement.
    pub fn update(&mut self, infos: &[SessionInfo]) -> Vec<ClientMsg> {
        let olds: Vec<SessionId> = self.items.iter().map(|e| e.old).collect();
        for e in &mut self.items {
            e.ended |= infos
                .iter()
                .find(|i| i.id == e.old)
                .is_none_or(|i| !is_active(i));
            if let Some(parent) = &e.wait_for {
                let new = infos
                    .iter()
                    .filter(|i| {
                        i.declared
                            && i.group.as_deref() == Some(e.group.as_str())
                            && i.name == *parent
                            && is_active(i)
                            && !olds.contains(&i.id)
                    })
                    .map(|i| i.id)
                    .min();
                if let Some(id) = new {
                    e.spec.parent = Some(id);
                    e.wait_for = None;
                }
            }
        }
        let (ready, waiting): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|e| e.ended && e.wait_for.is_none());
        self.items = waiting;
        ready
            .into_iter()
            .flat_map(|e| {
                [
                    ClientMsg::Forget { session: e.old },
                    ClientMsg::Spawn(e.spec),
                ]
            })
            .collect()
    }

    /// Drops the restarts of `group`, which would spawn it again; returns the sessions already
    /// killed for them.
    pub fn cancel(&mut self, group: &str) -> Vec<SessionId> {
        let (gone, kept): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|e| e.group == group);
        self.items = kept;
        gone.into_iter().map(|e| e.old).collect()
    }

    /// Drops the restarts that waited longer than [`TIMEOUT`] (the kill failed); returns the names.
    pub fn expire(&mut self, now: Instant) -> Vec<String> {
        let mut gone = Vec::new();
        self.items.retain(|e| {
            let keep = now.saturating_duration_since(e.since) < TIMEOUT;
            if !keep {
                gone.push(e.name.clone());
            }
            keep
        });
        gone
    }

    /// When the oldest restart times out.
    pub fn deadline(&self) -> Option<Instant> {
        self.items.iter().map(|e| e.since + TIMEOUT).min()
    }
}

#[cfg(test)]
mod tests {
    use menel_ipc::msg::{SessionKind, Size};

    use super::*;

    fn info(id: u64, name: &str, state: SessionState) -> SessionInfo {
        SessionInfo {
            id: SessionId(id),
            name: name.into(),
            kind: SessionKind::Native,
            state,
            size: Size { cols: 80, rows: 24 },
            created_ms: 0,
            pid: None,
            last_seq: 0,
            cwd: None,
            group: Some("echo".into()),
            parent: None,
            declared: true,
            color: None,
        }
    }

    fn declared(name: &str, parent: Option<&str>) -> DeclaredSession {
        DeclaredSession {
            name: name.into(),
            parent: parent.map(str::to_owned),
            spec: SessionSpec {
                name: name.into(),
                kind: SessionKind::Native,
                program: "sh".into(),
                args: Vec::new(),
                cwd: None,
                env: Vec::new(),
                size: Size { cols: 80, rows: 24 },
                group: Some("echo".into()),
                parent: None,
                declared: true,
                color: None,
            },
        }
    }

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn only_running_named_sessions_are_killed() {
        let infos = [
            info(1, "tyt", SessionState::Running),
            info(2, "api", SessionState::Exited(Some(0))),
        ];
        let mut r = Restarts::default();
        let kills = r.plan(
            &[
                declared("tyt", None),
                declared("api", None),
                declared("web", None),
            ],
            &names(&["tyt", "api", "web"]),
            &infos,
            "echo",
            Instant::now(),
        );
        assert_eq!(kills, [SessionId(1)]);
    }

    #[test]
    fn the_spawn_waits_for_the_host_to_end_the_old_session() {
        let mut r = Restarts::default();
        let infos = [info(1, "tyt", SessionState::Running)];
        r.plan(
            &[declared("tyt", None)],
            &names(&["tyt"]),
            &infos,
            "echo",
            Instant::now(),
        );
        assert!(r.update(&infos).is_empty(), "still running");
        let ended = [info(1, "tyt", SessionState::Killed)];
        let msgs = r.update(&ended);
        assert_eq!(msgs.len(), 2);
        assert_eq!(
            msgs[0],
            ClientMsg::Forget {
                session: SessionId(1)
            }
        );
        assert!(matches!(&msgs[1], ClientMsg::Spawn(s) if s.name == "tyt" && s.parent.is_none()));
        assert!(r.is_empty());
    }

    #[test]
    fn a_child_gets_its_running_parents_id() {
        let infos = [
            info(1, "tyt", SessionState::Running),
            info(2, "api", SessionState::Running),
        ];
        let mut r = Restarts::default();
        r.plan(
            &[declared("tyt", None), declared("api", Some("tyt"))],
            &names(&["api"]),
            &infos,
            "echo",
            Instant::now(),
        );
        let ended = [
            info(1, "tyt", SessionState::Running),
            info(2, "api", SessionState::Killed),
        ];
        let msgs = r.update(&ended);
        assert!(matches!(&msgs[1], ClientMsg::Spawn(s) if s.parent == Some(SessionId(1))));
    }

    #[test]
    fn a_child_of_a_restarted_parent_waits_for_the_new_parent() {
        let infos = [
            info(1, "tyt", SessionState::Running),
            info(2, "api", SessionState::Running),
        ];
        let mut r = Restarts::default();
        r.plan(
            &[declared("tyt", None), declared("api", Some("tyt"))],
            &names(&["tyt", "api"]),
            &infos,
            "echo",
            Instant::now(),
        );
        let ended = [
            info(1, "tyt", SessionState::Killed),
            info(2, "api", SessionState::Killed),
        ];
        let first = r.update(&ended);
        assert_eq!(first.len(), 2, "only the parent goes");
        assert!(matches!(&first[1], ClientMsg::Spawn(s) if s.name == "tyt"));
        let now = [
            info(1, "tyt", SessionState::Killed),
            info(2, "api", SessionState::Killed),
            info(3, "tyt", SessionState::Running),
        ];
        let second = r.update(&now);
        assert!(
            matches!(&second[1], ClientMsg::Spawn(s) if s.name == "api" && s.parent == Some(SessionId(3)))
        );
    }

    #[test]
    fn a_pending_restart_is_keyed_by_the_old_session_id() {
        let t0 = Instant::now();
        let infos = [info(1, "tyt", SessionState::Running)];
        let mut r = Restarts::default();
        r.plan(
            &[declared("tyt", None)],
            &names(&["tyt"]),
            &infos,
            "echo",
            t0,
        );
        assert!(
            r.plan(
                &[declared("tyt", None)],
                &names(&["tyt"]),
                &infos,
                "echo",
                t0
            )
            .is_empty(),
            "the old id is already pending"
        );
        assert_eq!(r.expire(t0 + TIMEOUT), ["tyt"], "the kill failed");
        assert_eq!(
            r.plan(
                &[declared("tyt", None)],
                &names(&["tyt"]),
                &infos,
                "echo",
                t0
            ),
            [SessionId(1)],
            "the dropped restart can be planned again"
        );
    }

    #[test]
    fn a_restart_that_never_ends_is_dropped_after_the_timeout() {
        let t0 = Instant::now();
        let mut r = Restarts::default();
        let infos = [info(1, "tyt", SessionState::Running)];
        r.plan(
            &[declared("tyt", None)],
            &names(&["tyt"]),
            &infos,
            "echo",
            t0,
        );
        assert_eq!(r.deadline(), Some(t0 + TIMEOUT));
        assert!(r.expire(t0 + Duration::from_secs(1)).is_empty());
        assert_eq!(r.expire(t0 + TIMEOUT), ["tyt"]);
        assert!(r.is_empty());
        assert_eq!(r.deadline(), None);
    }
}
