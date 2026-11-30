//! The agent detector: process trees, activity and hints in; agents, states and attention out.

use std::collections::BTreeMap;

use menel_ipc::msg::{
    AgentId, AgentInfo, AgentKind, AgentState, AttentionId, AttentionItem, AttentionKind,
    Confidence, SessionId,
};
use serde::{Deserialize, Serialize};

use crate::template::{AgentTemplate, builtin_templates};

/// One process of a session's tree, as observed by the host (leader first).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proc {
    /// Process id.
    pub pid: u32,
    /// Parent process id.
    pub ppid: u32,
    /// Executable name.
    pub name: String,
    /// Argument vector when readable.
    pub argv: Option<Vec<String>>,
    /// Opaque start time; `(pid, start_time)` identifies a process.
    pub start_time: u64,
}

/// A typed terminal signal, extracted by the VT parser without altering the byte stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// BEL (0x07).
    Bell,
    /// Desktop notification (OSC 9 or OSC 777 `notify`).
    Notify {
        /// Notification title, if any.
        title: Option<String>,
        /// Notification body.
        body: String,
    },
    /// Window title (OSC 0 or OSC 2).
    Title(String),
}

/// Something the detector concluded; mirrors the host's `ServerMsg` agent and attention events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectorEvent {
    /// A new agent was detected (state `Starting`).
    AgentDetected(AgentInfo),
    /// An agent changed state or confidence.
    AgentState {
        /// Agent concerned.
        agent: AgentId,
        /// New state.
        state: AgentState,
        /// Confidence in the new state.
        confidence: Confidence,
    },
    /// An agent's process is gone (always preceded by its terminal `AgentState`).
    AgentGone {
        /// Agent concerned.
        agent: AgentId,
    },
    /// A new attention item.
    Attention(AttentionItem),
    /// An attention item resolved itself.
    AttentionResolved(AttentionId),
}

/// Windows and thresholds, all in milliseconds unless stated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetectorConfig {
    /// Output quiet for this long, with a hint since the last activity, means waiting for input.
    pub quiet_window_ms: u64,
    /// Output quiet for this long with no hint means idle.
    pub idle_window_ms: u64,
    /// CPU use (percent of one core, over the interval between two `on_cpu` samples) that
    /// counts as activity.
    pub busy_cpu_percent: f64,
    /// How long a vanished session-leader agent waits for the session's exit code before it is
    /// finalized as ended with unknown status.
    pub exit_grace_ms: u64,
    /// Output (or CPU activity) arriving within this long after a bell, notification or title
    /// hint does **not** clear the hint: agents ring the bell and then redraw their prompt.
    /// Typing always clears it. `0` restores "any activity clears the hint".
    pub hint_grace_ms: u64,
}

impl Default for DetectorConfig {
    fn default() -> Self {
        Self {
            quiet_window_ms: 2500,
            idle_window_ms: 30_000,
            busy_cpu_percent: 3.0,
            exit_grace_ms: 2000,
            hint_grace_ms: 500,
        }
    }
}

struct Agent {
    id: AgentId,
    kind: AgentKind,
    pid: u32,
    start_time: u64,
    parent: Option<AgentId>,
    state: AgentState,
    confidence: Confidence,
    last_activity_ms: u64,
    /// Strongest waiting hint seen since the last activity.
    hint: Option<Confidence>,
    /// When the latest hint (of any strength) was seen; only meaningful while `hint` is set.
    hint_at_ms: u64,
    /// It was the session leader in the last tree observation.
    is_leader: bool,
    /// Set when a leader agent vanished from the tree and awaits the session exit code.
    exiting_since: Option<u64>,
    cpu_prev: Option<(u64, u64)>,
    waiting_attention: Option<AttentionId>,
}

#[derive(Default)]
struct SessionRec {
    agents: Vec<Agent>,
    last_title: Option<String>,
}

struct Ids {
    agent: u64,
    attention: u64,
}

/// Why activity was recorded.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Activity {
    Output,
    Input,
}

fn rank(c: Confidence) -> u8 {
    match c {
        Confidence::Low => 0,
        Confidence::Medium => 1,
        Confidence::High => 2,
    }
}

fn is_terminal(s: AgentState) -> bool {
    matches!(s, AgentState::Done | AgentState::Failed)
}

/// Turns host observations into agent detections, states and attention events.
pub struct Detector {
    templates: Vec<AgentTemplate>,
    config: DetectorConfig,
    sessions: BTreeMap<SessionId, SessionRec>,
    ids: Ids,
}

impl Detector {
    /// Creates a detector with the given templates (earlier templates win) and config.
    pub fn new(templates: Vec<AgentTemplate>, config: DetectorConfig) -> Self {
        Self {
            templates,
            config,
            sessions: BTreeMap::new(),
            ids: Ids {
                agent: 1,
                attention: 1,
            },
        }
    }

    /// Creates a detector with the built-in templates and the default config.
    pub fn with_builtins() -> Self {
        Self::new(builtin_templates(), DetectorConfig::default())
    }

    /// Sets the first ids to allocate, so ids stay monotonic across host restarts.
    pub fn with_next_ids(mut self, next_agent: u64, next_attention: u64) -> Self {
        self.ids = Ids {
            agent: next_agent,
            attention: next_attention,
        };
        self
    }

    /// New process tree of a session (about once a second, leader first).
    ///
    /// Agent roots are the topmost matching processes; matching processes below are subagents
    /// (`parent` = nearest agent ancestor). A matching direct child of the same kind is a wrapper
    /// (for example a native binary under its node shim) and is not an entity. Agents whose
    /// `(pid, start_time)` is no longer in the tree end: a session-leader agent waits up to
    /// `exit_grace_ms` for [`Detector::on_session_exit`], any other ends as `Done` with `Low`
    /// confidence because its exit code is unknown.
    pub fn on_proc_tree(
        &mut self,
        session: SessionId,
        procs: &[Proc],
        now_ms: u64,
    ) -> Vec<DetectorEvent> {
        let mut out = Vec::new();
        self.advance(session, now_ms, &mut out);
        let entities = classify(&self.templates, procs);
        let leader = procs.first().map(|p| (p.pid, p.start_time));
        let rec = self.sessions.entry(session).or_default();

        // Agents that vanished (including pid reuse: same pid, new start_time).
        let mut i = 0;
        while i < rec.agents.len() {
            let a = &rec.agents[i];
            if entities.iter().any(|e| e.key == (a.pid, a.start_time)) {
                let a = &mut rec.agents[i];
                a.is_leader = Some((a.pid, a.start_time)) == leader;
                a.exiting_since = None;
                i += 1;
                continue;
            }
            if a.is_leader {
                let a = &mut rec.agents[i];
                a.exiting_since.get_or_insert(now_ms);
                i += 1;
            } else {
                let a = rec.agents.remove(i);
                finalize(
                    a,
                    session,
                    Outcome::Unknown,
                    now_ms,
                    &mut self.ids,
                    &mut out,
                );
            }
        }
        // New agents, ancestors first so parents exist.
        for e in &entities {
            if rec.agents.iter().any(|a| (a.pid, a.start_time) == e.key) {
                continue;
            }
            let parent = e
                .parent_key
                .and_then(|k| rec.agents.iter().find(|a| (a.pid, a.start_time) == k))
                .map(|a| a.id);
            let id = AgentId(self.ids.agent);
            self.ids.agent += 1;
            let kind = AgentKind(self.templates[e.template].kind.clone());
            rec.agents.push(Agent {
                id,
                kind: kind.clone(),
                pid: e.key.0,
                start_time: e.key.1,
                parent,
                state: AgentState::Starting,
                confidence: Confidence::Medium,
                last_activity_ms: now_ms,
                hint: None,
                hint_at_ms: 0,
                is_leader: Some(e.key) == leader,
                exiting_since: None,
                cpu_prev: None,
                waiting_attention: None,
            });
            out.push(DetectorEvent::AgentDetected(AgentInfo {
                id,
                session,
                kind,
                pid: e.key.0,
                parent,
                state: AgentState::Starting,
                confidence: Confidence::Medium,
            }));
        }
        out
    }

    /// Output of `bytes` bytes arrived from the session. Ignored when `bytes` is 0.
    pub fn on_output(
        &mut self,
        session: SessionId,
        bytes: usize,
        now_ms: u64,
    ) -> Vec<DetectorEvent> {
        let mut out = Vec::new();
        self.advance(session, now_ms, &mut out);
        if bytes > 0 {
            self.activity_all(session, now_ms, Activity::Output, &mut out);
        }
        out
    }

    /// Recent visible terminal text. If it contains a template's prompt hint it counts as a
    /// `Medium` waiting hint (it is not activity). Call after [`Detector::on_output`].
    pub fn on_output_tail(
        &mut self,
        session: SessionId,
        text: &str,
        now_ms: u64,
    ) -> Vec<DetectorEvent> {
        let mut out = Vec::new();
        self.advance(session, now_ms, &mut out);
        let templates = &self.templates;
        if let Some(rec) = self.sessions.get_mut(&session) {
            for a in &mut rec.agents {
                let hit = templates.iter().filter(|t| t.kind == a.kind.0).any(|t| {
                    t.prompt_hints
                        .iter()
                        .any(|h| !h.is_empty() && text.contains(h.as_str()))
                });
                if hit {
                    add_hint(a, Confidence::Medium, now_ms);
                }
            }
        }
        out
    }

    /// A terminal signal arrived. `Bell` and `Notify` are `High` hints, a changed `Title` is a
    /// `Medium` hint. A hint only counts until the next activity.
    pub fn on_signal(
        &mut self,
        session: SessionId,
        signal: Signal,
        now_ms: u64,
    ) -> Vec<DetectorEvent> {
        let mut out = Vec::new();
        self.advance(session, now_ms, &mut out);
        let Some(rec) = self.sessions.get_mut(&session) else {
            return out;
        };
        let conf = match signal {
            Signal::Bell | Signal::Notify { .. } => Some(Confidence::High),
            Signal::Title(t) => {
                let changed = rec.last_title.as_deref() != Some(t.as_str());
                rec.last_title = Some(t);
                changed.then_some(Confidence::Medium)
            }
        };
        if let Some(c) = conf {
            for a in &mut rec.agents {
                add_hint(a, c, now_ms);
            }
        }
        out
    }

    /// The user typed into the session.
    pub fn on_input(&mut self, session: SessionId, now_ms: u64) -> Vec<DetectorEvent> {
        let mut out = Vec::new();
        self.advance(session, now_ms, &mut out);
        self.activity_all(session, now_ms, Activity::Input, &mut out);
        out
    }

    /// Cumulative CPU time of the agent process `pid`. The first sample is only a baseline; later
    /// ones count as activity when use between samples reaches `busy_cpu_percent`.
    pub fn on_cpu(
        &mut self,
        session: SessionId,
        pid: u32,
        cpu_ms_total: u64,
        now_ms: u64,
    ) -> Vec<DetectorEvent> {
        let mut out = Vec::new();
        self.advance(session, now_ms, &mut out);
        let busy = self.config.busy_cpu_percent;
        let mut hit = None;
        if let Some(rec) = self.sessions.get_mut(&session)
            && let Some(a) = rec.agents.iter_mut().find(|a| a.pid == pid)
        {
            if let Some((c0, t0)) = a.cpu_prev
                && now_ms > t0
            {
                let pct = cpu_ms_total.saturating_sub(c0) as f64 * 100.0 / (now_ms - t0) as f64;
                if pct >= busy {
                    hit = Some(a.id);
                }
            }
            a.cpu_prev = Some((cpu_ms_total, now_ms));
        }
        if let Some(id) = hit {
            self.activity(session, Some(id), now_ms, Activity::Output, &mut out);
        }
        out
    }

    /// The session ended. Its live leader agent finishes with the exit code (`Done` for 0,
    /// `Failed` otherwise); an unknown code (`None`) is `Done` with `Low` confidence. Other
    /// agents of the session end as `Done` with `Low` confidence.
    pub fn on_session_exit(
        &mut self,
        session: SessionId,
        code: Option<i32>,
        now_ms: u64,
    ) -> Vec<DetectorEvent> {
        let mut out = Vec::new();
        self.advance(session, now_ms, &mut out);
        if let Some(rec) = self.sessions.remove(&session) {
            for a in rec.agents {
                let outcome = if a.is_leader {
                    Outcome::Code(code)
                } else {
                    Outcome::Unknown
                };
                finalize(a, session, outcome, now_ms, &mut self.ids, &mut out);
            }
        }
        out
    }

    /// Id the next detected agent and the next attention item will get, to persist across host
    /// restarts (see [`Detector::with_next_ids`]).
    pub fn next_ids(&self) -> (u64, u64) {
        (self.ids.agent, self.ids.attention)
    }

    /// Whether the session currently has a tracked agent.
    pub fn has_agents(&self, session: SessionId) -> bool {
        self.sessions
            .get(&session)
            .is_some_and(|r| !r.agents.is_empty())
    }

    /// Whether [`Detector::on_output_tail`] could change anything for this session: it has an
    /// agent whose template has prompt hints. Lets the host skip building the text otherwise.
    pub fn wants_output_tail(&self, session: SessionId) -> bool {
        self.sessions.get(&session).is_some_and(|rec| {
            rec.agents.iter().any(|a| {
                self.templates
                    .iter()
                    .any(|t| t.kind == a.kind.0 && t.prompt_hints.iter().any(|h| !h.is_empty()))
            })
        })
    }

    /// Advances timers of every session: quiet and idle windows, exit grace.
    pub fn tick(&mut self, now_ms: u64) -> Vec<DetectorEvent> {
        let mut out = Vec::new();
        let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        for s in ids {
            self.advance(s, now_ms, &mut out);
        }
        out
    }

    fn advance(&mut self, session: SessionId, now: u64, out: &mut Vec<DetectorEvent>) {
        let cfg = self.config.clone();
        let Some(rec) = self.sessions.get_mut(&session) else {
            return;
        };
        let mut i = 0;
        while i < rec.agents.len() {
            let a = &mut rec.agents[i];
            if let Some(since) = a.exiting_since {
                if now.saturating_sub(since) >= cfg.exit_grace_ms {
                    let a = rec.agents.remove(i);
                    finalize(a, session, Outcome::Code(None), now, &mut self.ids, out);
                } else {
                    i += 1;
                }
                continue;
            }
            let quiet = now.saturating_sub(a.last_activity_ms);
            match (a.hint, a.state) {
                (Some(h), AgentState::Starting | AgentState::Working | AgentState::Idle)
                    if quiet >= cfg.quiet_window_ms =>
                {
                    set_state(a, AgentState::WaitingForInput, h, out);
                    if a.waiting_attention.is_none() && a.parent.is_none() {
                        let id = AttentionId(self.ids.attention);
                        self.ids.attention += 1;
                        a.waiting_attention = Some(id);
                        out.push(DetectorEvent::Attention(AttentionItem {
                            id,
                            kind: AttentionKind::WaitingForInput,
                            session,
                            agent: Some(a.id),
                            text: format!("{} is waiting for input", a.kind.0),
                            ts_ms: now,
                        }));
                    }
                }
                (Some(h), AgentState::WaitingForInput) if rank(h) > rank(a.confidence) => {
                    set_state(a, AgentState::WaitingForInput, h, out);
                }
                (None, AgentState::Starting | AgentState::Working)
                    if quiet >= cfg.idle_window_ms =>
                {
                    set_state(a, AgentState::Idle, Confidence::Low, out);
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn activity_all(
        &mut self,
        session: SessionId,
        now: u64,
        kind: Activity,
        out: &mut Vec<DetectorEvent>,
    ) {
        self.activity(session, None, now, kind, out);
    }

    /// Records activity for one agent (`Some`) or all agents of the session (`None`).
    fn activity(
        &mut self,
        session: SessionId,
        only: Option<AgentId>,
        now: u64,
        kind: Activity,
        out: &mut Vec<DetectorEvent>,
    ) {
        let grace = self.config.hint_grace_ms;
        let Some(rec) = self.sessions.get_mut(&session) else {
            return;
        };
        for a in &mut rec.agents {
            if only.is_some_and(|id| id != a.id) {
                continue;
            }
            a.last_activity_ms = now;
            // A redraw right after a bell is part of the same "I am waiting" gesture.
            if kind == Activity::Output
                && a.hint.is_some()
                && now.saturating_sub(a.hint_at_ms) < grace
            {
                continue;
            }
            a.hint = None;
            // Typing into a starting or working agent changes nothing visible; any other
            // activity (and typing into an idle or waiting agent) means it is working.
            let resumes = matches!(a.state, AgentState::Idle | AgentState::WaitingForInput);
            if kind == Activity::Input && !resumes {
                continue;
            }
            set_state(a, AgentState::Working, Confidence::Low, out);
        }
    }
}

fn add_hint(a: &mut Agent, c: Confidence, now: u64) {
    if a.hint.is_none_or(|h| rank(c) > rank(h)) {
        a.hint = Some(c);
    }
    a.hint_at_ms = now;
}

/// Changes state/confidence, emitting the event and resolving a waiting attention item when the
/// agent leaves `WaitingForInput`.
fn set_state(
    a: &mut Agent,
    state: AgentState,
    confidence: Confidence,
    out: &mut Vec<DetectorEvent>,
) {
    if a.state == state && a.confidence == confidence {
        return;
    }
    let left_waiting =
        a.state == AgentState::WaitingForInput && state != AgentState::WaitingForInput;
    a.state = state;
    a.confidence = confidence;
    out.push(DetectorEvent::AgentState {
        agent: a.id,
        state,
        confidence,
    });
    if left_waiting && let Some(id) = a.waiting_attention.take() {
        out.push(DetectorEvent::AttentionResolved(id));
    }
}

enum Outcome {
    /// Exit code of the session leader (`None`: the platform gave none).
    Code(Option<i32>),
    /// Exit code unknown (the agent ended inside a running session).
    Unknown,
}

fn finalize(
    mut a: Agent,
    session: SessionId,
    outcome: Outcome,
    now: u64,
    ids: &mut Ids,
    out: &mut Vec<DetectorEvent>,
) {
    let (state, conf, text) = match outcome {
        Outcome::Code(Some(0)) => (
            AgentState::Done,
            Confidence::High,
            format!("{} finished", a.kind.0),
        ),
        Outcome::Code(Some(c)) => (
            AgentState::Failed,
            Confidence::High,
            format!("{} failed (exit code {c})", a.kind.0),
        ),
        Outcome::Code(None) | Outcome::Unknown => (
            AgentState::Done,
            Confidence::Low,
            format!("{} ended (exit status unknown)", a.kind.0),
        ),
    };
    set_state(&mut a, state, conf, out);
    if a.parent.is_none() {
        let id = AttentionId(ids.attention);
        ids.attention += 1;
        let kind = if state == AgentState::Failed {
            AttentionKind::Failed
        } else {
            AttentionKind::Done
        };
        out.push(DetectorEvent::Attention(AttentionItem {
            id,
            kind,
            session,
            agent: Some(a.id),
            text,
            ts_ms: now,
        }));
    }
    debug_assert!(is_terminal(a.state));
    out.push(DetectorEvent::AgentGone { agent: a.id });
}

struct Entity {
    key: (u32, u64),
    template: usize,
    parent_key: Option<(u32, u64)>,
    depth: usize,
}

/// Classifies a tree into agent entities, ancestors first.
fn classify(templates: &[AgentTemplate], procs: &[Proc]) -> Vec<Entity> {
    let matched: Vec<Option<usize>> = procs
        .iter()
        .map(|p| {
            templates
                .iter()
                .position(|t| t.matches(&p.name, p.argv.as_deref()))
        })
        .collect();
    let index_of = |pid: u32| procs.iter().position(|p| p.pid == pid);
    // Ancestors of `i`, nearest first (bounded to survive malformed trees).
    let ancestors = |i: usize| {
        let mut v = Vec::new();
        let mut cur = i;
        while let Some(j) = index_of(procs[cur].ppid) {
            if j == cur || v.contains(&j) || v.len() > procs.len() {
                break;
            }
            v.push(j);
            cur = j;
        }
        v
    };
    let is_entity = |i: usize| {
        let Some(t) = matched[i] else { return false };
        match ancestors(i).into_iter().find(|&a| matched[a].is_some()) {
            None => true,
            Some(a) => !(matched[a] == Some(t) && procs[i].ppid == procs[a].pid),
        }
    };
    let mut entities: Vec<Entity> = (0..procs.len())
        .filter(|&i| is_entity(i))
        .map(|i| {
            let anc = ancestors(i);
            let parent = anc.iter().copied().find(|&a| is_entity(a));
            Entity {
                key: (procs[i].pid, procs[i].start_time),
                template: matched[i].unwrap_or(0),
                parent_key: parent.map(|a| (procs[a].pid, procs[a].start_time)),
                depth: anc.len(),
            }
        })
        .collect();
    entities.sort_by_key(|e| e.depth);
    entities
}
