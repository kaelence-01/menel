//! `wait`: blocks on the host's event feed until sessions reach a state (ADR-0023 §2).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use menel_ipc::msg::{AgentState, HostMsg, SessionId, SessionInfo, SessionState};
use serde_json::{Value, json};

use crate::client::{CliError, Client, EXIT_GONE, EXIT_TIMEOUT, Recv, host_error};
use crate::commands::{AgentTable, Io, parse, put, session_id};
use crate::format::is_active;

const DEFAULT_UNTIL: &str = "waiting,idle,done,failed";

/// The state push the host sends after `Hello` is already on its way when the client connects.
const SNAPSHOT_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Working,
    Waiting,
    Idle,
    Done,
    Failed,
    /// Only a condition of `--until`: no session is displayed in this state.
    Exited,
}

impl State {
    const ALL: [State; 6] = [
        State::Working,
        State::Waiting,
        State::Idle,
        State::Done,
        State::Failed,
        State::Exited,
    ];

    fn name(self) -> &'static str {
        match self {
            State::Working => "working",
            State::Waiting => "waiting",
            State::Idle => "idle",
            State::Done => "done",
            State::Failed => "failed",
            State::Exited => "exited",
        }
    }
}

fn parse_until(list: &str) -> Result<Vec<State>, CliError> {
    list.split(',')
        .map(|word| {
            State::ALL
                .into_iter()
                .find(|s| s.name() == word)
                .ok_or_else(|| {
                    CliError::usage(format!(
                        "invalid state `{word}` for --until (working, waiting, idle, done, failed, exited)"
                    ))
                })
        })
        .collect()
}

/// State of a session given its root agent's; `None` when the host lost it.
fn state_of(session: SessionState, agent: Option<AgentState>) -> Option<State> {
    Some(match session {
        SessionState::Exited(Some(0) | None) => State::Done,
        SessionState::Exited(Some(_)) | SessionState::Killed => State::Failed,
        SessionState::Lost => return None,
        SessionState::Booting | SessionState::Running => match agent {
            None | Some(AgentState::Starting | AgentState::Working) => State::Working,
            Some(AgentState::WaitingForInput) => State::Waiting,
            Some(AgentState::Idle) => State::Idle,
            Some(AgentState::Done) => State::Done,
            Some(AgentState::Failed) => State::Failed,
        },
    })
}

#[derive(Debug)]
struct Target {
    id: SessionId,
    name: Option<String>,
    /// Last state seen; `None` before the first one and for a session that is gone.
    state: Option<State>,
    exit_code: Option<i32>,
    reached: bool,
    gone: bool,
}

impl Target {
    fn new(id: SessionId) -> Self {
        Self {
            id,
            name: None,
            state: None,
            exit_code: None,
            reached: false,
            gone: false,
        }
    }

    fn state_name(&self) -> &'static str {
        self.state.map_or("gone", State::name)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Met,
    Gone,
}

struct Watch {
    until: Vec<State>,
    any: bool,
    targets: Vec<Target>,
    sessions: BTreeMap<SessionId, SessionInfo>,
    agents: AgentTable,
    listed: bool,
}

impl Watch {
    fn new(ids: &[SessionId], until: Vec<State>, any: bool) -> Self {
        Self {
            until,
            any,
            targets: ids.iter().copied().map(Target::new).collect(),
            sessions: BTreeMap::new(),
            agents: AgentTable::default(),
            listed: false,
        }
    }

    /// True once both halves of the initial state arrived; before that a running session would
    /// look `working` only because its agent is not known yet.
    fn ready(&self) -> bool {
        self.listed && self.agents.seen_snapshot
    }

    fn apply(&mut self, m: &HostMsg) {
        if !self.agents.apply(m) {
            match m {
                HostMsg::Sessions(v) => {
                    self.listed = true;
                    self.sessions = v.iter().map(|s| (s.id, s.clone())).collect();
                }
                HostMsg::SessionCreated(info) | HostMsg::SessionUpdated(info) => {
                    self.sessions.insert(info.id, info.clone());
                }
                HostMsg::SessionState { session, state } => {
                    if let Some(s) = self.sessions.get_mut(session) {
                        s.state = *state;
                    }
                }
                HostMsg::SessionRenamed { session, name } => {
                    if let Some(s) = self.sessions.get_mut(session) {
                        s.name.clone_from(name);
                    }
                }
                HostMsg::SessionRemoved { session } => {
                    self.sessions.remove(session);
                }
                // A restart: the host announces the new session first and removes the old later.
                HostMsg::SessionReplaced { old, new } => {
                    for t in self.targets.iter_mut().filter(|t| t.id == *old) {
                        t.id = *new;
                    }
                }
                _ => return,
            }
        }
        if self.ready() {
            self.refresh();
        }
    }

    fn refresh(&mut self) {
        for t in self.targets.iter_mut().filter(|t| !t.gone) {
            let session = self.sessions.get(&t.id);
            let agent = self
                .agents
                .agents
                .values()
                .find(|a| a.session == t.id && a.parent.is_none())
                .map(|a| a.state);
            let state = session.and_then(|s| state_of(s.state, agent));
            let Some((s, state)) = session.zip(state) else {
                t.gone = true;
                // A session that already got there keeps what it last showed.
                if !t.reached {
                    t.name = session.map(|s| s.name.clone()).or(t.name.take());
                    t.state = None;
                }
                continue;
            };
            let ended = !is_active(&s.state);
            t.name = Some(s.name.clone());
            t.state = Some(state);
            t.exit_code = match s.state {
                SessionState::Exited(c) => c,
                _ => None,
            };
            t.reached |=
                self.until.contains(&state) || (ended && self.until.contains(&State::Exited));
        }
    }

    fn verdict(&self) -> Option<Verdict> {
        if !self.ready() {
            return None;
        }
        let met = if self.any {
            self.targets.iter().any(|t| t.reached)
        } else {
            self.targets.iter().all(|t| t.reached)
        };
        if met {
            Some(Verdict::Met)
        } else if self.targets.iter().any(|t| t.gone && !t.reached) {
            Some(Verdict::Gone)
        } else {
            None
        }
    }

    fn report(&self, as_json: bool) -> String {
        if as_json {
            let rows: Vec<Value> = self
                .targets
                .iter()
                .map(|t| {
                    json!({
                        "id": t.id.0,
                        "name": t.name,
                        "state": t.state_name(),
                        "exit_code": t.exit_code,
                        "reached": t.reached,
                    })
                })
                .collect();
            return format!("{}\n", Value::Array(rows));
        }
        self.targets
            .iter()
            .map(|t| {
                let exit = t.exit_code.map_or(String::new(), |c| format!(" exit={c}"));
                format!(
                    "{} {} {}{exit}\n",
                    t.id.0,
                    t.name.as_deref().unwrap_or("-"),
                    t.state_name()
                )
            })
            .collect()
    }
}

pub(crate) fn cmd_wait(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("wait", args, &["any", "json"], &["until", "timeout"])?;
    if p.pos.is_empty() {
        return Err(CliError::usage(
            "`wait` needs at least one session ID; see `menel-cli wait --help`",
        ));
    }
    let ids = p
        .pos
        .iter()
        .map(|s| session_id(s))
        .collect::<Result<Vec<_>, _>>()?;
    let until = parse_until(p.opt("until").unwrap_or(DEFAULT_UNTIL))?;
    let timeout = p
        .opt("timeout")
        .map(|v| {
            v.parse::<f64>()
                .ok()
                .and_then(|s| Duration::try_from_secs_f64(s).ok())
                .ok_or_else(|| CliError::usage(format!("invalid value `{v}` for --timeout")))
        })
        .transpose()?;
    // A timeout too large for the clock is no timeout.
    let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
    let c = Client::connect(host, "menel-cli")?;
    let mut watch = Watch::new(&ids, until, p.flag("any"));
    let snapshot_deadline = Instant::now() + SNAPSHOT_WAIT;
    let verdict = loop {
        if let Some(v) = watch.verdict() {
            break Some(v);
        }
        // The initial state is read even with `--timeout 0`, so the report is never empty.
        let limit = if watch.ready() {
            deadline
        } else {
            Some(snapshot_deadline)
        };
        let left = match limit {
            Some(d) => d.saturating_duration_since(Instant::now()),
            None => Duration::from_secs(3600),
        };
        if left.is_zero() {
            if !watch.ready() {
                return Err(CliError::error("the host did not send its sessions"));
            }
            break None;
        }
        match c.recv(left) {
            Recv::Msg((_, HostMsg::Error { code, message })) => {
                return Err(host_error(code, &message));
            }
            Recv::Msg((_, m)) => watch.apply(&m),
            Recv::Timeout => {}
            Recv::Closed => return Err(CliError::error("host closed the connection")),
        }
    };
    let printed = put(io.out, &watch.report(p.flag("json")));
    let (code, msg) = match verdict {
        Some(Verdict::Met) => return printed,
        Some(Verdict::Gone) => (EXIT_GONE, "a session is gone"),
        None => (EXIT_TIMEOUT, "timed out"),
    };
    Err(CliError {
        code,
        msg: msg.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_ipc::msg::{
        AgentId, AgentInfo, AgentKind, Confidence, SessionKind, SessionState as S, Size,
    };

    fn info(id: u64, state: S) -> SessionInfo {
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
            group: None,
            parent: None,
            declared: false,
            color: None,
        }
    }

    fn agent(id: u64, session: u64, parent: Option<u64>, state: AgentState) -> AgentInfo {
        AgentInfo {
            id: AgentId(id),
            session: SessionId(session),
            kind: AgentKind("x".into()),
            pid: 1,
            parent: parent.map(AgentId),
            state,
            confidence: Confidence::High,
        }
    }

    fn watch(ids: &[u64], until: &str, any: bool, sessions: &[SessionInfo]) -> Watch {
        let ids: Vec<SessionId> = ids.iter().copied().map(SessionId).collect();
        let mut w = Watch::new(&ids, parse_until(until).unwrap(), any);
        w.apply(&HostMsg::Sessions(sessions.to_vec()));
        w
    }

    fn set_state(w: &mut Watch, id: u64, state: S) {
        w.apply(&HostMsg::SessionState {
            session: SessionId(id),
            state,
        });
    }

    #[test]
    fn session_states() {
        use AgentState as A;
        for (agent, want) in [
            (None, State::Working),
            (Some(A::Starting), State::Working),
            (Some(A::Working), State::Working),
            (Some(A::WaitingForInput), State::Waiting),
            (Some(A::Idle), State::Idle),
            (Some(A::Done), State::Done),
            (Some(A::Failed), State::Failed),
        ] {
            assert_eq!(state_of(S::Running, agent), Some(want), "{agent:?}");
        }
        // The end of the process wins over the agent.
        for (session, want) in [
            (S::Exited(Some(0)), Some(State::Done)),
            (S::Exited(None), Some(State::Done)),
            (S::Exited(Some(2)), Some(State::Failed)),
            (S::Killed, Some(State::Failed)),
            (S::Lost, None),
        ] {
            assert_eq!(state_of(session, Some(A::Working)), want, "{session:?}");
        }
    }

    #[test]
    fn until_words() {
        assert_eq!(
            parse_until(DEFAULT_UNTIL).unwrap(),
            [State::Waiting, State::Idle, State::Done, State::Failed]
        );
        for bad in ["", "done,", "running", "Done"] {
            assert_eq!(parse_until(bad).unwrap_err().code, 2, "{bad}");
        }
    }

    #[test]
    fn nothing_is_decided_before_the_agents_are_known() {
        let mut w = watch(&[1], "working", false, &[info(1, S::Running)]);
        assert_eq!(w.verdict(), None);
        w.apply(&HostMsg::Agents(vec![agent(1, 1, None, AgentState::Idle)]));
        assert_eq!(w.verdict(), None);
        assert!(!w.targets[0].reached);
    }

    #[test]
    fn all_keeps_what_was_reached_and_follows_the_root_agent() {
        let sessions = [info(1, S::Running), info(2, S::Running)];
        let mut w = watch(&[1, 2], "waiting,done", false, &sessions);
        w.apply(&HostMsg::Agents(vec![
            agent(1, 1, None, AgentState::Working),
            agent(2, 1, Some(1), AgentState::WaitingForInput),
        ]));
        assert!(!w.targets[0].reached);
        for state in [AgentState::WaitingForInput, AgentState::Working] {
            w.apply(&HostMsg::AgentState {
                agent: AgentId(1),
                state,
                confidence: Confidence::High,
            });
        }
        assert!(w.targets[0].reached);
        assert_eq!(w.targets[0].state_name(), "working");
        assert_eq!(w.verdict(), None);
        set_state(&mut w, 2, S::Exited(Some(0)));
        assert_eq!(w.verdict(), Some(Verdict::Met));
    }

    #[test]
    fn any_stops_at_the_first_and_exited_matches_every_end() {
        let sessions = [info(1, S::Running), info(2, S::Running)];
        let mut w = watch(&[1, 2], "exited", true, &sessions);
        w.apply(&HostMsg::Agents(vec![]));
        assert_eq!(w.verdict(), None);
        set_state(&mut w, 2, S::Killed);
        assert_eq!(w.verdict(), Some(Verdict::Met));
        assert_eq!(w.report(false), "1 s1 working\n2 s2 failed\n");
    }

    #[test]
    fn unknown_removed_and_lost_sessions_are_gone() {
        let mut w = watch(&[9], "done", false, &[]);
        w.apply(&HostMsg::Agents(vec![]));
        assert_eq!(w.verdict(), Some(Verdict::Gone));
        assert_eq!(w.report(false), "9 - gone\n");

        for end in [
            HostMsg::SessionRemoved {
                session: SessionId(1),
            },
            HostMsg::SessionState {
                session: SessionId(1),
                state: S::Lost,
            },
        ] {
            let mut w = watch(&[1], "done", false, &[info(1, S::Running)]);
            w.apply(&HostMsg::Agents(vec![]));
            w.apply(&end);
            assert_eq!(w.verdict(), Some(Verdict::Gone), "{end:?}");
            assert_eq!(w.report(false), "1 s1 gone\n");
        }
    }

    #[test]
    fn a_session_removed_after_reaching_is_not_an_error() {
        let sessions = [info(1, S::Running), info(2, S::Running)];
        let mut w = watch(&[1, 2], "done", false, &sessions);
        w.apply(&HostMsg::Agents(vec![]));
        set_state(&mut w, 1, S::Exited(Some(0)));
        w.apply(&HostMsg::SessionRemoved {
            session: SessionId(1),
        });
        assert_eq!(w.verdict(), None);
        assert_eq!(w.report(false), "1 s1 done exit=0\n2 s2 working\n");
    }

    #[test]
    fn a_restarted_session_is_followed() {
        let mut w = watch(&[1], "failed", false, &[info(1, S::Exited(Some(0)))]);
        w.apply(&HostMsg::Agents(vec![]));
        w.apply(&HostMsg::SessionCreated(info(2, S::Running)));
        w.apply(&HostMsg::SessionReplaced {
            old: SessionId(1),
            new: SessionId(2),
        });
        w.apply(&HostMsg::SessionRemoved {
            session: SessionId(1),
        });
        assert_eq!(w.verdict(), None);
        set_state(&mut w, 2, S::Exited(Some(7)));
        assert_eq!(w.verdict(), Some(Verdict::Met));
        assert_eq!(w.report(false), "2 s2 failed exit=7\n");
        let v: Value = serde_json::from_str(&w.report(true)).unwrap();
        assert_eq!(
            v,
            json!([{"id": 2, "name": "s2", "state": "failed", "exit_code": 7, "reached": true}])
        );
    }
}
