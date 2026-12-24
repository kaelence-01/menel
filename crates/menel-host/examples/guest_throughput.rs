//! Throughput of the real Windows path: `GuestBackend` over the stdio of `wsl.exe`.
//!
//! Runs `menel-bench plain` inside a WSL session and counts lines by their 10-digit prefix
//! (ADR-0002 Decision 3). Example, from WSL, with the example built for `x86_64-pc-windows-gnu`:
//!
//! ```text
//! guest_throughput.exe --guest-path /home/me/menel/target/release/menel-guest
//! ```
//!
//! `--bench-path` defaults to `menel-bench` next to `--guest-path`.

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use menel_host::backend::{Backend, BackendEvent};
use menel_host::guest::{GuestBackend, GuestConfig, GuestLauncher};
use menel_ipc::msg::{SessionId, SessionKind, SessionSpec, Size};

fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).cloned()
}

fn main() {
    let Some(guest_path) = arg("--guest-path") else {
        eprintln!(
            "usage: guest_throughput --guest-path <linux path> [--bench-path <linux path>] [--distro <name>] [--wsl-exe <path>] [--lines N]"
        );
        std::process::exit(2);
    };
    let bench = arg("--bench-path").unwrap_or_else(|| {
        let dir = guest_path.rsplit_once('/').map_or(".", |(d, _)| d);
        format!("{dir}/menel-bench")
    });
    let lines: u64 = arg("--lines")
        .and_then(|s| s.parse().ok())
        .unwrap_or(200_000);
    let distro = arg("--distro").unwrap_or_default();
    let backend = GuestBackend::new(GuestConfig {
        launcher: GuestLauncher::Wsl {
            wsl_exe: arg("--wsl-exe").unwrap_or_else(|| "wsl.exe".into()),
            guest_path,
            guest_copy: None,
        },
    });
    let spec = SessionSpec {
        name: "throughput".into(),
        kind: SessionKind::Wsl { distro },
        program: bench,
        args: vec![
            "plain".into(),
            "--lines".into(),
            lines.to_string(),
            "--width".into(),
            "100".into(),
        ],
        cwd: None,
        env: vec![],
        size: Size {
            cols: 120,
            rows: 40,
        },
        group: None,
        parent: None,
        declared: false,
        color: None,
    };
    let (tx, rx) = channel();
    let start = Instant::now();
    let _handle = backend.spawn(SessionId(1), &spec, tx).unwrap_or_else(|e| {
        eprintln!("spawn failed: {e}");
        std::process::exit(1);
    });
    let (mut buf, mut chunks, mut first, mut code) = (Vec::new(), 0u64, None, None);
    let deadline = Instant::now() + Duration::from_secs(180);
    while code.is_none() {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(BackendEvent::Output { bytes, .. }) => {
                first.get_or_insert_with(Instant::now);
                chunks += 1;
                buf.extend_from_slice(&bytes);
            }
            Ok(BackendEvent::Exited { code: c, .. }) => code = Some(c),
            Ok(BackendEvent::BackendError { message, .. }) => eprintln!("backend error: {message}"),
            Ok(BackendEvent::Lost { reason, .. }) => {
                eprintln!("session lost: {reason}");
                code = Some(None);
            }
            Ok(_) => {}
            Err(_) => {
                eprintln!("timeout");
                std::process::exit(1);
            }
        }
    }
    let total = start.elapsed().as_secs_f64();
    let streaming = first.map_or(total, |f| f.elapsed().as_secs_f64());

    let (mut next, mut got, mut gaps, mut bad) = (0u64, 0u64, 0u64, 0u64);
    for line in buf.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        let seq = line
            .get(..10)
            .filter(|p| p.iter().all(u8::is_ascii_digit))
            .and_then(|p| std::str::from_utf8(p).ok()?.parse::<u64>().ok());
        match seq {
            Some(s) => {
                got += 1;
                if s != next {
                    gaps += 1;
                }
                next = s + 1;
            }
            None => bad += 1,
        }
    }
    println!(
        "lines {got}/{lines}, gaps {gaps}, bad {bad}, exit {code:?}, chunks {chunks}, bytes {}",
        buf.len()
    );
    println!(
        "total {total:.2}s ({:.0} lines/s incl. guest start), first-byte to exit {streaming:.2}s ({:.0} lines/s, {:.1} MiB/s)",
        got as f64 / total,
        got as f64 / streaming,
        buf.len() as f64 / streaming / 1048576.0
    );
    if got != lines || gaps != 0 || bad != 0 || code != Some(Some(0)) {
        std::process::exit(1);
    }
}
