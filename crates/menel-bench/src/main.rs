//! `menel-bench` command-line driver. Run it inside the terminal under test to produce
//! deterministic output loads (see `menel_bench::fixtures`).

use std::io::{self, BufWriter, Write};
use std::process::ExitCode;
use std::time::Duration;

use menel_bench::agent_sim;
use menel_bench::fixture_line;
use menel_bench::fixtures::{Pacer, TUI_ENTER, TUI_LEAVE, ansi_line, tui_frame, write_bursts};

const USAGE: &str = "Usage:
  menel-bench plain --lines N --width W [--rate LPS]
  menel-bench ansi --lines N --width W [--rate LPS]
  menel-bench tui --frames F --rows R --cols C [--fps N]
  menel-bench burst --bursts B --burst-lines L --width W --pause-ms P
  menel-bench agent-sim [--seed N] [--duration-s D] [--prompt-every-s P] [--width W] [--tools]
  menel-bench tool-sim --ms N
  menel-bench --help";

/// Marker for a usage error (exit 2).
struct Usage;

/// Value of an optional numeric flag: `Ok(None)` if absent, `Err` if present but invalid.
fn opt_flag(args: &[String], name: &str) -> Result<Option<u64>, Usage> {
    match args.iter().position(|a| a == name) {
        None => Ok(None),
        Some(i) => args
            .get(i + 1)
            .and_then(|v| v.parse().ok())
            .map(Some)
            .ok_or(Usage),
    }
}

fn req_flag(args: &[String], name: &str) -> Result<u64, Usage> {
    opt_flag(args, name)?.ok_or(Usage)
}

fn to_usize(v: u64) -> Result<usize, Usage> {
    usize::try_from(v).map_err(|_| Usage)
}

fn to_u16(v: u64) -> Result<u16, Usage> {
    u16::try_from(v).map_err(|_| Usage)
}

/// Writes `lines` lines produced by `make`, paced at `rate` lines per second.
fn run_lines<W: Write>(
    out: &mut W,
    lines: u64,
    rate: u64,
    make: impl Fn(u64) -> String,
) -> io::Result<()> {
    let mut pacer = Pacer::new(rate);
    for seq in 0..lines {
        writeln!(out, "{}", make(seq))?;
        if pacer.tick(seq + 1) {
            out.flush()?;
        }
    }
    if pacer.is_limited() {
        out.flush()?;
        pacer.finish(lines);
    }
    out.flush()
}

fn run_frames<W: Write>(
    out: &mut W,
    frames: u64,
    rows: u16,
    cols: u16,
    fps: u64,
) -> io::Result<()> {
    let mut pacer = Pacer::with_check_every(fps, 1);
    for frame in 0..frames {
        out.write_all(tui_frame(frame, rows, cols).as_bytes())?;
        out.flush()?;
        pacer.tick(frame + 1);
    }
    Ok(())
}

fn run(args: &[String]) -> Result<io::Result<()>, Usage> {
    let mode = args.first().map(String::as_str).ok_or(Usage)?;
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    match mode {
        "plain" | "ansi" => {
            let lines = req_flag(args, "--lines")?;
            let width = to_usize(req_flag(args, "--width")?)?;
            let rate = opt_flag(args, "--rate")?.unwrap_or(0);
            Ok(if mode == "plain" {
                run_lines(&mut out, lines, rate, |s| fixture_line(s, width))
            } else {
                run_lines(&mut out, lines, rate, |s| ansi_line(s, width))
            })
        }
        "tui" => {
            let frames = req_flag(args, "--frames")?;
            let rows = to_u16(req_flag(args, "--rows")?)?;
            let cols = to_u16(req_flag(args, "--cols")?)?;
            let fps = opt_flag(args, "--fps")?.unwrap_or(0);
            let entered = out.write_all(TUI_ENTER.as_bytes());
            let body = entered.and_then(|()| run_frames(&mut out, frames, rows, cols, fps));
            // Always restore the terminal, even if a frame write failed.
            let left = out
                .write_all(TUI_LEAVE.as_bytes())
                .and_then(|()| out.flush());
            Ok(body.and(left))
        }
        "burst" => {
            let bursts = req_flag(args, "--bursts")?;
            let burst_lines = req_flag(args, "--burst-lines")?;
            let width = to_usize(req_flag(args, "--width")?)?;
            let pause = Duration::from_millis(req_flag(args, "--pause-ms")?);
            Ok(write_bursts(&mut out, bursts, burst_lines, width, pause).and_then(|_| out.flush()))
        }
        "agent-sim" => {
            let opts = agent_sim::Options {
                seed: opt_flag(args, "--seed")?.unwrap_or(1),
                duration_s: opt_flag(args, "--duration-s")?.unwrap_or(60),
                prompt_every_s: opt_flag(args, "--prompt-every-s")?.unwrap_or(30),
                width: to_usize(opt_flag(args, "--width")?.unwrap_or(100))?,
                tools: args.iter().any(|a| a == "--tools"),
            };
            Ok(agent_sim::run(opts, &mut io::stdin().lock(), &mut out).map(|_| ()))
        }
        "tool-sim" => {
            agent_sim::tool_sim(req_flag(args, "--ms")?);
            Ok(Ok(()))
        }
        _ => Err(Usage),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(&args) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(_)) => ExitCode::from(1),
        Err(Usage) => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
