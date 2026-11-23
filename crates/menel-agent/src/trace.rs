//! Agent detection traces: what the detector saw and concluded, one JSON object per line.
//!
//! `menel-host` writes a trace per session when [`TRACE_ENV`] names a directory, and
//! [`crate::replay`] feeds a trace back into a [`crate::Detector`] with other templates or
//! windows. Traces are how detection is calibrated against real agents: the owner runs a
//! scenario, labels what was really happening with marks, and the replay scores the detector.
//!
//! # Format (version [`TRACE_VERSION`])
//!
//! Every line is a [`TraceLine`]: `t` (the `now_ms` the detector got, milliseconds since the Unix
//! epoch, host clock), `s` (session id) and the [`TraceRecord`] fields, tagged by `ev`:
//!
//! ```text
//! {"t":1764000000000,"s":3,"ev":"header","version":1,"host":"0.1.0","os":"windows",...}
//! {"t":1764000000950,"s":3,"ev":"proc_tree","procs":[{"pid":10,"ppid":1,"name":"claude.exe",...}]}
//! {"t":1764000001002,"s":3,"ev":"output","bytes":412}
//! {"t":1764000001002,"s":3,"ev":"signal","signal":{"title":"✳ Claude Code"}}
//! {"t":1764000001500,"s":3,"ev":"tick"}
//! {"t":1764000004100,"s":3,"ev":"state","agent":7,"state":"WaitingForInput","confidence":"Medium"}
//! ```
//!
//! Rules the writer follows, so a replay with the header's templates and config reproduces the
//! recorded outputs:
//!
//! - A session's file is created at its first process-tree observation, and its first line is a
//!   [`TraceRecord::Header`]. Calls before that are no-ops for the detector and are not written.
//! - Inputs are written in the order the detector received them, each immediately followed by
//!   the outputs that call produced, all with the same `t`. A tick's outputs go to the file of
//!   the session each event belongs to.
//! - `proc_tree` is written only when the observed tree differs from the last one written for
//!   that session (the detector is idempotent for an unchanged tree).
//! - `output`, `tail`, `input`, `tick` and `metrics` are written only while the detector tracks
//!   an agent in the session (checked before the call): without one they change nothing.
//!   `signal`, `proc_tree` and `exit` are always written, since a title updates detector state.
//! - `tail` exists only when the header says `text: true`. It is throttled, so a replay with
//!   prompt hints is approximate (see [`TraceRecord::Tail`]).
//! - `metrics` and `mark` are not detector inputs; a replay uses them for reports and scoring.
//!
//! Marks live in a separate file, [`MARKS_FILE`], in the same directory (one per directory,
//! every session), written by `menel-cli agents mark`.

use menel_ipc::msg::{AgentState, AttentionKind, Confidence, SessionId};
use serde::{Deserialize, Serialize};

use crate::{AgentTemplate, DetectorConfig, Proc, Signal};

/// Version written in [`TraceRecord::Header`]; bumped on incompatible format changes.
pub const TRACE_VERSION: u32 = 1;

/// Environment variable of `menel-host`: directory to write agent traces into. Unset or blank
/// disables tracing.
pub const TRACE_ENV: &str = "MENEL_AGENT_TRACE";

/// Environment variable of `menel-host`: `1` or `true` also records the visible-text tail of each
/// session ([`TraceRecord::Tail`]). Off by default: the tail is what the agent shows on screen.
pub const TRACE_TEXT_ENV: &str = "MENEL_AGENT_TRACE_TEXT";

/// File of the trace directory that holds the marks of every session.
pub const MARKS_FILE: &str = "marks.jsonl";

/// Minimum time between two recorded [`TraceRecord::Tail`]s of one session.
pub const TAIL_MIN_INTERVAL_MS: u64 = 250;

/// File name of a session's trace: `s<session>-<started_ms>.jsonl`, where `started_ms` is when
/// the file was created (a host restart starts a new file for the same session).
pub fn trace_file_name(session: SessionId, started_ms: u64) -> String {
    format!("s{}-{started_ms}.jsonl", session.0)
}

/// One line of a trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceLine {
    /// Milliseconds since the Unix epoch (host clock): the `now_ms` the detector got.
    pub t: u64,
    /// Session id.
    pub s: u64,
    /// What happened.
    #[serde(flatten)]
    pub rec: TraceRecord,
}

impl TraceLine {
    /// The line as compact JSON, without the trailing newline.
    pub fn to_json(&self) -> String {
        // Serializing plain data with string keys cannot fail.
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Human label of what an agent was really doing, for scoring a replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkLabel {
    /// Producing output or thinking (`Starting` and `Working` count as this).
    Working,
    /// Waiting for the user: a question, a permission prompt, or its turn is over.
    Waiting,
    /// Running but nobody needs to act.
    Idle,
    /// Exited successfully.
    Done,
    /// Exited with an error.
    Failed,
}

impl MarkLabel {
    /// Label matching a detector state.
    pub fn of_state(state: AgentState) -> Self {
        match state {
            AgentState::Starting | AgentState::Working => Self::Working,
            AgentState::WaitingForInput => Self::Waiting,
            AgentState::Idle => Self::Idle,
            AgentState::Done => Self::Done,
            AgentState::Failed => Self::Failed,
        }
    }
}

/// What a [`TraceLine`] records.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum TraceRecord {
    // ----- context -------------------------------------------------------------------------
    /// First line of every file.
    Header {
        /// [`TRACE_VERSION`].
        version: u32,
        /// Version of `menel-host`.
        host: String,
        /// `std::env::consts::OS` of the host.
        os: String,
        /// Whether `tail` records are written.
        text: bool,
        /// Detector windows in effect.
        config: DetectorConfig,
        /// Templates in effect (built-in plus extras, merged), in priority order.
        templates: Vec<AgentTemplate>,
        /// Ids the detector would allocate next when the file was created, so a replay
        /// allocates the same ids.
        next_agent: u64,
        /// See `next_agent`.
        next_attention: u64,
    },

    // ----- detector inputs -----------------------------------------------------------------
    /// `Detector::on_proc_tree`, written only when the tree changed.
    ProcTree {
        /// The tree, leader first.
        procs: Vec<Proc>,
    },
    /// `Detector::on_output` with this many bytes.
    Output {
        /// Byte count of the chunk.
        bytes: usize,
    },
    /// `Detector::on_output_tail` with this text (only with `text: true`).
    ///
    /// The host feeds the detector a tail per output chunk, but writes one at most every
    /// [`TAIL_MIN_INTERVAL_MS`] per session, plus the latest unwritten one at the next tick.
    Tail {
        /// Visible text, escapes stripped, at most 256 characters.
        text: String,
    },
    /// `Detector::on_signal`. Notifications raised by `menel-cli notify` arrive here too.
    Signal {
        /// The signal.
        signal: Signal,
    },
    /// `Detector::on_input`.
    Input,
    /// `Detector::tick`.
    Tick,
    /// The session's leader exited. The detector received `code`, or `code.or(Some(-1))` when
    /// `killed`.
    Exit {
        /// Exit code, when the platform gave one.
        code: Option<i32>,
        /// The session was killed on request.
        killed: bool,
    },

    // ----- not detector inputs ---------------------------------------------------------------
    /// A session metrics sample (whole process tree).
    Metrics {
        /// Accumulated CPU time in milliseconds.
        cpu_ms: u64,
        /// Resident memory in bytes.
        rss_bytes: u64,
        /// Number of processes.
        procs: u32,
    },
    /// What the user says the session's top-level agent was really doing from `t` on.
    Mark {
        /// The label.
        label: MarkLabel,
        /// Free text, for example the scenario step.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },

    // ----- detector outputs ------------------------------------------------------------------
    /// `DetectorEvent::AgentDetected`.
    Detected {
        /// Agent id.
        agent: u64,
        /// Template kind.
        kind: String,
        /// Process id.
        pid: u32,
        /// Parent agent, for subagents.
        parent: Option<u64>,
    },
    /// `DetectorEvent::AgentState`.
    State {
        /// Agent id.
        agent: u64,
        /// New state.
        state: AgentState,
        /// Confidence in it.
        confidence: Confidence,
    },
    /// `DetectorEvent::AgentGone`.
    Gone {
        /// Agent id.
        agent: u64,
    },
    /// `DetectorEvent::Attention`.
    Attention {
        /// Attention id.
        id: u64,
        /// Why.
        kind: AttentionKind,
        /// Agent concerned.
        agent: Option<u64>,
        /// Text shown to the user.
        text: String,
    },
    /// `DetectorEvent::AttentionResolved`.
    Resolved {
        /// Attention id.
        id: u64,
    },
}

impl TraceRecord {
    /// Whether this record is a detector output (written by the detector, not fed to it).
    pub fn is_output(&self) -> bool {
        matches!(
            self,
            Self::Detected { .. }
                | Self::State { .. }
                | Self::Gone { .. }
                | Self::Attention { .. }
                | Self::Resolved { .. }
        )
    }

    /// The trace record of a detector event.
    pub fn from_event(event: &crate::DetectorEvent) -> Self {
        use crate::DetectorEvent as E;
        match event {
            E::AgentDetected(i) => Self::Detected {
                agent: i.id.0,
                kind: i.kind.0.clone(),
                pid: i.pid,
                parent: i.parent.map(|p| p.0),
            },
            E::AgentState {
                agent,
                state,
                confidence,
            } => Self::State {
                agent: agent.0,
                state: *state,
                confidence: *confidence,
            },
            E::AgentGone { agent } => Self::Gone { agent: agent.0 },
            E::Attention(a) => Self::Attention {
                id: a.id.0,
                kind: a.kind,
                agent: a.agent.map(|x| x.0),
                text: a.text.clone(),
            },
            E::AttentionResolved(id) => Self::Resolved { id: id.0 },
        }
    }
}

/// Parses JSON Lines into trace lines. Blank lines are skipped; the error names the line number.
pub fn parse_trace(text: &str) -> Result<Vec<TraceLine>, String> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| serde_json::from_str(l).map_err(|e| format!("trace line {}: {e}", i + 1)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin_templates;

    fn line(rec: TraceRecord) -> TraceLine {
        TraceLine { t: 1000, s: 3, rec }
    }

    #[test]
    fn every_record_round_trips_through_one_json_line() {
        let recs = vec![
            TraceRecord::Header {
                version: TRACE_VERSION,
                host: "0.1.0".into(),
                os: "windows".into(),
                text: false,
                config: DetectorConfig::default(),
                templates: builtin_templates(),
                next_agent: 4,
                next_attention: 9,
            },
            TraceRecord::ProcTree {
                procs: vec![Proc {
                    pid: 10,
                    ppid: 1,
                    name: "claude.exe".into(),
                    argv: Some(vec!["claude.exe".into()]),
                    start_time: 7,
                }],
            },
            TraceRecord::Output { bytes: 412 },
            TraceRecord::Tail {
                text: "Do you want to proceed?".into(),
            },
            TraceRecord::Signal {
                signal: Signal::Bell,
            },
            TraceRecord::Signal {
                signal: Signal::Title("✳ Claude Code".into()),
            },
            TraceRecord::Signal {
                signal: Signal::Notify {
                    title: None,
                    body: "your turn".into(),
                },
            },
            TraceRecord::Input,
            TraceRecord::Tick,
            TraceRecord::Exit {
                code: None,
                killed: true,
            },
            TraceRecord::Metrics {
                cpu_ms: 1,
                rss_bytes: 2,
                procs: 3,
            },
            TraceRecord::Mark {
                label: MarkLabel::Waiting,
                note: None,
            },
            TraceRecord::Detected {
                agent: 4,
                kind: "claude".into(),
                pid: 10,
                parent: None,
            },
            TraceRecord::State {
                agent: 4,
                state: AgentState::WaitingForInput,
                confidence: Confidence::Medium,
            },
            TraceRecord::Gone { agent: 4 },
            TraceRecord::Attention {
                id: 9,
                kind: AttentionKind::WaitingForInput,
                agent: Some(4),
                text: "claude is waiting for input".into(),
            },
            TraceRecord::Resolved { id: 9 },
        ];
        let lines: Vec<TraceLine> = recs.into_iter().map(line).collect();
        let text: String = lines.iter().map(|l| l.to_json() + "\n").collect();
        assert!(!text.lines().any(|l| l.contains('\n')));
        assert_eq!(parse_trace(&text).unwrap(), lines);
    }

    #[test]
    fn line_shape_is_flat_and_tagged() {
        assert_eq!(
            line(TraceRecord::Input).to_json(),
            r#"{"t":1000,"s":3,"ev":"input"}"#
        );
        assert_eq!(
            line(TraceRecord::Signal {
                signal: Signal::Bell
            })
            .to_json(),
            r#"{"t":1000,"s":3,"ev":"signal","signal":"bell"}"#
        );
        let mark = r#"{"t":5,"s":2,"ev":"mark","label":"waiting"}"#;
        assert_eq!(
            parse_trace(mark).unwrap()[0].rec,
            TraceRecord::Mark {
                label: MarkLabel::Waiting,
                note: None
            }
        );
    }

    #[test]
    fn config_fields_default_when_missing() {
        let c: DetectorConfig = serde_json::from_str(r#"{"quiet_window_ms":4000}"#).unwrap();
        assert_eq!(c.quiet_window_ms, 4000);
        assert_eq!(c.idle_window_ms, DetectorConfig::default().idle_window_ms);
    }

    #[test]
    fn parse_errors_name_the_line() {
        let err = parse_trace("{\"t\":1,\"s\":1,\"ev\":\"input\"}\n\nnot json").unwrap_err();
        assert!(err.starts_with("trace line 3:"), "{err}");
    }

    #[test]
    fn file_name() {
        assert_eq!(trace_file_name(SessionId(3), 42), "s3-42.jsonl");
    }
}
