//! Protocol-level tests of `menel-guest --stdio` over real pipes.
#![cfg(target_os = "linux")]

use std::process::{Command, Stdio};
use std::time::Duration;

use menel_ipc::codec::{read_frame, write_frame};
use menel_ipc::msg::guest::{GuestEvent, GuestRequest};
use menel_ipc::msg::{PROTOCOL_VERSION, Size};

fn start() -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_menel-guest"))
        .arg("--stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn hello_spawn_output_exit_then_shutdown() {
    let mut child = start();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let hello: GuestEvent = read_frame(&mut stdout).unwrap().unwrap();
    assert!(matches!(hello, GuestEvent::Hello { version, guest_pid }
        if version == PROTOCOL_VERSION && guest_pid == child.id()));
    write_frame(
        &mut stdin,
        &GuestRequest::Hello {
            version: PROTOCOL_VERSION,
        },
    )
    .unwrap();
    write_frame(
        &mut stdin,
        &GuestRequest::Spawn {
            id: 7,
            argv: vec!["sh".into(), "-c".into(), "echo guest-ok".into()],
            cwd: None,
            env: vec![],
            size: Size { cols: 80, rows: 24 },
        },
    )
    .unwrap();
    let (mut out, mut next_seq) = (Vec::new(), 0);
    let code = loop {
        match read_frame::<_, GuestEvent>(&mut stdout).unwrap().unwrap() {
            GuestEvent::Output { id: 7, seq, bytes } => {
                assert_eq!(seq, next_seq);
                next_seq += 1;
                out.extend(bytes);
            }
            GuestEvent::Exited { id: 7, code } => break code,
            _ => {}
        }
    };
    assert_eq!(code, Some(0));
    assert!(String::from_utf8_lossy(&out).contains("guest-ok"));
    write_frame(&mut stdin, &GuestRequest::Shutdown).unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn version_mismatch_is_rejected() {
    let mut child = start();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let _: GuestEvent = read_frame(&mut stdout).unwrap().unwrap();
    write_frame(
        &mut stdin,
        &GuestRequest::Hello {
            version: PROTOCOL_VERSION + 1,
        },
    )
    .unwrap();
    let ev: GuestEvent = read_frame(&mut stdout).unwrap().unwrap();
    assert!(matches!(ev, GuestEvent::Error { .. }));
    assert_eq!(child.wait().unwrap().code(), Some(1));
}

#[test]
fn stdin_eof_exits_zero() {
    let mut child = start();
    drop(child.stdin.take());
    let t = std::time::Instant::now();
    assert!(child.wait().unwrap().success());
    assert!(t.elapsed() < Duration::from_secs(5));
}
