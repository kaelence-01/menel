//! `agents mark` and `agents replay`: labelling a live session and replaying a recorded trace
//! offline (see `docs/guide/calibration.md`). Neither command talks to a host.
//!
//! The helpers take environment values as parameters so tests never touch the process
//! environment; only the thin `cmd_*` entry points read it.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use menel_agent::replay::{ReplayOptions, apply_setting, replay, report};
use menel_agent::trace::{MARKS_FILE, MarkLabel, TRACE_ENV, TraceLine, TraceRecord, parse_trace};
use menel_agent::{SESSION_ENV, parse_templates};
use menel_ipc::msg::SessionId;

use crate::client::CliError;
use crate::commands::{Io, now_ms, parse, parse_multi, put, session_id};

/// Labels accepted by `agents mark`.
const LABELS: &str = "working, waiting, idle, done, failed";

/// Parses a mark label.
pub(crate) fn parse_label(s: &str) -> Result<MarkLabel, CliError> {
    Ok(match s {
        "working" => MarkLabel::Working,
        "waiting" => MarkLabel::Waiting,
        "idle" => MarkLabel::Idle,
        "done" => MarkLabel::Done,
        "failed" => MarkLabel::Failed,
        _ => {
            return Err(CliError::usage(format!(
                "unknown label `{s}` (labels: {LABELS})"
            )));
        }
    })
}

fn label_str(l: MarkLabel) -> &'static str {
    match l {
        MarkLabel::Working => "working",
        MarkLabel::Waiting => "waiting",
        MarkLabel::Idle => "idle",
        MarkLabel::Done => "done",
        MarkLabel::Failed => "failed",
    }
}

/// The session to act on: `--session` first, else the value of `MENEL_SESSION_ID`. `None` when
/// neither is given; a value that is not a number is a usage error (an env value names the
/// variable).
pub(crate) fn session_from(
    opt: Option<&str>,
    env: Option<&str>,
) -> Result<Option<SessionId>, CliError> {
    if let Some(s) = opt {
        return session_id(s).map(Some);
    }
    match env.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) => v
            .parse::<u64>()
            .map(|n| Some(SessionId(n)))
            .map_err(|_| CliError::usage(format!("{SESSION_ENV}=`{v}` is not a valid session id"))),
    }
}

/// The real `MENEL_SESSION_ID` value, if set.
pub(crate) fn env_session() -> Option<String> {
    std::env::var(SESSION_ENV).ok()
}

/// `agents mark LABEL [--session ID] [--note TEXT]`.
pub(crate) fn cmd_mark(args: &[String], io: &mut Io) -> Result<(), CliError> {
    let trace_dir = std::env::var(TRACE_ENV).ok();
    let out = mark(
        args,
        env_session().as_deref(),
        trace_dir.as_deref(),
        now_ms(),
    )?;
    put(io.out, &out)
}

/// Appends one mark to `<trace dir>/marks.jsonl` and returns the line to print.
pub(crate) fn mark(
    args: &[String],
    env_session: Option<&str>,
    env_trace_dir: Option<&str>,
    now: u64,
) -> Result<String, CliError> {
    let p = parse("agents mark", args, &[], &["session", "note"])?;
    p.exact("agents mark", 1)?;
    let label = parse_label(&p.pos[0])?;
    let session = session_from(p.opt("session"), env_session)?.ok_or_else(|| {
        CliError::usage(format!(
            "no session: pass --session ID (see `menel-cli ls`) or set {SESSION_ENV}"
        ))
    })?;
    let dir = env_trace_dir
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .ok_or_else(|| {
            CliError::error(format!(
                "{TRACE_ENV} is not set: marks go next to the traces (see docs/guide/calibration.md)"
            ))
        })?;
    let dir = Path::new(dir);
    fs::create_dir_all(dir)
        .map_err(|e| CliError::error(format!("cannot create {}: {e}", dir.display())))?;
    let line = TraceLine {
        t: now,
        s: session.0,
        rec: TraceRecord::Mark {
            label,
            note: p.opt("note").map(str::to_owned),
        },
    };
    let path = dir.join(MARKS_FILE);
    let mut file = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .map_err(|e| CliError::error(format!("cannot open {}: {e}", path.display())))?;
    file.write_all(format!("{}\n", line.to_json()).as_bytes())
        .map_err(|e| CliError::error(format!("cannot write {}: {e}", path.display())))?;
    Ok(format!(
        "marked session {} {}\n",
        session.0,
        label_str(label)
    ))
}

/// `agents replay FILE [--marks FILE] [--templates FILE] [--set KEY=VALUE]... [--verbose]`.
pub(crate) fn cmd_replay(args: &[String], io: &mut Io) -> Result<(), CliError> {
    let out = replay_report(args)?;
    put(io.out, &out)
}

fn read_file(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path)
        .map_err(|e| CliError::error(format!("cannot read {}: {e}", path.display())))
}

/// Replays the trace named in `args` and returns the report.
pub(crate) fn replay_report(args: &[String]) -> Result<String, CliError> {
    let p = parse_multi(
        "agents replay",
        args,
        &["verbose"],
        &["marks", "templates"],
        &["set"],
    )?;
    p.exact("agents replay", 1)?;
    let file = PathBuf::from(&p.pos[0]);
    let trace = parse_trace(&read_file(&file)?)
        .map_err(|e| CliError::error(format!("{}: {e}", file.display())))?;

    let marks_path = match p.opt("marks") {
        Some(m) => Some(PathBuf::from(m)),
        None => {
            let dir = match file.parent() {
                Some(d) if !d.as_os_str().is_empty() => d,
                _ => Path::new("."),
            };
            let candidate = dir.join(MARKS_FILE);
            candidate.is_file().then_some(candidate)
        }
    };
    let marks = match &marks_path {
        Some(m) => parse_trace(&read_file(m)?)
            .map_err(|e| CliError::error(format!("{}: {e}", m.display())))?,
        None => Vec::new(),
    };

    let mut opts = ReplayOptions::default();
    if let Some(t) = p.opt("templates") {
        let path = Path::new(t);
        opts.templates = Some(
            parse_templates(&read_file(path)?)
                .map_err(|e| CliError::error(format!("{}: {e}", path.display())))?,
        );
    }
    let settings = p.multi("set");
    if !settings.is_empty() {
        let Some(TraceRecord::Header { config, .. }) = trace.first().map(|l| &l.rec) else {
            return Err(CliError::error(format!(
                "{}: trace does not start with a header",
                file.display()
            )));
        };
        let mut config = config.clone();
        for s in settings {
            apply_setting(&mut config, s).map_err(CliError::usage)?;
        }
        opts.config = Some(config);
    }

    let r = replay(&trace, &marks, &opts)
        .map_err(|e| CliError::error(format!("{}: {e}", file.display())))?;
    let mut text = report(&trace, &r, p.flag("verbose"));
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn tmp(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "menel-cli-cal-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn mark_appends_parseable_lines_and_creates_the_directory() {
        let dir = tmp("mark").join("nested");
        let d = dir.to_str();
        let out = mark(
            &a(&["waiting", "--session", "4", "--note", "asked"]),
            None,
            d,
            100,
        );
        assert_eq!(out.as_deref(), Ok("marked session 4 waiting\n"));
        // Session from the env value, no note.
        let out = mark(&a(&["done"]), Some("7"), d, 200);
        assert_eq!(out.as_deref(), Ok("marked session 7 done\n"));
        let text = fs::read_to_string(dir.join(MARKS_FILE)).unwrap();
        let lines = parse_trace(&text).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].t, lines[0].s), (100, 4));
        assert_eq!(
            lines[0].rec,
            TraceRecord::Mark {
                label: MarkLabel::Waiting,
                note: Some("asked".into())
            }
        );
        assert_eq!((lines[1].t, lines[1].s), (200, 7));
        assert_eq!(
            lines[1].rec,
            TraceRecord::Mark {
                label: MarkLabel::Done,
                note: None
            }
        );
        let _ = fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn mark_errors() {
        let d = Some("/unused");
        let e = mark(&a(&["sleeping", "--session", "1"]), None, d, 0).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(e.msg.contains("working, waiting, idle, done, failed"));
        let e = mark(&a(&["idle"]), None, d, 0).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(e.msg.contains("--session"));
        let e = mark(&a(&["idle"]), Some("abc"), d, 0).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(e.msg.contains("MENEL_SESSION_ID"));
        let e = mark(&a(&["idle", "--session", "1"]), None, None, 0).unwrap_err();
        assert!(e.msg.contains("MENEL_AGENT_TRACE is not set"));
        let e = mark(&a(&["idle", "--session", "1"]), None, Some("  "), 0).unwrap_err();
        assert!(e.msg.contains("MENEL_AGENT_TRACE is not set"));
        assert!(mark(&a(&[]), None, d, 0).is_err());
    }

    #[test]
    fn session_from_prefers_the_option() {
        assert_eq!(session_from(Some("3"), Some("9")), Ok(Some(SessionId(3))));
        assert_eq!(session_from(None, Some("9")), Ok(Some(SessionId(9))));
        assert_eq!(session_from(None, None), Ok(None));
        assert_eq!(session_from(None, Some("")), Ok(None));
        assert_eq!(session_from(Some("x"), Some("9")).unwrap_err().code, 2);
        let e = session_from(None, Some("x")).unwrap_err();
        assert_eq!(e.code, 2);
        assert!(e.msg.contains("MENEL_SESSION_ID"));
    }
}
