//! Command-line driver: argument parsing, sampling loop and summary.

use crate::classify::{Category, ProcInfo, classify};
use crate::csv::{self, Counters};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use crate::linux::Sampler;
#[cfg(windows)]
use crate::windows::Sampler;

const USAGE: &str = "\
Usage: menel-sample --terminal <name> [--terminal <name> ...] --out <file.csv>
                    [--interval-ms 500] [--duration-s 60] [--summary]

Samples the terminal processes (and their descendants) plus WSL environment processes
at a fixed interval and writes raw cumulative counters to CSV.

Options:
  --terminal <name>    Terminal executable name, e.g. WindowsTerminal.exe (repeatable, required)
  --out <file.csv>     Output CSV path (required)
  --interval-ms <n>    Sampling interval in milliseconds (default 500)
  --duration-s <n>     Run duration in seconds (default 60)
  --summary            Print a per-category summary to stdout at the end
  --help               Show this help";

struct Args {
    terminals: Vec<String>,
    out: String,
    interval_ms: u64,
    duration_s: u64,
    summary: bool,
}

enum Parsed {
    Run(Args),
    Help,
}

fn parse_args(argv: &[String]) -> Result<Parsed, String> {
    let mut terminals = Vec::new();
    let mut out = None;
    let mut interval_ms = 500u64;
    let mut duration_s = 60u64;
    let mut summary = false;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        let mut value = |flag: &str| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match a.as_str() {
            "--help" | "-h" => return Ok(Parsed::Help),
            "--summary" => summary = true,
            "--terminal" => terminals.push(value("--terminal")?),
            "--out" => out = Some(value("--out")?),
            "--interval-ms" => {
                interval_ms = value("--interval-ms")?
                    .parse()
                    .map_err(|_| "--interval-ms must be a positive integer".to_string())?;
            }
            "--duration-s" => {
                duration_s = value("--duration-s")?
                    .parse()
                    .map_err(|_| "--duration-s must be a non-negative integer".to_string())?;
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if interval_ms == 0 {
        return Err("--interval-ms must be a positive integer".to_string());
    }
    if terminals.is_empty() {
        return Err("at least one --terminal is required".to_string());
    }
    let out = out.ok_or_else(|| "--out is required".to_string())?;
    Ok(Parsed::Run(Args {
        terminals,
        out,
        interval_ms,
        duration_s,
        summary,
    }))
}

/// Per-category aggregates for `--summary`.
#[derive(Default)]
struct Stats {
    peak_ws: u64,
    peak_private: u64,
    max_procs: usize,
}

/// Tracks first/last CPU time per (pid, name) and per-category peaks.
#[derive(Default)]
struct Summary {
    cpu: HashMap<(u32, Category), (u64, u64, u32)>,
    stats: HashMap<Category, Stats>,
}

impl Summary {
    fn tick(&mut self, rows: &[(ProcInfo, Category, Counters)]) {
        let mut sums: HashMap<Category, (u64, u64, usize)> = HashMap::new();
        for (p, cat, c) in rows {
            let s = sums.entry(*cat).or_default();
            s.0 += c.working_set_bytes.unwrap_or(0);
            s.1 += c.private_bytes.unwrap_or(0);
            s.2 += 1;
            if let Some(cpu) = c.cpu_time_ms {
                let e = self.cpu.entry((p.pid, *cat)).or_insert((cpu, cpu, 0));
                e.1 = cpu;
                e.2 += 1;
            }
        }
        for (cat, (ws, pr, n)) in sums {
            let st = self.stats.entry(cat).or_default();
            st.peak_ws = st.peak_ws.max(ws);
            st.peak_private = st.peak_private.max(pr);
            st.max_procs = st.max_procs.max(n);
        }
    }

    fn print(&self) {
        println!(
            "{:<12} {:>12} {:>16} {:>18} {:>9}",
            "category", "cpu_ms", "peak_ws_bytes", "peak_private_bytes", "max_procs"
        );
        for cat in Category::ALL {
            let cpu: u64 = self
                .cpu
                .iter()
                .filter(|((_, c), (_, _, seen))| *c == cat && *seen >= 2)
                .map(|(_, (first, last, _))| last.saturating_sub(*first))
                .sum();
            let st = self.stats.get(&cat);
            println!(
                "{:<12} {:>12} {:>16} {:>18} {:>9}",
                cat.as_str(),
                cpu,
                st.map_or(0, |s| s.peak_ws),
                st.map_or(0, |s| s.peak_private),
                st.map_or(0, |s| s.max_procs)
            );
        }
        println!(
            "note: working-set sums double-count shared pages; never add them to private bytes."
        );
    }
}

fn run(args: &Args) -> Result<(), String> {
    let mut sampler = Sampler::new();
    let file = File::create(&args.out).map_err(|e| format!("cannot create {}: {e}", args.out))?;
    let mut w = BufWriter::new(file);
    let io_err = |e: std::io::Error| format!("write error: {e}");
    writeln!(w, "{}", csv::HEADER).map_err(io_err)?;

    let interval = Duration::from_millis(args.interval_ms);
    let total = Duration::from_secs(args.duration_s);
    let start = Instant::now();
    let mut summary = Summary::default();
    let mut n: u32 = 0;
    loop {
        let target = interval * n;
        if target >= total && n > 0 {
            break;
        }
        let now = start.elapsed();
        if target > now {
            std::thread::sleep(target - now);
        }
        let t_ms = start.elapsed().as_millis() as u64;
        let table = sampler.table();
        let relevant = classify(&table, &args.terminals);
        if n == 0 {
            let terms = relevant
                .iter()
                .filter(|(_, c)| *c == Category::Terminal)
                .count();
            eprintln!(
                "menel-sample: {} relevant processes at first tick ({terms} terminal)",
                relevant.len()
            );
            if terms == 0 {
                eprintln!(
                    "menel-sample: warning: no terminal process matched {:?}; sampling environment processes only",
                    args.terminals
                );
            }
        }
        let rows: Vec<_> = relevant
            .into_iter()
            .map(|(p, cat)| {
                let c = sampler.sample(p.pid);
                (p, cat, c)
            })
            .collect();
        for (p, cat, c) in &rows {
            writeln!(w, "{}", csv::row(t_ms, p.pid, p.ppid, &p.name, *cat, c)).map_err(io_err)?;
        }
        w.flush().map_err(io_err)?;
        if args.summary {
            summary.tick(&rows);
        }
        n += 1;
    }
    if args.summary {
        summary.print();
    }
    Ok(())
}

/// Parses the command line and runs the sampler; returns the process exit code.
pub fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&argv) {
        Ok(Parsed::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("menel-sample: {msg}\n{USAGE}");
            ExitCode::from(2)
        }
        Ok(Parsed::Run(args)) => match run(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(msg) => {
                eprintln!("menel-sample: {msg}");
                ExitCode::FAILURE
            }
        },
    }
}
