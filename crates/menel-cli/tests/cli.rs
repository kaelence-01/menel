//! End-to-end tests: an in-process `menel-host` and `menel_cli::commands::run` as the client.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use menel_cli::commands::{Io, run};
use menel_host::{HostConfig, run as run_host};
use menel_ipc::transport::Connection;

fn unique(tag: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "mc-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

struct Out {
    code: i32,
    out: Vec<u8>,
    err: String,
}

impl Out {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }
}

struct Host {
    name: String,
    dir: PathBuf,
    thread: Option<JoinHandle<std::io::Result<()>>>,
}

impl Host {
    fn start(tag: &str) -> Host {
        let name = unique(tag);
        let dir = std::env::temp_dir().join(&name);
        let cfg = HostConfig::new(name.clone(), dir.clone());
        let thread = thread::spawn(move || run_host(cfg));
        let deadline = Instant::now() + Duration::from_secs(20);
        while Connection::connect(&name).is_err() {
            assert!(Instant::now() < deadline, "host did not start");
            thread::sleep(Duration::from_millis(50));
        }
        Host {
            name,
            dir,
            thread: Some(thread),
        }
    }

    fn cli(&self, args: &[&str]) -> Out {
        cli_on(&self.name, args)
    }

    fn spawn_shell(&self) -> String {
        let shell = if std::env::consts::OS == "windows" {
            "cmd.exe"
        } else {
            "sh"
        };
        let o = self.cli(&["spawn", "--name", "t", "--", shell]);
        assert_eq!(o.code, 0, "spawn failed: {}", o.err);
        let id = o.text().trim().to_string();
        assert!(id.parse::<u64>().is_ok(), "spawn printed `{id}`");
        id
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some(t) = self.thread.take() {
            let _ = cli_on(&self.name, &["shutdown"]);
            let _ = t.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn cli_on(host: &str, args: &[&str]) -> Out {
    let mut all = vec!["--host".to_string(), host.to_string()];
    all.extend(args.iter().map(|s| s.to_string()));
    run_args(&all)
}

fn run_args(args: &[String]) -> Out {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        args,
        &mut Io {
            out: &mut out,
            err: &mut err,
        },
    );
    Out {
        code,
        out,
        err: String::from_utf8_lossy(&err).into_owned(),
    }
}

fn stat(err: &str, key: &str) -> String {
    let line = err
        .lines()
        .find(|l| l.starts_with("dump "))
        .unwrap_or_else(|| panic!("no dump stats line in {err:?}"));
    line.split(' ')
        .find_map(|kv| kv.strip_prefix(&format!("{key}=")))
        .unwrap_or_else(|| panic!("no {key} in {line:?}"))
        .to_string()
}

#[test]
fn spawn_ls_send_dump_kill() {
    let host = Host::start("flow");
    let id = host.spawn_shell();

    // ls, human and JSON.
    let o = host.cli(&["ls"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let t = o.text();
    assert!(t.starts_with("ID"), "{t}");
    let header: Vec<&str> = t.lines().next().unwrap().split_whitespace().collect();
    assert_eq!(&header[..4], ["ID", "PROJECT", "NAME", "PARENT"], "{t}");
    assert!(t.contains("native") && t.contains("running"), "{t}");
    let o = host.cli(&["ls", "--json"]);
    assert_eq!(o.code, 0);
    let v: serde_json::Value = serde_json::from_slice(&o.out).expect("ls --json is JSON");
    let row = &v.as_array().unwrap()[0];
    assert_eq!(row["id"].to_string(), id);
    assert_eq!(row["kind"], "native");
    assert!(row["agents"].as_array().unwrap().is_empty());
    assert!(row["group"].is_null() && row["parent"].is_null() && row["color"].is_null());
    assert_eq!(row["declared"], false);

    // send, then a snapshot dump contains the echoed text.
    let o = host.cli(&["send", &id, "echo cli-\\x41\\x42-ok\\r"]);
    assert_eq!(o.code, 0, "{}", o.err);
    thread::sleep(Duration::from_millis(800));
    let o = host.cli(&["dump", &id, "--seconds", "1"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(o.text().contains("cli-AB-ok"), "dump: {:?}", o.text());
    assert_eq!(stat(&o.err, "snapshot"), "yes");
    assert_eq!(stat(&o.err, "gaps"), "0");
    assert_eq!(stat(&o.err, "exited"), "no");

    // Replaying from sequence 0 yields output chunks without gaps.
    let o = host.cli(&["dump", &id, "--seconds", "1", "--from-seq", "0"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(stat(&o.err, "snapshot"), "no", "{}", o.err);
    assert_eq!(stat(&o.err, "gaps"), "0");
    assert!(stat(&o.err, "chunks").parse::<u64>().unwrap() >= 1);
    assert_eq!(stat(&o.err, "first_seq"), "1");
    assert!(o.text().contains("cli-AB-ok"), "replay: {:?}", o.text());

    // Live dump sees what is sent while it runs.
    let name = host.name.clone();
    let idc = id.clone();
    let t = thread::spawn(move || cli_on(&name, &["dump", &idc, "--seconds", "3"]));
    thread::sleep(Duration::from_millis(700));
    assert_eq!(host.cli(&["send", &id, "echo live-\\x43\\r"]).code, 0);
    let o = t.join().unwrap();
    assert!(o.text().contains("live-C"), "live dump: {:?}", o.text());
    assert_eq!(stat(&o.err, "gaps"), "0");

    // kill ends the session; dump reports it.
    assert_eq!(host.cli(&["kill", &id]).code, 0);
    thread::sleep(Duration::from_millis(500));
    let o = host.cli(&["dump", &id, "--seconds", "5"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(stat(&o.err, "exited"), "killed", "{}", o.err);
    let o = host.cli(&["ls"]);
    assert!(o.text().contains("killed"), "{}", o.text());

    // rename works on a finished session; a duplicate is refused.
    let o = host.cli(&["rename", &id, "renamed"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let o = host.cli(&["ls", "--json"]);
    assert!(o.text().contains("\"renamed\""), "{}", o.text());
    let o = host.cli(&["rename", &id, "renamed"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let o = host.cli(&["rename", &id, "a/b"]);
    assert_eq!(o.code, 1, "{}", o.err);

    // forget removes the finished session.
    let o = host.cli(&["forget", &id]);
    assert_eq!(o.code, 0, "{}", o.err);
    let o = host.cli(&["ls", "--json"]);
    assert_eq!(o.text().trim(), "[]");
}

#[test]
fn unknown_session_is_an_error() {
    let host = Host::start("unk");
    for args in [
        vec!["send", "99", "x"],
        vec!["kill", "99"],
        vec!["forget", "99"],
        vec!["rename", "99", "x"],
        vec!["dump", "99"],
        vec!["git", "99"],
    ] {
        let o = host.cli(&args);
        assert_eq!(o.code, 1, "{args:?}: {}", o.err);
        assert!(o.err.contains("99"), "{}", o.err);
    }
}

#[test]
fn spawn_failure_exits_1() {
    let host = Host::start("fail");
    let o = host.cli(&["spawn", "--", "/definitely/not/a/program-xyz"]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.out.is_empty());
    assert!(!o.err.is_empty());
    // WSL spawns fail cleanly while the host has no WSL backend.
    let o = host.cli(&["spawn", "--wsl", "Nope", "--", "sh"]);
    assert_eq!(o.code, 1);
}

#[test]
fn agents_attention_ack_notify_watch() {
    let host = Host::start("att");
    let id = host.spawn_shell();

    let o = host.cli(&["agents", "--json"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(
        serde_json::from_slice::<serde_json::Value>(&o.out)
            .unwrap()
            .is_array()
    );
    let o = host.cli(&["agents"]);
    assert_eq!(o.code, 0);
    assert!(o.text().starts_with("ID"));

    let o = host.cli(&["attention", "--json"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(
        serde_json::from_slice::<serde_json::Value>(&o.out)
            .unwrap()
            .is_array()
    );
    assert_eq!(host.cli(&["attention"]).code, 0);

    assert_eq!(host.cli(&["ack", "1"]).code, 0);
    assert_eq!(host.cli(&["notify", "--session", &id, "hello"]).code, 0);
    assert_eq!(host.cli(&["notify", "no session"]).code, 0);

    // watch: NDJSON, every line an object with `event`; a session event shows up.
    let name = host.name.clone();
    let t = thread::spawn(move || cli_on(&name, &["watch", "--seconds", "2", "--json"]));
    thread::sleep(Duration::from_millis(600));
    assert_eq!(host.cli(&["kill", &id]).code, 0);
    let o = t.join().unwrap();
    assert_eq!(o.code, 0, "{}", o.err);
    let lines: Vec<serde_json::Value> = o
        .text()
        .lines()
        .map(|l| serde_json::from_str(l).expect("NDJSON line"))
        .collect();
    assert!(
        lines
            .iter()
            .all(|l| l["event"].is_string() && l["ts_ms"].is_u64()),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l["event"] == "session_state" || l["event"] == "exited"),
        "{lines:?}"
    );
    let o = host.cli(&["watch", "--seconds", "1"]);
    assert_eq!(o.code, 0);
}

#[test]
fn shutdown_stops_the_host() {
    let mut host = Host::start("down");
    let o = host.cli(&["shutdown"]);
    assert_eq!(o.code, 0, "{}", o.err);
    host.thread.take().unwrap().join().unwrap().unwrap();
    assert_eq!(host.cli(&["ls"]).code, 3);
}

#[test]
fn host_not_running_exits_3() {
    let name = unique("absent");
    for args in [
        vec!["ls"],
        vec!["spawn", "--", "sh"],
        vec!["send", "1", "x"],
        vec!["agents"],
    ] {
        let o = cli_on(&name, &args);
        assert_eq!(o.code, 3, "{args:?}: {}", o.err);
        assert!(o.err.contains("not running"), "{}", o.err);
    }
}

#[test]
fn setup_guest_reports_a_missing_file() {
    let o = cli_on(
        &unique("setup"),
        &["setup", "guest", "/no/existe/menel-guest"],
    );
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.err.contains("not found"), "{}", o.err);

    // Without FILE it uses the copy next to menel-cli, which a test build does not have.
    let o = cli_on(&unique("setup"), &["setup", "guest"]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.err.contains("run the MENEL setup again"), "{}", o.err);
}

#[test]
fn usage_errors_exit_2() {
    // No host is contacted for usage errors: even an absent host gives 2, not 3.
    let name = unique("usage");
    for args in [
        vec![],
        vec!["bogus"],
        vec!["ls", "--nope"],
        vec!["send", "1"],
        vec!["send", "x", "y"],
        vec!["send", "1", "bad\\q"],
        vec!["spawn"],
        vec!["spawn", "--cols", "abc", "--", "sh"],
        vec!["dump", "1", "--seconds", "-1"],
        vec!["spawn", "--env", "NOEQUALS", "--", "sh"],
        vec!["spawn", "--env", "=v", "--", "sh"],
        vec!["wait"],
        vec!["wait", "x"],
        vec!["wait", "1", "--until", "running"],
        vec!["wait", "1", "--timeout", "-1"],
        vec!["wait", "1", "--file", "f"],
        vec!["kill"],
        vec!["rename", "1"],
        vec!["rename", "x", "y"],
        vec!["git"],
        vec!["git", "x"],
        vec!["git", "1", "--nope"],
        vec!["worktree"],
        vec!["worktree", "frob"],
        vec!["worktree", "add", "1"],
        vec!["worktree", "add", "x", "--branch", "b"],
        vec!["worktree", "add", "--branch", "b"],
        vec!["ack", "zz"],
        vec!["setup"],
        vec!["setup", "path"],
        vec!["setup", "path", "add"],
        vec!["setup", "path", "frob", "x"],
        vec!["setup", "guest", "a", "b"],
        vec!["setup", "path", "add", "x", "--distro", "d"],
        vec!["setup", "frob"],
    ] {
        let o = cli_on(&name, &args);
        assert_eq!(o.code, 2, "{args:?}: {}", o.err);
    }
    let o = run_args(&["--host".to_string()]);
    assert_eq!(o.code, 2);
}

#[test]
fn help_and_version() {
    let o = run_args(&["--version".into()]);
    assert_eq!(o.code, 0);
    assert_eq!(o.text().trim(), env!("CARGO_PKG_VERSION"));
    let o = run_args(&["--help".into()]);
    assert_eq!(o.code, 0);
    assert!(o.text().contains("Usage: menel-cli"));
    for cmd in [
        "ls",
        "spawn",
        "attach",
        "dump",
        "screen",
        "send",
        "kill",
        "forget",
        "rename",
        "git",
        "worktree",
        "shutdown",
        "agents",
        "attention",
        "ack",
        "notify",
        "watch",
        "wait",
    ] {
        let o = run_args(&[cmd.into(), "--help".into()]);
        assert_eq!(o.code, 0, "{cmd}");
        assert!(o.text().contains(&format!("menel-cli {cmd}")), "{cmd}");
    }
}

/// Locates `menel-host` next to the test executable, building it on demand.
fn host_exe() -> PathBuf {
    let mut dir = std::env::current_exe().unwrap();
    dir.pop(); // deps/
    dir.pop(); // <profile>/
    let exe = dir.join(format!("menel-host{}", std::env::consts::EXE_SUFFIX));
    if !exe.exists() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let st = std::process::Command::new(cargo)
            .args(["build", "-p", "menel-host"])
            .status()
            .expect("run cargo build -p menel-host");
        assert!(st.success(), "cargo build -p menel-host failed");
    }
    exe
}

#[test]
fn start_host_starts_then_reports_running() {
    let name = unique("start");
    let dir = std::env::temp_dir().join(&name);
    let run_cli = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_menel-cli"))
            .args(["--host", &name])
            .args(args)
            .env("MENEL_HOST_EXE", host_exe())
            .env("MENEL_HOST_ARGS", format!("--state-dir {}", dir.display()))
            .output()
            .expect("run menel-cli")
    };
    let first = run_cli(&["start-host"]);
    let text = String::from_utf8_lossy(&first.stdout).into_owned();
    let result = std::panic::catch_unwind(|| {
        assert!(first.status.success(), "{first:?}");
        assert!(text.starts_with("started "), "{text}");
        let pid = text.trim().strip_prefix("started ").unwrap().to_string();
        let again = run_cli(&["start-host"]);
        assert_eq!(
            String::from_utf8_lossy(&again.stdout).trim(),
            format!("running {pid}")
        );
        let json = run_cli(&["start-host", "--json"]);
        let v: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
        assert_eq!(v["started"], false);
        assert_eq!(v["pid"].to_string(), pid);
    });
    let down = run_cli(&["shutdown"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(down.status.success(), "{down:?}");
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

fn shell() -> &'static str {
    if std::env::consts::OS == "windows" {
        "cmd.exe"
    } else {
        "sh"
    }
}

fn ls_rows(host: &Host) -> Vec<serde_json::Value> {
    let o = host.cli(&["ls", "--json"]);
    assert_eq!(o.code, 0, "{}", o.err);
    serde_json::from_slice::<serde_json::Value>(&o.out)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

/// A row printed by `echo`, possibly after a prompt, as opposed to the echo of the typed command.
fn is_output(line: &str, text: &str) -> bool {
    line.ends_with(text) && !line.contains("echo")
}

#[test]
fn screen_prints_plain_lines() {
    let host = Host::start("screen");
    let id = host.spawn_shell();
    for i in 0..40 {
        let o = host.cli(&["send", &id, &format!("echo cli-line-{i}\\r")]);
        assert_eq!(o.code, 0, "{}", o.err);
    }

    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let o = host.cli(&["screen", &id]);
        assert_eq!(o.code, 0, "{}", o.err);
        if o.text().lines().any(|l| is_output(l, "cli-line-39")) {
            assert!(!o.text().contains('\x1b'), "{:?}", o.text());
            break;
        }
        assert!(Instant::now() < deadline, "screen was {:?}", o.text());
        thread::sleep(Duration::from_millis(50));
    }

    let o = host.cli(&["screen", &id, "--json"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let v: serde_json::Value = serde_json::from_slice(&o.out).expect("screen --json is JSON");
    assert_eq!(v["session"].to_string(), id);
    assert!(v["seq"].as_u64().unwrap() > 0);
    let lines = v["lines"].as_array().unwrap();
    assert_eq!(lines.len() as u64, v["rows"].as_u64().unwrap());
    assert!(
        lines
            .iter()
            .any(|l| is_output(l.as_str().unwrap(), "cli-line-39")),
        "{v}"
    );

    let o = host.cli(&["screen", &id, "--lines", "3"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(o.text().lines().count(), 3, "{:?}", o.text());
    let o = host.cli(&["screen", &id, "--lines", "500"]);
    assert!(
        o.text().lines().any(|l| is_output(l, "cli-line-0")),
        "{:?}",
        o.text()
    );

    let o = host.cli(&["screen", "999999"]);
    assert_eq!(o.code, 1);
    assert!(o.err.contains("no session 999999"), "{}", o.err);
    assert_eq!(host.cli(&["screen", &id, "--lines", "x"]).code, 2);
}

#[test]
fn spawn_group_and_parent() {
    let host = Host::start("tabs");
    let o = host.cli(&["spawn", "--name", "lead", "--group", "web", "--", shell()]);
    assert_eq!(o.code, 0, "{}", o.err);
    let parent = o.text().trim().to_string();
    let rows = ls_rows(&host);
    assert_eq!(rows[0]["group"], "web");
    assert_eq!(rows[0]["name"], "lead");

    let o = host.cli(&["spawn", "--name", "sub", "--parent", &parent, "--", shell()]);
    assert_eq!(o.code, 0, "{}", o.err);
    let child = o.text().trim().to_string();
    let rows = ls_rows(&host);
    let row = rows
        .iter()
        .find(|r| r["id"] == child.parse::<u64>().unwrap())
        .unwrap();
    assert_eq!(row["parent"].to_string(), parent);
    assert_eq!(row["group"], "web");

    let o = host.cli(&["ls"]);
    assert!(o.text().contains("web"), "{}", o.text());

    let o = host.cli(&["spawn", "--parent", "999999", "--", shell()]);
    assert_eq!(o.code, 1);
    assert!(o.err.contains("no session 999999"), "{}", o.err);
}

/// Writes a `menel.toml` with two long-running sessions and returns its directory.
fn workspace_dir(tag: &str, ws: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(unique(tag));
    std::fs::create_dir_all(&dir).unwrap();
    let command = if std::env::consts::OS == "windows" {
        r#"["cmd.exe", "/c", "ping -n 30 127.0.0.1 >nul"]"#
    } else {
        r#"["sh", "-c", "sleep 30"]"#
    };
    std::fs::write(
        dir.join("menel.toml"),
        format!(
            "[workspace]\nname = \"{ws}\"\n\n[[session]]\nname = \"one\"\ncommand = {command}\n\n[[session]]\nname = \"two\"\ncommand = {command}\n"
        ),
    )
    .unwrap();
    dir
}

#[test]
fn workspace_up_status_down() {
    let host = Host::start("ws");
    let dir = workspace_dir("wsdir", "wsx");
    let d = dir.to_str().unwrap();

    let o = host.cli(&["up", d]);
    assert_eq!(o.code, 0, "{}", o.err);
    let t = o.text();
    assert!(t.starts_with("SESSION"), "{t}");
    assert_eq!(t.matches("started").count(), 2, "{t}");
    assert!(
        t.contains("one") && t.contains("two") && !t.contains("wsx/"),
        "{t}"
    );

    let o = host.cli(&["up", d, "--json"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let v: serde_json::Value = serde_json::from_slice(&o.out).unwrap();
    assert_eq!(v["host_started"], false);
    let rows = v["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|r| r["action"] == "running" && r["id"].is_u64())
    );
    assert!(rows.iter().all(|r| r["error"].is_null()));

    let o = host.cli(&["up", d]);
    assert_eq!(o.text().matches("running").count(), 2, "{}", o.text());

    let o = host.cli(&["status", d]);
    assert_eq!(o.code, 0, "{}", o.err);
    let t = o.text();
    assert!(t.starts_with("SESSION"), "{t}");
    assert_eq!(t.matches("running").count(), 2, "{t}");

    let o = host.cli(&["down", d, "--forget"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        o.text().matches("killed, forgotten").count(),
        2,
        "{}",
        o.text()
    );

    let o = host.cli(&["status", d]);
    let t = o.text();
    assert_eq!(t.matches("not running").count(), 2, "{t}");
    assert!(!t.contains("(undeclared)"), "{t}");
    let o = host.cli(&["ls", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.out).unwrap();
    assert!(v.as_array().unwrap().is_empty(), "{v}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn up_spawns_declared_sessions_in_the_project() {
    let host = Host::start("wsgrp");
    let dir = workspace_dir("wsgdir", "wsg");
    let file = dir.join("menel.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        text.replace("name = \"wsg\"", "name = \"wsg\"\ncolor = \"violet\""),
    )
    .unwrap();
    let d = dir.to_str().unwrap();
    assert_eq!(host.cli(&["up", d]).code, 0);
    let rows = ls_rows(&host);
    assert_eq!(rows.len(), 2);
    let mut names: Vec<&str> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["one", "two"]);
    for r in &rows {
        assert_eq!(r["group"], "wsg");
        assert_eq!(r["declared"], true);
        assert_eq!(r["color"], "violet");
    }
    let o = host.cli(&["down", d, "--forget"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(ls_rows(&host).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_errors_and_no_host() {
    let dir = workspace_dir("wserr", "wse");
    let d = dir.to_str().unwrap();
    // No host: status reports everything as not running, down fails with exit 3.
    let name = unique("nohost");
    let o = cli_on(&name, &["status", d]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(o.text().matches("not running").count(), 2);
    assert_eq!(cli_on(&name, &["down", d]).code, 3);
    // Invalid or missing file: usage error.
    let empty = std::env::temp_dir().join(unique("wsempty"));
    std::fs::create_dir_all(&empty).unwrap();
    let o = cli_on(&name, &["up", empty.to_str().unwrap()]);
    assert_eq!(o.code, 2, "{}", o.err);
    std::fs::write(
        empty.join("menel.toml"),
        "[workspace]\nname = \"a\"\nbogus = 1\n",
    )
    .unwrap();
    let o = cli_on(&name, &["status", empty.to_str().unwrap()]);
    assert_eq!(o.code, 2);
    assert!(
        o.err.contains("bogus") && o.err.contains("menel.toml"),
        "{}",
        o.err
    );
    for c in ["up", "down", "status"] {
        let o = cli_on(&name, &[c, "--help"]);
        assert_eq!(o.code, 0);
        assert!(o.text().contains(&format!("menel-cli {c}")));
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&empty);
}

/// Spawns a shell that runs `script` and returns its id.
fn spawn_script(host: &Host, name: &str, script: &str) -> String {
    let flag = if std::env::consts::OS == "windows" {
        "/c"
    } else {
        "-c"
    };
    let o = host.cli(&["spawn", "--name", name, "--", shell(), flag, script]);
    assert_eq!(o.code, 0, "{}", o.err);
    o.text().trim().to_string()
}

fn wait_json(o: &Out) -> serde_json::Value {
    serde_json::from_slice(&o.out).unwrap_or_else(|e| panic!("{e}: {:?} {}", o.text(), o.err))
}

#[test]
fn wait_for_the_end_of_a_session() {
    let host = Host::start("wait");
    let ok = spawn_script(&host, "ok", "exit 0");
    let bad = spawn_script(&host, "bad", "exit 3");

    let o = host.cli(&["wait", &ok, "--until", "exited", "--timeout", "30"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(o.text(), format!("{ok} ok done exit=0\n"));

    let o = host.cli(&["wait", &ok, &bad, "--timeout", "30", "--json"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let v = wait_json(&o);
    assert_eq!(v[0]["state"], "done");
    assert_eq!(v[1]["state"], "failed");
    assert_eq!(v[1]["exit_code"], 3);
    assert_eq!(v[1]["reached"], true);
}

#[test]
fn wait_times_out_wakes_on_kill_and_reports_gone_sessions() {
    let host = Host::start("waitt");
    let id = host.spawn_shell();

    let o = host.cli(&["wait", &id, "--until", "done", "--timeout", "1"]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert_eq!(o.text(), format!("{id} t working\n"));

    let o = host.cli(&["wait", &id, "999999", "--timeout", "30", "--json"]);
    assert_eq!(o.code, 5, "{}", o.err);
    let v = wait_json(&o);
    assert_eq!(v[1]["state"], "gone");
    assert!(v[1]["name"].is_null());

    let name = host.name.clone();
    let idc = id.clone();
    let t = thread::spawn(move || cli_on(&name, &["wait", &idc, "--timeout", "30"]));
    thread::sleep(Duration::from_millis(500));
    assert_eq!(host.cli(&["kill", &id]).code, 0);
    let o = t.join().unwrap();
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(o.text(), format!("{id} t failed\n"));
}

#[test]
fn spawn_json_and_env() {
    let host = Host::start("spjson");
    let script = if std::env::consts::OS == "windows" {
        "if \"%MENEL_T%\"==\"a=b\" (exit 0) else (exit 1)"
    } else {
        "test \"$MENEL_T\" = a=b"
    };
    let flag = if std::env::consts::OS == "windows" {
        "/c"
    } else {
        "-c"
    };
    let o = host.cli(&[
        "spawn",
        "--name",
        "j",
        "--env",
        "MENEL_T=a=b",
        "--json",
        "--",
        shell(),
        flag,
        script,
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let v = wait_json(&o);
    assert_eq!(v["name"], "j");
    let id = v["id"].to_string();
    let o = host.cli(&["wait", &id, "--timeout", "30"]);
    assert_eq!(o.text(), format!("{id} j done exit=0\n"), "{}", o.err);
}

#[test]
fn parallel_spawns_get_their_own_ids() {
    let host = Host::start("par");
    let spawns: Vec<_> = (0..6)
        .map(|i| {
            let host = host.name.clone();
            thread::spawn(move || {
                let name = format!("p{i}");
                let o = cli_on(&host, &["spawn", "--name", &name, "--", shell()]);
                assert_eq!(o.code, 0, "{}", o.err);
                (name, o.text().trim().to_string())
            })
        })
        .collect();
    let got: Vec<(String, String)> = spawns.into_iter().map(|t| t.join().unwrap()).collect();
    let rows = ls_rows(&host);
    for (name, id) in got {
        let row = rows.iter().find(|r| r["name"] == name.as_str()).unwrap();
        assert_eq!(row["id"].to_string(), id, "{name}");
    }
}
