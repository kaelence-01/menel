//! `GuestBackend` against a real `menel-guest` (direct launch), through the `Backend` trait.
//!
//! Needs the guest binary: `cargo build -p menel-guest`, or point `MENEL_GUEST_PATH` at one.
//! Without it, or on a system other than Linux, every test prints `SKIP` and passes.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use menel_host::backend::{Backend, BackendEvent, SessionHandle};
use menel_host::guest::{GuestBackend, GuestConfig, GuestLauncher};
use menel_ipc::msg::{MetricsScope, SessionId, SessionKind, SessionSpec, Size};

const WAIT: Duration = Duration::from_secs(10);

fn guest_path() -> PathBuf {
    std::env::var_os("MENEL_GUEST_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/menel-guest")
        })
}

fn backend() -> Option<GuestBackend> {
    // `menel-guest` is a Linux program (it runs inside WSL): a direct launch only works on Linux.
    if std::env::consts::OS != "linux" {
        println!("SKIP: menel-guest runs on Linux only");
        return None;
    }
    let path = guest_path();
    if !path.is_file() {
        println!(
            "SKIP: {} not found (cargo build -p menel-guest)",
            path.display()
        );
        return None;
    }
    Some(GuestBackend::new(GuestConfig {
        launcher: GuestLauncher::Direct {
            guest_path: path.display().to_string(),
        },
    }))
}

fn spec(program: &str, args: &[&str]) -> SessionSpec {
    SessionSpec {
        name: "test".into(),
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

struct Run {
    handle: Box<dyn SessionHandle>,
    rx: Receiver<BackendEvent>,
    output: String,
}

fn start(b: &GuestBackend, id: u64, program: &str, args: &[&str]) -> Run {
    let (tx, rx) = channel();
    let handle = b.spawn(SessionId(id), &spec(program, args), tx).unwrap();
    Run {
        handle,
        rx,
        output: String::new(),
    }
}

impl Run {
    /// Consumes events until `pred` returns true for one; accumulates output.
    fn until(
        &mut self,
        what: &str,
        mut pred: impl FnMut(&BackendEvent, &str) -> bool,
    ) -> BackendEvent {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let ev = self.rx.recv_timeout(left).unwrap_or_else(|_| {
                panic!(
                    "timeout waiting for {what}; output so far {:?}",
                    self.output
                )
            });
            if let BackendEvent::Output { bytes, .. } = &ev {
                self.output.push_str(&String::from_utf8_lossy(bytes));
            }
            if pred(&ev, &self.output) {
                return ev;
            }
        }
    }

    fn until_output(&mut self, needle: &str) {
        self.until(needle, |_, out| out.contains(needle));
    }

    fn until_exit(&mut self) -> Option<i32> {
        match self.until("Exited", |e, _| matches!(e, BackendEvent::Exited { .. })) {
            BackendEvent::Exited { code, .. } => code,
            _ => unreachable!(),
        }
    }
}

fn sleeper_alive(arg: &str) -> bool {
    menel_proc::snapshot()
        .unwrap()
        .iter()
        .any(|e| e.argv.as_deref() == Some(&["sleep".to_string(), arg.to_string()]))
}

fn wait_sleeper(arg: &str, alive: bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while sleeper_alive(arg) != alive {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[test]
fn echo_output_and_exit() {
    let Some(b) = backend() else { return };
    assert_eq!(b.name(), "guest");
    let mut r = start(&b, 1, "sh", &["-c", "echo guest-ok"]);
    assert_eq!(r.until_exit(), Some(0));
    assert!(r.output.contains("guest-ok"), "{:?}", r.output);
}

#[test]
fn interactive_input() {
    let Some(b) = backend() else { return };
    let mut r = start(&b, 1, "bash", &["--norc"]);
    r.handle.write(b"echo $((6*7))marker\n").unwrap();
    r.until_output("42marker");
    r.handle.write(b"exit 5\n").unwrap();
    assert_eq!(r.until_exit(), Some(5));
}

#[test]
fn resize_reaches_the_pty() {
    let Some(b) = backend() else { return };
    let mut r = start(&b, 1, "bash", &["--norc"]);
    r.handle.write(b"stty size\n").unwrap();
    r.until_output("24 80\r\n");
    r.handle
        .resize(Size {
            cols: 132,
            rows: 40,
        })
        .unwrap();
    r.handle.write(b"stty size\n").unwrap();
    r.until_output("40 132\r\n");
    r.handle.write(b"exit\n").unwrap();
    r.until_exit();
}

#[test]
fn kill_takes_down_the_tree() {
    let Some(b) = backend() else { return };
    assert!(!sleeper_alive("84.1"), "stale marker process");
    let mut r = start(&b, 1, "sh", &["-c", "sleep 84.1 & wait"]);
    assert!(wait_sleeper("84.1", true), "sleep never started");
    r.handle.kill().unwrap();
    r.until_exit();
    assert!(wait_sleeper("84.1", false), "descendant survived kill");
    r.handle.kill().unwrap(); // idempotent
}

#[test]
fn metrics_and_proctree_events() {
    let Some(b) = backend() else { return };
    assert!(!sleeper_alive("84.2"), "stale marker process");
    let mut r = start(&b, 7, "sh", &["-c", "sleep 84.2 & wait"]);
    assert_eq!(r.handle.pid(), None, "no tree observed yet");
    let tree = r.until("ProcTree", |e, _| {
        matches!(e, BackendEvent::ProcTree { .. })
    });
    let BackendEvent::ProcTree { session, procs } = tree else {
        unreachable!()
    };
    assert_eq!(session, SessionId(7));
    assert_eq!(procs[0].name, "sh");
    assert_eq!(procs[0].argv.as_deref().unwrap()[0], "sh");
    assert!(
        procs
            .iter()
            .any(|p| p.name == "sleep" && p.ppid == procs[0].pid)
    );
    assert_eq!(r.handle.pid(), Some(procs[0].pid));
    let m = r.until("Metrics", |e, _| matches!(e, BackendEvent::Metrics { .. }));
    let BackendEvent::Metrics { session, metrics } = m else {
        unreachable!()
    };
    assert_eq!(session, SessionId(7));
    assert_eq!(metrics.scope, MetricsScope::Session(SessionId(7)));
    assert!(metrics.procs >= 2 && metrics.rss_bytes > 0, "{metrics:?}");
    r.handle.kill().unwrap();
    r.until_exit();
}

#[test]
fn guest_death_ends_sessions_and_next_spawn_restarts() {
    let Some(b) = backend() else { return };
    assert!(!sleeper_alive("84.3"), "stale marker process");
    let mut r = start(&b, 1, "sh", &["-c", "sleep 84.3 & wait"]);
    assert!(wait_sleeper("84.3", true), "sleep never started");
    let pids = b.guest_pids();
    assert_eq!(pids.len(), 1);
    // The guest is our own child: kill exactly that pid.
    let status = std::process::Command::new("kill")
        .args(["-9", &pids[0].to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let lost = r.until("Lost", |e, _| matches!(e, BackendEvent::Lost { .. }));
    let BackendEvent::Lost { session, reason } = lost else {
        unreachable!()
    };
    assert_eq!(session, SessionId(1));
    // Killed with SIGKILL: the reason carries the guest's real exit status, not a kill of ours.
    assert!(reason.contains("guest process exited"), "{reason}");
    // The session's PTY closed with the guest, so its tree gets SIGHUP.
    assert!(
        wait_sleeper("84.3", false),
        "session tree survived the guest"
    );

    let mut r2 = start(&b, 2, "sh", &["-c", "echo again"]);
    assert_eq!(r2.until_exit(), Some(0));
    assert!(r2.output.contains("again"));
    let new_pids = b.guest_pids();
    assert_eq!(new_pids.len(), 1);
    assert_ne!(new_pids[0], pids[0], "a fresh guest must have been started");
}
