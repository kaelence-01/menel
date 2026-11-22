//! Integration tests against the real `menel-host` binary.
//!
//! `CARGO_BIN_EXE_*` only exists for binaries of this package, so the host binary is looked up
//! next to the test executable (`target/<profile>/menel-host`) and built on demand.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use menel_client::{Client, ClientError, HostLaunch, Recv, ensure_host};
use menel_ipc::msg::ClientMsg;
use menel_ipc::transport::Connection;

fn unique(tag: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "mcl-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

fn host_exe() -> PathBuf {
    let mut dir = std::env::current_exe().unwrap();
    dir.pop(); // deps/
    dir.pop(); // <profile>/
    let exe = dir.join(format!("menel-host{}", std::env::consts::EXE_SUFFIX));
    if !exe.exists() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let st = Command::new(cargo)
            .args(["build", "-p", "menel-host"])
            .status()
            .expect("run cargo build -p menel-host");
        assert!(st.success(), "cargo build -p menel-host failed");
    }
    assert!(exe.exists(), "{} not found", exe.display());
    exe
}

/// Shuts the host down when dropped, even if the test panics.
struct Guard {
    name: String,
    dir: PathBuf,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Ok(mut c) = Client::connect(&self.name, "test:guard") {
            let _ = c.send(ClientMsg::Shutdown);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while Connection::connect(&self.name).is_ok() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn ensure_host_starts_then_reuses() {
    let name = unique("auto");
    let dir = std::env::temp_dir().join(&name);
    let _guard = Guard {
        name: name.clone(),
        dir: dir.clone(),
    };
    let launch = HostLaunch {
        exe: host_exe(),
        args: vec![
            "serve".into(),
            "--name".into(),
            name.clone(),
            "--state-dir".into(),
            dir.to_string_lossy().into_owned(),
        ],
    };
    let (mut first, started) =
        ensure_host(&name, "test:first", &launch, Duration::from_secs(20)).unwrap();
    assert!(started);
    assert!(first.host_pid > 0);
    let (second, started) =
        ensure_host(&name, "test:second", &launch, Duration::from_secs(20)).unwrap();
    assert!(!started);
    assert_eq!(second.host_pid, first.host_pid);

    first.send(ClientMsg::Shutdown).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Connection::connect(&name).is_ok() {
        assert!(Instant::now() < deadline, "host did not exit");
        thread::sleep(Duration::from_millis(50));
    }
    assert!(matches!(
        first.recv(Duration::from_secs(5)),
        Recv::Msg(_) | Recv::Closed
    ));
}

#[test]
fn connect_without_host_is_no_host() {
    let name = unique("none");
    assert!(matches!(
        Client::connect(&name, "test"),
        Err(ClientError::NoHost(_))
    ));
}

#[test]
fn ensure_host_reports_a_host_that_exits_early() {
    let name = unique("dead");
    let launch = HostLaunch {
        exe: host_exe(),
        args: vec!["--definitely-not-an-option".into()],
    };
    let r = ensure_host(&name, "test", &launch, Duration::from_millis(600));
    assert!(matches!(r, Err(ClientError::Io(_))), "{:?}", r.err());
}
