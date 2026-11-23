//! `agents replay` and the help text through `menel_cli::commands::run`. No host is started and
//! nothing here depends on or changes the process environment (`agents mark` and the session
//! lookup are covered by the unit tests in `src/calibrate.rs`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use menel_agent::trace::{MARKS_FILE, MarkLabel, TRACE_VERSION, TraceLine, TraceRecord};
use menel_agent::{DetectorConfig, Proc, Signal, builtin_templates};
use menel_cli::commands::{Io, run};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "menel-cli-it-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str]) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        &args,
        &mut Io {
            out: &mut out,
            err: &mut err,
        },
    );
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn line(t: u64, rec: TraceRecord) -> TraceLine {
    TraceLine { t, s: 1, rec }
}

fn write_lines(path: &Path, lines: &[TraceLine]) {
    let text: String = lines.iter().map(|l| l.to_json() + "\n").collect();
    fs::write(path, text).unwrap();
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

fn write_trace(path: &Path) {
    let lines = vec![
        line(
            0,
            TraceRecord::Header {
                version: TRACE_VERSION,
                host: "0.1.0".into(),
                os: "linux".into(),
                text: false,
                config: DetectorConfig::default(),
                templates: builtin_templates(),
                next_agent: 1,
                next_attention: 1,
            },
        ),
        line(
            1000,
            TraceRecord::ProcTree {
                procs: vec![proc(10, 1, "bash", 1), proc(20, 10, "claude", 5)],
            },
        ),
        line(1100, TraceRecord::Output { bytes: 100 }),
        line(
            1200,
            TraceRecord::Signal {
                signal: Signal::Bell,
            },
        ),
        line(1300, TraceRecord::Output { bytes: 40 }),
        line(2000, TraceRecord::Tick),
        line(3000, TraceRecord::Tick),
        line(4000, TraceRecord::Tick),
        line(12_000, TraceRecord::Tick),
    ];
    write_lines(path, &lines);
}

fn write_marks(path: &Path) {
    let m = |t, label| line(t, TraceRecord::Mark { label, note: None });
    write_lines(
        path,
        &[m(2000, MarkLabel::Working), m(4500, MarkLabel::Waiting)],
    );
}

#[test]
fn replay_scores_with_marks_next_to_the_trace() {
    let d = TmpDir::new("replay");
    let trace = d.path("s1-0.jsonl");
    write_trace(&trace);
    let (code, out, err) = cli(&["agents", "replay", s(&trace)]);
    assert_eq!(code, 0, "{err}");
    assert!(!out.contains("score:"), "no marks yet: {out}");

    write_marks(&d.path(MARKS_FILE));
    let (code, out, err) = cli(&["agents", "replay", s(&trace)]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("score:"), "{out}");
    assert!(out.contains("MARK waiting"), "{out}");

    // An explicit --marks file is used, and must exist.
    let other = d.path("other.jsonl");
    write_marks(&other);
    let (code, out, _) = cli(&["agents", "replay", s(&trace), "--marks", s(&other)]);
    assert_eq!(code, 0);
    assert!(out.contains("score:"));
    let missing = d.path("no.jsonl");
    let (code, _, err) = cli(&["agents", "replay", s(&trace), "--marks", s(&missing)]);
    assert_eq!(code, 1);
    assert!(err.contains("no.jsonl"), "{err}");
}

#[test]
fn replay_applies_every_repeated_set() {
    let d = TmpDir::new("set");
    let trace = d.path("t.jsonl");
    write_trace(&trace);
    let (code, out, err) = cli(&[
        "agents",
        "replay",
        s(&trace),
        "--set",
        "quiet_window_ms=10000",
        "--set=hint_grace_ms=100",
        "--verbose",
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("quiet_window_ms=10000"), "{out}");
    assert!(out.contains("hint_grace_ms=100"), "{out}");
    assert!(out.contains("(differs from the recorded header)"), "{out}");

    let (code, _, err) = cli(&["agents", "replay", s(&trace), "--set", "nope=1"]);
    assert_eq!(code, 2);
    assert!(err.contains("nope"), "{err}");
    let (code, _, err) = cli(&["agents", "replay", s(&trace), "--set", "quiet_window_ms"]);
    assert_eq!(code, 2);
    assert!(err.contains("key=value"), "{err}");
}

#[test]
fn replay_templates_replace_the_header_ones() {
    let d = TmpDir::new("tpl");
    let trace = d.path("t.jsonl");
    write_trace(&trace);
    let tpl = d.path("tpl.json");
    fs::write(&tpl, r#"[{"kind":"mine","match_any":[{"name":"mine"}]}]"#).unwrap();
    let (code, out, err) = cli(&["agents", "replay", s(&trace), "--templates", s(&tpl)]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("templates: mine\n"), "{out}");
    assert!(!out.contains("claude pid"), "claude must not match: {out}");

    fs::write(&tpl, "not json").unwrap();
    let (code, _, err) = cli(&["agents", "replay", s(&trace), "--templates", s(&tpl)]);
    assert_eq!(code, 1);
    assert!(err.contains("tpl.json"), "{err}");
}

#[test]
fn replay_missing_or_broken_file_names_the_path() {
    let d = TmpDir::new("err");
    let missing = d.path("missing.jsonl");
    let (code, _, err) = cli(&["agents", "replay", s(&missing)]);
    assert_eq!(code, 1);
    assert!(err.contains("missing.jsonl"), "{err}");

    let bad = d.path("bad.jsonl");
    fs::write(&bad, "{not json}\n").unwrap();
    let (code, _, err) = cli(&["agents", "replay", s(&bad)]);
    assert_eq!(code, 1);
    assert!(err.contains("bad.jsonl") && err.contains("line 1"), "{err}");

    let (code, _, _) = cli(&["agents", "replay"]);
    assert_eq!(code, 2);
}

#[test]
fn agents_without_subcommand_still_needs_a_host() {
    let host = format!("cal-nohost-{}", std::process::id());
    let (code, _, err) = cli(&["--host", &host, "agents", "--json"]);
    assert_eq!(code, 3, "{err}");
    let (code, _, err) = cli(&["--host", &host, "agents", "extra"]);
    assert_eq!(code, 2, "{err}");
}

#[test]
fn help_lists_the_new_forms() {
    let (code, out, _) = cli(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.contains("agents replay FILE"));
    assert!(out.contains("agents mark LABEL"));
    let (_, out, _) = cli(&["agents", "--help"]);
    assert!(out.contains("REPLACES"));
    let (_, out, _) = cli(&["notify", "--help"]);
    assert!(out.contains("MENEL_SESSION_ID"));
}
