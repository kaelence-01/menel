//! Agent detection end to end: a host runs in-process (or as the real binary) and the test
//! client speaks the real frames. On Unix the "agent" is a shell whose `argv[0]` is `claude`
//! (`exec -a claude sh -c ...`), matched by the built-in template; everywhere a custom template
//! that matches the session's shell exercises the same pipeline.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use menel_host::{HostConfig, Limits, run};
use menel_ipc::codec::{read_frame, write_frame};
use menel_ipc::msg::{
    AgentInfo, AgentState, AttentionItem, AttentionKind, ClientMsg, Confidence, ErrorCode, HostMsg,
    PROTOCOL_VERSION, SessionId, SessionInfo, SessionKind, SessionSpec, SessionState, Size,
};
use menel_ipc::transport::Connection;

const WAIT: Duration = Duration::from_secs(30);

fn unique(tag: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "ma-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

fn is_windows() -> bool {
    std::env::consts::OS == "windows"
}

/// The agent flows use `exec -a claude sh -c ...`; they run on Unix only (Windows covers the
/// same pipeline with a custom template matching `cmd.exe`).
fn skip_on_windows() -> bool {
    if is_windows() {
        println!("SKIP: needs a POSIX shell");
    }
    is_windows()
}

/// Agent detection reads the session's process tree. Where `menel-proc` cannot inspect processes
/// yet (macOS until M8), detection cannot happen and these tests are skipped.
fn skip_without_proc_inspection() -> bool {
    let unsupported = matches!(
        menel_proc::snapshot(),
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported
    );
    if unsupported {
        println!("SKIP: process inspection is not supported on this platform");
    }
    unsupported
}

/// Unix-only detection flows: need a POSIX shell and process inspection.
fn skip_unix_detection() -> bool {
    skip_on_windows() || skip_without_proc_inspection()
}

fn spec(name: &str, program: &str, args: &[&str]) -> SessionSpec {
    SessionSpec {
        name: name.into(),
        kind: SessionKind::Native,
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        cwd: None,
        env: vec![],
        size: Size { cols: 80, rows: 24 },
        group: None,
        parent: None,
        declared: false,
        color: None,
    }
}

fn shell_spec(name: &str) -> SessionSpec {
    if is_windows() {
        spec(name, "cmd.exe", &["/q"])
    } else {
        spec(name, "sh", &[])
    }
}

/// Template that makes the session's own shell an agent of kind `testagent`, on any OS.
const SHELL_TEMPLATE: &str = r#"[{"kind":"testagent","match_any":[{"name":"sh"},{"name":"cmd"}]}]"#;

struct Host {
    name: String,
    dir: PathBuf,
    thread: Option<JoinHandle<std::io::Result<()>>>,
}

impl Host {
    fn start(tag: &str, templates: &str, limits: Limits) -> Host {
        let dir = std::env::temp_dir().join(unique(tag));
        Host::start_in(unique(tag), dir, templates, limits)
    }

    fn start_in(name: String, dir: PathBuf, templates: &str, limits: Limits) -> Host {
        let mut cfg = HostConfig::new(name.clone(), dir.clone());
        cfg.limits = limits;
        if !templates.is_empty() {
            cfg.agent_templates = menel_agent::parse_templates(templates).unwrap();
        }
        let thread = thread::spawn(move || run(cfg));
        let deadline = Instant::now() + WAIT;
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

    fn client(&self, who: &str) -> Client {
        Client::connect(&self.name, who)
    }

    fn shutdown(&mut self) {
        if let Some(t) = self.thread.take() {
            self.client("shutdown").send(ClientMsg::Shutdown);
            t.join().unwrap().unwrap();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if !thread::panicking() {
            self.shutdown();
        } else if self.thread.take().is_some()
            && let Ok(mut c) = Connection::connect(&self.name)
        {
            let hello = ClientMsg::Hello {
                version: PROTOCOL_VERSION,
                client: "x".into(),
            };
            let _ = write_frame(&mut c, &hello);
            let _ = write_frame(&mut c, &ClientMsg::Shutdown);
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Client {
    conn: Connection,
    rx: Receiver<HostMsg>,
}

impl Client {
    fn connect(name: &str, who: &str) -> Client {
        let conn = Connection::connect(name).expect("connect");
        let mut reader = conn.try_clone().unwrap();
        let (tx, rx) = channel();
        thread::spawn(move || {
            while let Ok(Some(m)) = read_frame::<_, HostMsg>(&mut reader) {
                if tx.send(m).is_err() {
                    break;
                }
            }
        });
        let mut c = Client { conn, rx };
        c.send(ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            client: who.into(),
        });
        assert!(matches!(c.recv(), HostMsg::Hello { .. }));
        c
    }

    fn send(&mut self, m: ClientMsg) {
        write_frame(&mut self.conn, &m).unwrap();
    }

    fn recv_timeout(&self, t: Duration) -> Option<HostMsg> {
        self.rx.recv_timeout(t).ok()
    }

    fn recv(&self) -> HostMsg {
        self.recv_timeout(WAIT)
            .expect("timed out waiting for a message")
    }

    /// Skips messages until `f` returns a value.
    fn expect<T>(&self, what: &str, mut f: impl FnMut(&HostMsg) -> Option<T>) -> T {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let m = self
                .recv_timeout(left)
                .unwrap_or_else(|| panic!("timed out waiting for: {what}"));
            if let Some(v) = f(&m) {
                return v;
            }
        }
    }

    fn spawn(&mut self, spec: SessionSpec) -> SessionInfo {
        self.send(ClientMsg::Spawn(spec));
        self.expect("SessionCreated", |m| match m {
            HostMsg::SessionCreated(i) => Some(i.clone()),
            HostMsg::Error { message, .. } => panic!("spawn failed: {message}"),
            _ => None,
        })
    }

    fn input(&mut self, s: SessionId, text: &str) {
        self.send(ClientMsg::Input {
            session: s,
            bytes: text.as_bytes().to_vec(),
        });
    }

    fn list(&mut self) -> Vec<SessionInfo> {
        self.send(ClientMsg::List);
        self.expect("Sessions", |m| match m {
            HostMsg::Sessions(v) => Some(v.clone()),
            _ => None,
        })
    }

    fn detected(&self, kind: &str) -> AgentInfo {
        self.expect("AgentDetected", |m| match m {
            HostMsg::AgentDetected(a) if a.kind.0 == kind => Some(a.clone()),
            _ => None,
        })
    }

    fn state(&self, agent: &AgentInfo, want: AgentState) -> Confidence {
        self.expect(&format!("AgentState {want:?}"), |m| match m {
            HostMsg::AgentState {
                agent: a,
                state,
                confidence,
            } if *a == agent.id && *state == want => Some(*confidence),
            _ => None,
        })
    }

    fn attention(&self, kind: AttentionKind) -> AttentionItem {
        self.expect(&format!("Attention {kind:?}"), |m| match m {
            HostMsg::Attention(i) if i.kind == kind => Some(i.clone()),
            _ => None,
        })
    }

    fn resolved(&self, id: menel_ipc::msg::AttentionId) {
        self.expect("AttentionResolved", |m| match m {
            HostMsg::AttentionResolved { id: i } if *i == id => Some(()),
            _ => None,
        });
    }
}

/// `exec -a claude sh -c SCRIPT` inside bash: the process is named `claude` by its argv[0].
fn claude_spec(name: &str, script: &str) -> SessionSpec {
    spec(
        name,
        "bash",
        &["-c", &format!("exec -a claude sh -c '{script}'")],
    )
}

/// Script that waits for input, prints and rings the bell, then waits again, then exits 0.
const CLAUDE_SCRIPT: &str =
    "read a; echo busy; printf \"\\a\"; read b; echo resumed; read c; exit 0";

/// Drives the claude agent to `WaitingForInput`; returns the client and the interesting ids.
fn claude_waiting(host: &Host) -> (Client, SessionInfo, AgentInfo, AttentionItem) {
    let mut c = host.client("driver");
    let info = c.spawn(claude_spec("agent", CLAUDE_SCRIPT));
    let agent = c.detected("claude");
    assert_eq!(agent.session, info.id);
    assert_eq!(agent.state, AgentState::Starting);
    assert_eq!(agent.parent, None);
    // Output after detection: working.
    c.input(info.id, "go\r");
    c.state(&agent, AgentState::Working);
    // The bell (in the script's output), then quiet for the quiet window: waiting, with the
    // strongest confidence because the hint was a bell.
    assert_eq!(
        c.state(&agent, AgentState::WaitingForInput),
        Confidence::High
    );
    let item = c.attention(AttentionKind::WaitingForInput);
    assert_eq!(item.agent, Some(agent.id));
    assert_eq!(item.session, info.id);
    (c, info, agent, item)
}

#[test]
fn claude_lifecycle_detected_working_waiting_resumed_done() {
    if skip_unix_detection() {
        return;
    }
    let host = Host::start("life", "", Limits::default());
    let (mut c, info, agent, item) = claude_waiting(&host);

    // The user answers: working again and the waiting item resolves itself.
    c.input(info.id, "yes\r");
    c.state(&agent, AgentState::Working);
    c.resolved(item.id);

    // The agent exits 0: the session state comes first, then done with an attention item, and
    // the agent is gone.
    c.input(info.id, "\r");
    c.expect("SessionState exited", |m| match m {
        HostMsg::SessionState {
            state: SessionState::Exited(Some(0)),
            ..
        } => Some(()),
        _ => None,
    });
    assert_eq!(c.state(&agent, AgentState::Done), Confidence::High);
    let done = c.attention(AttentionKind::Done);
    assert_eq!(done.agent, Some(agent.id));
    c.expect("AgentGone", |m| {
        matches!(m, HostMsg::AgentGone { agent: a } if *a == agent.id).then_some(())
    });
}

#[test]
fn nonzero_exit_is_failed() {
    if skip_unix_detection() {
        return;
    }
    let host = Host::start("fail", "", Limits::default());
    let mut c = host.client("c");
    let info = c.spawn(claude_spec("agent", "read a; exit 3"));
    let agent = c.detected("claude");
    c.input(info.id, "\r");
    c.state(&agent, AgentState::Failed);
    assert_eq!(c.attention(AttentionKind::Failed).agent, Some(agent.id));
}

#[test]
fn late_client_sees_agents_and_open_attention_on_hello() {
    if skip_unix_detection() {
        return;
    }
    let host = Host::start("late", "", Limits::default());
    let (_driver, _info, agent, item) = claude_waiting(&host);

    // Hello is answered with Hello, then the sessions, the agents and one Attention per item.
    let late = host.client("late");
    let agents = late.expect("Agents", |m| match m {
        HostMsg::Agents(v) => Some(v.clone()),
        _ => None,
    });
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].id, agent.id);
    assert_eq!(agents[0].state, AgentState::WaitingForInput);
    assert_eq!(agents[0].confidence, Confidence::High);
    assert_eq!(late.attention(AttentionKind::WaitingForInput).id, item.id);

    // `List` brings the same state again.
    let mut late = late;
    late.send(ClientMsg::List);
    late.expect("Attention after List", |m| {
        matches!(m, HostMsg::Attention(i) if i.id == item.id).then_some(())
    });
}

#[test]
fn ack_attention_resolves_and_late_clients_no_longer_see_it() {
    if skip_unix_detection() {
        return;
    }
    let host = Host::start("ack", "", Limits::default());
    let (mut c, _info, agent, item) = claude_waiting(&host);
    let mut other = host.client("other");
    // Drain `other`'s initial state, then acknowledge from `c`.
    other.list();
    c.send(ClientMsg::AckAttention { id: item.id });
    c.resolved(item.id);
    other.resolved(item.id); // broadcast to everybody
    // Acknowledging twice is harmless; the agent itself keeps waiting.
    c.send(ClientMsg::AckAttention { id: item.id });
    let late = host.client("late");
    let agents = late.expect("Agents", |m| match m {
        HostMsg::Agents(v) => Some(v.clone()),
        _ => None,
    });
    assert_eq!(agents[0].id, agent.id);
    assert_eq!(agents[0].state, AgentState::WaitingForInput);
    // The next thing `late` sees is not an Attention item (use a marker request to bound it).
    let mut late = late;
    late.send(ClientMsg::List);
    let mut saw_attention = false;
    let mut sessions_seen = 0;
    late.expect("Sessions after List", |m| {
        match m {
            HostMsg::Attention(_) => saw_attention = true,
            HostMsg::Sessions(_) => {
                sessions_seen += 1;
                return (sessions_seen == 1).then_some(());
            }
            _ => {}
        }
        None
    });
    assert!(!saw_attention, "acknowledged item must not be re-sent");
}

#[test]
fn notify_from_a_client_is_a_waiting_hint() {
    if skip_unix_detection() {
        return;
    }
    let host = Host::start("notify", "", Limits::default());
    let mut c = host.client("c");
    let info = c.spawn(claude_spec("agent", "read a; echo busy; read b; exit 0"));
    let agent = c.detected("claude");
    c.input(info.id, "go\r");
    c.state(&agent, AgentState::Working);
    // No bell in the output; an agent hook reports through `menel-cli notify`.
    c.send(ClientMsg::Notify {
        session: Some(info.id),
        text: "needs you".into(),
    });
    assert_eq!(
        c.state(&agent, AgentState::WaitingForInput),
        Confidence::High
    );
    c.attention(AttentionKind::WaitingForInput);
}

#[test]
fn custom_template_detects_the_shell_and_ids_survive_a_restart() {
    if skip_without_proc_inspection() {
        return;
    }
    let dir = std::env::temp_dir().join(unique("ids"));
    let name = unique("ids");
    let mut host = Host::start_in(name.clone(), dir.clone(), SHELL_TEMPLATE, Limits::default());
    let mut c = host.client("c");
    let info = c.spawn(shell_spec("sh"));
    let agent = c.detected("testagent");
    assert_eq!(agent.id.0, 1);
    c.input(info.id, "exit 0\r");
    c.state(&agent, AgentState::Done);
    let done = c.attention(AttentionKind::Done);
    assert_eq!(done.id.0, 1);
    drop(c);
    host.shutdown();

    let text = std::fs::read_to_string(dir.join("state.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["next_agent_id"], 2);
    assert_eq!(json["next_attention_id"], 2);

    // A new host on the same state dir continues the id sequences.
    let host2 = Host::start_in(
        unique("ids2"),
        dir.clone(),
        SHELL_TEMPLATE,
        Limits::default(),
    );
    let mut c = host2.client("c");
    let info = c.spawn(shell_spec("sh2"));
    let agent = c.detected("testagent");
    assert_eq!(agent.id.0, 2);
    c.input(info.id, "exit 0\r");
    assert_eq!(c.attention(AttentionKind::Done).id.0, 2);
    drop(host2);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------------
// The real binary: MENEL_AGENT_TEMPLATES, --guest-direct and --wsl-guest parsing
// ---------------------------------------------------------------------------------------------

/// The `menel-host` binary Cargo built for this test. `MENEL_HOST_BIN` overrides it (a Windows
/// test executable started from WSL cannot use the Linux-style compile-time path).
fn host_bin() -> Command {
    match std::env::var_os("MENEL_HOST_BIN") {
        Some(p) => Command::new(p),
        None => Command::new(env!("CARGO_BIN_EXE_menel-host")),
    }
}

struct Bin {
    child: Child,
    dir: PathBuf,
}

impl Drop for Bin {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn start_bin(tag: &str, templates: Option<&str>, extra: &[&str]) -> (Bin, String) {
    let name = unique(tag);
    let dir = std::env::temp_dir().join(unique(tag));
    let mut cmd = host_bin();
    cmd.args(["serve", "--name", &name, "--state-dir"])
        .arg(&dir)
        .args(extra)
        .stdin(Stdio::null());
    match templates {
        Some(t) => cmd.env("MENEL_AGENT_TEMPLATES", t),
        None => cmd.env_remove("MENEL_AGENT_TEMPLATES"),
    };
    let child = cmd.spawn().expect("start menel-host");
    let bin = Bin { child, dir };
    let deadline = Instant::now() + WAIT;
    while Connection::connect(&name).is_err() {
        assert!(Instant::now() < deadline, "menel-host did not start");
        thread::sleep(Duration::from_millis(50));
    }
    (bin, name)
}

#[test]
fn env_templates_add_a_kind_to_the_builtins() {
    if skip_without_proc_inspection() {
        return;
    }
    let json = r#"[{"kind":"envagent","match_any":[{"name":"sh"},{"name":"cmd"}]}]"#;
    let (mut bin, name) = start_bin("env", Some(json), &[]);
    let mut c = Client::connect(&name, "c");
    let info = c.spawn(shell_spec("sh"));
    let agent = c.detected("envagent");
    assert_eq!(agent.session, info.id);
    c.send(ClientMsg::Shutdown);
    let status = bin.child.wait().unwrap();
    assert!(status.success());
}

#[test]
fn builtins_still_work_next_to_env_templates() {
    if skip_unix_detection() {
        return;
    }
    let json = r#"[{"kind":"envagent","match_any":[{"argv0":"nomatch-zz"}]}]"#;
    let (mut bin, name) = start_bin("envb", Some(json), &[]);
    let mut c = Client::connect(&name, "c");
    c.spawn(claude_spec("a", "read a"));
    c.detected("claude");
    c.send(ClientMsg::Shutdown);
    assert!(bin.child.wait().unwrap().success());
}

#[test]
fn invalid_env_templates_are_a_usage_error() {
    let out = host_bin()
        .args(["serve", "--name", &unique("badenv"), "--state-dir"])
        .arg(std::env::temp_dir().join(unique("badenv")))
        .env("MENEL_AGENT_TEMPLATES", "[{\"kind\":\"\"}]")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("MENEL_AGENT_TEMPLATES"));
}

#[test]
fn guest_flags_exclude_each_other() {
    let out = host_bin()
        .args(["serve", "--wsl-guest", "/x", "--guest-direct", "/y"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn guest_direct_with_a_missing_binary_fails_the_spawn_cleanly() {
    // `--guest-direct` pointing at a missing binary: the host must report SpawnFailed, not die.
    let (_bin, name) = start_bin("gd", None, &["--guest-direct", "/nonexistent/menel-guest"]);
    let mut c = Client::connect(&name, "c");
    let mut s = shell_spec("w");
    s.kind = SessionKind::Wsl {
        distro: String::new(),
    };
    c.send(ClientMsg::Spawn(s));
    c.expect("SpawnFailed", |m| match m {
        HostMsg::Error {
            code: ErrorCode::SpawnFailed,
            ..
        } => Some(()),
        _ => None,
    });
    c.list(); // the host still answers
}

#[test]
fn guest_direct_runs_wsl_sessions_through_the_real_guest() {
    if skip_unix_detection() {
        return;
    }
    let guest = std::env::var_os("MENEL_GUEST_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/menel-guest")
        });
    if !guest.is_file() {
        println!(
            "SKIP: {} not found (cargo build -p menel-guest)",
            guest.display()
        );
        return;
    }
    let guest = guest.display().to_string();
    let (_bin, name) = start_bin("gd2", None, &["--guest-direct", &guest]);
    let mut c = Client::connect(&name, "c");
    let mut s = spec("w", "sh", &["-c", "exit 7"]);
    s.kind = SessionKind::Wsl {
        distro: String::new(),
    };
    let info = c.spawn(s);
    c.expect("Exited(7) from the guest", |m| match m {
        HostMsg::SessionState {
            session,
            state: SessionState::Exited(Some(7)),
        } if *session == info.id => Some(()),
        _ => None,
    });
}

// ---------------------------------------------------------------------------------------------
// Finished sessions: retention and Forget
// ---------------------------------------------------------------------------------------------

fn exit_session(c: &mut Client, info: &SessionInfo) {
    c.input(info.id, "exit 0\r");
    c.expect("Exited", |m| match m {
        HostMsg::SessionState {
            session,
            state: SessionState::Exited(_),
        } if *session == info.id => Some(()),
        _ => None,
    });
}

#[test]
fn forget_removes_only_finished_sessions() {
    let host = Host::start("forget", "", Limits::default());
    let mut c = host.client("c");
    let live = c.spawn(shell_spec("live"));
    let done = c.spawn(shell_spec("done"));
    exit_session(&mut c, &done);

    // Running: refused.
    c.send(ClientMsg::Forget { session: live.id });
    c.expect("BadRequest", |m| match m {
        HostMsg::Error {
            code: ErrorCode::BadRequest,
            ..
        } => Some(()),
        _ => None,
    });
    // Unknown: refused.
    c.send(ClientMsg::Forget {
        session: SessionId(9999),
    });
    c.expect("UnknownSession", |m| match m {
        HostMsg::Error {
            code: ErrorCode::UnknownSession,
            ..
        } => Some(()),
        _ => None,
    });
    // Finished: gone; the running one stays.
    assert_eq!(c.list().len(), 2);
    c.send(ClientMsg::Forget { session: done.id });
    let left = c.list();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, live.id);
}

#[test]
fn finished_session_drops_engine_and_ring_after_the_retention_but_keeps_metadata() {
    let limits = Limits {
        finished_retain: Duration::from_millis(400),
        ..Limits::default()
    };
    let host = Host::start("retain", "", limits);
    let mut c = host.client("c");
    let s = c.spawn(shell_spec("s"));
    exit_session(&mut c, &s);
    // Within the retention a late client can still attach and gets the final screen.
    let mut early = host.client("early");
    early.send(ClientMsg::Attach {
        session: s.id,
        from_seq: None,
    });
    early.expect("Snapshot while retained", |m| {
        matches!(m, HostMsg::Snapshot { .. }).then_some(())
    });

    // `early` stays attached: nothing is dropped however long it takes.
    thread::sleep(Duration::from_millis(1200));
    let mut also = host.client("also");
    also.send(ClientMsg::Attach {
        session: s.id,
        from_seq: None,
    });
    also.expect("Snapshot while a client is attached", |m| {
        matches!(m, HostMsg::Snapshot { .. }).then_some(())
    });

    // Everybody detaches: the next housekeeping drops the screen, the metadata stays.
    early.send(ClientMsg::Detach { session: s.id });
    also.send(ClientMsg::Detach { session: s.id });
    thread::sleep(Duration::from_millis(1000));
    let mut late = host.client("late");
    late.send(ClientMsg::Attach {
        session: s.id,
        from_seq: None,
    });
    late.expect("attach refused after expiry", |m| match m {
        HostMsg::Error {
            code: ErrorCode::BadRequest,
            ..
        } => Some(()),
        _ => None,
    });
    let listed = late.list();
    assert_eq!(listed.len(), 1);
    assert!(matches!(listed[0].state, SessionState::Exited(_)));
}
