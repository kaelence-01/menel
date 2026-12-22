//! End-to-end tests: a host runs in-process on a unique transport name and a temp state dir; the
//! test client speaks the real `ClientMsg`/`HostMsg` frames.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use menel_core::{AlacrittyEngine, TerminalEngine};
use menel_host::backend::{Backend, BackendEvent, ExecRequest, SessionHandle};
use menel_host::guest::{GuestBackend, GuestConfig, GuestLauncher};
use menel_host::state::{self, StateFile};
use menel_host::{HostConfig, Limits, run};
use menel_ipc::SeqTracker;
use menel_ipc::codec::{read_frame, write_frame};
use menel_ipc::msg::git::{GitErrorKind, GitInfo};
use menel_ipc::msg::{
    ClientMsg, ErrorCode, FEATURE_ADOPT, FEATURE_GIT, FEATURE_RESTART, FEATURE_SCREEN,
    FEATURE_WORKTREE_ADD, HostMsg, PROTOCOL_VERSION, ProjectColor, SeqCheck, SessionId,
    SessionInfo, SessionKind, SessionSpec, SessionState, Size,
};
use menel_ipc::transport::Connection;

const WAIT: Duration = Duration::from_secs(20);
/// Deadline for the multi-megabyte floods: a `cmd.exe` loop on a busy CI runner can take longer
/// than [`WAIT`].
const FLOOD_WAIT: Duration = Duration::from_secs(120);

fn unique(tag: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "mh-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

fn is_windows() -> bool {
    std::env::consts::OS == "windows"
}

fn shell_spec(name: &str) -> SessionSpec {
    let (program, args) = if is_windows() {
        ("cmd.exe", vec!["/q".to_string()])
    } else {
        ("sh", vec![])
    };
    SessionSpec {
        name: name.into(),
        kind: SessionKind::Native,
        program: program.into(),
        args,
        cwd: None,
        env: vec![],
        size: Size { cols: 80, rows: 24 },
        group: None,
        parent: None,
        declared: false,
        color: None,
    }
}

/// A host running on its own thread.
struct Host {
    name: String,
    dir: PathBuf,
    thread: Option<JoinHandle<std::io::Result<()>>>,
}

impl Host {
    fn start(tag: &str) -> Host {
        let dir = std::env::temp_dir().join(unique(tag));
        Host::start_with(unique(tag), dir, Limits::default())
    }

    fn start_with(name: String, dir: PathBuf, limits: Limits) -> Host {
        let mut cfg = HostConfig::new(name, dir);
        cfg.limits = limits;
        Host::start_config(cfg)
    }

    fn start_config(cfg: HostConfig) -> Host {
        let (name, dir) = (cfg.name.clone(), cfg.state_dir.clone());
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

    /// Asks the host to exit and waits for `run` to return.
    fn shutdown(&mut self) {
        if let Some(t) = self.thread.take() {
            let mut c = self.client("test-shutdown");
            c.send(ClientMsg::Shutdown);
            t.join().unwrap().unwrap();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if !thread::panicking() {
            self.shutdown();
        } else if let Some(_t) = self.thread.take() {
            // Best effort: ask the host to stop, do not wait.
            if let Ok(mut c) = Connection::connect(&self.name) {
                let _ = write_frame(
                    &mut c,
                    &ClientMsg::Hello {
                        version: PROTOCOL_VERSION,
                        client: "x".into(),
                    },
                );
                let _ = write_frame(&mut c, &ClientMsg::Shutdown);
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Client {
    conn: Connection,
    rx: Receiver<HostMsg>,
}

impl Client {
    fn raw(name: &str) -> Connection {
        Connection::connect(name).expect("connect")
    }

    /// Connects, says Hello and waits for the host's Hello.
    fn connect(name: &str, who: &str) -> Client {
        let mut c = Client::connect_no_hello(name);
        c.send(ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            client: who.into(),
        });
        assert!(matches!(c.recv(), HostMsg::Hello { .. }));
        c
    }

    fn connect_no_hello(name: &str) -> Client {
        let conn = Client::raw(name);
        let mut reader = conn.try_clone().unwrap();
        let (tx, rx) = channel();
        thread::spawn(move || {
            while let Ok(Some(m)) = read_frame::<_, HostMsg>(&mut reader) {
                if tx.send(m).is_err() {
                    break;
                }
            }
        });
        Client { conn, rx }
    }

    fn send(&mut self, m: ClientMsg) {
        write_frame(&mut self.conn, &m).unwrap();
    }

    fn recv_timeout(&self, t: Duration) -> Option<HostMsg> {
        match self.rx.recv_timeout(t) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    fn recv(&self) -> HostMsg {
        self.recv_timeout(WAIT)
            .expect("timed out waiting for a message")
    }

    /// Skips messages until `f` returns a value.
    fn expect<T>(&self, f: impl FnMut(&HostMsg) -> Option<T>) -> T {
        self.expect_within(WAIT, f)
    }

    /// [`Client::expect`] with its own deadline.
    fn expect_within<T>(&self, wait: Duration, mut f: impl FnMut(&HostMsg) -> Option<T>) -> T {
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let m = self
                .recv_timeout(left)
                .expect("timed out waiting for the expected message");
            if let Some(v) = f(&m) {
                return v;
            }
        }
    }

    fn spawn_shell(&mut self, name: &str) -> SessionInfo {
        self.send(ClientMsg::Spawn(shell_spec(name)));
        self.expect(|m| match m {
            HostMsg::SessionCreated(i) => Some(i.clone()),
            HostMsg::Error { message, .. } => panic!("spawn failed: {message}"),
            _ => None,
        })
    }

    /// Spawns `spec` and returns the created session, or the error the host answered with.
    fn try_spawn(&mut self, spec: SessionSpec) -> Result<SessionInfo, (ErrorCode, String)> {
        self.send(ClientMsg::Spawn(spec));
        self.expect(|m| match m {
            HostMsg::SessionCreated(i) => Some(Ok(i.clone())),
            HostMsg::Error { code, message } => Some(Err((*code, message.clone()))),
            _ => None,
        })
    }

    fn list(&mut self) -> Vec<SessionInfo> {
        self.send(ClientMsg::List);
        self.expect(|m| match m {
            HostMsg::Sessions(v) => Some(v.clone()),
            _ => None,
        })
    }

    fn input(&mut self, s: SessionId, text: &str) {
        self.send(ClientMsg::Input {
            session: s,
            bytes: text.as_bytes().to_vec(),
        });
    }

    /// Collects `Output` chunks of `s` until the accumulated text contains `needle`.
    fn output_until(&self, s: SessionId, needle: &str) -> Vec<(u64, Vec<u8>)> {
        self.output_until_within(s, needle, WAIT)
    }

    /// [`Client::output_until`] with its own deadline.
    fn output_until_within(
        &self,
        s: SessionId,
        needle: &str,
        wait: Duration,
    ) -> Vec<(u64, Vec<u8>)> {
        let mut chunks = Vec::new();
        let mut text = Vec::new();
        self.expect_within(wait, |m| {
            if let HostMsg::Output {
                session,
                seq,
                bytes,
            } = m
                && *session == s
            {
                chunks.push((*seq, bytes.clone()));
                text.extend_from_slice(bytes);
                // Only the tail can hold a match that is not seen yet; keeps this linear.
                if text.len() > 64 * 1024 + needle.len() {
                    text.drain(..text.len() - 64 * 1024);
                }
                return String::from_utf8_lossy(&text)
                    .contains(needle)
                    .then_some(());
            }
            None
        });
        chunks
    }
}

fn assert_contiguous(start_after: u64, chunks: &[(u64, Vec<u8>)]) {
    let mut t = SeqTracker::starting_after(start_after);
    for (seq, _) in chunks {
        assert_eq!(
            t.observe(*seq),
            SeqCheck::Ok,
            "gap or duplicate at seq {seq}"
        );
    }
}

fn echo_cmd(text: &str) -> String {
    format!("echo {text}\r")
}

#[test]
fn hello_and_version_mismatch() {
    let host = Host::start("hello");
    // Good handshake.
    let mut c = Client::connect_no_hello(&host.name);
    c.send(ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        client: "t".into(),
    });
    match c.recv() {
        HostMsg::Hello {
            version,
            host_pid,
            features,
        } => {
            assert_eq!(version, PROTOCOL_VERSION);
            assert_eq!(
                features,
                [
                    FEATURE_GIT,
                    FEATURE_ADOPT,
                    FEATURE_RESTART,
                    FEATURE_SCREEN,
                    FEATURE_WORKTREE_ADD
                ]
            );
            assert_eq!(host_pid, std::process::id());
        }
        m => panic!("unexpected {m:?}"),
    }
    // Wrong version: error, then the connection closes.
    let mut bad = Client::connect_no_hello(&host.name);
    bad.send(ClientMsg::Hello {
        version: PROTOCOL_VERSION + 1,
        client: "old".into(),
    });
    assert!(matches!(
        bad.recv(),
        HostMsg::Error {
            code: ErrorCode::VersionMismatch,
            ..
        }
    ));
    assert!(bad.recv_timeout(WAIT).is_none(), "connection should close");
    // Anything but Hello first is rejected.
    let mut rude = Client::connect_no_hello(&host.name);
    rude.send(ClientMsg::List);
    assert!(matches!(
        rude.recv(),
        HostMsg::Error {
            code: ErrorCode::BadRequest,
            ..
        }
    ));
}

#[test]
fn unknown_request_is_answered_and_the_connection_survives() {
    use std::io::Write;
    let host = Host::start("unknown");
    let mut c = host.client("test");
    // A well-framed payload with a variant index no `ClientMsg` has.
    c.conn.write_all(&[2, 0, 0, 0, 100, 0]).unwrap();
    c.expect(|m| match m {
        HostMsg::Error {
            code: ErrorCode::BadRequest,
            message,
        } if message == "unknown request" => Some(()),
        _ => None,
    });
    c.send(ClientMsg::List);
    c.expect(|m| matches!(m, HostMsg::Sessions(_)).then_some(()));
}

/// A throwaway repository: `<tmp>/<unique>/repo` with one commit on `main` and a branch `dev`.
/// Dropping it removes the whole folder, worktrees included.
struct Repo {
    base: PathBuf,
    root: PathBuf,
}

fn git_cmd(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

impl Repo {
    /// `None` (after printing why) when `git` is not installed.
    fn new() -> Option<Repo> {
        if !Command::new("git")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            println!("SKIP: git is not installed");
            return None;
        }
        let base = std::env::temp_dir().join(unique("repo"));
        let root = base.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        git_cmd(&root, &["init", "-q"]);
        git_cmd(&root, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        git_cmd(&root, &["add", "a.txt"]);
        git_cmd(&root, &["commit", "-q", "-m", "first"]);
        git_cmd(&root, &["branch", "dev"]);
        Some(Repo { base, root })
    }

    fn git(&self, args: &[&str]) -> String {
        git_cmd(&self.root, args)
    }

    fn path(&self) -> String {
        self.root.display().to_string()
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn same_path(a: &str, b: &Path) -> bool {
    match (Path::new(a).canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

impl Client {
    fn spawn_in(&mut self, kind: SessionKind, cwd: Option<String>) -> SessionId {
        let mut spec = shell_spec("git");
        spec.kind = kind;
        spec.cwd = cwd;
        self.try_spawn(spec).expect("spawn").id
    }

    /// Asks for the status and returns the next `GitStatus` of `s` the host sends.
    fn git_status(&mut self, s: SessionId) -> Option<GitInfo> {
        self.send(ClientMsg::GitStatus { session: s });
        self.next_git_status(s, |_| true)
    }

    fn next_git_status(
        &self,
        s: SessionId,
        mut want: impl FnMut(&Option<GitInfo>) -> bool,
    ) -> Option<GitInfo> {
        self.expect(|m| match m {
            HostMsg::GitStatus { session, info } if *session == s && want(info) => {
                Some(info.clone())
            }
            _ => None,
        })
    }

    fn git_done(&self, s: SessionId) -> Result<String, menel_ipc::msg::git::GitError> {
        self.expect(|m| match m {
            HostMsg::GitDone { session, result } if *session == s => Some(result.clone()),
            _ => None,
        })
    }
}

/// The status cache answers for a second; a test that changes the folder waits it out.
fn let_cache_expire() {
    thread::sleep(Duration::from_millis(1100));
}

#[test]
fn git_on_a_native_session_end_to_end() {
    let Some(repo) = Repo::new() else { return };
    let host = Host::start("git-native");
    let mut c = host.client("test");
    let s = c.spawn_in(SessionKind::Native, Some(repo.path()));

    // The spawn folder serves until the session reports one.
    let info = c.git_status(s).expect("inside a repository");
    assert!(same_path(&info.root, &repo.root), "{}", info.root);
    assert_eq!(info.branch.as_deref(), Some("main"));
    assert_eq!(info.changed, 0);
    assert!(!info.linked);

    std::fs::write(repo.root.join("new.txt"), "x").unwrap();
    let_cache_expire();
    assert_eq!(c.git_status(s).unwrap().changed, 1);

    c.send(ClientMsg::GitBranches { session: s });
    let (local, remote) = c.expect(|m| match m {
        HostMsg::GitBranches {
            session,
            local,
            remote,
            ..
        } if *session == s => Some((local.clone(), remote.clone())),
        _ => None,
    });
    let names: Vec<_> = local.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["dev", "main"]);
    assert!(local.iter().any(|b| b.name == "main" && b.current));
    assert!(remote.is_empty());

    // A modified tracked file refuses the switch.
    std::fs::remove_file(repo.root.join("new.txt")).unwrap();
    std::fs::write(repo.root.join("a.txt"), "two\n").unwrap();
    c.send(ClientMsg::GitSwitch {
        session: s,
        branch: "dev".into(),
    });
    let e = c.git_done(s).unwrap_err();
    assert_eq!(e.kind, GitErrorKind::Uncommitted { changed: 1 });

    repo.git(&["checkout", "--", "."]);
    c.send(ClientMsg::GitSwitch {
        session: s,
        branch: "dev".into(),
    });
    assert_eq!(c.git_done(s).unwrap(), "Switched to dev");
    let info = c
        .next_git_status(s, |i| {
            i.as_ref()
                .is_some_and(|i| i.branch.as_deref() == Some("dev"))
        })
        .unwrap();
    assert_eq!(info.changed, 0);

    // `main` is free now: it gets a worktree next to the repository.
    c.send(ClientMsg::GitWorktree {
        session: s,
        branch: "main".into(),
    });
    let path = c.git_done(s).unwrap();
    let expected = repo.base.join("repo.worktrees").join("main");
    assert!(expected.is_dir());
    assert!(same_path(&path, &expected), "{path}");

    // Asking again finds it, and switching to it is refused with its path.
    c.send(ClientMsg::GitWorktree {
        session: s,
        branch: "main".into(),
    });
    assert_eq!(c.git_done(s).unwrap(), path);
    c.send(ClientMsg::GitSwitch {
        session: s,
        branch: "main".into(),
    });
    match c.git_done(s).unwrap_err().kind {
        GitErrorKind::CheckedOutElsewhere { path } => assert!(same_path(&path, &expected)),
        k => panic!("unexpected {k:?}"),
    }

    // A bad name never reaches git's switch.
    c.send(ClientMsg::GitSwitch {
        session: s,
        branch: "--detach".into(),
    });
    assert_eq!(c.git_done(s).unwrap_err().kind, GitErrorKind::Failed);
    c.send(ClientMsg::GitSwitch {
        session: s,
        branch: "nope".into(),
    });
    assert_eq!(c.git_done(s).unwrap_err().kind, GitErrorKind::NotFound);
    kill_and_forget(&mut c, s);
}

#[test]
fn git_worktree_add_creates_reuses_and_refuses() {
    let Some(repo) = Repo::new() else { return };
    let host = Host::start("git-worktree-add");
    let mut c = host.client("test");
    let s = c.spawn_in(SessionKind::Native, Some(repo.path()));
    let add = |c: &mut Client, branch: &str, base: Option<&str>, reuse: bool| {
        c.send(ClientMsg::GitWorktreeAdd {
            session: s,
            branch: branch.into(),
            base: base.map(str::to_owned),
            reuse,
        });
        c.git_done(s)
    };
    let trees = repo.base.join("repo.worktrees");

    let path = add(&mut c, "feat/new", Some("dev"), false).unwrap();
    assert!(same_path(&path, &trees.join("feat-new")), "{path}");
    assert_eq!(
        repo.git(&["rev-parse", "feat/new"]),
        repo.git(&["rev-parse", "dev"])
    );
    let e = add(&mut c, "feat/new", Some("dev"), false).unwrap_err();
    assert_eq!(e.kind, GitErrorKind::BranchExists);
    let again = add(&mut c, "feat/new", None, true).unwrap();
    assert!(same_path(&again, &trees.join("feat-new")), "{again}");

    let e = add(&mut c, "dev", None, false).unwrap_err();
    assert_eq!(e.kind, GitErrorKind::BranchExists);
    let path = add(&mut c, "dev", None, true).unwrap();
    assert!(same_path(&path, &trees.join("dev")), "{path}");

    let taken = trees.join("taken");
    std::fs::create_dir_all(&taken).unwrap();
    std::fs::write(taken.join("keep.txt"), "x").unwrap();
    match add(&mut c, "taken", Some("main"), false).unwrap_err().kind {
        GitErrorKind::PathExists { path } => assert!(same_path(&path, &taken), "{path}"),
        k => panic!("unexpected {k:?}"),
    }
    assert!(taken.join("keep.txt").is_file());
    // git would create the branch before finding the folder taken; the host checks first.
    assert_eq!(repo.git(&["branch", "--list", "taken"]), "");
    let empty = trees.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert!(matches!(
        add(&mut c, "empty", Some("main"), false).unwrap_err().kind,
        GitErrorKind::PathExists { .. }
    ));

    let e = add(&mut c, "other", Some("nope"), false).unwrap_err();
    assert_eq!(e.kind, GitErrorKind::NotFound);
    assert_eq!(e.message, "base nope not found");
    kill_and_forget(&mut c, s);
}

#[test]
fn git_outside_a_repository_and_without_a_folder() {
    let plain = std::env::temp_dir().join(unique("plain"));
    std::fs::create_dir_all(&plain).unwrap();
    let host = Host::start("git-plain");
    let mut c = host.client("test");
    let inside = c.spawn_in(SessionKind::Native, Some(plain.display().to_string()));
    assert_eq!(c.git_status(inside), None);

    let none = c.spawn_in(SessionKind::Native, None);
    assert_eq!(c.git_status(none), None);
    c.send(ClientMsg::GitBranches { session: none });
    c.expect(|m| match m {
        HostMsg::GitBranches {
            session,
            local,
            remote,
            worktrees,
        } if *session == none => {
            assert!(local.is_empty() && remote.is_empty() && worktrees.is_empty());
            Some(())
        }
        _ => None,
    });
    for req in [
        ClientMsg::GitSwitch {
            session: none,
            branch: "dev".into(),
        },
        ClientMsg::GitWorktree {
            session: none,
            branch: "dev".into(),
        },
    ] {
        c.send(req);
        let e = c.git_done(none).unwrap_err();
        assert_eq!(e.kind, GitErrorKind::Failed);
        assert_eq!(e.message, "this session has not reported its folder");
    }

    c.send(ClientMsg::GitStatus {
        session: SessionId(999),
    });
    c.expect(|m| match m {
        HostMsg::Error {
            code: ErrorCode::UnknownSession,
            ..
        } => Some(()),
        _ => None,
    });
    kill_and_forget(&mut c, inside);
    kill_and_forget(&mut c, none);
    let _ = std::fs::remove_dir_all(&plain);
}

#[test]
fn git_status_is_broadcast_to_every_client() {
    let Some(repo) = Repo::new() else { return };
    let host = Host::start("git-broadcast");
    let mut a = host.client("a");
    let b = host.client("b");
    let s = a.spawn_in(SessionKind::Native, Some(repo.path()));
    let info = a.git_status(s).unwrap();
    let seen = b.next_git_status(s, |_| true).unwrap();
    assert_eq!(seen, info);
    kill_and_forget(&mut a, s);
}

/// The same status through `menel-guest`, started directly (Linux, `cargo build -p
/// menel-guest` first); skipped without the binary.
#[test]
fn git_status_through_the_guest() {
    if std::env::consts::OS != "linux" {
        println!("SKIP: menel-guest runs on Linux only");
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
    let Some(repo) = Repo::new() else { return };
    let dir = std::env::temp_dir().join(unique("git-guest"));
    let mut cfg = HostConfig::new(unique("git-guest"), dir);
    cfg.guest = Some(Box::new(GuestBackend::new(GuestConfig {
        launcher: GuestLauncher::Direct {
            guest_path: guest.display().to_string(),
        },
    })));
    let host = Host::start_config(cfg);
    let mut c = host.client("test");
    let s = c.spawn_in(
        SessionKind::Wsl {
            distro: String::new(),
        },
        Some(repo.path()),
    );
    let info = c.git_status(s).expect("inside a repository");
    assert_eq!(info.branch.as_deref(), Some("main"));
    assert!(same_path(&info.root, &repo.root), "{}", info.root);
    c.send(ClientMsg::GitSwitch {
        session: s,
        branch: "dev".into(),
    });
    assert_eq!(c.git_done(s).unwrap(), "Switched to dev");
    kill_and_forget(&mut c, s);
}

#[test]
fn spawn_attach_input_output_contiguous() {
    let host = Host::start("echo");
    let mut c = host.client("test");
    let info = c.spawn_shell("echo-session");
    assert_eq!(info.state, SessionState::Running);
    assert!(info.pid.is_some());
    c.send(ClientMsg::Attach {
        session: info.id,
        from_seq: None,
    });
    let snap_seq = c.expect(|m| match m {
        HostMsg::Snapshot {
            session, seq, size, ..
        } if *session == info.id => {
            assert_eq!(*size, Size { cols: 80, rows: 24 });
            Some(*seq)
        }
        _ => None,
    });
    c.input(info.id, &echo_cmd("menel-host-ok"));
    let chunks = c.output_until(info.id, "menel-host-ok");
    assert_contiguous(snap_seq, &chunks);
    assert_eq!(c.list().len(), 1);
}

#[test]
fn reattach_replays_without_gaps() {
    let host = Host::start("replay");
    let mut a = host.client("a");
    let info = a.spawn_shell("replay");
    a.send(ClientMsg::Attach {
        session: info.id,
        from_seq: None,
    });
    a.input(info.id, &echo_cmd("menel-first"));
    let chunks = a.output_until(info.id, "menel-first");
    a.send(ClientMsg::Detach { session: info.id });
    // Everything `a` received live up to the detach counts as seen (a real client tracks this
    // with `SeqTracker`); the List answer marks the end of what was sent before the detach.
    let mut last = chunks.last().unwrap().0;
    a.send(ClientMsg::List);
    a.expect(|m| match m {
        HostMsg::Output { seq, .. } => {
            last = last.max(*seq);
            None
        }
        HostMsg::Sessions(_) => Some(()),
        _ => None,
    });
    // An observer shows when the host has produced more output while `a` is detached.
    let mut obs = host.client("obs");
    obs.send(ClientMsg::Attach {
        session: info.id,
        from_seq: Some(0),
    });
    a.input(info.id, &echo_cmd("menel-while-away"));
    obs.output_until(info.id, "menel-while-away");
    a.send(ClientMsg::Attach {
        session: info.id,
        from_seq: Some(last),
    });
    let replay = a.output_until(info.id, "menel-while-away");
    assert_eq!(
        replay[0].0,
        last + 1,
        "replay must start right after from_seq"
    );
    assert_contiguous(last, &replay);
}

#[test]
fn attach_without_seq_sends_a_snapshot_of_the_screen() {
    let host = Host::start("snap");
    let mut a = host.client("a");
    let info = a.spawn_shell("snap");
    a.send(ClientMsg::Attach {
        session: info.id,
        from_seq: None,
    });
    a.input(info.id, &echo_cmd("menel-host-ok"));
    a.output_until(info.id, "menel-host-ok");
    let mut b = host.client("b");
    b.send(ClientMsg::Attach {
        session: info.id,
        from_seq: None,
    });
    let (size, vt) = b.expect(|m| match m {
        HostMsg::Snapshot { size, vt, .. } => Some((*size, vt.clone())),
        _ => None,
    });
    let mut engine = AlacrittyEngine::new(size.cols, size.rows);
    engine.feed(&vt);
    let screen = engine.snapshot_text().join("\n");
    assert!(
        screen.contains("menel-host-ok"),
        "snapshot screen was:\n{screen}"
    );
}

fn screen_text(c: &mut Client, session: SessionId, lines: u32) -> (u64, Vec<String>) {
    c.send(ClientMsg::ScreenText { session, lines });
    c.expect(|m| match m {
        HostMsg::ScreenText {
            session: s,
            seq,
            cols,
            rows,
            lines,
        } if *s == session => {
            assert_eq!((*cols, *rows), (80, 24));
            Some((*seq, lines.clone()))
        }
        HostMsg::Error { message, .. } => panic!("screen failed: {message}"),
        _ => None,
    })
}

/// A row printed by `echo`, possibly after a prompt, as opposed to the echo of the typed command.
fn is_output(line: &str, text: &str) -> bool {
    line.ends_with(text) && !line.contains("echo")
}

/// Polls the visible screen until a line holds `text` as output; returns that screen.
fn wait_screen(c: &mut Client, session: SessionId, text: &str) -> (u64, Vec<String>) {
    let deadline = Instant::now() + WAIT;
    loop {
        let (seq, lines) = screen_text(c, session, 0);
        if lines.iter().any(|l| is_output(l, text)) {
            return (seq, lines);
        }
        assert!(Instant::now() < deadline, "screen was {lines:?}");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn screen_text_returns_the_screen_and_the_scrollback() {
    let host = Host::start("screen");
    let mut c = host.client("test");
    let info = c.spawn_shell("screen");
    c.send(ClientMsg::Attach {
        session: info.id,
        from_seq: None,
    });
    // The first output must not race the tty echo of the commands typed after it, or it shares
    // a line with them; so the rest is typed once it is on screen.
    c.input(info.id, &echo_cmd("screen-line-0"));
    wait_screen(&mut c, info.id, "screen-line-0");
    for i in 1..40 {
        c.input(info.id, &echo_cmd(&format!("screen-line-{i}")));
    }
    c.input(info.id, &echo_cmd("screen-done"));

    let (seq, visible) = wait_screen(&mut c, info.id, "screen-done");
    assert!(seq > 0);
    assert_eq!(visible.len(), 24);
    assert!(
        visible
            .iter()
            .all(|l| !l.contains('\x1b') && !l.ends_with(' ')),
        "{visible:?}"
    );

    assert_eq!(screen_text(&mut c, info.id, 5).1.len(), 5);
    let (_, all) = screen_text(&mut c, info.id, u32::MAX);
    assert!(all.len() > 40, "{}", all.len());
    assert!(all.iter().any(|l| is_output(l, "screen-line-0")), "{all:?}");

    c.send(ClientMsg::ScreenText {
        session: SessionId(999),
        lines: 0,
    });
    assert_eq!(expect_error(&mut c), ErrorCode::UnknownSession);
}

#[test]
fn resize_updates_session_info() {
    let host = Host::start("resize");
    let mut c = host.client("t");
    let info = c.spawn_shell("resize");
    c.send(ClientMsg::Resize {
        session: info.id,
        size: Size {
            cols: 100,
            rows: 30,
        },
    });
    let listed = c.list();
    assert_eq!(
        listed[0].size,
        Size {
            cols: 100,
            rows: 30
        }
    );
    c.send(ClientMsg::Resize {
        session: info.id,
        size: Size { cols: 0, rows: 30 },
    });
    c.expect(|m| {
        matches!(
            m,
            HostMsg::Error {
                code: ErrorCode::BadRequest,
                ..
            }
        )
        .then_some(())
    });
    c.send(ClientMsg::Resize {
        session: SessionId(999),
        size: Size { cols: 10, rows: 10 },
    });
    c.expect(|m| {
        matches!(
            m,
            HostMsg::Error {
                code: ErrorCode::UnknownSession,
                ..
            }
        )
        .then_some(())
    });
}

#[test]
fn forget_broadcasts_session_removed() {
    let host = Host::start("forget");
    let mut a = host.client("a");
    let mut b = host.client("b");
    let info = a.spawn_shell("forget");
    a.send(ClientMsg::Kill { session: info.id });
    a.expect(|m| match m {
        HostMsg::SessionState { session, state }
            if *session == info.id
                && matches!(state, SessionState::Killed | SessionState::Exited(_)) =>
        {
            Some(())
        }
        _ => None,
    });
    a.send(ClientMsg::Forget { session: info.id });
    for c in [&a, &b] {
        c.expect(|m| match m {
            HostMsg::SessionRemoved { session } if *session == info.id => Some(()),
            _ => None,
        });
    }
    assert!(b.list().iter().all(|s| s.id != info.id));
}

#[test]
fn rename_broadcasts_and_updates_the_list() {
    let host = Host::start("rename");
    let mut a = host.client("a");
    let b = host.client("b");
    let info = a.spawn_shell("before");
    a.send(ClientMsg::Rename {
        session: info.id,
        name: "  after ".into(),
    });
    for c in [&a, &b] {
        let name = c.expect(|m| match m {
            HostMsg::SessionRenamed { session, name } if *session == info.id => Some(name.clone()),
            _ => None,
        });
        assert_eq!(name, "after");
    }
    let listed = a.list();
    assert!(listed.iter().any(|s| s.id == info.id && s.name == "after"));
    // Same name again: no error and no broadcast.
    a.send(ClientMsg::Rename {
        session: info.id,
        name: "after".into(),
    });
    assert!(a.list().iter().any(|s| s.name == "after"));
}

fn adopt(session: SessionId, group: &str, name: &str, parent: Option<SessionId>) -> ClientMsg {
    ClientMsg::Adopt {
        session,
        group: group.into(),
        name: name.into(),
        parent,
        color: Some(ProjectColor::Lime),
    }
}

fn expect_error(c: &mut Client) -> ErrorCode {
    c.expect(|m| match m {
        HostMsg::Error { code, .. } => Some(*code),
        HostMsg::SessionUpdated(_) => panic!("adopt was accepted"),
        _ => None,
    })
}

#[test]
fn adopt_updates_and_broadcasts_without_restarting() {
    let host = Host::start("adopt");
    let mut a = host.client("a");
    let b = host.client("b");
    let info = a.spawn_shell("loose");
    a.send(adopt(info.id, " web ", " api ", None));
    for c in [&a, &b] {
        let got = c.expect(|m| match m {
            HostMsg::SessionUpdated(i) if i.id == info.id => Some(i.clone()),
            _ => None,
        });
        assert_eq!(got.group.as_deref(), Some("web"));
        assert_eq!(got.name, "api");
        assert!(got.declared);
        assert_eq!(got.color, Some(ProjectColor::Lime));
        assert_eq!(got.parent, None);
        assert_eq!(got.state, SessionState::Running);
        assert_eq!(got.pid, info.pid);
        assert!(got.last_seq >= info.last_seq);
    }
    let listed = a.list();
    let s = listed.iter().find(|s| s.id == info.id).unwrap();
    assert!(s.declared && s.group.as_deref() == Some("web") && s.name == "api");
    assert_eq!(s.state, SessionState::Running);
}

#[test]
fn adopt_refusals_answer_errors() {
    let host = Host::start("adopt-bad");
    let mut a = host.client("a");
    let one = a.spawn_shell("one");
    let taken = a
        .try_spawn(SessionSpec {
            group: Some("web".into()),
            ..shell_spec("api")
        })
        .unwrap();
    let other = a
        .try_spawn(SessionSpec {
            group: Some("other".into()),
            ..shell_spec("o")
        })
        .unwrap();
    let done = a.spawn_shell("done");
    kill_and_forget_keep(&mut a, done.id);
    let cases = [
        (
            adopt(SessionId(9999), "web", "x", None),
            ErrorCode::UnknownSession,
        ),
        (adopt(done.id, "web", "x", None), ErrorCode::BadRequest),
        (adopt(one.id, "a/b", "x", None), ErrorCode::BadRequest),
        (adopt(one.id, "web", "  ", None), ErrorCode::BadRequest),
        (adopt(one.id, "web", "api", None), ErrorCode::BadRequest),
        (
            adopt(one.id, "web", "x", Some(SessionId(9999))),
            ErrorCode::UnknownSession,
        ),
        (
            adopt(one.id, "web", "x", Some(one.id)),
            ErrorCode::BadRequest,
        ),
        (
            adopt(one.id, "web", "x", Some(other.id)),
            ErrorCode::BadRequest,
        ),
    ];
    for (msg, want) in cases {
        a.send(msg.clone());
        assert_eq!(expect_error(&mut a), want, "{msg:?}");
    }
    let _ = taken;
    let listed = a.list();
    let s = listed.iter().find(|s| s.id == one.id).unwrap();
    assert!(!s.declared && s.group.is_none() && s.name == "one");
}

/// Kills a session and waits until it is no longer active, without forgetting it.
fn kill_and_forget_keep(c: &mut Client, id: SessionId) {
    c.send(ClientMsg::Kill { session: id });
    c.expect(|m| match m {
        HostMsg::SessionState { session, state }
            if *session == id
                && matches!(state, SessionState::Killed | SessionState::Exited(_)) =>
        {
            Some(())
        }
        _ => None,
    });
}

#[test]
fn adopt_name_clash_ignores_finished_sessions() {
    let host = Host::start("adopt-finished");
    let mut a = host.client("a");
    let old = a
        .try_spawn(SessionSpec {
            group: Some("web".into()),
            ..shell_spec("api")
        })
        .unwrap();
    kill_and_forget_keep(&mut a, old.id);
    let one = a.spawn_shell("one");
    a.send(adopt(one.id, "web", "api", None));
    a.expect(|m| match m {
        HostMsg::SessionUpdated(i) if i.id == one.id => Some(()),
        HostMsg::Error { .. } => panic!("refused"),
        _ => None,
    });
}

#[test]
fn adopt_rejects_a_parent_cycle() {
    let host = Host::start("adopt-cycle");
    let mut a = host.client("a");
    let root = a.spawn_shell("root");
    let leaf = a.spawn_shell("leaf");
    a.send(adopt(root.id, "web", "root", None));
    a.send(adopt(leaf.id, "web", "leaf", Some(root.id)));
    for want in [root.id, leaf.id] {
        a.expect(|m| match m {
            HostMsg::SessionUpdated(i) if i.id == want => Some(()),
            HostMsg::Error { .. } => panic!("refused"),
            _ => None,
        });
    }
    a.send(adopt(root.id, "web", "root", Some(leaf.id)));
    assert_eq!(expect_error(&mut a), ErrorCode::BadRequest);
    let listed = a.list();
    let r = listed.iter().find(|s| s.id == root.id).unwrap();
    assert_eq!(r.parent, None);
}

#[test]
fn adopting_a_tree_parent_first_keeps_the_links() {
    let host = Host::start("adopt-tree");
    let mut a = host.client("a");
    let root = a.spawn_shell("root");
    let kid = a.spawn_shell("kid");
    a.send(adopt(root.id, "web", "root", None));
    a.send(adopt(kid.id, "web", "kid", Some(root.id)));
    for want in [root.id, kid.id] {
        a.expect(|m| match m {
            HostMsg::SessionUpdated(i) if i.id == want => Some(()),
            HostMsg::Error { .. } => panic!("refused"),
            _ => None,
        });
    }
    let listed = a.list();
    let k = listed.iter().find(|s| s.id == kid.id).unwrap();
    assert_eq!(k.parent, Some(root.id));
    assert_eq!(k.group.as_deref(), Some("web"));
}

fn kill_and_forget(c: &mut Client, id: SessionId) {
    c.send(ClientMsg::Kill { session: id });
    c.expect(|m| match m {
        HostMsg::SessionState { session, state }
            if *session == id
                && matches!(state, SessionState::Killed | SessionState::Exited(_)) =>
        {
            Some(())
        }
        _ => None,
    });
    c.send(ClientMsg::Forget { session: id });
    c.expect(|m| match m {
        HostMsg::SessionRemoved { session } if *session == id => Some(()),
        _ => None,
    });
}

#[test]
fn spawn_with_unknown_parent_is_refused() {
    let host = Host::start("parent-unknown");
    let mut a = host.client("a");
    let got = a.try_spawn(SessionSpec {
        parent: Some(SessionId(9999)),
        ..shell_spec("child")
    });
    assert_eq!(got.unwrap_err().0, ErrorCode::UnknownSession);
}

#[test]
fn child_inherits_the_group_of_its_parent() {
    let host = Host::start("parent-group");
    let mut a = host.client("a");
    let parent = a
        .try_spawn(SessionSpec {
            group: Some("web".into()),
            ..shell_spec("parent")
        })
        .unwrap();
    let child = a
        .try_spawn(SessionSpec {
            parent: Some(parent.id),
            ..shell_spec("child")
        })
        .unwrap();
    assert_eq!(child.group.as_deref(), Some("web"));
    assert_eq!(child.parent, Some(parent.id));
    let listed = a.list();
    let listed_child = listed.iter().find(|s| s.id == child.id).unwrap();
    assert_eq!(listed_child.group.as_deref(), Some("web"));
}

#[test]
fn child_in_another_group_is_refused() {
    let host = Host::start("parent-other-group");
    let mut a = host.client("a");
    let parent = a
        .try_spawn(SessionSpec {
            group: Some("web".into()),
            ..shell_spec("parent")
        })
        .unwrap();
    let got = a.try_spawn(SessionSpec {
        group: Some("other".into()),
        parent: Some(parent.id),
        ..shell_spec("child")
    });
    assert_eq!(got.unwrap_err().0, ErrorCode::BadRequest);
}

#[test]
fn spawn_with_a_bad_group_name_is_refused() {
    let host = Host::start("group-bad");
    let mut a = host.client("a");
    let got = a.try_spawn(SessionSpec {
        group: Some("a/b".into()),
        ..shell_spec("x")
    });
    assert_eq!(got.unwrap_err().0, ErrorCode::BadRequest);
}

#[test]
fn declared_sessions_cannot_be_renamed() {
    let host = Host::start("rename-declared");
    let mut a = host.client("a");
    let info = a
        .try_spawn(SessionSpec {
            group: Some("web".into()),
            declared: true,
            ..shell_spec("api")
        })
        .unwrap();
    a.send(ClientMsg::Rename {
        session: info.id,
        name: "other".into(),
    });
    let code = a.expect(|m| match m {
        HostMsg::Error { code, .. } => Some(*code),
        HostMsg::SessionRenamed { .. } => panic!("declared session was renamed"),
        _ => None,
    });
    assert_eq!(code, ErrorCode::BadRequest);
}

#[test]
fn rename_unique_only_within_the_group() {
    let host = Host::start("rename-groups");
    let mut a = host.client("a");
    let web = a
        .try_spawn(SessionSpec {
            group: Some("web".into()),
            ..shell_spec("x")
        })
        .unwrap();
    let other = a
        .try_spawn(SessionSpec {
            group: Some("other".into()),
            ..shell_spec("y")
        })
        .unwrap();
    let same = a
        .try_spawn(SessionSpec {
            group: Some("web".into()),
            ..shell_spec("z")
        })
        .unwrap();
    a.send(ClientMsg::Rename {
        session: other.id,
        name: "x".into(),
    });
    a.expect(|m| match m {
        HostMsg::SessionRenamed { session, name } if *session == other.id && name == "x" => {
            Some(())
        }
        HostMsg::Error { message, .. } => panic!("rename across groups failed: {message}"),
        _ => None,
    });
    a.send(ClientMsg::Rename {
        session: same.id,
        name: "x".into(),
    });
    let code = a.expect(|m| match m {
        HostMsg::Error { code, .. } => Some(*code),
        HostMsg::SessionRenamed { .. } => panic!("duplicate name in the same group accepted"),
        _ => None,
    });
    assert_eq!(code, ErrorCode::BadRequest);
    let _ = web;
}

#[test]
fn forgetting_a_parent_clears_parent_of_its_children() {
    let host = Host::start("forget-parent");
    let mut a = host.client("a");
    let parent = a.spawn_shell("parent");
    let child = a
        .try_spawn(SessionSpec {
            parent: Some(parent.id),
            ..shell_spec("child")
        })
        .unwrap();
    kill_and_forget(&mut a, parent.id);
    let listed = a.list();
    let child = listed.iter().find(|s| s.id == child.id).unwrap();
    assert_eq!(child.parent, None);
}

#[test]
fn bell_reaches_attached_and_unattached_clients() {
    let host = Host::start("bell");
    let mut a = host.client("a");
    let b = host.client("b");
    let info = a.spawn_shell("bell");
    a.send(ClientMsg::Attach {
        session: info.id,
        from_seq: None,
    });
    // cmd.exe echoes a raw BEL typed into it; sh needs printf to emit one.
    let ring = if is_windows() {
        "echo \u{7}\r"
    } else {
        "printf '\\a'\r"
    };
    a.input(info.id, ring);
    for c in [&a, &b] {
        c.expect(|m| match m {
            HostMsg::Bell { session } if *session == info.id => Some(()),
            _ => None,
        });
    }
}

#[test]
fn working_dir_reports_broadcast_only_on_change() {
    if is_windows() {
        return;
    }
    let host = Host::start("cwd");
    let mut a = host.client("a");
    // The pause lets `SessionCreated` go out before the first report: under load the host could
    // otherwise read the OSC 7 first and create the session with the reported cwd.
    let script = concat!(
        "sleep 1; ",
        r"printf '\033]7;file://h/tmp/a%%20b\007'; ",
        r"printf '\033]7;file://h/tmp/a%%20b\007'; ",
        r"printf '\033]7;file://h/tmp/c\007'; ",
        "sleep 2",
    );
    let mut spec = shell_spec("cwd");
    spec.args = vec!["-c".into(), script.into()];
    spec.cwd = Some("/".into());
    a.send(ClientMsg::Spawn(spec));
    let info = a.expect(|m| match m {
        HostMsg::SessionCreated(i) => Some(i.clone()),
        HostMsg::Error { message, .. } => panic!("spawn failed: {message}"),
        _ => None,
    });
    assert_eq!(info.cwd.as_deref(), Some("/"));
    let next_cwd = |a: &Client| {
        a.expect(|m| match m {
            HostMsg::SessionCwd { session, cwd } if *session == info.id => Some(cwd.clone()),
            _ => None,
        })
    };
    assert_eq!(next_cwd(&a), "/tmp/a b");
    assert_eq!(next_cwd(&a), "/tmp/c");
    let listed = a.list();
    let s = listed.iter().find(|s| s.id == info.id).unwrap();
    assert_eq!(s.cwd.as_deref(), Some("/tmp/c"));
}

#[test]
fn session_cwd_is_the_absolute_launch_folder_until_reported() {
    let host = Host::start("launch-cwd");
    let mut a = host.client("a");
    let absolute = std::env::temp_dir().to_string_lossy().into_owned();
    for (cwd, shown) in [(absolute.as_str(), Some(absolute.as_str())), (".", None)] {
        let mut spec = shell_spec("launch-cwd");
        spec.cwd = Some(cwd.into());
        let info = a.try_spawn(spec).expect("spawn");
        assert_eq!(info.cwd.as_deref(), shown);
        let listed = a.list();
        let s = listed.iter().find(|s| s.id == info.id).unwrap();
        assert_eq!(s.cwd.as_deref(), shown);
    }
}

#[test]
fn rename_refusals_answer_errors() {
    let host = Host::start("rename-bad");
    let mut a = host.client("a");
    let one = a.spawn_shell("one");
    let two = a.spawn_shell("two");
    let ws = a
        .try_spawn(SessionSpec {
            group: Some("proj".into()),
            declared: true,
            ..shell_spec("api")
        })
        .unwrap();
    let cases = [
        (one.id, "   ", ErrorCode::BadRequest),
        (one.id, "a/b", ErrorCode::BadRequest),
        (one.id, "two", ErrorCode::BadRequest),
        (ws.id, "free", ErrorCode::BadRequest),
        (SessionId(9999), "free", ErrorCode::UnknownSession),
    ];
    for (session, name, want) in cases {
        a.send(ClientMsg::Rename {
            session,
            name: name.into(),
        });
        let got = a.expect(|m| match m {
            HostMsg::Error { code, .. } => Some(*code),
            HostMsg::SessionRenamed { .. } => panic!("{name:?} was accepted"),
            _ => None,
        });
        assert_eq!(got, want, "{name:?}");
    }
    let names: Vec<_> = a.list().into_iter().map(|s| s.name).collect();
    assert!(names.contains(&"one".into()) && names.contains(&"api".into()));
    let _ = two;
}

#[test]
fn kill_ends_the_process() {
    let host = Host::start("kill");
    let mut c = host.client("t");
    let info = c.spawn_shell("kill");
    let pid = info.pid.unwrap();
    c.send(ClientMsg::Kill { session: info.id });
    let state = c.expect(|m| match m {
        HostMsg::SessionState { session, state } if *session == info.id => Some(*state),
        _ => None,
    });
    assert!(
        matches!(state, SessionState::Killed | SessionState::Exited(_)),
        "{state:?}"
    );
    // The process must be gone (skipped where menel-proc cannot snapshot).
    let deadline = Instant::now() + WAIT;
    while let Ok(snap) = menel_proc::snapshot() {
        if !snap.iter().any(|p| p.pid == pid) {
            break;
        }
        assert!(Instant::now() < deadline, "process {pid} is still alive");
        thread::sleep(Duration::from_millis(100));
    }
    assert!(matches!(
        c.list()[0].state,
        SessionState::Killed | SessionState::Exited(_)
    ));
}

#[test]
fn metrics_arrive_about_once_per_second() {
    // Metrics come from process inspection, which macOS lacks until M8.
    if matches!(
        menel_proc::snapshot(),
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported
    ) {
        println!("SKIP: process inspection is not supported on this platform");
        return;
    }
    let host = Host::start("metrics");
    let mut c = host.client("t");
    let info = c.spawn_shell("metrics");
    let mut stamps = Vec::new();
    while stamps.len() < 3 {
        let m = c.expect(|m| match m {
            HostMsg::Metrics(m) => Some(*m),
            _ => None,
        });
        assert_eq!(m.scope, menel_ipc::msg::MetricsScope::Session(info.id));
        assert!(m.procs >= 1);
        stamps.push(Instant::now());
    }
    let gap = stamps[2] - stamps[1];
    assert!(
        gap > Duration::from_millis(500) && gap < Duration::from_millis(2500),
        "metrics gap was {gap:?}"
    );
}

#[test]
fn slow_client_does_not_stall_others() {
    let limits = Limits {
        ring_bytes: 1 << 20,
        queue_msgs: 256,
        queue_bytes: 2 << 20,
        ..Limits::default()
    };
    let dir = std::env::temp_dir().join(unique("slow"));
    let host = Host::start_with(unique("slow"), dir, limits);
    let mut fast = host.client("fast");
    let info = fast.spawn_shell("flood");
    fast.send(ClientMsg::Attach {
        session: info.id,
        from_seq: None,
    });

    // `slow` attaches and then never reads from its socket (no reader thread).
    let mut slow = Client::raw(&host.name);
    let hello = ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        client: "slow".into(),
    };
    write_frame(&mut slow, &hello).unwrap();
    write_frame(
        &mut slow,
        &ClientMsg::Attach {
            session: info.id,
            from_seq: None,
        },
    )
    .unwrap();
    // Make sure the host handled the attach before the flood starts.
    thread::sleep(Duration::from_millis(500));
    fast.list();

    let flood = if is_windows() {
        format!(
            "for /l %i in (1,1,20000) do @echo menel-flood-line-{}\r\necho menel-done-%errorlevel%\r",
            "x".repeat(200)
        )
    } else {
        "yes menel-flood-line | head -c 30000000; echo menel-done-$((20+22))\r".to_string()
    };
    fast.input(info.id, &flood);
    let marker = if is_windows() {
        "menel-done-0"
    } else {
        "menel-done-42"
    };
    let chunks = fast.output_until_within(info.id, marker, FLOOD_WAIT);
    assert_contiguous(chunks[0].0 - 1, &chunks);
    // The host is still responsive.
    assert_eq!(fast.list().len(), 1);

    // `slow` was dropped by the host: once it reads, its stream ends instead of growing forever.
    // (The host already shut the connection down; a late request may fail with a broken pipe.)
    let _ = write_frame(&mut slow, &ClientMsg::List);
    let mut reader = slow.try_clone().unwrap();
    let (tx, rx) = channel();
    thread::spawn(move || {
        while let Ok(Some(m)) = read_frame::<_, HostMsg>(&mut reader) {
            if tx.send(m).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => panic!("slow client was never disconnected"),
        }
    }
}

#[test]
fn dropped_slow_client_is_cut_without_any_further_request() {
    let limits = Limits {
        ring_bytes: 1 << 20,
        queue_msgs: 64,
        queue_bytes: 1 << 20,
        ..Limits::default()
    };
    let dir = std::env::temp_dir().join(unique("cut"));
    let host = Host::start_with(unique("cut"), dir, limits);
    let mut fast = host.client("fast");
    let info = fast.spawn_shell("flood");
    fast.send(ClientMsg::Attach {
        session: info.id,
        from_seq: None,
    });
    // `slow` attaches and never reads and never sends anything else.
    let mut slow = Client::raw(&host.name);
    write_frame(
        &mut slow,
        &ClientMsg::Hello {
            version: PROTOCOL_VERSION,
            client: "slow".into(),
        },
    )
    .unwrap();
    write_frame(
        &mut slow,
        &ClientMsg::Attach {
            session: info.id,
            from_seq: None,
        },
    )
    .unwrap();
    thread::sleep(Duration::from_millis(500));
    fast.list();
    let flood = if is_windows() {
        format!(
            "for /l %i in (1,1,20000) do @echo menel-flood-line-{}\r\necho menel-done-%errorlevel%\r",
            "x".repeat(200)
        )
    } else {
        "yes menel-flood-line | head -c 30000000; echo menel-done-$((20+22))\r".to_string()
    };
    fast.input(info.id, &flood);
    let marker = if is_windows() {
        "menel-done-0"
    } else {
        "menel-done-42"
    };
    fast.output_until_within(info.id, marker, FLOOD_WAIT);

    // The host shut the connection down when it dropped `slow`: reading it ends (after the data
    // already buffered) without `slow` sending anything.
    let mut reader = slow.try_clone().unwrap();
    let (tx, rx) = channel();
    thread::spawn(move || {
        while let Ok(Some(_)) = read_frame::<_, HostMsg>(&mut reader) {}
        let _ = tx.send(());
    });
    assert!(
        rx.recv_timeout(WAIT).is_ok(),
        "the dropped client's connection was never closed by the host"
    );
}

#[test]
fn restart_marks_running_sessions_lost() {
    let dir = std::env::temp_dir().join(unique("lost"));
    std::fs::create_dir_all(&dir).unwrap();
    let mk = |id: u64, state| SessionInfo {
        id: SessionId(id),
        name: format!("old-{id}"),
        kind: SessionKind::Native,
        state,
        size: Size { cols: 80, rows: 24 },
        created_ms: 1,
        pid: Some(4242),
        last_seq: 10,
        cwd: None,
        group: None,
        parent: None,
        declared: false,
        color: None,
    };
    let file = StateFile {
        version: 1,
        next_session_id: 8,
        next_agent_id: 1,
        next_attention_id: 1,
        sessions: vec![
            mk(5, SessionState::Running),
            mk(6, SessionState::Booting),
            mk(7, SessionState::Exited(Some(0))),
        ],
        launches: Default::default(),
    };
    state::save(&dir, &file).unwrap();

    let mut host = Host::start_with(unique("lost"), dir.clone(), Limits::default());
    let mut c = host.client("t");
    let listed = c.list();
    let states: Vec<_> = listed.iter().map(|s| (s.id.0, s.state)).collect();
    assert_eq!(
        states,
        vec![
            (5, SessionState::Lost),
            (6, SessionState::Lost),
            (7, SessionState::Exited(Some(0)))
        ]
    );
    assert!(
        listed
            .iter()
            .all(|s| s.state == SessionState::Exited(Some(0)) || s.pid.is_none())
    );
    // Lost sessions cannot be attached; ids are never reused.
    c.send(ClientMsg::Attach {
        session: SessionId(5),
        from_seq: None,
    });
    c.expect(|m| {
        matches!(
            m,
            HostMsg::Error {
                code: ErrorCode::BadRequest,
                ..
            }
        )
        .then_some(())
    });
    let fresh = c.spawn_shell("fresh");
    assert_eq!(fresh.id, SessionId(8));
    drop(c);
    host.shutdown();

    // A second restart on the same directory keeps the history and the allocator.
    let mut host2 = Host::start_with(unique("lost2"), dir.clone(), Limits::default());
    let mut c2 = host2.client("t");
    let listed = c2.list();
    assert_eq!(listed.len(), 4);
    assert_eq!(listed[3].id, SessionId(8));
    assert_eq!(listed[3].state, SessionState::Killed);
    assert_eq!(c2.spawn_shell("again").id, SessionId(9));
    drop(c2);
    host2.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

/// WSL backend whose sessions are lost (like a dying guest) right after they start.
struct LosingBackend;

struct IdleHandle;

impl SessionHandle for IdleHandle {
    fn write(&self, _: &[u8]) -> std::io::Result<()> {
        Ok(())
    }
    fn resize(&self, _: Size) -> std::io::Result<()> {
        Ok(())
    }
    fn kill(&self) -> std::io::Result<()> {
        Ok(())
    }
    fn pid(&self) -> Option<u32> {
        None
    }
    fn exec(&self, _: &ExecRequest) -> std::io::Result<menel_proc::ExecOutput> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

impl Backend for LosingBackend {
    fn name(&self) -> &'static str {
        "losing"
    }

    fn spawn(
        &self,
        session: SessionId,
        _: &SessionSpec,
        events: std::sync::mpsc::Sender<BackendEvent>,
    ) -> std::io::Result<Box<dyn SessionHandle>> {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            let _ = events.send(BackendEvent::Lost {
                session,
                reason: "guest process exited (exit status: 1)".into(),
            });
        });
        Ok(Box::new(IdleHandle))
    }
}

#[test]
fn backend_loss_marks_the_session_lost() {
    let mut cfg = HostConfig::new(
        unique("losing"),
        std::env::temp_dir().join(unique("losing")),
    );
    cfg.guest = Some(Box::new(LosingBackend));
    let mut host = Host::start_config(cfg);
    let mut c = host.client("t");
    let mut spec = shell_spec("wsl");
    spec.kind = SessionKind::Wsl {
        distro: "Ubuntu".into(),
    };
    c.send(ClientMsg::Spawn(spec));
    let id = c.expect(|m| match m {
        HostMsg::SessionCreated(i) => Some(i.id),
        HostMsg::Error { message, .. } => panic!("spawn failed: {message}"),
        _ => None,
    });
    let state = c.expect(|m| match m {
        HostMsg::SessionState { session, state } if *session == id => Some(*state),
        _ => None,
    });
    assert_eq!(state, SessionState::Lost);
    // Input to it is refused like for any finished session.
    c.input(id, "x");
    c.expect(|m| matches!(m, HostMsg::Error { .. }).then_some(()));
    drop(c);
    host.shutdown();
}

#[test]
fn second_host_on_same_name_fails() {
    let host = Host::start("dup");
    let dir2 = std::env::temp_dir().join(unique("dup2"));
    let err = run(HostConfig::new(host.name.clone(), dir2.clone())).expect_err("must not start");
    assert_eq!(err.kind(), ErrorKind::AddrInUse, "{err}");
    let _ = std::fs::remove_dir_all(dir2);
}

#[test]
fn wsl_spawn_without_backend_fails_cleanly() {
    let host = Host::start("nowsl");
    let mut c = host.client("t");
    let mut spec = shell_spec("wsl");
    spec.kind = SessionKind::Wsl {
        distro: "Debian".into(),
    };
    c.send(ClientMsg::Spawn(spec));
    c.expect(|m| {
        matches!(
            m,
            HostMsg::Error {
                code: ErrorCode::SpawnFailed,
                ..
            }
        )
        .then_some(())
    });
    let mut bad = shell_spec("bad");
    bad.program = "menel-no-such-program".into();
    c.send(ClientMsg::Spawn(bad));
    c.expect(|m| {
        matches!(
            m,
            HostMsg::Error {
                code: ErrorCode::SpawnFailed,
                ..
            }
        )
        .then_some(())
    });
    assert!(
        c.list().is_empty(),
        "failed spawns must not leave sessions behind"
    );
}

/// Collects the messages about a restart of `old` until it is removed, in arrival order.
fn restart_events(c: &Client, old: SessionId) -> Vec<HostMsg> {
    let mut seen = Vec::new();
    loop {
        let m = c.recv();
        if let HostMsg::Error { message, .. } = &m {
            panic!("restart failed: {message}");
        }
        let done = matches!(&m, HostMsg::SessionRemoved { session } if *session == old);
        if matches!(
            m,
            HostMsg::SessionCreated(_)
                | HostMsg::SessionReplaced { .. }
                | HostMsg::SessionUpdated(_)
                | HostMsg::SessionRemoved { .. }
        ) {
            seen.push(m);
        }
        if done {
            return seen;
        }
    }
}

#[test]
fn restart_replaces_a_finished_session_and_moves_its_children() {
    let host = Host::start("restart");
    let mut a = host.client("a");
    let main = a
        .try_spawn(SessionSpec {
            group: Some("web".into()),
            ..shell_spec("main")
        })
        .unwrap();
    let child = a
        .try_spawn(SessionSpec {
            parent: Some(main.id),
            ..shell_spec("child")
        })
        .unwrap();
    kill_and_forget_keep(&mut a, main.id);
    // Connected now, so its queue holds nothing from before the restart.
    let b = host.client("b");
    a.send(ClientMsg::Restart { session: main.id });
    for c in [&a, &b] {
        let seen = restart_events(c, main.id);
        let HostMsg::SessionCreated(new) = &seen[0] else {
            panic!("the new session comes first: {seen:?}");
        };
        assert_ne!(new.id, main.id, "ids are never reused");
        assert_eq!(
            (new.name.as_str(), new.group.as_deref()),
            ("main", Some("web"))
        );
        assert_eq!(
            seen[1],
            HostMsg::SessionReplaced {
                old: main.id,
                new: new.id
            }
        );
        assert!(seen.iter().any(|m| matches!(m,
            HostMsg::SessionUpdated(i) if i.id == child.id && i.parent == Some(new.id))));
        assert_eq!(
            seen.last(),
            Some(&HostMsg::SessionRemoved { session: main.id })
        );
    }
    let listed = a.list();
    assert!(listed.iter().all(|s| s.id != main.id));
    let new = listed.iter().find(|s| s.name == "main").unwrap().id;
    a.send(ClientMsg::Attach {
        session: new,
        from_seq: None,
    });
    a.input(new, &echo_cmd("restarted-ok"));
    a.output_until(new, "restarted-ok");
}

#[test]
fn restart_refuses_a_running_or_unknown_session() {
    let host = Host::start("restart-refused");
    let mut a = host.client("a");
    let running = a.spawn_shell("busy");
    a.send(ClientMsg::Restart {
        session: running.id,
    });
    assert_eq!(expect_error(&mut a), ErrorCode::BadRequest);
    a.send(ClientMsg::Restart {
        session: SessionId(999),
    });
    assert_eq!(expect_error(&mut a), ErrorCode::UnknownSession);
}

#[test]
fn a_lost_session_restarts_with_the_launch_kept_in_state() {
    let dir = std::env::temp_dir().join(unique("restart-lost"));
    let mut host = Host::start_with(unique("restart-lost"), dir.clone(), Limits::default());
    let mut a = host.client("a");
    let mut spec = shell_spec("kept");
    spec.env = vec![("MENEL_TEST_SECRET".into(), "s3cret".into())];
    let kept = a.try_spawn(spec).unwrap();
    drop(a);
    host.shutdown();

    let text = std::fs::read_to_string(dir.join(state::STATE_FILE)).unwrap();
    assert!(text.contains("launches"), "{text}");
    assert!(!text.contains("s3cret"), "the environment is never written");
    let mut file = state::load(&dir).unwrap();
    assert_eq!(file.launches[&kept.id.0].program, shell_spec("x").program);
    // As if the host had died with the session running, plus a native session from a host
    // that kept no launches.
    for s in &mut file.sessions {
        s.state = SessionState::Running;
    }
    let mut old = file.sessions[0].clone();
    old.id = SessionId(file.next_session_id);
    old.name = "older".into();
    file.next_session_id += 1;
    file.sessions.push(old.clone());
    state::save(&dir, &file).unwrap();

    let host2 = Host::start_with(unique("restart-lost2"), dir.clone(), Limits::default());
    let mut c = host2.client("c");
    c.send(ClientMsg::Restart { session: kept.id });
    let seen = restart_events(&c, kept.id);
    assert!(matches!(&seen[0], HostMsg::SessionCreated(i) if i.name == "kept"));
    c.send(ClientMsg::Restart { session: old.id });
    assert_eq!(expect_error(&mut c), ErrorCode::BadRequest);
}
