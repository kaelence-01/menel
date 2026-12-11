//! Acceptance harness (`menel-guest spike`).
//!
//! Starts this same binary as `menel-guest --stdio` over plain pipes (the transport the host
//! uses, ADR-0002) and drives it as a host would. Every test prints a PASS/FAIL line with
//! numbers; the process exits non-zero if any test fails.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use menel_ipc::codec::{Frame, read_message, write_frame};
use menel_ipc::msg::guest::{GuestEvent, GuestRequest, ProcEntry};
use menel_ipc::msg::{PROTOCOL_VERSION, Size};

type TestResult = Result<String, String>;
type TestFn = fn(&Ctx) -> TestResult;

const SUSTAINED_LINES: u64 = 200_000;
const SUSTAINED_WIDTH: u64 = 100;

struct Ctx {
    guest: PathBuf,
    bench: PathBuf,
}

#[derive(Clone, Copy)]
struct MetricSample {
    at: Instant,
    cpu_ms: u64,
    rss_bytes: u64,
    procs: u32,
}

#[derive(Default)]
struct Stream {
    buf: Vec<u8>,
    exit: Option<Option<i32>>,
    next_seq: u64,
    frames: u64,
    frame_gaps: u64,
    metrics: Vec<MetricSample>,
    trees: Vec<Vec<ProcEntry>>,
}

/// A host-side connection to one guest process, demultiplexed into per-session state.
struct Hub {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<GuestEvent>,
    streams: HashMap<u64, Stream>,
    guest_pid: u32,
}

fn size(cols: u16, rows: u16) -> Size {
    Size { cols, rows }
}

impl Hub {
    fn start(guest: &Path) -> Result<Self, String> {
        let mut child = Command::new(guest)
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", guest.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let mut stdout = child.stdout.take().ok_or("no stdout")?;
        let (tx, rx) = sync_channel::<GuestEvent>(256);
        thread::spawn(move || {
            while let Ok(Some(frame)) = read_message::<_, GuestEvent>(&mut stdout) {
                if let Frame::Msg(event) = frame
                    && tx.send(event).is_err()
                {
                    break;
                }
            }
        });
        let mut hub = Self {
            child,
            stdin: Some(stdin),
            rx,
            streams: HashMap::new(),
            guest_pid: 0,
        };
        hub.send(&GuestRequest::Hello {
            version: PROTOCOL_VERSION,
        })?;
        match hub.rx.recv_timeout(Duration::from_secs(5)) {
            Ok(GuestEvent::Hello { version, guest_pid }) if version == PROTOCOL_VERSION => {
                hub.guest_pid = guest_pid;
                Ok(hub)
            }
            other => Err(format!("bad first frame from guest: {other:?}")),
        }
    }

    fn send(&mut self, req: &GuestRequest) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("stdin closed")?;
        write_frame(stdin, req).map_err(|e| format!("send: {e}"))
    }

    fn spawn(&mut self, id: u64, cols: u16, rows: u16, argv: &[&str]) -> Result<(), String> {
        self.streams.insert(id, Stream::default());
        self.send(&GuestRequest::Spawn {
            id,
            argv: argv.iter().map(|s| s.to_string()).collect(),
            cwd: None,
            env: Vec::new(),
            size: size(cols, rows),
        })
    }

    fn input(&mut self, id: u64, bytes: &[u8]) -> Result<(), String> {
        self.send(&GuestRequest::Input {
            id,
            bytes: bytes.to_vec(),
        })
    }

    /// Processes events until `cond` holds, failing after `timeout`.
    fn wait(
        &mut self,
        timeout: Duration,
        what: &str,
        cond: impl Fn(&HashMap<u64, Stream>) -> bool,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while !cond(&self.streams) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(event) => self.apply(event),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("timeout after {timeout:?} waiting for {what}"));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!("guest closed the pipe waiting for {what}"));
                }
            }
        }
        Ok(())
    }

    fn apply(&mut self, event: GuestEvent) {
        match event {
            GuestEvent::Output { id, seq, bytes } => {
                let s = self.streams.entry(id).or_default();
                if seq != s.next_seq {
                    s.frame_gaps += 1;
                }
                s.next_seq = seq + 1;
                s.frames += 1;
                s.buf.extend_from_slice(&bytes);
            }
            GuestEvent::Exited { id, code } => {
                self.streams.entry(id).or_default().exit = Some(code)
            }
            GuestEvent::Metrics {
                id,
                cpu_ms,
                rss_bytes,
                procs,
                ..
            } => self
                .streams
                .entry(id)
                .or_default()
                .metrics
                .push(MetricSample {
                    at: Instant::now(),
                    cpu_ms,
                    rss_bytes,
                    procs,
                }),
            GuestEvent::ProcTree { id, procs } => {
                self.streams.entry(id).or_default().trees.push(procs)
            }
            GuestEvent::Error { message } => eprintln!("spike: guest error: {message}"),
            GuestEvent::Hello { .. } | GuestEvent::ExecDone { .. } => {}
        }
    }

    fn wait_exit(&mut self, id: u64, timeout: Duration) -> Result<Option<i32>, String> {
        self.wait(timeout, "Exited", |s| s[&id].exit.is_some())?;
        Ok(self.streams[&id].exit.unwrap())
    }

    fn text(&self, id: u64) -> String {
        String::from_utf8_lossy(&self.streams[&id].buf).into_owned()
    }

    /// Closes stdin (EOF) and waits for the guest to exit; returns its exit code.
    fn finish(&mut self, timeout: Duration) -> Result<Option<i32>, String> {
        self.stdin = None;
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(st) = self.child.try_wait().map_err(|e| e.to_string())? {
                return Ok(st.code());
            }
            if Instant::now() > deadline {
                return Err(format!("guest still running {timeout:?} after EOF"));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = write_frame(&mut stdin, &GuestRequest::Shutdown);
            let _ = stdin.flush();
        }
        let deadline = Instant::now() + Duration::from_secs(6);
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() > deadline {
                let _ = self.child.kill(); // our own child
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.wait();
    }
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn t_echo(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::start(&ctx.guest)?;
    hub.spawn(1, 80, 24, &["sh", "-c", "echo menel-hello"])?;
    let code = hub.wait_exit(1, Duration::from_secs(5))?;
    let out = hub.text(1);
    if !out.contains("menel-hello") || code != Some(0) {
        return Err(format!("output {out:?}, exit code {code:?}"));
    }
    Ok(format!(
        "guest pid {}, exit {code:?}, output {out:?}",
        hub.guest_pid
    ))
}

fn t_interactive(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::start(&ctx.guest)?;
    hub.spawn(1, 80, 24, &["bash", "--norc"])?;
    hub.input(1, b"echo menel-ping\n")?;
    hub.wait(Duration::from_secs(5), "menel-ping twice", |s| {
        count(&String::from_utf8_lossy(&s[&1].buf), "menel-ping") >= 2
    })?;
    hub.input(1, b"exit\n")?;
    let code = hub.wait_exit(1, Duration::from_secs(5))?;
    Ok(format!("seen twice (echo + output), exit {code:?}"))
}

fn t_resize(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::start(&ctx.guest)?;
    hub.spawn(1, 80, 24, &["sh", "-c", "stty size; sleep 1; stty size"])?;
    hub.wait(Duration::from_secs(5), "first size", |s| {
        String::from_utf8_lossy(&s[&1].buf).contains("24 80")
    })?;
    hub.send(&GuestRequest::Resize {
        id: 1,
        size: size(132, 40),
    })?;
    let code = hub.wait_exit(1, Duration::from_secs(5))?;
    let out = hub.text(1);
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    if lines != ["24 80", "40 132"] || code != Some(0) {
        return Err(format!("lines {lines:?}, exit {code:?}"));
    }
    Ok("24 80 -> 40 132".into())
}

struct Analysis {
    lines: u64,
    gaps: u64,
    bad: u64,
}

/// Reassembles lines (the PTY emits CRLF) and checks the `"{seq:010} "` prefix is continuous.
fn analyze(buf: &[u8]) -> Analysis {
    let mut next = 0u64;
    let mut a = Analysis {
        lines: 0,
        gaps: 0,
        bad: 0,
    };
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
                a.lines += 1;
                if s != next {
                    a.gaps += 1;
                }
                next = s + 1;
            }
            None => a.bad += 1,
        }
    }
    a
}

fn bench_argv(ctx: &Ctx) -> Vec<String> {
    vec![
        ctx.bench.display().to_string(),
        "plain".into(),
        "--lines".into(),
        SUSTAINED_LINES.to_string(),
        "--width".into(),
        SUSTAINED_WIDTH.to_string(),
    ]
}

fn check_load(hub: &Hub, id: u64, code: Option<i32>) -> Result<(Analysis, u64, u64), String> {
    let s = &hub.streams[&id];
    let a = analyze(&s.buf);
    if code != Some(0)
        || a.lines != SUSTAINED_LINES
        || a.gaps != 0
        || a.bad != 0
        || s.frame_gaps != 0
    {
        return Err(format!(
            "session {id}: exit {code:?}, lines {}/{SUSTAINED_LINES}, line gaps {}, bad lines {}, \
             frame gaps {} ({} frames)",
            a.lines, a.gaps, a.bad, s.frame_gaps, s.frames
        ));
    }
    Ok((a, s.frames, s.buf.len() as u64))
}

fn t_sustained(ctx: &Ctx) -> TestResult {
    let argv = bench_argv(ctx);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    let mut hub = Hub::start(&ctx.guest)?;
    let start = Instant::now();
    hub.spawn(1, 120, 40, &argv)?;
    let code = hub.wait_exit(1, Duration::from_secs(120))?;
    let secs = start.elapsed().as_secs_f64();
    let (a, frames, bytes) = check_load(&hub, 1, code)?;
    Ok(format!(
        "{} lines in {secs:.2}s = {:.0} lines/s, {:.1} MiB/s, {frames} frames, 0 line gaps, 0 seq gaps",
        a.lines,
        a.lines as f64 / secs,
        bytes as f64 / secs / 1048576.0,
    ))
}

fn t_ctrlc(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::start(&ctx.guest)?;
    hub.spawn(1, 80, 24, &["bash", "--norc", "-c", "sleep 30"])?;
    thread::sleep(Duration::from_millis(500));
    let start = Instant::now();
    hub.input(1, &[0x03])?;
    let code = hub.wait_exit(1, Duration::from_secs(2))?;
    Ok(format!(
        "exited in {:.0} ms with code {code:?}",
        start.elapsed().as_secs_f64() * 1000.0
    ))
}

fn t_four(ctx: &Ctx) -> TestResult {
    let argv = bench_argv(ctx);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    let mut hub = Hub::start(&ctx.guest)?;
    let start = Instant::now();
    for id in 1..=4 {
        hub.spawn(id, 120, 40, &argv)?;
    }
    hub.wait(Duration::from_secs(180), "4 exits", |s| {
        (1..=4).all(|i| s.get(&i).is_some_and(|x| x.exit.is_some()))
    })?;
    let secs = start.elapsed().as_secs_f64();
    let mut total = 0;
    for id in 1..=4 {
        let code = hub.streams[&id].exit.unwrap();
        total += check_load(&hub, id, code)?.0.lines;
    }
    Ok(format!(
        "4 concurrent sessions, {total} lines in {secs:.2}s = {:.0} lines/s aggregate, 0 gaps in each",
        total as f64 / secs
    ))
}

/// True if a process whose whole command line is exactly `sleep <arg>` exists.
fn sleeper_alive(arg: &str) -> bool {
    menel_proc::snapshot().is_ok_and(|snap| {
        snap.iter()
            .any(|e| e.argv.as_deref() == Some(&["sleep".to_string(), arg.to_string()]))
    })
}

fn wait_sleeper(arg: &str, alive: bool, timeout: Duration) -> bool {
    let start = Instant::now();
    while sleeper_alive(arg) != alive {
        if start.elapsed() > timeout {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
    true
}

fn t_kill_tree(ctx: &Ctx) -> TestResult {
    if sleeper_alive("83.7") {
        return Err("stale `sleep 83.7` already running".into());
    }
    let mut hub = Hub::start(&ctx.guest)?;
    hub.spawn(1, 80, 24, &["bash", "--norc", "-c", "sleep 83.7 & wait"])?;
    if !wait_sleeper("83.7", true, Duration::from_secs(3)) {
        return Err("sleep never started".into());
    }
    let start = Instant::now();
    hub.send(&GuestRequest::Kill { id: 1 })?;
    let code = hub.wait_exit(1, Duration::from_secs(3))?;
    if !wait_sleeper("83.7", false, Duration::from_secs(3)) {
        return Err("sleep still alive 3 s after Kill".into());
    }
    Ok(format!(
        "leader exit {code:?}; whole tree gone in {:.0} ms",
        start.elapsed().as_secs_f64() * 1000.0
    ))
}

fn t_stdin_eof(ctx: &Ctx) -> TestResult {
    if sleeper_alive("83.9") {
        return Err("stale `sleep 83.9` already running".into());
    }
    let mut hub = Hub::start(&ctx.guest)?;
    hub.spawn(1, 80, 24, &["bash", "--norc", "-c", "sleep 83.9 & wait"])?;
    if !wait_sleeper("83.9", true, Duration::from_secs(3)) {
        return Err("sleep never started".into());
    }
    let start = Instant::now();
    let code = hub.finish(Duration::from_secs(8))?;
    if !wait_sleeper("83.9", false, Duration::from_secs(2)) {
        return Err("session tree survived the guest".into());
    }
    Ok(format!(
        "guest exit {code:?} in {:.0} ms, session tree gone",
        start.elapsed().as_secs_f64() * 1000.0
    ))
}

fn t_metrics(ctx: &Ctx) -> TestResult {
    // A CPU-bound shell loop lasting ~4 s: the sustained load ends too fast to span several
    // one-second samples.
    let script = "end=$((SECONDS+4)); while [ $SECONDS -lt $end ]; do :; done";
    let mut hub = Hub::start(&ctx.guest)?;
    hub.spawn(1, 80, 24, &["bash", "--norc", "-c", script])?;
    hub.wait_exit(1, Duration::from_secs(15))?;
    let s = &hub.streams[&1];
    let m = &s.metrics;
    if m.len() < 3 {
        return Err(format!("only {} Metrics frames in ~4 s", m.len()));
    }
    let gaps: Vec<f64> = m
        .windows(2)
        .map(|w| w[1].at.duration_since(w[0].at).as_secs_f64())
        .collect();
    let avg = gaps.iter().sum::<f64>() / gaps.len() as f64;
    let monotonic = m.windows(2).all(|w| w[1].cpu_ms >= w[0].cpu_ms);
    let (first, last) = (m[0], m[m.len() - 1]);
    if !(0.8..=1.25).contains(&avg)
        || !monotonic
        || last.cpu_ms <= first.cpu_ms
        || m.iter().any(|x| x.procs < 1)
    {
        return Err(format!(
            "avg interval {avg:.2}s, monotonic {monotonic}, cpu {}..{} ms, min procs {}",
            first.cpu_ms,
            last.cpu_ms,
            m.iter().map(|x| x.procs).min().unwrap_or(0)
        ));
    }
    let trees = &s.trees;
    let leader_ok = |t: &Vec<ProcEntry>| {
        t.first()
            .is_some_and(|p| p.name == "bash" && p.argv.first().is_some_and(|a| a.contains("bash")))
    };
    if trees.len() < 3 || !trees.iter().all(leader_ok) {
        return Err(format!(
            "ProcTree: {} frames, leader-first-with-argv {}",
            trees.len(),
            trees.iter().all(leader_ok)
        ));
    }
    Ok(format!(
        "{} Metrics (avg {avg:.2}s, cpu_ms {}..{}, rss {:.1} MiB, procs {}), {} ProcTree (leader {:?} first)",
        m.len(),
        first.cpu_ms,
        last.cpu_ms,
        last.rss_bytes as f64 / 1048576.0,
        last.procs,
        trees.len(),
        trees[0][0].argv,
    ))
}

/// Finds `menel-bench` in `target/release`, building it if needed.
fn find_bench() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let release = exe
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.join("release").join("menel-bench"))
        .ok_or("cannot locate target dir")?;
    if release.is_file() {
        return Ok(release);
    }
    eprintln!("menel-bench missing, running: cargo build --release -p menel-bench");
    let ok = Command::new("cargo")
        .args(["build", "--release", "-p", "menel-bench"])
        .status()
        .is_ok_and(|s| s.success());
    if ok && release.is_file() {
        Ok(release)
    } else {
        Err(format!("{} not found and build failed", release.display()))
    }
}

/// Runs every acceptance test. Returns the process exit code.
pub fn run() -> i32 {
    let (guest, bench) = match (std::env::current_exe(), find_bench()) {
        (Ok(g), Ok(b)) => (g, b),
        (Err(e), _) => {
            eprintln!("spike: {e}");
            return 1;
        }
        (_, Err(e)) => {
            eprintln!("spike: {e}");
            return 1;
        }
    };
    let ctx = Ctx { guest, bench };
    println!(
        "menel-guest spike: guest = {} --stdio over pipes\n",
        ctx.guest.display()
    );

    let tests: [(&str, TestFn); 9] = [
        ("echo", t_echo),
        ("interactive", t_interactive),
        ("resize", t_resize),
        ("sustained", t_sustained),
        ("ctrlc", t_ctrlc),
        ("four", t_four),
        ("kill-tree", t_kill_tree),
        ("stdin-eof", t_stdin_eof),
        ("metrics+tree", t_metrics),
    ];
    let mut failed = 0;
    for (name, test) in tests {
        let (tag, detail) = match test(&ctx) {
            Ok(d) => ("PASS", d),
            Err(d) => {
                failed += 1;
                ("FAIL", d)
            }
        };
        println!("{tag}  {name:<13} {detail}");
    }
    println!("\n{}/{} passed", tests.len() - failed, tests.len());
    i32::from(failed > 0)
}
