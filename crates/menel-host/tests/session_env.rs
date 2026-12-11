//! `MENEL_SESSION_ID` reaches every spawned session so agent hooks can run `menel-cli notify`
//! without `--session`. A host runs in-process; the test client speaks the real frames.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use menel_host::{HostConfig, run};
use menel_ipc::codec::{read_frame, write_frame};
use menel_ipc::msg::{
    ClientMsg, HostMsg, PROTOCOL_VERSION, SessionId, SessionKind, SessionSpec, Size,
};
use menel_ipc::transport::Connection;

const WAIT: Duration = Duration::from_secs(20);

fn unique(tag: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "mse-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

fn is_windows() -> bool {
    std::env::consts::OS == "windows"
}

fn spec(env: Vec<(String, String)>) -> SessionSpec {
    let (program, args) = if is_windows() {
        ("cmd.exe", vec!["/q".to_string()])
    } else {
        ("sh", vec![])
    };
    SessionSpec {
        name: "env".into(),
        kind: SessionKind::Native,
        program: program.into(),
        args,
        cwd: None,
        env,
        size: Size { cols: 80, rows: 24 },
        group: None,
        parent: None,
        declared: false,
        color: None,
    }
}

/// Spawns a shell with `env`, asks it to print `MENEL_SESSION_ID` and returns the session id and
/// everything the session printed up to the answer.
fn run_session(env: Vec<(String, String)>) -> (SessionId, String) {
    let name = unique("e");
    let dir = std::env::temp_dir().join(unique("e"));
    let cfg = HostConfig::new(name.clone(), dir.clone());
    let host = thread::spawn(move || run(cfg));
    let deadline = Instant::now() + WAIT;
    while Connection::connect(&name).is_err() {
        assert!(Instant::now() < deadline, "host did not start");
        thread::sleep(Duration::from_millis(50));
    }

    let mut conn = Connection::connect(&name).expect("connect");
    let mut reader = conn.try_clone().unwrap();
    let (tx, rx) = channel();
    thread::spawn(move || {
        while let Ok(Some(m)) = read_frame::<_, HostMsg>(&mut reader) {
            if tx.send(m).is_err() {
                break;
            }
        }
    });
    let hello = ClientMsg::Hello {
        version: PROTOCOL_VERSION,
        client: "env-test".into(),
    };
    write_frame(&mut conn, &hello).unwrap();
    write_frame(&mut conn, &ClientMsg::Spawn(spec(env))).unwrap();

    let mut id = None;
    let mut seen = String::new();
    let deadline = Instant::now() + WAIT;
    // The typed command echoes the unexpanded variable name, so only the expanded answer
    // (`SID=<digits>`) can match.
    let var = if is_windows() {
        "%MENEL_SESSION_ID%"
    } else {
        "$MENEL_SESSION_ID"
    };
    let answered = |s: &str| {
        s.split("SID=")
            .skip(1)
            .any(|rest| rest.starts_with(|c: char| c.is_ascii_digit() || c == 'x'))
    };
    while Instant::now() < deadline && !answered(&seen) {
        let Ok(m) = rx.recv_timeout(Duration::from_millis(200)) else {
            continue;
        };
        match m {
            HostMsg::SessionCreated(info) => {
                id = Some(info.id);
                let attach = ClientMsg::Attach {
                    session: info.id,
                    from_seq: Some(0),
                };
                write_frame(&mut conn, &attach).unwrap();
                let cmd = format!("echo SID={var}\r");
                let input = ClientMsg::Input {
                    session: info.id,
                    bytes: cmd.into_bytes(),
                };
                write_frame(&mut conn, &input).unwrap();
            }
            HostMsg::Output { bytes, .. } => seen.push_str(&String::from_utf8_lossy(&bytes)),
            HostMsg::Error { message, .. } => panic!("host error: {message}"),
            _ => {}
        }
    }
    write_frame(&mut conn, &ClientMsg::Shutdown).unwrap();
    host.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (id.expect("session created"), seen)
}

#[test]
fn session_gets_its_id_in_the_environment() {
    let (id, seen) = run_session(Vec::new());
    assert!(
        seen.contains(&format!("SID={}", id.0)),
        "session id {} not found in output: {seen:?}",
        id.0
    );
}

#[test]
fn an_explicit_value_is_kept() {
    let (_, seen) = run_session(vec![("MENEL_SESSION_ID".into(), "x42".into())]);
    assert!(seen.contains("SID=x42"), "output: {seen:?}");
}
