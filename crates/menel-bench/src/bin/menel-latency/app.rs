//! Command-line driver: argument parsing, calibration, measurement loop and reporting.

use crate::csv::{self, Meta, Status};
use crate::diff::{self, Rect};
use crate::stats::{self, Lcg, UnstableRun};
use crate::{selftest, win};
use std::fs;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

const USAGE: &str = "\
Usage: menel-latency --iterations <n> --out <file.csv> [--delay-s 5] [--interval-ms 120]
                     [--timeout-ms 1000] [--preflight-ms 1500] [--summary] [--self-test]

Black-box keystroke-to-echo latency probe. After the delay it takes the foreground window,
types 'x' and Backspace into it with SendInput and measures the time until the echo appears
on screen. Click into an idle terminal prompt during the countdown.

Options:
  --iterations <n>    Number of measured keystrokes (required)
  --out <file.csv>    Output CSV path (required)
  --delay-s <n>       Seconds before the foreground window is taken (default 5)
  --interval-ms <n>   Mean pause between samples, +/- 20 % jitter (default 120)
  --timeout-ms <n>    Per-sample echo timeout (default 1000)
  --summary           Print count and min/mean/p50/p95/p99/max to stdout
  --self-test         Measure the probe's own window instead of the foreground window
  --help              Show this help

Exit codes: 0 ok, 2 bad arguments or runtime error, 3 foreground window changed,
4 echo not detected, 5 screen not static (blinking cursor or animation).";

const POLL_TIMEOUT_MS: u64 = 1000;

struct Args {
    iterations: usize,
    out: String,
    delay_s: u64,
    interval_ms: u64,
    timeout_ms: u64,
    preflight_ms: u64,
    summary: bool,
    self_test: bool,
}

enum Parsed {
    Run(Args),
    Help,
}

fn parse_args(argv: &[String]) -> Result<Parsed, String> {
    let (mut iterations, mut out) = (None, None);
    let (mut delay_s, mut interval_ms, mut timeout_ms, mut preflight_ms) =
        (5u64, 120u64, 1000u64, 1500u64);
    let (mut summary, mut self_test) = (false, false);
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        let mut value = |flag: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        fn num<T: std::str::FromStr>(flag: &str, v: String) -> Result<T, String> {
            v.parse()
                .map_err(|_| format!("{flag} expects a non-negative integer, got '{v}'"))
        }
        match a.as_str() {
            "--help" | "-h" => return Ok(Parsed::Help),
            "--summary" => summary = true,
            "--self-test" => self_test = true,
            "--iterations" => iterations = Some(num("--iterations", value("--iterations")?)?),
            "--out" => out = Some(value("--out")?),
            "--delay-s" => delay_s = num("--delay-s", value("--delay-s")?)?,
            "--interval-ms" => interval_ms = num("--interval-ms", value("--interval-ms")?)?,
            "--preflight-ms" => preflight_ms = num("--preflight-ms", value("--preflight-ms")?)?,
            "--timeout-ms" => timeout_ms = num("--timeout-ms", value("--timeout-ms")?)?,
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    let iterations: usize = iterations.ok_or("--iterations is required")?;
    if iterations == 0 {
        return Err("--iterations must be at least 1".into());
    }
    if timeout_ms == 0 {
        return Err("--timeout-ms must be at least 1".into());
    }
    Ok(Parsed::Run(Args {
        iterations,
        out: out.ok_or("--out is required")?,
        delay_s,
        interval_ms,
        timeout_ms,
        preflight_ms,
        summary,
        self_test,
    }))
}

/// Terminal failure with its exit code.
struct Fail {
    code: u8,
    msg: String,
}

impl Fail {
    fn new(code: u8, msg: impl Into<String>) -> Self {
        Self {
            code,
            msg: msg.into(),
        }
    }
}

struct Sample {
    latency_ms: Option<f64>,
    status: Status,
}

/// What was measured, even when the run was aborted midway.
struct Report {
    region: Option<(i32, i32, usize, usize)>,
    samples: Vec<Sample>,
    abort: Option<Fail>,
}

/// Safety guard: fails unless the target is still the foreground window.
fn guard(target: HWND) -> Result<(), Fail> {
    let now = win::foreground();
    if now == target {
        Ok(())
    } else {
        Err(Fail::new(
            3,
            format!(
                "foreground window changed: aborted to avoid typing into another window (now: class='{}' title='{}')",
                win::window_class(now),
                win::window_title(now)
            ),
        ))
    }
}

fn type_x(target: HWND) -> Result<(), Fail> {
    guard(target)?;
    win::send_char(u16::from(b'x')).map_err(|e| Fail::new(2, e))
}

fn type_backspace(target: HWND) -> Result<(), Fail> {
    guard(target)?;
    win::send_backspace().map_err(|e| Fail::new(2, e))
}

fn win_err(e: String) -> Fail {
    Fail::new(2, e)
}

const NOT_STATIC: &str = "screen not static (blinking cursor or animation?): disable cursor blinking in the terminal and the system, then retry";

/// Captures the client rect every 50 ms for `duration_ms` without sending keys; fails with
/// exit code 5 if anything changes.
fn preflight(client: (i32, i32, usize, usize), duration_ms: u64) -> Result<(), Fail> {
    if duration_ms == 0 {
        return Ok(());
    }
    let (cx, cy, cw, ch) = client;
    let mut cap = win::Capture::new(cx, cy, cw, ch).map_err(win_err)?;
    cap.grab().map_err(win_err)?;
    let first = cap.pixels().to_vec();
    let end = Instant::now() + Duration::from_millis(duration_ms);
    while Instant::now() < end {
        sleep(Duration::from_millis(50));
        cap.grab().map_err(win_err)?;
        if let Some(b) = diff::bounding_box(&first, cap.pixels(), cw, ch, cap.stride()) {
            return Err(Fail::new(
                5,
                format!(
                    "{NOT_STATIC} (changed box in client area: x={} y={} w={} h={})",
                    b.x, b.y, b.w, b.h
                ),
            ));
        }
    }
    Ok(())
}

/// Finds the echo region: returns `(x, y, w, h)` in screen pixels.
fn calibrate(target: HWND, client: (i32, i32, usize, usize)) -> Result<Rect, Fail> {
    let (cx, cy, cw, ch) = client;
    let mut cap = win::Capture::new(cx, cy, cw, ch).map_err(win_err)?;
    cap.grab().map_err(win_err)?;
    let first = cap.pixels().to_vec();
    type_x(target)?;
    sleep(Duration::from_millis(500));
    cap.grab().map_err(win_err)?;
    let bbox = diff::bounding_box(&first, cap.pixels(), cw, ch, cap.stride());
    // Always try to restore the prompt before judging the result.
    type_backspace(target)?;
    let Some(bbox) = bbox else {
        return Err(Fail::new(
            4,
            "echo not detected: is the window at an idle prompt?",
        ));
    };
    let deadline = Instant::now() + Duration::from_millis(POLL_TIMEOUT_MS);
    while Instant::now() < deadline {
        cap.grab().map_err(win_err)?;
        if diff::region_equal(&first, cap.pixels(), cap.stride(), bbox) {
            break;
        }
    }
    Ok(diff::pad_clamp(bbox, 2, cw, ch))
}

fn measure(
    args: &Args,
    target: HWND,
    region: (i32, i32, usize, usize),
    samples: &mut Vec<Sample>,
) -> Result<(), Fail> {
    let (rx, ry, rw, rh) = region;
    let mut cap = win::Capture::new(rx, ry, rw, rh).map_err(win_err)?;
    let freq = win::qpf();
    let timeout_ticks = args.timeout_ms as i64 * freq / 1000;
    let restore_ticks = POLL_TIMEOUT_MS as i64 * freq / 1000;
    let mut rng = Lcg::new(42);
    let mut baseline: Vec<u8> = Vec::new();
    let mut unstable_run = UnstableRun::default();
    for _ in 0..args.iterations {
        guard(target)?;
        cap.grab().map_err(win_err)?;
        baseline.clear();
        baseline.extend_from_slice(cap.pixels());
        sleep(Duration::from_millis(20));
        cap.grab().map_err(win_err)?;
        let unstable = cap.pixels() != baseline.as_slice();
        let abort = unstable_run.record(unstable);
        if unstable {
            samples.push(Sample {
                latency_ms: None,
                status: Status::Unstable,
            });
            if abort {
                return Err(Fail::new(5, NOT_STATIC));
            }
            sleep(Duration::from_secs_f64(
                rng.jitter(args.interval_ms as f64) / 1000.0,
            ));
            continue;
        }
        let t0 = win::qpc();
        type_x(target)?;
        let mut latency = None;
        loop {
            cap.grab().map_err(win_err)?;
            let now = win::qpc();
            if cap.pixels() != baseline.as_slice() {
                latency = Some(win::ticks_to_ms(t0, now, freq));
                break;
            }
            if now - t0 >= timeout_ticks {
                break;
            }
        }
        type_backspace(target)?;
        let restore_start = win::qpc();
        let mut restored = false;
        loop {
            cap.grab().map_err(win_err)?;
            if cap.pixels() == baseline.as_slice() {
                restored = true;
                break;
            }
            if win::qpc() - restore_start >= restore_ticks {
                break;
            }
        }
        let status = match (latency, restored) {
            (None, _) => Status::Timeout,
            (Some(_), false) => Status::RestoreFail,
            (Some(_), true) => Status::Ok,
        };
        samples.push(Sample {
            latency_ms: latency,
            status,
        });
        sleep(Duration::from_secs_f64(
            rng.jitter(args.interval_ms as f64) / 1000.0,
        ));
    }
    Ok(())
}

fn run_target(args: &Args, target: HWND, report: &mut Report, meta: &mut Meta) {
    let result = (|| {
        let client = win::client_rect(target).map_err(win_err)?;
        preflight(client, args.preflight_ms)?;
        let bbox = calibrate(target, client)?;
        let region = (
            client.0 + bbox.x as i32,
            client.1 + bbox.y as i32,
            bbox.w,
            bbox.h,
        );
        report.region = Some(region);
        meta.region = region;
        eprintln!(
            "calibrated region: x={} y={} w={} h={}",
            region.0, region.1, region.2, region.3
        );
        measure(args, target, region, &mut report.samples)
    })();
    report.abort = result.err();
}

fn write_csv(path: &str, meta: &Meta, samples: &[Sample]) -> Result<(), String> {
    let mut text = csv::preamble(meta);
    for (i, s) in samples.iter().enumerate() {
        text.push_str(&csv::row(i + 1, s.latency_ms, s.status));
        text.push('\n');
    }
    fs::write(path, text).map_err(|e| format!("cannot write {path}: {e}"))
}

fn print_summary(samples: &[Sample]) {
    let ok: Vec<f64> = samples
        .iter()
        .filter(|s| s.status == Status::Ok)
        .filter_map(|s| s.latency_ms)
        .collect();
    let count = |st| samples.iter().filter(|s| s.status == st).count();
    let (timeouts, restore_fail) = (count(Status::Timeout), count(Status::RestoreFail));
    let unstable = count(Status::Unstable);
    println!("ok: {}", ok.len());
    println!("timeouts: {timeouts}");
    println!("restore_fail: {restore_fail}");
    println!("unstable: {unstable}");
    match stats::summarize(&ok, timeouts, restore_fail, unstable) {
        Some(s) => {
            println!("min_ms: {:.3}", s.min);
            println!("mean_ms: {:.3}", s.mean);
            println!("p50_ms: {:.3}", s.p50);
            println!("p95_ms: {:.3}", s.p95);
            println!("p99_ms: {:.3}", s.p99);
            println!("max_ms: {:.3}", s.max);
        }
        None => println!("no ok samples"),
    }
}

/// Binary entry point.
pub fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(Parsed::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Run(a)) => a,
        Err(e) => {
            eprintln!("menel-latency: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = win::init_dpi() {
        eprintln!("menel-latency: warning: {e}");
    }
    let mut window = None;
    let target = if args.self_test {
        match selftest::open() {
            Ok(w) => {
                let hwnd = w.hwnd;
                window = Some(w);
                let deadline = Instant::now() + Duration::from_secs(2);
                while win::foreground() != hwnd {
                    if Instant::now() >= deadline {
                        if let Some(w) = window.take() {
                            w.close();
                        }
                        eprintln!(
                            "menel-latency: self-test window did not become the foreground window within 2 s"
                        );
                        return ExitCode::from(3);
                    }
                    sleep(Duration::from_millis(20));
                }
                // Let the first paint and the activation animation settle.
                sleep(Duration::from_millis(500));
                hwnd
            }
            Err(e) => {
                eprintln!("menel-latency: {e}");
                return ExitCode::from(2);
            }
        }
    } else {
        for left in (1..=args.delay_s).rev() {
            eprintln!("taking the foreground window in {left} s: click into the terminal now");
            sleep(Duration::from_secs(1));
        }
        win::foreground()
    };
    if target.is_invalid() {
        eprintln!("menel-latency: no foreground window");
        return ExitCode::from(2);
    }
    let mut meta = Meta {
        monitor_hz: win::monitor_hz(target),
        window_title: win::window_title(target),
        window_class: win::window_class(target),
        region: (0, 0, 0, 0),
        iterations: args.iterations,
    };
    eprintln!(
        "target: title='{}' class='{}' monitor_hz={}",
        meta.window_title, meta.window_class, meta.monitor_hz
    );
    let mut report = Report {
        region: None,
        samples: Vec::new(),
        abort: None,
    };
    run_target(&args, target, &mut report, &mut meta);
    if let Some(w) = window.take() {
        w.close();
    }
    let mut code = 0u8;
    if report.region.is_some() {
        if let Err(e) = write_csv(&args.out, &meta, &report.samples) {
            eprintln!("menel-latency: {e}");
            code = 2;
        }
        if args.summary {
            print_summary(&report.samples);
        }
    }
    if let Some(f) = report.abort {
        eprintln!("menel-latency: {}", f.msg);
        code = f.code;
    }
    ExitCode::from(code)
}
