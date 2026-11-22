//! Windows-only test bodies for `conpty-spike`.

use std::process::{Command, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::thread;
use std::time::{Duration, Instant};

use menel_pty::backend::ConPty;
use menel_pty::text::{Utf8Decoder, strip_vt};
use menel_pty::{Pty, PtyCommand, PtySize};
use std::ops::Deref;
use std::sync::mpsc::Receiver;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

type TestResult = Result<String, String>;

type TestFn = fn() -> TestResult;

const ALL: &[(&str, TestFn)] = &[
    ("echo", t_echo),
    ("interactive", t_interactive),
    ("resize", t_resize),
    ("sustained", t_sustained),
    ("ctrlc", t_ctrlc),
    ("close-busy", t_close_busy),
    ("four", t_four),
    ("wsl", t_wsl),
    ("leaks", t_leaks),
    ("utf8", t_utf8),
];

pub fn run(args: Vec<String>) -> i32 {
    let Some(which) = args.first() else {
        eprintln!(
            "usage: conpty-spike <test|all|throughput --cmd \"<command line>\" [--lines N]>; tests: {}",
            names()
        );
        return 2;
    };
    println!("backend: system kernel32 ConPTY; {}", windows_version());
    if which == "throughput" {
        return match throughput(&args[1..]) {
            Ok(d) => {
                println!("PASS throughput: {d}");
                0
            }
            Err(d) => {
                println!("FAIL throughput: {d}");
                1
            }
        };
    }
    let selected: Vec<_> = if which == "all" {
        ALL.iter().collect()
    } else {
        ALL.iter().filter(|(n, _)| n == which).collect()
    };
    if selected.is_empty() {
        eprintln!("unknown test {which:?}; tests: {}", names());
        return 2;
    }
    let mut failed = 0;
    let mut rows = Vec::new();
    for (name, f) in selected {
        let t = Instant::now();
        let r = f();
        let (verdict, detail) = match r {
            Ok(d) => ("PASS", d),
            Err(d) => {
                failed += 1;
                ("FAIL", d)
            }
        };
        let line = format!(
            "{verdict} {name} ({:.2}s): {detail}",
            t.elapsed().as_secs_f64()
        );
        println!("{line}");
        rows.push(line);
    }
    if which == "all" {
        println!("---- summary ----");
        for r in &rows {
            println!("{r}");
        }
    }
    println!("{} passed, {failed} failed", rows.len() - failed);
    i32::from(failed > 0)
}

fn names() -> String {
    ALL.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
}

fn windows_version() -> String {
    Command::new("cmd.exe")
        .args(["/c", "ver"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|_| "unknown Windows version".into())
}

// ---------------------------------------------------------------- helpers

/// A ConPTY plus its output receiver. `rx` is declared first so it drops first: the reader
/// thread then stops, which lets the ConPTY shutdown finish.
struct Session {
    rx: Receiver<Vec<u8>>,
    pty: ConPty,
}

impl Session {
    fn spawn(cmd: &PtyCommand, size: PtySize) -> std::io::Result<Self> {
        let pty = ConPty::spawn(cmd, size)?;
        let rx = pty
            .take_output()
            .ok_or_else(|| std::io::Error::other("no output"))?;
        Ok(Self { rx, pty })
    }

    fn output(&self) -> &Receiver<Vec<u8>> {
        &self.rx
    }

    fn close(self) -> std::io::Result<()> {
        drop(self.rx);
        self.pty.close()
    }
}

impl Deref for Session {
    type Target = ConPty;
    fn deref(&self) -> &ConPty {
        &self.pty
    }
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize::new(rows, cols).expect("non-zero size")
}

fn spawn(program: &str, args: &[&str]) -> Result<Session, String> {
    let mut cmd = PtyCommand::new(program);
    cmd.args = args.iter().map(|s| (*s).to_string()).collect();
    Session::spawn(&cmd, size(24, 80)).map_err(|e| format!("spawn {program}: {e}"))
}

/// Reads chunks into `acc` until `pred(acc)` holds, the stream ends or `timeout` elapses.
fn read_until(
    pty: &Session,
    acc: &mut Vec<u8>,
    timeout: Duration,
    mut pred: impl FnMut(&[u8], usize) -> bool,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        match pty.output().recv_timeout(left) {
            Ok(chunk) => {
                let start = acc.len();
                acc.extend_from_slice(&chunk);
                if pred(acc, start) {
                    return true;
                }
            }
            Err(RecvTimeoutError::Timeout) => return false,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// Reads until no chunk arrives for `quiet` (or the stream ends).
fn drain_quiet(pty: &Session, acc: &mut Vec<u8>, quiet: Duration) {
    while let Ok(chunk) = pty.output().recv_timeout(quiet) {
        acc.extend_from_slice(&chunk);
    }
}

fn contains_from(acc: &[u8], start: usize, needle: &[u8]) -> bool {
    let from = start.saturating_sub(needle.len());
    acc[from..].windows(needle.len()).any(|w| w == needle)
}

fn text(acc: &[u8]) -> String {
    strip_vt(&String::from_utf8_lossy(acc))
}

fn wait_exit(pty: &Session, timeout: Duration) -> Option<u32> {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if let Ok(Some(c)) = pty.try_wait() {
            return Some(c);
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

fn processes() -> Vec<(u32, u32, String)> {
    let mut out = Vec::new();
    // SAFETY: standard Toolhelp enumeration; the snapshot handle is closed below.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e
                .szExeFile
                .iter()
                .take_while(|&&c| c != 0)
                .copied()
                .collect::<Vec<_>>();
            out.push((
                e.th32ProcessID,
                e.th32ParentProcessID,
                String::from_utf16_lossy(&n),
            ));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// `root` plus all its descendants as `(pid, name)`.
fn tree(root: u32) -> Vec<(u32, String)> {
    let all = processes();
    let mut found: Vec<(u32, String)> = all
        .iter()
        .filter(|p| p.0 == root)
        .map(|p| (p.0, p.2.clone()))
        .collect();
    let mut i = 0;
    while i < found.len() {
        let parent = found[i].0;
        for p in all.iter().filter(|p| p.1 == parent && p.0 != parent) {
            if !found.iter().any(|f| f.0 == p.0) {
                found.push((p.0, p.2.clone()));
            }
        }
        i += 1;
    }
    found
}

fn alive(pid: u32, name: &str) -> bool {
    processes()
        .iter()
        .any(|p| p.0 == pid && p.2.eq_ignore_ascii_case(name))
}

fn handle_count() -> u32 {
    let mut n = 0u32;
    // SAFETY: pseudo-handle of the current process and a valid out-pointer.
    let _ = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) };
    n
}

// ---------------------------------------------------------------- tests

fn t_echo() -> TestResult {
    let pty = spawn("cmd.exe", &["/c", "echo", "menel-hello"])?;
    let mut acc = Vec::new();
    let found = read_until(&pty, &mut acc, Duration::from_secs(10), |a, s| {
        contains_from(a, s, b"menel-hello")
    });
    let code = wait_exit(&pty, Duration::from_secs(10));
    if !found {
        return Err(format!("marker not seen; got {:?}", text(&acc)));
    }
    match code {
        Some(0) => Ok(format!("output {} bytes, exit code 0", acc.len())),
        other => Err(format!("exit code {other:?}")),
    }
}

fn t_interactive() -> TestResult {
    let pty = spawn("cmd.exe", &[])?;
    pty.write_all(b"echo menel-ping\r\n")
        .map_err(|e| e.to_string())?;
    let mut acc = Vec::new();
    let ok = read_until(&pty, &mut acc, Duration::from_secs(10), |a, _| {
        text(a).matches("menel-ping").count() >= 2
    });
    if !ok {
        return Err(format!("expected 2x menel-ping, got {:?}", text(&acc)));
    }
    pty.write_all(b"exit\r\n").map_err(|e| e.to_string())?;
    let code =
        wait_exit(&pty, Duration::from_secs(5)).ok_or("cmd.exe did not exit after `exit`")?;
    Ok(format!("saw echo+output, exit code {code}"))
}

fn t_resize() -> TestResult {
    let script = "$Host.UI.RawUI.WindowSize.Width; Start-Sleep 1; $Host.UI.RawUI.WindowSize.Width";
    let pty = spawn("powershell.exe", &["-NoProfile", "-Command", script])?;
    // Digit-only tokens of the VT-stripped output. ConPTY repaints cells with cursor moves, so
    // a repainted "80" can be glued to the previous one ("8080"); only repeats of 80 are valid
    // before the final 132.
    let toks = |a: &[u8]| -> Vec<String> {
        text(a)
            .split_whitespace()
            .filter(|t| t.bytes().all(|b| b.is_ascii_digit()))
            .map(str::to_string)
            .collect()
    };
    let mut acc = Vec::new();
    if !read_until(&pty, &mut acc, Duration::from_secs(20), |a, _| {
        toks(a).iter().any(|t| t.starts_with("80"))
    }) {
        return Err(format!("first width not seen: {:?}", text(&acc)));
    }
    pty.resize(size(24, 132))
        .map_err(|e| format!("resize: {e}"))?;
    let ok = read_until(&pty, &mut acc, Duration::from_secs(10), |a, _| {
        toks(a).last().is_some_and(|t| t == "132")
    });
    let t = toks(&acc);
    let (last, before) = t.split_last().ok_or("no tokens")?;
    let valid = ok
        && last == "132"
        && before
            .iter()
            .all(|x| x.len() % 2 == 0 && x.as_bytes().chunks(2).all(|c| c == b"80"));
    let d = format!("width tokens {t:?} (80 cols before resize, 132 after)");
    if valid { Ok(d) } else { Err(d) }
}

struct Stats {
    distinct: usize,
    missing: usize,
    dups: usize,
    reordered: usize,
    bytes: usize,
    secs: f64,
}

/// Numbers following `menel-line-` in VT-stripped output, in order of appearance. A number at the
/// very end of the buffer is ignored because it may be truncated.
fn line_numbers(stripped: &str) -> Vec<u64> {
    const TAG: &str = "menel-line-";
    let mut out = Vec::new();
    let mut rest = stripped;
    while let Some(i) = rest.find(TAG) {
        rest = &rest[i + TAG.len()..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && digits < rest.len() {
            if let Ok(n) = rest[..digits].parse() {
                out.push(n);
            }
        }
    }
    out
}

fn analyze(acc: &[u8], n: u64, secs: f64) -> Stats {
    let nums = line_numbers(&text(acc));
    let mut seen = vec![false; n as usize + 1];
    let (mut dups, mut reordered, mut prev) = (0, 0, 0u64);
    for &x in &nums {
        if x == 0 || x > n {
            continue;
        }
        if seen[x as usize] {
            dups += 1;
        } else {
            seen[x as usize] = true;
        }
        if x < prev {
            reordered += 1;
        }
        prev = x;
    }
    let distinct = seen.iter().filter(|s| **s).count();
    Stats {
        distinct,
        missing: n as usize - distinct,
        dups,
        reordered,
        bytes: acc.len(),
        secs,
    }
}

fn load_args(n: u64) -> Vec<String> {
    [
        "/c",
        "for",
        "/L",
        "%i",
        "in",
        &format!("(1,1,{n})"),
        "do",
        "@echo",
        "menel-line-%i",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect()
}

fn spawn_load(n: u64) -> Result<Session, String> {
    let mut cmd = PtyCommand::new("cmd.exe");
    cmd.args = load_args(n);
    Session::spawn(&cmd, size(24, 80)).map_err(|e| format!("spawn load: {e}"))
}

fn run_sustained(n: u64) -> Result<Stats, String> {
    let pty = spawn_load(n)?;
    let start = Instant::now();
    let marker = format!("menel-line-{n}");
    let mut acc = Vec::new();
    let found = read_until(&pty, &mut acc, Duration::from_secs(120), |a, s| {
        contains_from(a, s, marker.as_bytes())
    });
    let secs = start.elapsed().as_secs_f64();
    drain_quiet(&pty, &mut acc, Duration::from_millis(500));
    let exited = wait_exit(&pty, Duration::from_secs(10));
    if !found {
        let st = analyze(&acc, n, secs);
        return Err(format!(
            "final line never seen; got {} distinct lines",
            st.distinct
        ));
    }
    if exited != Some(0) {
        return Err(format!("child exit code {exited:?}"));
    }
    Ok(analyze(&acc, n, secs))
}

fn describe(s: &Stats, n: u64) -> String {
    format!(
        "lines {}/{n}, gaps {}, dups {}, reordered {}, {} bytes, {:.0} lines/s",
        s.distinct,
        s.missing,
        s.dups,
        s.reordered,
        s.bytes,
        s.distinct as f64 / s.secs
    )
}

fn t_sustained() -> TestResult {
    const N: u64 = 20_000;
    let s = run_sustained(N)?;
    let d = describe(&s, N);
    if s.missing == 0 && s.reordered == 0 {
        Ok(d)
    } else {
        Err(d)
    }
}

fn t_ctrlc() -> TestResult {
    let pty = spawn("ping", &["-t", "127.0.0.1"])?;
    let mut acc = Vec::new();
    let started = read_until(&pty, &mut acc, Duration::from_secs(5), |a, _| {
        text(a).contains("Reply from") || text(a).contains("Respuesta desde")
    });
    thread::sleep(Duration::from_secs(1));
    let t = Instant::now();
    pty.write_all(&[0x03]).map_err(|e| e.to_string())?;
    match wait_exit(&pty, Duration::from_secs(3)) {
        Some(code) => Ok(format!(
            "ping running before: {started}; exited in {} ms, exit code {code:#x}",
            t.elapsed().as_millis()
        )),
        None => Err("ping still running 3 s after Ctrl+C".into()),
    }
}

fn t_close_busy() -> TestResult {
    let pty = spawn_load(2_000_000)?;
    let pid = pty.child_id();
    let mut acc = Vec::new();
    if !read_until(&pty, &mut acc, Duration::from_secs(10), |a, s| {
        contains_from(a, s, b"menel-line-")
    }) {
        return Err("load never started".into());
    }
    // Stop reading entirely: the reader thread fills the channel and blocks (backpressure).
    thread::sleep(Duration::from_millis(1500));
    let t = Instant::now();
    pty.close().map_err(|e| e.to_string())?;
    let ms = t.elapsed().as_millis();
    thread::sleep(Duration::from_millis(200));
    let gone = !alive(pid, "cmd.exe");
    if ms < 5000 && gone {
        Ok(format!(
            "closed in {ms} ms with the consumer stalled; child gone: {gone}"
        ))
    } else {
        Err(format!("close took {ms} ms; child gone: {gone}"))
    }
}

fn t_four() -> TestResult {
    const N: u64 = 20_000;
    let t = Instant::now();
    let handles: Vec<_> = (0..4).map(|_| thread::spawn(|| run_sustained(N))).collect();
    let mut parts = Vec::new();
    let mut bad = false;
    for (i, h) in handles.into_iter().enumerate() {
        match h
            .join()
            .map_err(|_| "session thread panicked".to_string())?
        {
            Ok(s) => {
                bad |= s.missing != 0 || s.reordered != 0;
                parts.push(format!("#{i}: {}", describe(&s, N)));
            }
            Err(e) => {
                bad = true;
                parts.push(format!("#{i}: {e}"));
            }
        }
    }
    let d = format!(
        "{:.2}s total; {}",
        t.elapsed().as_secs_f64(),
        parts.join(" | ")
    );
    if bad { Err(d) } else { Ok(d) }
}

fn pgrep_sleep() -> Option<bool> {
    let st = Command::new("wsl.exe")
        .args(["-e", "pgrep", "-f", "sleep 61.7"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    Some(st.success())
}

fn t_wsl() -> TestResult {
    if pgrep_sleep() == Some(true) {
        return Err("a `sleep 61.7` already exists before the test; aborting".into());
    }
    let pty = spawn("wsl.exe", &["-e", "sh", "-c", "echo menel-wsl; sleep 61.7"])?;
    let pid = pty.child_id();
    let mut acc = Vec::new();
    if !read_until(&pty, &mut acc, Duration::from_secs(30), |a, s| {
        contains_from(a, s, b"menel-wsl")
    }) {
        return Err(format!("menel-wsl not seen: {:?}", text(&acc)));
    }
    thread::sleep(Duration::from_millis(500));
    let before = tree(pid);
    let was_running = pgrep_sleep() == Some(true);
    let t = Instant::now();
    pty.close().map_err(|e| e.to_string())?;
    let close_ms = t.elapsed().as_millis();

    let mut windows_left = before.clone();
    let mut sleep_left = true;
    let end = Instant::now() + Duration::from_secs(15);
    let mut windows_gone_ms = None;
    let mut linux_gone_ms = None;
    while Instant::now() < end {
        windows_left.retain(|(p, n)| alive(*p, n));
        if windows_left.is_empty() && windows_gone_ms.is_none() {
            windows_gone_ms = Some(t.elapsed().as_millis());
        }
        if sleep_left && pgrep_sleep() == Some(false) {
            sleep_left = false;
            linux_gone_ms = Some(t.elapsed().as_millis());
        }
        if windows_left.is_empty() && !sleep_left {
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }
    if sleep_left {
        // It is our own uniquely named process: clean it up.
        let _ = Command::new("wsl.exe")
            .args(["-e", "pkill", "-f", "sleep 61.7"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let names: Vec<String> = before.iter().map(|(p, n)| format!("{n}:{p}")).collect();
    let d = format!(
        "tree before close [{}]; sleep running before close: {was_running}; close {close_ms} ms; \
         windows tree gone after {windows_gone_ms:?} ms, linux sleep gone after {linux_gone_ms:?} ms",
        names.join(", ")
    );
    if windows_left.is_empty() && !sleep_left && was_running {
        Ok(d)
    } else {
        Err(format!(
            "{d}; leftover windows: {windows_left:?}, linux sleep alive: {sleep_left}"
        ))
    }
}

fn leak_cycle() -> Result<(), String> {
    let pty = spawn("cmd.exe", &["/c", "exit"])?;
    pty.wait().map_err(|e| e.to_string())?;
    pty.close().map_err(|e| e.to_string())
}

fn t_leaks() -> TestResult {
    for _ in 0..5 {
        leak_cycle()?;
    }
    let before = handle_count();
    let t = Instant::now();
    for _ in 0..1000 {
        leak_cycle()?;
    }
    let secs = t.elapsed().as_secs_f64();
    let after = handle_count();
    let diff = i64::from(after) - i64::from(before);
    let d =
        format!("handles before {before}, after {after} (diff {diff}); 1000 cycles in {secs:.1}s");
    if diff <= 5 { Ok(d) } else { Err(d) }
}

fn t_utf8() -> TestResult {
    let script = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Write-Output 'ñandú 日本語 🦀'";
    let pty = spawn("powershell.exe", &["-NoProfile", "-Command", script])?;
    let mut dec = Utf8Decoder::new();
    let mut decoded = String::new();
    let mut raw_len = 0;
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline && !strip_vt(&decoded).contains("🦀") {
        match pty.output().recv_timeout(Duration::from_millis(200)) {
            Ok(c) => {
                raw_len += c.len();
                decoded.push_str(&dec.push(&c));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    while let Ok(c) = pty.output().recv_timeout(Duration::from_millis(300)) {
        raw_len += c.len();
        decoded.push_str(&dec.push(&c));
    }
    decoded.push_str(&dec.finish());
    let clean = strip_vt(&decoded);
    if clean.contains("ñandú 日本語 🦀") {
        Ok(format!("intact in {raw_len} raw bytes"))
    } else {
        Err(format!("not intact: {clean:?}"))
    }
}

/// Splits a command line on whitespace, honouring double quotes (no escapes).
fn split_command(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// Sequence numbers of fixture lines (exactly 10 digits followed by a space, anywhere in the
/// VT-stripped text, which is robust to lines glued together by cursor movement). The fixture
/// payload is letters only, so the pattern is unambiguous.
fn fixture_seqs(stripped: &str) -> Vec<u64> {
    let b = stripped.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i - start == 10 && b.get(i) == Some(&b' ') {
                out.push(stripped[start..i].parse().unwrap_or(u64::MAX));
            }
        } else {
            i += 1;
        }
    }
    out
}

/// `throughput --cmd "<command line>" [--lines N]`: runs a menel-bench style fixture in a
/// 120x40 ConPTY and checks sequence continuity (seq starts at 0).
fn throughput(args: &[String]) -> TestResult {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
    };
    let line = flag("--cmd").ok_or("missing --cmd")?;
    let expect: Option<u64> = match flag("--lines") {
        Some(v) => Some(v.parse().map_err(|_| "bad --lines")?),
        None => None,
    };
    let parts = split_command(line);
    let (program, rest) = parts.split_first().ok_or("empty --cmd")?;
    let mut cmd = PtyCommand::new(program.clone());
    cmd.args = rest.to_vec();
    let pty = Session::spawn(&cmd, size(40, 120)).map_err(|e| format!("spawn: {e}"))?;

    let start = Instant::now();
    let mut acc = Vec::new();
    let mut last_data = start;
    let mut exit = None;
    let mut exited_at = None;
    loop {
        match pty.output().recv_timeout(Duration::from_millis(50)) {
            Ok(c) => {
                acc.extend_from_slice(&c);
                last_data = Instant::now();
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if exit.is_none() {
            exit = pty.try_wait().map_err(|e| e.to_string())?;
            if exit.is_some() {
                exited_at = Some(Instant::now());
            }
        }
        // After exit keep draining until the stream has been quiet for 500 ms.
        if exited_at.is_some() && last_data.elapsed() > Duration::from_millis(500) {
            break;
        }
        if start.elapsed() > Duration::from_secs(300) {
            return Err("timeout after 300 s".into());
        }
    }
    let data_secs = last_data.duration_since(start).as_secs_f64();
    let wall = start.elapsed().as_secs_f64();

    let seqs = fixture_seqs(&text(&acc));
    let max = seqs.iter().copied().filter(|&x| x != u64::MAX).max();
    let n = expect.unwrap_or_else(|| max.map_or(0, |m| m + 1));
    let mut seen = vec![false; n as usize];
    let (mut dups, mut reordered, mut prev, mut outside) = (0u64, 0u64, None::<u64>, 0u64);
    for &x in &seqs {
        if x >= n {
            outside += 1;
            continue;
        }
        if std::mem::replace(&mut seen[x as usize], true) {
            dups += 1;
        }
        if prev.is_some_and(|p| x < p) {
            reordered += 1;
        }
        prev = Some(x);
    }
    let distinct = seen.iter().filter(|s| **s).count() as u64;
    let gaps = n - distinct;
    let d = format!(
        "cmd exit {exit:?}; lines {distinct}/{n}, gaps {gaps}, dups {dups}, reordered {reordered}, \
         outside-range {outside}, raw {} bytes, last data at {data_secs:.2}s ({:.0} lines/s), wall {wall:.2}s",
        acc.len(),
        distinct as f64 / data_secs
    );
    if gaps == 0 && exit == Some(0) {
        Ok(d)
    } else {
        Err(d)
    }
}
