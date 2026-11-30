//! Offline replay of agent traces (see [`crate::trace`]): feed a recorded session back into a
//! [`Detector`], optionally with other templates or windows, score its conclusions against the
//! human marks and render a plain-text report.
//!
//! Pure logic: the trace is already parsed, nothing here reads a clock or touches the OS.

use std::collections::{BTreeMap, BTreeSet};

use menel_ipc::msg::{AgentState, AttentionKind, SessionId};

use crate::trace::{MarkLabel, TRACE_VERSION, TraceLine, TraceRecord};
use crate::{AgentTemplate, Detector, DetectorConfig, Signal};

/// What to change against the trace header. `None` uses the header's value.
#[derive(Debug, Clone, Default)]
pub struct ReplayOptions {
    /// Templates to use instead of the header's.
    pub templates: Option<Vec<AgentTemplate>>,
    /// Detector windows to use instead of the header's.
    pub config: Option<DetectorConfig>,
}

const SETTING_KEYS: &str =
    "quiet_window_ms, idle_window_ms, busy_cpu_percent, exit_grace_ms, hint_grace_ms";

/// Applies `key=value` to a config. Keys are the `DetectorConfig` field names. Errors name the
/// key: unknown key, missing `=`, or a value that does not parse (u64 fields; `busy_cpu_percent`
/// f64, finite and >= 0).
pub fn apply_setting(config: &mut DetectorConfig, assignment: &str) -> Result<(), String> {
    let Some((key, value)) = assignment.split_once('=') else {
        return Err(format!(
            "setting '{assignment}': expected key=value (keys: {SETTING_KEYS})"
        ));
    };
    let (key, value) = (key.trim(), value.trim());
    let int = || {
        value.parse::<u64>().map_err(|_| {
            format!("setting '{key}': '{value}' is not a non-negative integer (milliseconds)")
        })
    };
    match key {
        "quiet_window_ms" => config.quiet_window_ms = int()?,
        "idle_window_ms" => config.idle_window_ms = int()?,
        "exit_grace_ms" => config.exit_grace_ms = int()?,
        "hint_grace_ms" => config.hint_grace_ms = int()?,
        "busy_cpu_percent" => {
            let v = value
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or_else(|| format!("setting '{key}': '{value}' is not a finite number >= 0"))?;
            config.busy_cpu_percent = v;
        }
        _ => return Err(format!("unknown setting '{key}' (keys: {SETTING_KEYS})")),
    }
    Ok(())
}

/// Result of a replay.
#[derive(Debug, Clone)]
pub struct Replay {
    /// Session id.
    pub session: u64,
    /// `os` of the header.
    pub os: String,
    /// `host` of the header.
    pub host: String,
    /// `text` of the header: the trace has visible-text tails.
    pub text: bool,
    /// `t` of the first trace line.
    pub start_ms: u64,
    /// Max `t` over the trace lines and this session's marks.
    pub end_ms: u64,
    /// Templates in effect.
    pub templates: Vec<AgentTemplate>,
    /// Config in effect.
    pub config: DetectorConfig,
    /// Templates and config equal the header's, so the outputs should match the recorded ones.
    pub same_as_recorded: bool,
    /// Detector outputs produced by the replay (`t` = time of the input that produced them).
    pub outputs: Vec<TraceLine>,
    /// Marks of this session, sorted by `t` (stable).
    pub marks: Vec<TraceLine>,
}

/// Replays one session's trace. `marks` may hold marks of any session (they are filtered by `s`)
/// and non-mark lines (ignored).
pub fn replay(
    trace: &[TraceLine],
    marks: &[TraceLine],
    opts: &ReplayOptions,
) -> Result<Replay, String> {
    let no_header = || "trace does not start with a header".to_string();
    let first = trace.first().ok_or_else(no_header)?;
    let TraceRecord::Header {
        version,
        host,
        os,
        text,
        config: hdr_config,
        templates: hdr_templates,
        next_agent,
        next_attention,
    } = &first.rec
    else {
        return Err(no_header());
    };
    if *version != TRACE_VERSION {
        return Err(format!(
            "trace version {version} is not supported (this build reads version {TRACE_VERSION})"
        ));
    }
    let s = first.s;
    if let Some((i, l)) = trace.iter().enumerate().find(|(_, l)| l.s != s) {
        return Err(format!(
            "trace line index {i} belongs to session {}, the header's is {s}",
            l.s
        ));
    }

    let same_as_recorded = opts.templates.as_ref().is_none_or(|t| t == hdr_templates)
        && opts.config.as_ref().is_none_or(|c| c == hdr_config);
    let templates = opts
        .templates
        .clone()
        .unwrap_or_else(|| hdr_templates.clone());
    let config = opts.config.clone().unwrap_or_else(|| hdr_config.clone());

    let session = SessionId(s);
    let mut det = Detector::new(templates.clone(), config.clone())
        .with_next_ids(*next_agent, *next_attention);
    let mut outputs = Vec::new();
    for line in &trace[1..] {
        let t = line.t;
        let events = match &line.rec {
            TraceRecord::ProcTree { procs } => det.on_proc_tree(session, procs, t),
            TraceRecord::Output { bytes } => det.on_output(session, *bytes, t),
            TraceRecord::Tail { text } => det.on_output_tail(session, text, t),
            TraceRecord::Signal { signal } => det.on_signal(session, signal.clone(), t),
            TraceRecord::Input => det.on_input(session, t),
            TraceRecord::Tick => det.tick(t),
            TraceRecord::Exit { code, killed } => {
                let code = if *killed { code.or(Some(-1)) } else { *code };
                det.on_session_exit(session, code, t)
            }
            _ => continue,
        };
        outputs.extend(events.iter().map(|ev| TraceLine {
            t,
            s,
            rec: TraceRecord::from_event(ev),
        }));
    }

    let mut marks: Vec<TraceLine> = marks
        .iter()
        .filter(|m| m.s == s && matches!(m.rec, TraceRecord::Mark { .. }))
        .cloned()
        .collect();
    marks.sort_by_key(|m| m.t);
    let end_ms = trace
        .iter()
        .chain(marks.iter())
        .map(|l| l.t)
        .max()
        .unwrap_or(first.t);

    Ok(Replay {
        session: s,
        os: os.clone(),
        host: host.clone(),
        text: *text,
        start_ms: first.t,
        end_ms,
        templates,
        config,
        same_as_recorded,
        outputs,
        marks,
    })
}

/// Maximum differing lines [`compare`] describes.
const MAX_DIFFS: usize = 20;

/// Differences between the recorded outputs (the `is_output` lines of `trace`) and `replayed`,
/// compared in order (`t`, `s` and record). At most 20 human-readable lines, plus a final line
/// about differing lengths if any. Empty when identical.
pub fn compare(trace: &[TraceLine], replayed: &[TraceLine]) -> Vec<String> {
    let recorded: Vec<&TraceLine> = trace.iter().filter(|l| l.rec.is_output()).collect();
    let mut out: Vec<String> = recorded
        .iter()
        .zip(replayed)
        .enumerate()
        .filter(|(_, (a, b))| **a != *b)
        .take(MAX_DIFFS)
        .map(|(i, (a, b))| {
            format!(
                "output #{i}: recorded {} / replayed {}",
                a.to_json(),
                b.to_json()
            )
        })
        .collect();
    if recorded.len() != replayed.len() {
        out.push(format!(
            "recorded {} outputs, replayed {}",
            recorded.len(),
            replayed.len()
        ));
    }
    out
}

/// One mark and how fast the prediction caught up with it.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    /// Time of the mark.
    pub t: u64,
    /// Label of the mark.
    pub label: MarkLabel,
    /// Note of the mark.
    pub note: Option<String>,
    /// Signed ms from the mark until the prediction matched the label (negative or 0: it already
    /// matched, since that long); `None`: it never matched before the next mark (or the end).
    pub latency_ms: Option<i64>,
}

/// Agreement between the replayed predictions and the marks.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    /// Milliseconds from the first mark to `end_ms`.
    pub scored_ms: u64,
    /// Milliseconds where prediction and truth agree.
    pub agree_ms: u64,
    /// `(truth, predicted, ms)` for `truth != predicted`, `ms > 0`, sorted by `ms` descending
    /// then by labels. `None` = no top-level agent at that time.
    pub confusion: Vec<(MarkLabel, Option<MarkLabel>, u64)>,
    /// One per mark.
    pub transitions: Vec<Transition>,
}

fn label_index(l: MarkLabel) -> u8 {
    match l {
        MarkLabel::Working => 0,
        MarkLabel::Waiting => 1,
        MarkLabel::Idle => 2,
        MarkLabel::Done => 3,
        MarkLabel::Failed => 4,
    }
}

fn label_name(l: MarkLabel) -> &'static str {
    match l {
        MarkLabel::Working => "working",
        MarkLabel::Waiting => "waiting",
        MarkLabel::Idle => "idle",
        MarkLabel::Done => "done",
        MarkLabel::Failed => "failed",
    }
}

/// Times at which the top-level agent's predicted label changed (to `None`: no agent).
fn prediction_changes(outputs: &[TraceLine]) -> Vec<(u64, Option<MarkLabel>)> {
    let mut changes: Vec<(u64, Option<MarkLabel>)> = Vec::new();
    let mut current: Option<u64> = None;
    let mut predicted: Option<MarkLabel> = None;
    for o in outputs {
        let next = match &o.rec {
            TraceRecord::Detected {
                agent,
                parent: None,
                ..
            } => {
                current = Some(*agent);
                Some(MarkLabel::Working)
            }
            TraceRecord::State { agent, state, .. } if current == Some(*agent) => {
                Some(MarkLabel::of_state(*state))
            }
            _ => continue,
        };
        if next != predicted {
            predicted = next;
            changes.push((o.t, predicted));
        }
    }
    changes
}

fn predicted_at(changes: &[(u64, Option<MarkLabel>)], x: u64) -> Option<MarkLabel> {
    changes.iter().rev().find(|c| c.0 <= x).and_then(|c| c.1)
}

/// Scores the replayed prediction of the session's top-level agent against the marks. `None`
/// when the replay has no marks.
pub fn score(r: &Replay) -> Option<Score> {
    let marks: Vec<(u64, MarkLabel, Option<String>)> = r
        .marks
        .iter()
        .filter_map(|m| match &m.rec {
            TraceRecord::Mark { label, note } => Some((m.t, *label, note.clone())),
            _ => None,
        })
        .collect();
    let first_t = marks.first()?.0;
    let end = r.end_ms.max(first_t);
    let changes = prediction_changes(&r.outputs);
    let truth_at = |x: u64| marks.iter().rev().find(|m| m.0 <= x).map(|m| m.1);

    let mut pts: Vec<u64> = vec![first_t, end];
    pts.extend(marks.iter().map(|m| m.0));
    pts.extend(changes.iter().map(|c| c.0));
    pts.retain(|&t| (first_t..=end).contains(&t));
    pts.sort_unstable();
    pts.dedup();

    let mut agree_ms = 0;
    let mut confusion: Vec<(MarkLabel, Option<MarkLabel>, u64)> = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (Some(truth), pred) = (truth_at(a), predicted_at(&changes, a)) else {
            continue;
        };
        if pred == Some(truth) {
            agree_ms += b - a;
        } else if let Some(c) = confusion.iter_mut().find(|c| c.0 == truth && c.1 == pred) {
            c.2 += b - a;
        } else {
            confusion.push((truth, pred, b - a));
        }
    }
    confusion.sort_by_key(|c| {
        (
            std::cmp::Reverse(c.2),
            label_index(c.0),
            c.1.map_or(u8::MAX, label_index),
        )
    });

    let transitions = marks
        .iter()
        .enumerate()
        .map(|(i, (t, label, note))| {
            let window_end = marks.get(i + 1).map_or(end, |m| m.0);
            let since = changes
                .iter()
                .take_while(|c| c.0 <= *t)
                .last()
                .and_then(|c| (c.1 == Some(*label)).then_some(c.0));
            let latency_ms = if let Some(since) = since {
                let lower = if i > 0 {
                    since.max(marks[i - 1].0)
                } else {
                    since
                };
                Some(-((*t - lower) as i64))
            } else {
                changes
                    .iter()
                    .find(|c| c.0 > *t && c.0 <= window_end && c.1 == Some(*label))
                    .map(|c| (c.0 - *t) as i64)
            };
            Transition {
                t: *t,
                label: *label,
                note: note.clone(),
                latency_ms,
            }
        })
        .collect();

    Some(Score {
        scored_ms: end - first_t,
        agree_ms,
        confusion,
        transitions,
    })
}

// ----- report ------------------------------------------------------------------------------

/// `+MM:SS.s` relative to `start` (minutes may exceed 59; `-` when before `start`).
fn fmt_rel(t: u64, start: u64) -> String {
    let (sign, d) = if t >= start {
        ('+', t - start)
    } else {
        ('-', start - t)
    };
    format!(
        "{sign}{:02}:{:02}.{}",
        d / 60_000,
        d % 60_000 / 1000,
        d % 1000 / 100
    )
}

/// `1h02m`, `3m05s` or `12.4s`.
fn fmt_dur(ms: u64) -> String {
    if ms >= 3_600_000 {
        format!("{}h{:02}m", ms / 3_600_000, ms % 3_600_000 / 60_000)
    } else if ms >= 60_000 {
        format!("{}m{:02}s", ms / 60_000, ms % 60_000 / 1000)
    } else {
        format!("{}.{}s", ms / 1000, ms % 1000 / 100)
    }
}

fn fmt_latency(ms: Option<i64>) -> String {
    match ms {
        None => "never".into(),
        Some(v) => {
            let (sign, a) = if v < 0 {
                ('-', v.unsigned_abs())
            } else {
                ('+', v as u64)
            };
            format!("{sign}{}.{}s", a / 1000, a % 1000 / 100)
        }
    }
}

fn quoted(note: &Option<String>) -> String {
    note.as_ref().map_or(String::new(), |n| format!(" \"{n}\""))
}

const STATE_ORDER: [AgentState; 6] = [
    AgentState::Starting,
    AgentState::Working,
    AgentState::WaitingForInput,
    AgentState::Idle,
    AgentState::Done,
    AgentState::Failed,
];

struct AgentRow {
    id: u64,
    kind: String,
    pid: u32,
    parent: Option<u64>,
    state: AgentState,
    since: u64,
    closed: bool,
    times: Vec<(AgentState, u64)>,
    attention: Vec<(AttentionKind, u32)>,
}

impl AgentRow {
    fn close_span(&mut self, until: u64) {
        let ms = until.saturating_sub(self.since);
        if let Some(e) = self.times.iter_mut().find(|e| e.0 == self.state) {
            e.1 += ms;
        } else {
            self.times.push((self.state, ms));
        }
        self.since = until;
    }
}

fn agent_rows(r: &Replay) -> Vec<AgentRow> {
    let mut rows: Vec<AgentRow> = Vec::new();
    for o in &r.outputs {
        match &o.rec {
            TraceRecord::Detected {
                agent,
                kind,
                pid,
                parent,
            } => rows.push(AgentRow {
                id: *agent,
                kind: kind.clone(),
                pid: *pid,
                parent: *parent,
                state: AgentState::Starting,
                since: o.t,
                closed: false,
                times: Vec::new(),
                attention: Vec::new(),
            }),
            TraceRecord::State { agent, state, .. } => {
                if let Some(a) = rows.iter_mut().find(|a| a.id == *agent && !a.closed) {
                    a.close_span(o.t);
                    a.state = *state;
                    a.closed = matches!(state, AgentState::Done | AgentState::Failed);
                }
            }
            TraceRecord::Gone { agent } => {
                if let Some(a) = rows.iter_mut().find(|a| a.id == *agent && !a.closed) {
                    a.close_span(o.t);
                    a.closed = true;
                }
            }
            TraceRecord::Attention {
                kind,
                agent: Some(agent),
                ..
            } => {
                if let Some(a) = rows.iter_mut().find(|a| a.id == *agent) {
                    if let Some(e) = a.attention.iter_mut().find(|e| e.0 == *kind) {
                        e.1 += 1;
                    } else {
                        a.attention.push((*kind, 1));
                    }
                }
            }
            _ => {}
        }
    }
    for a in rows.iter_mut().filter(|a| !a.closed) {
        a.close_span(r.end_ms);
    }
    rows
}

fn input_counts(trace: &[TraceLine]) -> String {
    let (mut procs, mut chunks, mut bytes, mut bells, mut notifs) = (0, 0, 0usize, 0, 0);
    let (mut inputs, mut ticks, mut tails, mut metrics) = (0, 0, 0, 0);
    let mut titles = Vec::new();
    for l in trace {
        match &l.rec {
            TraceRecord::ProcTree { .. } => procs += 1,
            TraceRecord::Output { bytes: b } => {
                chunks += 1;
                bytes += b;
            }
            TraceRecord::Signal { signal } => match signal {
                Signal::Bell => bells += 1,
                Signal::Notify { .. } => notifs += 1,
                Signal::Title(t) => titles.push(t.as_str()),
            },
            TraceRecord::Input => inputs += 1,
            TraceRecord::Tick => ticks += 1,
            TraceRecord::Tail { .. } => tails += 1,
            TraceRecord::Metrics { .. } => metrics += 1,
            _ => {}
        }
    }
    let distinct = titles.iter().collect::<BTreeSet<_>>().len();
    format!(
        "inputs: proc trees {procs}, output chunks {chunks} ({bytes} bytes), bells {bells}, \
         notifications {notifs}, titles {} ({distinct} distinct), inputs {inputs}, ticks {ticks}, \
         tails {tails}, metrics samples {metrics}",
        titles.len()
    )
}

fn truncate_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Plain-text report: summary, inputs, agents, timeline, score and recorded-vs-replayed check.
/// `verbose` adds the trace's signals and input to the timeline.
pub fn report(trace: &[TraceLine], r: &Replay, verbose: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    out.push(format!(
        "session {} · {} · host {} · {} · text tails: {}",
        r.session,
        r.os,
        r.host,
        fmt_dur(r.end_ms.saturating_sub(r.start_ms)),
        if r.text { "yes" } else { "no" }
    ));
    let c = &r.config;
    out.push(format!(
        "config: quiet_window_ms={} idle_window_ms={} busy_cpu_percent={} exit_grace_ms={} \
         hint_grace_ms={}",
        c.quiet_window_ms, c.idle_window_ms, c.busy_cpu_percent, c.exit_grace_ms, c.hint_grace_ms
    ));
    let kinds: Vec<&str> = r.templates.iter().map(|t| t.kind.as_str()).collect();
    out.push(format!("templates: {}", kinds.join(", ")));
    if !r.same_as_recorded {
        out.push("(differs from the recorded header)".into());
    }
    out.push(String::new());
    out.push(input_counts(trace));

    out.push(String::new());
    out.push("agents:".into());
    let rows = agent_rows(r);
    if rows.is_empty() {
        out.push("  (none detected)".into());
    }
    for a in &rows {
        let mut line = format!("  #{} {} pid {}", a.id, a.kind, a.pid);
        if let Some(p) = a.parent {
            line.push_str(&format!(" parent #{p}"));
        }
        let times: Vec<String> = STATE_ORDER
            .iter()
            .filter_map(|s| a.times.iter().find(|e| e.0 == *s && e.1 > 0))
            .map(|e| format!("{:?} {}", e.0, fmt_dur(e.1)))
            .collect();
        line.push_str(&format!(" | {}", times.join(", ")));
        if !a.attention.is_empty() {
            let att: Vec<String> = a
                .attention
                .iter()
                .map(|(k, n)| format!("{k:?} x{n}"))
                .collect();
            line.push_str(&format!(" | attention: {}", att.join(", ")));
        }
        out.push(line);
    }

    out.push(String::new());
    out.push("timeline:".into());
    // (t, rank, text): inputs, then the outputs they produced, then marks.
    let mut entries: Vec<(u64, u8, String)> = Vec::new();
    if verbose {
        for l in trace {
            let text = match &l.rec {
                TraceRecord::Signal { signal } => match signal {
                    Signal::Bell => "bell".to_string(),
                    Signal::Notify { body, .. } => format!("notify: {body}"),
                    Signal::Title(t) => format!("title: {}", truncate_chars(t, 60)),
                },
                TraceRecord::Input => "input".to_string(),
                _ => continue,
            };
            entries.push((l.t, 0, text));
        }
    }
    let mut states: BTreeMap<u64, AgentState> = BTreeMap::new();
    for o in &r.outputs {
        let text = match &o.rec {
            TraceRecord::Detected {
                agent,
                kind,
                pid,
                parent,
            } => {
                states.insert(*agent, AgentState::Starting);
                let p = parent.map_or(String::new(), |p| format!(" parent #{p}"));
                format!("Detected #{agent} {kind} pid {pid}{p}")
            }
            TraceRecord::State {
                agent,
                state,
                confidence,
            } => {
                let old = states
                    .insert(*agent, *state)
                    .unwrap_or(AgentState::Starting);
                format!("State #{agent} {old:?} -> {state:?} ({confidence:?})")
            }
            TraceRecord::Gone { agent } => format!("Gone #{agent}"),
            TraceRecord::Attention {
                id,
                kind,
                agent,
                text,
            } => {
                let a = agent.map_or(String::new(), |a| format!(" agent #{a}"));
                format!("Attention !{id} {kind:?}{a} \"{text}\"")
            }
            TraceRecord::Resolved { id } => format!("Resolved !{id}"),
            _ => continue,
        };
        entries.push((o.t, 1, text));
    }
    for m in &r.marks {
        if let TraceRecord::Mark { label, note } = &m.rec {
            entries.push((
                m.t,
                2,
                format!("MARK {}{}", label_name(*label), quoted(note)),
            ));
        }
    }
    entries.sort_by_key(|e| (e.0, e.1));
    for (t, _, text) in entries {
        out.push(format!("  {} {text}", fmt_rel(t, r.start_ms)));
    }

    if let Some(sc) = score(r) {
        out.push(String::new());
        out.push("score:".into());
        let pct = if sc.scored_ms == 0 {
            0.0
        } else {
            sc.agree_ms as f64 * 100.0 / sc.scored_ms as f64
        };
        out.push(format!(
            "  agreement {pct:.1}% of {}",
            fmt_dur(sc.scored_ms)
        ));
        for (truth, pred, ms) in &sc.confusion {
            out.push(format!(
                "  truth={} predicted={} {}",
                label_name(*truth),
                pred.map_or("none", label_name),
                fmt_dur(*ms)
            ));
        }
        for tr in &sc.transitions {
            out.push(format!(
                "  {} {} latency {}{}",
                fmt_rel(tr.t, r.start_ms),
                label_name(tr.label),
                fmt_latency(tr.latency_ms),
                quoted(&tr.note)
            ));
        }
    }

    if r.same_as_recorded {
        out.push(String::new());
        out.push("recorded vs replayed:".into());
        let diffs = compare(trace, &r.outputs);
        if diffs.is_empty() {
            out.push("  identical".into());
        } else {
            out.extend(diffs.into_iter().map(|d| format!("  {d}")));
        }
    }
    out.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use menel_ipc::msg::Confidence;

    use super::*;
    use crate::{Proc, builtin_templates};

    const S: u64 = 1;

    fn line(t: u64, rec: TraceRecord) -> TraceLine {
        TraceLine { t, s: S, rec }
    }

    fn header_rec(config: DetectorConfig) -> TraceRecord {
        TraceRecord::Header {
            version: TRACE_VERSION,
            host: "0.1.0".into(),
            os: "linux".into(),
            text: false,
            config,
            templates: builtin_templates(),
            next_agent: 1,
            next_attention: 1,
        }
    }

    fn header() -> TraceLine {
        line(0, header_rec(DetectorConfig::default()))
    }

    fn proc(pid: u32, ppid: u32, name: &str, start: u64) -> Proc {
        Proc {
            pid,
            ppid,
            name: name.into(),
            argv: Some(vec![name.into()]),
            start_time: start,
        }
    }

    fn claude_tree() -> TraceRecord {
        TraceRecord::ProcTree {
            procs: vec![proc(10, 1, "bash", 1), proc(20, 10, "claude", 5)],
        }
    }

    fn mark(t: u64, s: u64, label: MarkLabel, note: Option<&str>) -> TraceLine {
        TraceLine {
            t,
            s,
            rec: TraceRecord::Mark {
                label,
                note: note.map(Into::into),
            },
        }
    }

    /// Inputs of a claude session: output, bell, output, ticks, optionally typing at 5000.
    fn claude_inputs(typing: bool) -> Vec<(u64, TraceRecord)> {
        let mut v = vec![
            (1000, claude_tree()),
            (1100, TraceRecord::Output { bytes: 100 }),
            (
                1200,
                TraceRecord::Signal {
                    signal: Signal::Bell,
                },
            ),
            (1300, TraceRecord::Output { bytes: 40 }),
            (2000, TraceRecord::Tick),
            (3000, TraceRecord::Tick),
            (4000, TraceRecord::Tick),
        ];
        if typing {
            v.push((5000, TraceRecord::Input));
        } else {
            v.push((12_000, TraceRecord::Tick));
        }
        v
    }

    fn plain(inputs: Vec<(u64, TraceRecord)>) -> Vec<TraceLine> {
        std::iter::once(header())
            .chain(inputs.into_iter().map(|(t, r)| line(t, r)))
            .collect()
    }

    /// What the host writes: each input followed by the outputs a live detector produced.
    fn recorded(inputs: Vec<(u64, TraceRecord)>) -> Vec<TraceLine> {
        let mut det = Detector::new(builtin_templates(), DetectorConfig::default());
        let sid = SessionId(S);
        let mut v = vec![header()];
        for (t, rec) in inputs {
            let events = match &rec {
                TraceRecord::ProcTree { procs } => det.on_proc_tree(sid, procs, t),
                TraceRecord::Output { bytes } => det.on_output(sid, *bytes, t),
                TraceRecord::Signal { signal } => det.on_signal(sid, signal.clone(), t),
                TraceRecord::Input => det.on_input(sid, t),
                TraceRecord::Tick => det.tick(t),
                other => unreachable!("{other:?}"),
            };
            v.push(line(t, rec));
            v.extend(events.iter().map(|e| line(t, TraceRecord::from_event(e))));
        }
        v
    }

    fn states_of(r: &Replay) -> Vec<(u64, AgentState)> {
        r.outputs
            .iter()
            .filter_map(|o| match &o.rec {
                TraceRecord::State { state, .. } => Some((o.t, *state)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn invalid_traces_are_errors() {
        let opts = ReplayOptions::default();
        let err = replay(&[], &[], &opts).unwrap_err();
        assert_eq!(err, "trace does not start with a header");
        let err = replay(&[line(0, TraceRecord::Tick)], &[], &opts).unwrap_err();
        assert_eq!(err, "trace does not start with a header");

        let mut h = header();
        if let TraceRecord::Header { version, .. } = &mut h.rec {
            *version = 9;
        }
        let err = replay(&[h], &[], &opts).unwrap_err();
        assert!(
            err.contains('9') && err.contains(&TRACE_VERSION.to_string()),
            "{err}"
        );

        let mut t = plain(vec![(1, TraceRecord::Tick), (2, TraceRecord::Tick)]);
        t[2].s = 7;
        let err = replay(&t, &[], &opts).unwrap_err();
        assert!(err.contains("index 2") && err.contains('7'), "{err}");
    }

    #[test]
    fn claude_bell_then_quiet_waits_and_typing_resolves() {
        let t = plain(claude_inputs(true));
        let r = replay(&t, &[], &ReplayOptions::default()).unwrap();
        assert_eq!(r.start_ms, 0);
        assert_eq!(r.end_ms, 5000);
        assert_eq!(
            states_of(&r),
            vec![
                (1100, AgentState::Working),
                (4000, AgentState::WaitingForInput),
                (5000, AgentState::Working),
            ]
        );
        let kinds: Vec<_> = r
            .outputs
            .iter()
            .filter(|o| matches!(o.rec, TraceRecord::Attention { .. }))
            .collect();
        assert_eq!(kinds.len(), 1);
        assert!(matches!(
            r.outputs.last().map(|o| &o.rec),
            Some(TraceRecord::Resolved { .. })
        ));
        assert!(r.outputs.iter().all(|o| o.s == S));
    }

    #[test]
    fn replay_of_a_recorded_trace_is_identical_and_tampering_is_reported() {
        let mut t = recorded(claude_inputs(true));
        assert!(t.iter().any(|l| l.rec.is_output()));
        let r = replay(&t, &[], &ReplayOptions::default()).unwrap();
        assert!(r.same_as_recorded);
        assert!(compare(&t, &r.outputs).is_empty());

        let i = t
            .iter()
            .position(|l| matches!(l.rec, TraceRecord::State { .. }))
            .unwrap();
        t[i].rec = TraceRecord::State {
            agent: 1,
            state: AgentState::Idle,
            confidence: Confidence::Low,
        };
        let diffs = compare(&t, &r.outputs);
        assert_eq!(diffs.len(), 1, "{diffs:?}");
        assert!(diffs[0].starts_with("output #1"), "{diffs:?}");

        // Dropping a replayed output adds a length line.
        let diffs = compare(&t, &r.outputs[..r.outputs.len() - 1]);
        assert!(diffs.last().unwrap().contains("outputs"), "{diffs:?}");
    }

    #[test]
    fn compare_caps_differences() {
        let rec = |a: u64| TraceLine {
            t: 1,
            s: S,
            rec: TraceRecord::Gone { agent: a },
        };
        let a: Vec<_> = (0..30).map(rec).collect();
        let b: Vec<_> = (100..130).map(rec).collect();
        assert_eq!(compare(&a, &b).len(), 20);
    }

    #[test]
    fn other_config_delays_waiting() {
        let t = plain(claude_inputs(false));
        let base = replay(&t, &[], &ReplayOptions::default()).unwrap();
        assert!(base.same_as_recorded);
        assert!(states_of(&base).contains(&(4000, AgentState::WaitingForInput)));

        let config = DetectorConfig {
            quiet_window_ms: 10_000,
            ..DetectorConfig::default()
        };
        let slow = replay(
            &t,
            &[],
            &ReplayOptions {
                config: Some(config),
                ..ReplayOptions::default()
            },
        )
        .unwrap();
        assert!(!slow.same_as_recorded);
        assert_eq!(slow.config.quiet_window_ms, 10_000);
        assert!(states_of(&slow).contains(&(12_000, AgentState::WaitingForInput)));

        // Same value passed explicitly is still "the recorded config".
        let same = ReplayOptions {
            config: Some(DetectorConfig::default()),
            templates: Some(builtin_templates()),
        };
        assert!(replay(&t, &[], &same).unwrap().same_as_recorded);
    }

    #[test]
    fn apply_setting_covers_every_key_and_error() {
        let mut c = DetectorConfig::default();
        for (a, check) in [
            ("quiet_window_ms=11", 0),
            ("idle_window_ms=12", 1),
            ("exit_grace_ms=13", 2),
            ("hint_grace_ms=14", 3),
        ] {
            apply_setting(&mut c, a).unwrap();
            let got = [
                c.quiet_window_ms,
                c.idle_window_ms,
                c.exit_grace_ms,
                c.hint_grace_ms,
            ];
            assert_eq!(got[check], 11 + check as u64);
        }
        apply_setting(&mut c, " busy_cpu_percent = 7.5 ").unwrap();
        assert_eq!(c.busy_cpu_percent, 7.5);

        let before = c.clone();
        let err = apply_setting(&mut c, "nope=1").unwrap_err();
        assert!(err.contains("nope"), "{err}");
        let err = apply_setting(&mut c, "quiet_window_ms").unwrap_err();
        assert!(err.contains("quiet_window_ms"), "{err}");
        for bad in [
            "quiet_window_ms=abc",
            "quiet_window_ms=-1",
            "hint_grace_ms=1.5",
            "busy_cpu_percent=-1",
            "busy_cpu_percent=NaN",
            "busy_cpu_percent=inf",
            "busy_cpu_percent=x",
        ] {
            let err = apply_setting(&mut c, bad).unwrap_err();
            assert!(err.contains(bad.split('=').next().unwrap()), "{bad}: {err}");
        }
        assert_eq!(c, before);
    }

    fn out_line(t: u64, rec: TraceRecord) -> TraceLine {
        line(t, rec)
    }

    #[test]
    fn score_is_exact_on_known_timings() {
        let outputs = vec![
            out_line(
                1000,
                TraceRecord::Detected {
                    agent: 1,
                    kind: "claude".into(),
                    pid: 20,
                    parent: None,
                },
            ),
            // A subagent never counts.
            out_line(
                1500,
                TraceRecord::Detected {
                    agent: 2,
                    kind: "claude".into(),
                    pid: 21,
                    parent: Some(1),
                },
            ),
            out_line(
                1600,
                TraceRecord::State {
                    agent: 2,
                    state: AgentState::Idle,
                    confidence: Confidence::Low,
                },
            ),
            out_line(
                5000,
                TraceRecord::State {
                    agent: 1,
                    state: AgentState::WaitingForInput,
                    confidence: Confidence::High,
                },
            ),
            out_line(
                9500,
                TraceRecord::State {
                    agent: 1,
                    state: AgentState::Working,
                    confidence: Confidence::Low,
                },
            ),
        ];
        let marks = vec![
            mark(2000, S, MarkLabel::Working, Some("start")),
            mark(4000, S, MarkLabel::Waiting, None),
            mark(9000, S, MarkLabel::Working, None),
            mark(11_000, S, MarkLabel::Idle, Some("late")),
            mark(3000, 2, MarkLabel::Failed, None),
        ];
        let trace = vec![header(), line(12_000, TraceRecord::Tick)];
        let r = replay(&trace, &marks, &ReplayOptions::default()).unwrap();
        assert_eq!(r.marks.len(), 4, "other session's mark is ignored");
        let r = Replay {
            outputs: outputs.clone(),
            ..r
        };

        let sc = score(&r).unwrap();
        assert_eq!(sc.scored_ms, 10_000);
        assert_eq!(sc.agree_ms, 7500);
        assert_eq!(
            sc.confusion,
            vec![
                (MarkLabel::Waiting, Some(MarkLabel::Working), 1000),
                (MarkLabel::Idle, Some(MarkLabel::Working), 1000),
                (MarkLabel::Working, Some(MarkLabel::Waiting), 500),
            ]
        );
        let lat: Vec<_> = sc.transitions.iter().map(|t| t.latency_ms).collect();
        // Already working since 1000 (first mark: unbounded), waiting 1 s late, working 0.5 s
        // late, idle never.
        assert_eq!(lat, vec![Some(-1000), Some(1000), Some(500), None]);
        assert_eq!(sc.transitions[0].note.as_deref(), Some("start"));
        assert_eq!(sc.transitions[3].label, MarkLabel::Idle);

        // Matching since before the previous mark is bounded by that mark; switching exactly at
        // the mark is 0.
        let marks2 = vec![
            mark(2000, S, MarkLabel::Working, None),
            mark(3000, S, MarkLabel::Working, None),
            mark(5000, S, MarkLabel::Waiting, None),
        ];
        let r2 = Replay {
            marks: marks2,
            ..r.clone()
        };
        let lat: Vec<_> = score(&r2)
            .unwrap()
            .transitions
            .iter()
            .map(|t| t.latency_ms)
            .collect();
        assert_eq!(lat, vec![Some(-1000), Some(-1000), Some(0)]);

        // No marks: no score. No agent at all: everything is "none".
        let none = Replay {
            marks: vec![],
            ..r.clone()
        };
        assert!(score(&none).is_none());
        let bare = Replay {
            outputs: vec![],
            marks: vec![mark(0, S, MarkLabel::Working, None)],
            ..r
        };
        let sc = score(&bare).unwrap();
        assert_eq!(sc.agree_ms, 0);
        assert_eq!(sc.confusion, vec![(MarkLabel::Working, None, 12_000)]);
        assert_eq!(sc.transitions[0].latency_ms, None);
    }

    #[test]
    fn report_has_every_section() {
        let t = recorded(claude_inputs(true));
        let marks = vec![
            mark(2000, S, MarkLabel::Working, None),
            mark(4500, S, MarkLabel::Waiting, Some("asked a question")),
            mark(9, 99, MarkLabel::Done, None),
        ];
        let r = replay(&t, &marks, &ReplayOptions::default()).unwrap();
        let text = report(&t, &r, false);
        for needle in [
            "session 1 ",
            "text tails: no",
            "config: quiet_window_ms=2500",
            "templates: ",
            "inputs: proc trees 1",
            "agents:",
            "#1 claude pid 20",
            "timeline:",
            "State #1 Working -> WaitingForInput (High)",
            "MARK waiting \"asked a question\"",
            "score:",
            "agreement",
            "truth=",
            "latency",
            "recorded vs replayed:",
            "identical",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in\n{text}");
        }
        assert!(!text.contains("(differs"));
        assert!(!text.contains(" bell\n"));
        assert!(report(&t, &r, true).contains(" bell\n"));

        let other = replay(
            &t,
            &[],
            &ReplayOptions {
                config: Some(DetectorConfig {
                    quiet_window_ms: 1,
                    ..DetectorConfig::default()
                }),
                ..ReplayOptions::default()
            },
        )
        .unwrap();
        let text = report(&t, &other, false);
        assert!(text.contains("(differs from the recorded header)"));
        assert!(!text.contains("recorded vs replayed:"));
        assert!(!text.contains("score:"));
    }

    #[test]
    fn formats() {
        assert_eq!(fmt_rel(1000 + 75 * 60_000 + 2300, 1000), "+75:02.3");
        assert_eq!(fmt_rel(5, 10), "-00:00.0");
        assert_eq!(fmt_dur(12_400), "12.4s");
        assert_eq!(fmt_dur(185_000), "3m05s");
        assert_eq!(fmt_dur(3_720_000), "1h02m");
        assert_eq!(fmt_latency(Some(-1500)), "-1.5s");
        assert_eq!(fmt_latency(Some(0)), "+0.0s");
        assert_eq!(fmt_latency(None), "never");
    }

    #[test]
    fn killed_exit_without_code_fails_the_leader() {
        let tree = TraceRecord::ProcTree {
            procs: vec![proc(20, 1, "claude", 5)],
        };
        let exit = |killed| {
            plain(vec![
                (1000, tree.clone()),
                (2000, TraceRecord::Exit { code: None, killed }),
            ])
        };
        let r = replay(&exit(true), &[], &ReplayOptions::default()).unwrap();
        assert_eq!(states_of(&r), vec![(2000, AgentState::Failed)]);
        assert!(
            r.outputs
                .iter()
                .any(|o| matches!(o.rec, TraceRecord::Gone { .. }))
        );
        let r = replay(&exit(false), &[], &ReplayOptions::default()).unwrap();
        assert_eq!(states_of(&r), vec![(2000, AgentState::Done)]);
    }
}
