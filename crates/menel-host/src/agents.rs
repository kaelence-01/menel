//! Agent detection and the attention queue of the host (ADR-0005 sections 3 to 5).
//!
//! [`Agents`] owns a [`menel_agent::Detector`] and feeds it what the registry observes: process
//! trees, output activity, terminal signals, input and exits. It maps the detector's events to
//! [`HostMsg`]s the core broadcasts, and keeps the host-side state: the agents currently known and
//! the open attention items, so a late client can be brought up to date.
//!
//! Signal sources: BEL and OSC 9/777 notifications come from a per-session
//! [`menel_core::signals::Scanner`] over the raw output (the terminal engine's own `Bell` event is
//! ignored on purpose, so one bell is never counted twice); window titles come from the engine's
//! `Title` events. Time is passed in (`now_ms`, milliseconds since the Unix epoch) so the type
//! stays deterministic and testable.

use std::collections::{BTreeMap, HashMap};

use menel_agent::{AgentTemplate, Detector, DetectorConfig, DetectorEvent, Proc, Signal};
use menel_core::EngineEvent;
use menel_core::signals::{Scanner, Signal as VtSignal};
use menel_ipc::msg::{AgentId, AgentInfo, AttentionId, AttentionItem, HostMsg, SessionId};

use crate::backend::ProcObservation;

/// Open attention items kept before the oldest are dropped (and reported as resolved).
const MAX_OPEN_ATTENTION: usize = 512;
/// Raw output bytes kept per session to build the visible-text tail.
const TAIL_RAW_BYTES: usize = 2048;
/// Characters of visible text handed to the detector's prompt-hint matcher.
const TAIL_CHARS: usize = 256;

/// The agent detector plus the host-side agent and attention state.
pub struct Agents {
    detector: Detector,
    scanners: HashMap<SessionId, Scanner>,
    tails: HashMap<SessionId, Vec<u8>>,
    agents: BTreeMap<AgentId, AgentInfo>,
    attention: BTreeMap<AttentionId, AttentionItem>,
}

impl Agents {
    /// Wraps an already configured detector.
    pub fn new(detector: Detector) -> Self {
        Self {
            detector,
            scanners: HashMap::new(),
            tails: HashMap::new(),
            agents: BTreeMap::new(),
            attention: BTreeMap::new(),
        }
    }

    /// Detector with the built-in templates plus `extra` (see
    /// [`menel_agent::merge_templates`]), default windows, and ids continuing from the persisted
    /// ones.
    pub fn with_templates(extra: Vec<AgentTemplate>, next_agent: u64, next_attention: u64) -> Self {
        Self::new(
            Detector::new(
                menel_agent::merge_templates(extra),
                DetectorConfig::default(),
            )
            .with_next_ids(next_agent, next_attention),
        )
    }

    /// Ids the next agent and attention item will get, for persistence.
    pub fn next_ids(&self) -> (u64, u64) {
        self.detector.next_ids()
    }

    /// Agents currently tracked, by id.
    pub fn agents(&self) -> Vec<AgentInfo> {
        self.agents.values().cloned().collect()
    }

    /// Open attention items, oldest id first.
    pub fn attention(&self) -> Vec<AttentionItem> {
        self.attention.values().cloned().collect()
    }

    /// A session's process tree was observed (about once per second), leader first.
    pub fn on_proc_tree(
        &mut self,
        session: SessionId,
        procs: &[ProcObservation],
        now_ms: u64,
    ) -> Vec<HostMsg> {
        let procs: Vec<Proc> = procs
            .iter()
            .map(|p| Proc {
                pid: p.pid,
                ppid: p.ppid,
                name: p.name.clone(),
                argv: p.argv.clone(),
                start_time: p.start_time,
            })
            .collect();
        let ev = self.detector.on_proc_tree(session, &procs, now_ms);
        self.apply(ev)
    }

    /// Raw `bytes` of output arrived for a session: activity, terminal signals (BEL, OSC 9/777)
    /// and, when some agent's template has prompt hints, the visible-text tail.
    pub fn on_output(&mut self, session: SessionId, bytes: &[u8], now_ms: u64) -> Vec<HostMsg> {
        let mut ev = self.detector.on_output(session, bytes.len(), now_ms);
        if self.detector.has_agents(session) {
            // Scan only while an agent could use the result (the scanner is cheap but the host
            // sees every byte of every session).
            let signals = self.scanners.entry(session).or_default().push(bytes);
            for s in signals {
                let s = match s {
                    VtSignal::Bell => Signal::Bell,
                    VtSignal::Notify { title, body } => Signal::Notify { title, body },
                };
                ev.extend(self.detector.on_signal(session, s, now_ms));
            }
            if self.detector.wants_output_tail(session) {
                let raw = self.tails.entry(session).or_default();
                raw.extend_from_slice(bytes);
                if raw.len() > TAIL_RAW_BYTES {
                    raw.drain(..raw.len() - TAIL_RAW_BYTES);
                }
                let text = menel_pty::text::strip_vt(&String::from_utf8_lossy(raw));
                let skip = text.chars().count().saturating_sub(TAIL_CHARS);
                let tail: String = text.chars().skip(skip).collect();
                ev.extend(self.detector.on_output_tail(session, &tail, now_ms));
            }
        }
        self.apply(ev)
    }

    /// The terminal engine of a session produced an event. Only `Title` matters here: bells come
    /// from the raw-output scanner.
    pub fn on_engine_event(
        &mut self,
        session: SessionId,
        event: &EngineEvent,
        now_ms: u64,
    ) -> Vec<HostMsg> {
        match event {
            EngineEvent::Title(t) => {
                let ev = self
                    .detector
                    .on_signal(session, Signal::Title(t.clone()), now_ms);
                self.apply(ev)
            }
            _ => Vec::new(),
        }
    }

    /// A client sent input to a session.
    pub fn on_input(&mut self, session: SessionId, now_ms: u64) -> Vec<HostMsg> {
        let ev = self.detector.on_input(session, now_ms);
        self.apply(ev)
    }

    /// A session's leader exited (`code`), or was killed (`killed`: a missing code then counts as
    /// a failure).
    pub fn on_exit(
        &mut self,
        session: SessionId,
        code: Option<i32>,
        killed: bool,
        now_ms: u64,
    ) -> Vec<HostMsg> {
        self.scanners.remove(&session);
        self.tails.remove(&session);
        let code = if killed { code.or(Some(-1)) } else { code };
        let ev = self.detector.on_session_exit(session, code, now_ms);
        self.apply(ev)
    }

    /// A client acknowledged an attention item. Unknown or already resolved ids are ignored.
    pub fn on_ack(&mut self, id: AttentionId) -> Vec<HostMsg> {
        if self.attention.remove(&id).is_some() {
            vec![HostMsg::AttentionResolved { id }]
        } else {
            Vec::new()
        }
    }

    /// A client raised a notification (for example an agent hook running `menel-cli notify`).
    /// With a session it counts as a notification signal for that session's agents, the
    /// strongest waiting hint; without one there is nothing to attach it to.
    pub fn on_notify(
        &mut self,
        session: Option<SessionId>,
        text: &str,
        now_ms: u64,
    ) -> Vec<HostMsg> {
        let Some(session) = session else {
            return Vec::new();
        };
        let signal = Signal::Notify {
            title: None,
            body: text.to_owned(),
        };
        let ev = self.detector.on_signal(session, signal, now_ms);
        self.apply(ev)
    }

    /// Periodic timer (about every 500 ms): quiet and idle windows, exit grace.
    pub fn tick(&mut self, now_ms: u64) -> Vec<HostMsg> {
        let ev = self.detector.tick(now_ms);
        self.apply(ev)
    }

    /// Drops the attention items of a session that was forgotten, reporting each as resolved.
    pub fn forget_session(&mut self, session: SessionId) -> Vec<HostMsg> {
        self.scanners.remove(&session);
        self.tails.remove(&session);
        let ids: Vec<AttentionId> = self
            .attention
            .values()
            .filter(|a| a.session == session)
            .map(|a| a.id)
            .collect();
        ids.into_iter()
            .filter_map(|id| self.attention.remove(&id).map(|_| id))
            .map(|id| HostMsg::AttentionResolved { id })
            .collect()
    }

    /// Updates host-side state from detector events and maps them to protocol messages.
    fn apply(&mut self, events: Vec<DetectorEvent>) -> Vec<HostMsg> {
        let mut out = Vec::with_capacity(events.len());
        for e in events {
            match e {
                DetectorEvent::AgentDetected(info) => {
                    self.agents.insert(info.id, info.clone());
                    out.push(HostMsg::AgentDetected(info));
                }
                DetectorEvent::AgentState {
                    agent,
                    state,
                    confidence,
                } => {
                    if let Some(a) = self.agents.get_mut(&agent) {
                        a.state = state;
                        a.confidence = confidence;
                    }
                    out.push(HostMsg::AgentState {
                        agent,
                        state,
                        confidence,
                    });
                }
                DetectorEvent::AgentGone { agent } => {
                    self.agents.remove(&agent);
                    out.push(HostMsg::AgentGone { agent });
                }
                DetectorEvent::Attention(item) => {
                    self.attention.insert(item.id, item.clone());
                    out.push(HostMsg::Attention(item));
                    while self.attention.len() > MAX_OPEN_ATTENTION {
                        if let Some((id, _)) = self.attention.pop_first() {
                            out.push(HostMsg::AttentionResolved { id });
                        }
                    }
                }
                DetectorEvent::AttentionResolved(id) => {
                    // Already acknowledged by a client: nothing left to report.
                    if self.attention.remove(&id).is_some() {
                        out.push(HostMsg::AttentionResolved { id });
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_ipc::msg::{AgentState, AttentionKind};

    const S: SessionId = SessionId(1);

    fn obs(pid: u32, ppid: u32, name: &str, argv: &[&str]) -> ProcObservation {
        ProcObservation {
            pid,
            ppid,
            name: name.into(),
            argv: Some(argv.iter().map(|s| s.to_string()).collect()),
            start_time: 1,
        }
    }

    fn agents_with_claude() -> Agents {
        let mut a = Agents::with_templates(Vec::new(), 1, 1);
        let out = a.on_proc_tree(S, &[obs(10, 1, "sh", &["claude"])], 0);
        assert!(matches!(&out[0], HostMsg::AgentDetected(i) if i.kind.0 == "claude"));
        a
    }

    #[test]
    fn bell_in_output_waits_once_and_acknowledging_resolves() {
        let mut a = agents_with_claude();
        a.on_output(S, b"working...", 100);
        a.on_output(S, b"\x07", 200);
        assert!(a.on_engine_event(S, &EngineEvent::Bell, 200).is_empty());
        let out = a.tick(3000);
        assert!(out.iter().any(|m| matches!(
            m,
            HostMsg::AgentState {
                state: AgentState::WaitingForInput,
                ..
            }
        )));
        let item = a.attention();
        assert_eq!(item.len(), 1);
        assert_eq!(item[0].kind, AttentionKind::WaitingForInput);
        assert_eq!(a.agents()[0].state, AgentState::WaitingForInput);
        let id = item[0].id;
        assert_eq!(a.on_ack(id), vec![HostMsg::AttentionResolved { id }]);
        assert!(a.attention().is_empty());
        assert!(a.on_ack(id).is_empty());
        // Typing now resumes the agent; the already-acknowledged item is not reported again.
        let out = a.on_input(S, 4000);
        assert!(
            !out.iter()
                .any(|m| matches!(m, HostMsg::AttentionResolved { .. }))
        );
    }

    #[test]
    fn notify_hook_counts_as_a_signal_for_the_session() {
        let mut a = agents_with_claude();
        a.on_output(S, b"x", 100);
        assert!(a.on_notify(None, "nobody", 150).is_empty());
        a.on_notify(Some(S), "your turn", 200);
        a.tick(3000);
        assert_eq!(a.attention().len(), 1);
    }

    #[test]
    fn title_change_is_a_medium_hint() {
        let mut a = agents_with_claude();
        a.on_output(S, b"x", 100);
        a.on_engine_event(S, &EngineEvent::Title("claude: ready".into()), 200);
        let out = a.tick(3000);
        assert!(out.iter().any(|m| matches!(
            m,
            HostMsg::AgentState {
                confidence: menel_ipc::msg::Confidence::Medium,
                ..
            }
        )));
    }

    #[test]
    fn exit_finishes_the_agent_and_keeps_the_done_item_until_acknowledged() {
        let mut a = agents_with_claude();
        let out = a.on_exit(S, Some(0), false, 500);
        assert!(out.iter().any(|m| matches!(m, HostMsg::AgentGone { .. })));
        assert!(a.agents().is_empty());
        let items = a.attention();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, AttentionKind::Done);
        // Forgetting the session drops its items.
        let out = a.forget_session(S);
        assert_eq!(out.len(), 1);
        assert!(a.attention().is_empty());
    }

    #[test]
    fn killed_without_code_fails() {
        let mut a = agents_with_claude();
        a.on_exit(S, None, true, 500);
        assert_eq!(a.attention()[0].kind, AttentionKind::Failed);
    }

    #[test]
    fn prompt_hint_text_is_stripped_of_escapes_across_chunks() {
        let tpl = r#"[{"kind":"claude","match_any":[{"argv0":"claude"}],"prompt_hints":["Proceed? (y/n)"]}]"#;
        let extra = menel_agent::parse_templates(tpl).unwrap();
        let mut a = Agents::with_templates(extra, 1, 1);
        a.on_proc_tree(S, &[obs(10, 1, "sh", &["claude"])], 0);
        a.on_output(S, b"x", 100);
        // The hint is split by colour codes and across two chunks.
        a.on_output(S, b"Proceed? \x1b[1m(y", 1000);
        a.on_output(S, b"/n)\x1b[0m", 1010);
        a.tick(5000);
        assert_eq!(a.attention().len(), 1);
    }

    #[test]
    fn ids_continue_from_persisted_values() {
        let mut a = Agents::with_templates(Vec::new(), 40, 70);
        a.on_proc_tree(S, &[obs(10, 1, "sh", &["claude"])], 0);
        a.on_exit(S, Some(0), false, 10);
        assert_eq!(a.next_ids(), (41, 71));
    }

    #[test]
    fn attention_queue_is_bounded() {
        let mut a = Agents::with_templates(Vec::new(), 1, 1);
        for i in 0..(MAX_OPEN_ATTENTION as u64 + 5) {
            let s = SessionId(100 + i);
            a.on_proc_tree(s, &[obs(10, 1, "sh", &["claude"])], 0);
            a.on_exit(s, Some(0), false, 1);
        }
        assert_eq!(a.attention().len(), MAX_OPEN_ATTENTION);
    }
}
