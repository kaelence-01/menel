//! `menel-bench` command-line driver. Usage: `menel-bench plain --lines N --width W`.

use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

const USAGE: &str = "Usage: menel-bench plain --lines N --width W";

fn parse_flag(args: &[String], name: &str) -> Option<usize> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1)?.parse().ok()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("plain") {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let (Some(lines), Some(width)) = (parse_flag(&args, "--lines"), parse_flag(&args, "--width"))
    else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut out = BufWriter::new(io::stdout().lock());
    for seq in 0..lines as u64 {
        if writeln!(out, "{}", menel_bench::fixture_line(seq, width)).is_err() {
            return ExitCode::from(1);
        }
    }
    if out.flush().is_err() {
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
