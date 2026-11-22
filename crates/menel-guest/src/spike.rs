//! Acceptance harness for the guest-path spike (`menel-guest spike`).
//!
//! Starts a server in-process and exercises it as a client over real TCP. Every test prints a
//! PASS/FAIL line with numbers; the process exits non-zero if any test fails.

use std::collections::HashMap;
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::thread;
use std::time::{Duration, Instant};

use crate::client::Client;
use crate::frame::Frame;
use crate::server;

type TestResult = Result<String, String>;
type TestFn = fn(&Ctx) -> TestResult;

const SUSTAINED_LINES: u64 = 200_000;
const SUSTAINED_WIDTH: u64 = 100;
const LATENCY_ROUNDS: usize = 200;

struct Ctx {
    port: u16,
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
    exit: Option<i32>,
    next_seq: u64,
    frames: u64,
    frame_gaps: u64,
    metrics: Vec<MetricSample>,
}

/// Demultiplexes the frames of one connection into per-session state.
struct Hub {
    client: Client,
    streams: HashMap<u32, Stream>,
}

impl Hub {
    fn connect(port: u16) -> Result<Self, String> {
        let client = Client::connect(port).map_err(|e| format!("connect: {e}"))?;
        Ok(Self {
            client,
            streams: HashMap::new(),
        })
    }

    fn spawn(&mut self, id: u32, cols: u16, rows: u16, argv: &[&str]) -> Result<(), String> {
        self.streams.insert(id, Stream::default());
        self.client
            .spawn(id, cols, rows, argv)
            .map_err(|e| format!("spawn: {e}"))
    }

    fn input(&self, id: u32, bytes: &[u8]) -> Result<(), String> {
        self.client
            .input(id, bytes)
            .map_err(|e| format!("input: {e}"))
    }

    fn send(&self, frame: Frame) -> Result<(), String> {
        self.client.send(&frame).map_err(|e| format!("send: {e}"))
    }

    /// Processes frames until `cond` holds, failing after `timeout`.
    fn wait(
        &mut self,
        timeout: Duration,
        what: &str,
        cond: impl Fn(&HashMap<u32, Stream>) -> bool,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        while !cond(&self.streams) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.client.rx.recv_timeout(left) {
                Ok(frame) => self.apply(frame),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("timeout after {timeout:?} waiting for {what}"));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!("connection closed waiting for {what}"));
                }
            }
        }
        Ok(())
    }

    fn apply(&mut self, frame: Frame) {
        match frame {
            Frame::Output { id, seq, bytes } => {
                let s = self.streams.entry(id).or_default();
                if seq != s.next_seq {
                    s.frame_gaps += 1;
                }
                s.next_seq = seq + 1;
                s.frames += 1;
                s.buf.extend_from_slice(&bytes);
            }
            Frame::Exited { id, code } => self.streams.entry(id).or_default().exit = Some(code),
            Frame::Metrics {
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
            Frame::Hello { .. } | Frame::Spawn { .. } | Frame::Input { .. } => {}
            Frame::Resize { .. } | Frame::Kill { .. } => {}
        }
    }

    fn wait_exit(&mut self, id: u32, timeout: Duration) -> Result<i32, String> {
        self.wait(timeout, "Exited", |s| s[&id].exit.is_some())?;
        Ok(self.streams[&id].exit.unwrap())
    }

    fn text(&self, id: u32) -> String {
        String::from_utf8_lossy(&self.streams[&id].buf).into_owned()
    }
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn t_echo(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::connect(ctx.port)?;
    hub.spawn(1, 80, 24, &["sh", "-c", "echo menel-hello"])?;
    let code = hub.wait_exit(1, Duration::from_secs(5))?;
    let out = hub.text(1);
    if !out.contains("menel-hello") || code != 0 {
        return Err(format!("output {out:?}, exit code {code}"));
    }
    Ok(format!("exit {code}, output {out:?}"))
}

fn t_interactive(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::connect(ctx.port)?;
    hub.spawn(1, 80, 24, &["bash", "--norc"])?;
    hub.input(1, b"echo menel-ping\n")?;
    hub.wait(Duration::from_secs(5), "menel-ping twice", |s| {
        count(&String::from_utf8_lossy(&s[&1].buf), "menel-ping") >= 2
    })?;
    hub.input(1, b"exit\n")?;
    let code = hub.wait_exit(1, Duration::from_secs(5))?;
    Ok(format!("seen twice (echo + output), exit {code}"))
}

fn t_resize(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::connect(ctx.port)?;
    hub.spawn(1, 80, 24, &["sh", "-c", "stty size; sleep 1; stty size"])?;
    hub.wait(Duration::from_secs(5), "first size", |s| {
        String::from_utf8_lossy(&s[&1].buf).contains("24 80")
    })?;
    hub.send(Frame::Resize {
        id: 1,
        cols: 132,
        rows: 40,
    })?;
    let code = hub.wait_exit(1, Duration::from_secs(5))?;
    let out = hub.text(1);
    let lines: Vec<&str> = out.lines().map(str::trim).collect();
    if lines != ["24 80", "40 132"] || code != 0 {
        return Err(format!("lines {lines:?}, exit {code}"));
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
    let (mut next, mut a) = (
        0u64,
        Analysis {
            lines: 0,
            gaps: 0,
            bad: 0,
        },
    );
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

fn check_load(hub: &Hub, id: u32, code: i32) -> Result<(Analysis, u64, u64), String> {
    let s = &hub.streams[&id];
    let a = analyze(&s.buf);
    if code != 0 || a.lines != SUSTAINED_LINES || a.gaps != 0 || a.bad != 0 || s.frame_gaps != 0 {
        return Err(format!(
            "session {id}: exit {code}, lines {}/{SUSTAINED_LINES}, line gaps {}, bad lines {}, \
             frame gaps {} ({} frames)",
            a.lines, a.gaps, a.bad, s.frame_gaps, s.frames
        ));
    }
    Ok((a, s.frames, s.buf.len() as u64))
}

fn t_sustained(ctx: &Ctx) -> TestResult {
    let argv = bench_argv(ctx);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    let mut hub = Hub::connect(ctx.port)?;
    let start = Instant::now();
    hub.spawn(1, 120, 40, &argv)?;
    let code = hub.wait_exit(1, Duration::from_secs(120))?;
    let secs = start.elapsed().as_secs_f64();
    let (a, frames, bytes) = check_load(&hub, 1, code)?;
    Ok(format!(
        "{} lines in {secs:.2}s = {:.0} lines/s, {:.1} MiB/s, {frames} frames, 0 line gaps, 0 frame seq gaps",
        a.lines,
        a.lines as f64 / secs,
        bytes as f64 / secs / 1048576.0,
    ))
}

fn t_ctrlc(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::connect(ctx.port)?;
    hub.spawn(1, 80, 24, &["bash", "--norc", "-c", "sleep 30"])?;
    thread::sleep(Duration::from_millis(500));
    let start = Instant::now();
    hub.input(1, &[0x03])?;
    let code = hub.wait_exit(1, Duration::from_secs(2))?;
    Ok(format!(
        "exited in {:.0} ms with code {code}",
        start.elapsed().as_secs_f64() * 1000.0
    ))
}

fn t_four(ctx: &Ctx) -> TestResult {
    let argv = bench_argv(ctx);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    let mut hub = Hub::connect(ctx.port)?;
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

fn pgrep(pattern: &str) -> bool {
    Command::new("pgrep")
        .args(["-f", pattern])
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn t_kill_tree(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::connect(ctx.port)?;
    hub.spawn(
        1,
        80,
        24,
        &["bash", "--norc", "-c", "sleep 91.3 & sleep 91.4 & wait"],
    )?;
    let up = Instant::now();
    while !(pgrep("sleep 91.3") && pgrep("sleep 91.4")) {
        if up.elapsed() > Duration::from_secs(3) {
            return Err("sleeps never started".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    let start = Instant::now();
    hub.send(Frame::Kill { id: 1 })?;
    let code = hub.wait_exit(1, Duration::from_secs(3))?;
    while pgrep("sleep 91.3") || pgrep("sleep 91.4") {
        if start.elapsed() > Duration::from_secs(3) {
            return Err("sleep processes still alive 3 s after Kill".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(format!(
        "leader exit {code}; whole tree gone in {:.0} ms",
        start.elapsed().as_secs_f64() * 1000.0
    ))
}

fn t_metrics(ctx: &Ctx) -> TestResult {
    // A CPU-bound shell loop lasting ~4 s: the sustained load ends too fast to span several
    // one-second samples.
    let script = "end=$((SECONDS+4)); while [ $SECONDS -lt $end ]; do :; done";
    let mut hub = Hub::connect(ctx.port)?;
    hub.spawn(1, 80, 24, &["bash", "--norc", "-c", script])?;
    hub.wait_exit(1, Duration::from_secs(15))?;
    let m = &hub.streams[&1].metrics;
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
        || m.iter().any(|s| s.procs < 1)
    {
        return Err(format!(
            "avg interval {avg:.2}s, monotonic {monotonic}, cpu {}..{} ms, min procs {}",
            first.cpu_ms,
            last.cpu_ms,
            m.iter().map(|s| s.procs).min().unwrap_or(0)
        ));
    }
    Ok(format!(
        "{} frames, avg interval {avg:.2}s, cpu_ms {}..{}, rss {:.1} MiB, procs {}",
        m.len(),
        first.cpu_ms,
        last.cpu_ms,
        last.rss_bytes as f64 / 1048576.0,
        last.procs
    ))
}

fn t_windows_reach(_ctx: &Ctx) -> TestResult {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    thread::spawn(move || {
        let _ = server::serve(listener);
    });
    let script = format!(
        "$c=New-Object Net.Sockets.TcpClient('127.0.0.1',{port}); $s=$c.GetStream(); \
         $b=New-Object byte[] 64; $n=$s.Read($b,0,64); $n; $c.Close()"
    );
    let start = Instant::now();
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run powershell.exe from WSL: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill(); // our own child
            let _ = child.wait();
            return Err("powershell.exe did not finish within 30 s".into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    match stdout.trim().parse::<usize>() {
        Ok(n) if n > 0 => Ok(format!(
            "Windows read {n} bytes (Hello frame) from 127.0.0.1:{port} in {:.2}s",
            start.elapsed().as_secs_f64()
        )),
        _ => Err(format!(
            "stdout {:?}, stderr {:?}, status {}",
            stdout.trim(),
            stderr.trim(),
            out.status
        )),
    }
}

fn t_latency(ctx: &Ctx) -> TestResult {
    let mut hub = Hub::connect(ctx.port)?;
    // Raw mode without echo, so the byte that comes back was really transformed by `cat`.
    hub.spawn(
        1,
        80,
        24,
        &["sh", "-c", "stty raw -echo; printf ready; exec cat"],
    )?;
    hub.wait(Duration::from_secs(5), "ready", |s| {
        s[&1].buf.ends_with(b"ready")
    })?;
    let mut samples = Vec::with_capacity(LATENCY_ROUNDS);
    for i in 0..LATENCY_ROUNDS {
        let byte = b'a' + (i % 26) as u8;
        let before = hub.streams[&1].buf.len();
        let t = Instant::now();
        hub.input(1, &[byte])?;
        hub.wait(Duration::from_secs(2), "echo byte", |s| {
            s[&1].buf.len() > before
        })?;
        samples.push(t.elapsed().as_secs_f64() * 1000.0);
        if hub.streams[&1].buf[before..] != [byte] {
            return Err(format!(
                "round {i}: expected {byte:#x}, got different bytes"
            ));
        }
    }
    hub.send(Frame::Kill { id: 1 })?;
    hub.wait_exit(1, Duration::from_secs(5))?;
    samples.sort_by(f64::total_cmp);
    Ok(format!(
        "{LATENCY_ROUNDS} round trips: p50 {:.3} ms, p95 {:.3} ms, max {:.3} ms",
        percentile(&samples, 0.5),
        percentile(&samples, 0.95),
        samples[samples.len() - 1]
    ))
}

/// Finds `menel-bench` next to this executable, building it if needed.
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
pub fn run(port: u16) -> i32 {
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("spike: cannot bind 127.0.0.1:{port}: {e}");
            return 1;
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
    thread::spawn(move || {
        let _ = server::serve(listener);
    });
    let bench = match find_bench() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("spike: {e}");
            return 1;
        }
    };
    let ctx = Ctx { port, bench };
    println!("menel-guest spike: server on 127.0.0.1:{port}\n");

    let tests: [(&str, TestFn); 10] = [
        ("echo", t_echo),
        ("interactive", t_interactive),
        ("resize", t_resize),
        ("sustained", t_sustained),
        ("ctrlc", t_ctrlc),
        ("four", t_four),
        ("kill-tree", t_kill_tree),
        ("metrics", t_metrics),
        ("windows-reach", t_windows_reach),
        ("latency", t_latency),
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
