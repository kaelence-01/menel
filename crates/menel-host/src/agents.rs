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

use menel_agent::trace::TraceRecord;
use menel_agent::{AgentTemplate, Detector, DetectorConfig, DetectorEvent, Proc, Signal};
use menel_core::EngineEvent;
use menel_core::signals::{Scanner, Signal as VtSignal};
use menel_ipc::msg::{AgentId, AgentInfo, AttentionId, AttentionItem, HostMsg, Metrics, SessionId};

use crate::TraceConfig;
use crate::backend::ProcObservation;
use crate::trace::Recorder;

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
    /// Effective templates and windows of the detector, copied into trace headers.
    templates: Vec<AgentTemplate>,
    config: DetectorConfig,
    /// Agent trace recorder; `None` (the default) records nothing.
    recorder: Option<Recorder>,
}

impl Agents {
    /// Detector with the built-in templates plus `extra` (see
    /// [`menel_agent::merge_templates`]), default windows, and ids continuing from the persisted
    /// ones.
    pub fn with_templates(extra: Vec<AgentTemplate>, next_agent: u64, next_attention: u64) -> Self {
        let templates = menel_agent::merge_templates(extra);
        let config = DetectorConfig::default();
        let detector = Detector::new(templates.clone(), config.clone())
            .with_next_ids(next_agent, next_attention);
        Self {
            detector,
            scanners: HashMap::new(),
            tails: HashMap::new(),
            agents: BTreeMap::new(),
            attention: BTreeMap::new(),
            templates,
            config,
            recorder: None,
        }
    }

    /// Records detector traces as configured (see [`crate::TraceConfig`]); `None` keeps
    /// recording off.
    pub fn with_trace(mut self, trace: Option<TraceConfig>) -> Self {
        self.recorder = trace.map(Recorder::new);
        self
    }

    /// Whether a trace was requested but stopped after an I/O error.
    #[cfg(test)]
    fn trace_disabled(&self) -> bool {
        self.recorder.as_ref().is_some_and(Recorder::is_disabled)
    }

    /// Writes `rec` and then the outputs of the detector call that followed, all at `now_ms`.
    /// Only for sessions that have a trace file.
    fn trace(
        &mut self,
        session: SessionId,
        now_ms: u64,
        rec: Option<TraceRecord>,
        events: &[DetectorEvent],
    ) {
        let Some(r) = &mut self.recorder else {
            return;
        };
        if !r.has_file(session) {
            return;
        }
        if let Some(rec) = rec {
            r.record(session, now_ms, rec);
        }
        for e in events {
            r.record_event(Some(session), now_ms, e);
        }
    }

    /// Whether `session`'s inputs are recorded: tracing on, file open and an agent tracked.
    /// Must be evaluated before the detector call.
    fn tracked(&self, session: SessionId) -> bool {
        self.recorder
            .as_ref()
            .is_some_and(|r| r.has_file(session) && self.detector.has_agents(session))
    }

    /// Records a session metrics sample. Not a detector input: no detector call.
    pub fn on_metrics(&mut self, session: SessionId, metrics: &Metrics, now_ms: u64) {
        if self.tracked(session) {
            let rec = TraceRecord::Metrics {
                cpu_ms: metrics.cpu_ms,
                rss_bytes: metrics.rss_bytes,
                procs: metrics.procs,
            };
            self.trace(session, now_ms, Some(rec), &[]);
        }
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
        if let Some(r) = &mut self.recorder {
            // The header carries the ids as they were before this call.
            r.open(
                session,
                now_ms,
                &self.config,
                &self.templates,
                self.detector.next_ids(),
            );
            r.record_proc_tree(session, now_ms, &procs);
        }
        let ev = self.detector.on_proc_tree(session, &procs, now_ms);
        self.trace(session, now_ms, None, &ev);
        self.apply(ev)
    }

    /// Raw `bytes` of output arrived for a session: activity, terminal signals (BEL, OSC 9/777)
    /// and, when some agent's template has prompt hints, the visible-text tail.
    pub fn on_output(&mut self, session: SessionId, bytes: &[u8], now_ms: u64) -> Vec<HostMsg> {
        let tracked = self.tracked(session);
        let mut ev = self.detector.on_output(session, bytes.len(), now_ms);
        if tracked {
            let rec = TraceRecord::Output { bytes: bytes.len() };
            self.trace(session, now_ms, Some(rec), &ev);
        }
        if self.detector.has_agents(session) {
            // Scan only while an agent could use the result (the scanner is cheap but the host
            // sees every byte of every session).
            let signals = self.scanners.entry(session).or_default().push(bytes);
            for s in signals {
                let s = match s {
                    VtSignal::Bell => Signal::Bell,
                    VtSignal::Notify { title, body } => Signal::Notify { title, body },
                    VtSignal::WorkingDir(_) => continue,
                };
                let more = self.detector.on_signal(session, s.clone(), now_ms);
                let rec = TraceRecord::Signal { signal: s };
                self.trace(session, now_ms, Some(rec), &more);
                ev.extend(more);
            }
            let wants = self.detector.wants_output_tail(session);
            let record_text = tracked && self.recorder.as_ref().is_some_and(Recorder::text);
            if wants || record_text {
                let raw = self.tails.entry(session).or_default();
                raw.extend_from_slice(bytes);
                if raw.len() > TAIL_RAW_BYTES {
                    raw.drain(..raw.len() - TAIL_RAW_BYTES);
                }
                let text = menel_pty::text::strip_vt(&String::from_utf8_lossy(raw));
                let skip = text.chars().count().saturating_sub(TAIL_CHARS);
                let tail: String = text.chars().skip(skip).collect();
                if record_text && let Some(r) = &mut self.recorder {
                    r.offer_tail(session, now_ms, &tail);
                }
                if wants {
                    let more = self.detector.on_output_tail(session, &tail, now_ms);
                    self.trace(session, now_ms, None, &more);
                    ev.extend(more);
                }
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
                let signal = Signal::Title(t.clone());
                let ev = self.detector.on_signal(session, signal.clone(), now_ms);
                self.trace(session, now_ms, Some(TraceRecord::Signal { signal }), &ev);
                self.apply(ev)
            }
            _ => Vec::new(),
        }
    }

    /// A client sent input to a session.
    pub fn on_input(&mut self, session: SessionId, now_ms: u64) -> Vec<HostMsg> {
        let tracked = self.tracked(session);
        let ev = self.detector.on_input(session, now_ms);
        if tracked {
            self.trace(session, now_ms, Some(TraceRecord::Input), &ev);
        }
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
        let raw_code = code;
        let code = if killed { code.or(Some(-1)) } else { code };
        let ev = self.detector.on_session_exit(session, code, now_ms);
        let rec = TraceRecord::Exit {
            code: raw_code,
            killed,
        };
        self.trace(session, now_ms, Some(rec), &ev);
        if let Some(r) = &mut self.recorder {
            r.close(session);
        }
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
        let ev = self.detector.on_signal(session, signal.clone(), now_ms);
        self.trace(session, now_ms, Some(TraceRecord::Signal { signal }), &ev);
        self.apply(ev)
    }

    /// Periodic timer (about every 500 ms): quiet and idle windows, exit grace.
    pub fn tick(&mut self, now_ms: u64) -> Vec<HostMsg> {
        // Sessions that had an agent before the call get a `Tick` line.
        let ticked: Vec<SessionId> = match &self.recorder {
            Some(r) => r
                .sessions()
                .into_iter()
                .filter(|s| self.detector.has_agents(*s))
                .collect(),
            None => Vec::new(),
        };
        let ev = self.detector.tick(now_ms);
        if self.recorder.is_some() {
            // Route before `apply` drops the agents of `AgentGone` events.
            let routed: Vec<Option<SessionId>> = ev.iter().map(|e| self.event_session(e)).collect();
            if let Some(r) = &mut self.recorder {
                for s in ticked {
                    r.flush_pending_tail(s, now_ms);
                    r.record(s, now_ms, TraceRecord::Tick);
                }
                for (e, s) in ev.iter().zip(routed) {
                    r.record_event(s, now_ms, e);
                }
                r.flush_all();
            }
        }
        self.apply(ev)
    }

    /// Session a detector event belongs to, when it can be told from what the host knows.
    /// Attention resolutions are routed by the recorder.
    fn event_session(&self, event: &DetectorEvent) -> Option<SessionId> {
        match event {
            DetectorEvent::AgentDetected(i) => Some(i.session),
            DetectorEvent::AgentState { agent, .. } | DetectorEvent::AgentGone { agent } => {
                self.agents.get(agent).map(|a| a.session)
            }
            DetectorEvent::Attention(a) => Some(a.session),
            DetectorEvent::AttentionResolved(_) => None,
        }
    }

    /// Drops the attention items of a session that was forgotten, reporting each as resolved.
    pub fn forget_session(&mut self, session: SessionId) -> Vec<HostMsg> {
        if let Some(r) = &mut self.recorder {
            r.close(session);
        }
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

    // ----- agent trace recording ---------------------------------------------------------

    use menel_agent::trace::{TraceLine, TraceRecord, parse_trace};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Unique temp directory, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            Self(std::env::temp_dir().join(format!("menel-trace-{tag}-{}-{n}", std::process::id())))
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn traced(dir: &Path, text: bool) -> Agents {
        Agents::with_templates(Vec::new(), 5, 7).with_trace(Some(TraceConfig {
            dir: dir.to_path_buf(),
            text,
        }))
    }

    /// Every trace file of a session, oldest name first, parsed.
    fn files(dir: &Path, s: SessionId) -> Vec<Vec<TraceLine>> {
        let prefix = format!("s{}-", s.0);
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.starts_with(&prefix))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
            .iter()
            .map(|n| parse_trace(&std::fs::read_to_string(dir.join(n)).unwrap()).unwrap())
            .collect()
    }

    fn read(dir: &Path, s: SessionId) -> Vec<TraceLine> {
        files(dir, s).into_iter().next().unwrap_or_default()
    }

    fn ev(l: &TraceLine) -> String {
        serde_json::to_value(&l.rec).unwrap()["ev"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn kinds(lines: &[TraceLine]) -> Vec<String> {
        lines.iter().map(ev).collect()
    }

    fn claude_tree() -> [ProcObservation; 1] {
        [obs(10, 1, "sh", &["claude"])]
    }

    #[test]
    fn tracing_is_off_by_default() {
        let dir = TempDir::new("off");
        let mut a = Agents::with_templates(Vec::new(), 1, 1);
        a.on_proc_tree(S, &claude_tree(), 0);
        a.on_output(S, b"x", 10);
        a.on_input(S, 20);
        a.tick(30);
        a.on_exit(S, Some(0), false, 40);
        assert!(!dir.0.exists());
        // `with_trace(None)` is the same.
        let mut a = Agents::with_templates(Vec::new(), 1, 1).with_trace(None);
        a.on_proc_tree(S, &claude_tree(), 0);
        assert!(!dir.0.exists());
    }

    #[test]
    fn header_comes_first_with_ids_from_before_detection() {
        let dir = TempDir::new("header");
        let mut a = traced(&dir.0, false);
        // A session that never reports a process tree gets no file.
        let quiet = SessionId(9);
        a.on_output(quiet, b"x", 5);
        a.on_input(quiet, 6);
        a.on_engine_event(quiet, &EngineEvent::Title("t".into()), 7);
        a.on_proc_tree(S, &claude_tree(), 10);
        a.tick(20);
        drop(a);
        assert!(files(&dir.0, quiet).is_empty());
        let lines = read(&dir.0, S);
        assert_eq!(kinds(&lines)[..3], ["header", "proc_tree", "detected"]);
        assert_eq!(kinds(&lines)[3], "tick");
        let TraceRecord::Header {
            version,
            os,
            text,
            config,
            templates,
            next_agent,
            next_attention,
            ..
        } = &lines[0].rec
        else {
            panic!("first line is not a header");
        };
        assert_eq!(*version, menel_agent::trace::TRACE_VERSION);
        assert_eq!(os, std::env::consts::OS);
        assert!(!text);
        assert_eq!(*config, DetectorConfig::default());
        assert!(templates.iter().any(|t| t.kind == "claude"));
        assert_eq!((*next_agent, *next_attention), (5, 7));
        assert!(lines.iter().all(|l| l.s == S.0));
        assert_eq!(lines[0].t, 10);
        assert!(matches!(
            &lines[2].rec,
            TraceRecord::Detected { agent: 5, .. }
        ));
    }

    #[test]
    fn proc_trees_are_written_only_when_they_change() {
        let dir = TempDir::new("tree");
        let mut a = traced(&dir.0, false);
        let tree = claude_tree();
        a.on_proc_tree(S, &tree, 10);
        a.on_proc_tree(S, &tree, 1010);
        a.on_proc_tree(S, &tree, 2010);
        let bigger = [tree[0].clone(), obs(11, 10, "node", &["node"])];
        a.on_proc_tree(S, &bigger, 3010);
        a.on_proc_tree(S, &bigger, 4010);
        drop(a);
        let lines = read(&dir.0, S);
        let trees: Vec<(u64, usize)> = lines
            .iter()
            .filter_map(|l| match &l.rec {
                TraceRecord::ProcTree { procs } => Some((l.t, procs.len())),
                _ => None,
            })
            .collect();
        assert_eq!(trees, [(10, 1), (3010, 2)]);
    }

    #[test]
    fn inputs_are_written_only_while_an_agent_is_tracked() {
        let dir = TempDir::new("gate");
        let mut a = traced(&dir.0, false);
        a.on_proc_tree(S, &[obs(10, 1, "sh", &["sh"])], 10);
        a.on_output(S, b"x", 20);
        a.on_input(S, 30);
        a.tick(40);
        // Titles update detector state, so they are written even without an agent.
        a.on_engine_event(S, &EngineEvent::Title("claude: hi".into()), 50);
        a.on_proc_tree(S, &claude_tree(), 60);
        a.on_output(S, b"y", 70);
        a.on_input(S, 80);
        a.tick(90);
        drop(a);
        assert_eq!(
            kinds(&read(&dir.0, S)),
            [
                "header",
                "proc_tree",
                "signal",
                "proc_tree",
                "detected",
                "output",
                "state",
                "input",
                "tick"
            ]
        );
    }

    #[test]
    fn each_input_is_followed_by_its_outputs_with_the_same_time() {
        let dir = TempDir::new("order");
        let mut a = traced(&dir.0, false);
        a.on_proc_tree(S, &claude_tree(), 0);
        a.on_output(S, b"working", 100);
        a.on_output(S, b"\x07", 200);
        a.tick(3000);
        let id = a.attention()[0].id;
        // The client acknowledges: the detector still resolves the item when the user types.
        a.on_ack(id);
        a.on_input(S, 4000);
        drop(a);
        let lines = read(&dir.0, S);
        let k = kinds(&lines);
        // The bell is a signal written right after the output chunk that carried it.
        let bell = k.iter().position(|e| e == "signal").unwrap();
        assert_eq!(k[bell - 1], "output");
        assert_eq!(lines[bell].t, 200);
        let input = k.iter().position(|e| e == "input").unwrap();
        assert_eq!(lines[input].t, 4000);
        assert!(
            matches!(&lines[input + 1].rec, TraceRecord::State { .. }),
            "{k:?}"
        );
        let resolved = &lines[input + 2];
        assert!(matches!(&resolved.rec, TraceRecord::Resolved { id: i } if *i == id.0));
        assert!(lines[input..=input + 2].iter().all(|l| l.t == 4000));
    }

    #[test]
    fn tick_outputs_are_routed_to_the_session_they_belong_to() {
        let dir = TempDir::new("route");
        let (s1, s2) = (SessionId(1), SessionId(2));
        let mut a = traced(&dir.0, false);
        a.on_proc_tree(s1, &claude_tree(), 0);
        a.on_proc_tree(s2, &claude_tree(), 0);
        // Session 2's agent leaves the tree: it waits for the exit code, and the grace ends in
        // a tick.
        a.on_proc_tree(s2, &[obs(11, 1, "sh", &["sh"])], 1000);
        let out = a.tick(3100);
        assert!(out.iter().any(|m| matches!(m, HostMsg::AgentGone { .. })));
        drop(a);
        let (l1, l2) = (read(&dir.0, s1), read(&dir.0, s2));
        assert_eq!(kinds(&l1), ["header", "proc_tree", "detected", "tick"]);
        let k2 = kinds(&l2);
        let tick = k2.iter().position(|e| e == "tick").unwrap();
        assert_eq!(k2[tick..], ["tick", "state", "attention", "gone"]);
        assert!(l2[tick..].iter().all(|l| l.t == 3100));
    }

    #[test]
    fn tails_are_recorded_only_with_text_and_throttled() {
        // Text off: no tail lines.
        let dir = TempDir::new("notext");
        let mut a = traced(&dir.0, false);
        a.on_proc_tree(S, &claude_tree(), 0);
        a.on_output(S, b"x", 100);
        a.tick(500);
        drop(a);
        assert!(!kinds(&read(&dir.0, S)).contains(&"tail".to_owned()));

        // Text on: written at most every 250 ms, the pending one at the tick.
        let dir = TempDir::new("text");
        let mut a = traced(&dir.0, true);
        a.on_proc_tree(S, &claude_tree(), 0);
        for (i, (t, chunk)) in [(100, "x"), (200, "y"), (300, "z"), (400, "w"), (450, "v")]
            .into_iter()
            .enumerate()
        {
            let _ = i;
            a.on_output(S, chunk.as_bytes(), t);
        }
        a.tick(500);
        drop(a);
        let lines = read(&dir.0, S);
        let tails: Vec<(u64, String)> = lines
            .iter()
            .filter_map(|l| match &l.rec {
                TraceRecord::Tail { text } => Some((l.t, text.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            tails,
            [
                (100, "x".to_owned()),
                (400, "xyzw".to_owned()),
                (500, "xyzwv".to_owned())
            ]
        );
        // The pending tail goes right before the tick line.
        let k = kinds(&lines);
        assert_eq!(k[k.len() - 2..], ["tail", "tick"]);
        assert!(matches!(
            &lines[0].rec,
            TraceRecord::Header { text: true, .. }
        ));
    }

    #[test]
    fn exit_writes_raw_code_and_closes_the_file() {
        let dir = TempDir::new("exit");
        let (s1, s2) = (SessionId(1), SessionId(2));
        let mut a = traced(&dir.0, false);
        a.on_proc_tree(s1, &claude_tree(), 0);
        a.on_proc_tree(s2, &claude_tree(), 0);
        a.on_exit(s1, Some(3), false, 500);
        a.on_exit(s2, None, true, 500);
        // The files are closed: later input for them writes nothing, and a new tree for the
        // same session id starts a new file without trouble.
        a.on_input(s1, 600);
        a.on_proc_tree(s1, &claude_tree(), 700);
        let l1 = files(&dir.0, s1);
        assert_eq!(l1.len(), 2);
        drop(a);

        let first = &files(&dir.0, s1)[0];
        let exit = first.iter().position(|l| ev(l) == "exit").unwrap();
        assert_eq!(
            first[exit].rec,
            TraceRecord::Exit {
                code: Some(3),
                killed: false
            }
        );
        // Outputs of the exit follow the line; nothing after them.
        assert!(first[exit + 1..].iter().all(|l| l.rec.is_output()));
        assert!(!first.iter().any(|l| ev(l) == "input"));
        let second = &files(&dir.0, s1)[1];
        assert_eq!(kinds(second)[..2], ["header", "proc_tree"]);

        // The detector got -1 for the kill, the trace has the raw (missing) code.
        let k = &files(&dir.0, s2)[0];
        assert!(k.iter().any(|l| l.rec
            == TraceRecord::Exit {
                code: None,
                killed: true
            }));
    }

    #[test]
    fn an_unwritable_directory_disables_recording_without_failing() {
        let base = TempDir::new("blocked");
        std::fs::create_dir_all(&base.0).unwrap();
        let file = base.0.join("plain-file");
        std::fs::write(&file, b"x").unwrap();
        let mut a = traced(&file.join("traces"), true);
        assert!(a.trace_disabled());
        let out = a.on_proc_tree(S, &claude_tree(), 0);
        assert!(matches!(&out[0], HostMsg::AgentDetected(_)));
        a.on_output(S, b"x", 10);
        a.on_input(S, 20);
        a.tick(30);
        a.on_exit(S, Some(0), false, 40);
        assert!(!file.join("traces").exists());
    }
}
