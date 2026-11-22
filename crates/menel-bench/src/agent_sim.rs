//! Synthetic AI coding agent for the M3 soak (`menel-bench agent-sim`).
//!
//! The *plan* (think / work / redraw phases) and every line's text are pure functions of the
//! seed, so two runs with the same seed produce the same output stream (apart from prompt
//! timing, which follows the wall clock). Every non-redraw output line starts with the fixture
//! prefix `"{seq:010} "` and `seq` is continuous across the run, so loss can be detected after
//! stripping VT (see [`crate::strip_ansi`], [`crate::parse_seq`], [`crate::find_gaps`]).
//!
//! The agent periodically prompts for approval (text + BEL + OSC 9) and blocks on stdin until a
//! line arrives. While it waits it prints nothing.
//!
//! OS-specific code: none (portable across Windows, Linux, macOS).

use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Interval at which output bursts are flushed.
const TICK: Duration = Duration::from_millis(20);
/// Frames drawn by one full-screen redraw phase.
const REDRAW_FRAMES: u32 = 12;

/// Small deterministic generator (SplitMix64).
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// Creates a generator from `seed`.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform value in `lo..=hi`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next_u64() % (hi - lo + 1)
    }
}

/// One step of the agent's behaviour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Quiet period.
    Think {
        /// Duration in milliseconds.
        ms: u64,
    },
    /// Burst of output lines.
    Work {
        /// Duration in milliseconds.
        ms: u64,
        /// Lines per second.
        lps: u64,
        /// Lifetime of the tool process spawned with `--tools`, in milliseconds.
        tool_ms: u64,
    },
    /// Full-screen, cursor-addressed redraw (alternate screen).
    Redraw,
}

/// Infinite deterministic sequence of [`Phase`]s for a seed.
#[derive(Debug, Clone)]
pub struct Schedule {
    rng: Rng,
    next_is_work: bool,
}

impl Schedule {
    /// Creates the schedule for `seed`.
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            next_is_work: false,
        }
    }
}

impl Iterator for Schedule {
    type Item = Phase;

    fn next(&mut self) -> Option<Phase> {
        let phase = if !self.next_is_work {
            Phase::Think {
                ms: self.rng.range(1000, 4000),
            }
        } else if self.rng.range(0, 5) == 0 {
            Phase::Redraw
        } else {
            Phase::Work {
                ms: self.rng.range(1000, 5000),
                lps: self.rng.range(200, 2000),
                tool_ms: self.rng.range(500, 3000),
            }
        };
        // A redraw is followed by more work; otherwise think and work alternate.
        self.next_is_work = !self.next_is_work || matches!(phase, Phase::Redraw);
        Some(phase)
    }
}

const FILES: [&str; 6] = [
    "src/main.rs",
    "src/lib.rs",
    "crates/core/src/term.rs",
    "tests/session.rs",
    "docs/adr/0005.md",
    "Cargo.toml",
];
const TESTS: [&str; 5] = [
    "session::spawn_ok",
    "ring::wraps",
    "proto::roundtrip",
    "agent::detects",
    "pty::resize",
];

/// Text (plain, without prefix or colors) and SGR color code for the work line `seq`.
/// A pure function of `(seed, seq)`.
fn work_text(seed: u64, seq: u64) -> (u8, String) {
    let h = Rng::new(seed ^ seq.wrapping_mul(0xA24B_AED4_963E_E407)).next_u64();
    let file = FILES[(h >> 8) as usize % FILES.len()];
    let n = (h >> 16) % 900 + 1;
    match h % 5 {
        0 => (36, format!("● Read {file} ({n} lines)")),
        1 => (32, format!("+ added line {n} in {file}")),
        2 => (31, format!("- removed line {n} in {file}")),
        3 => (
            33,
            format!(
                "test {} ... ok ({n} ms)",
                TESTS[(h >> 24) as usize % TESTS.len()]
            ),
        ),
        _ => (35, format!("● Edit {file}:{n}")),
    }
}

/// Formats work line `seq`: `"{seq:010} "` + colored text, visible text capped to `width`
/// columns (the prefix included). Contains no newline.
pub fn work_line(seed: u64, seq: u64, width: usize) -> String {
    let (color, mut text) = work_text(seed, seq);
    let room = width.saturating_sub(11).max(1);
    if let Some((idx, _)) = text.char_indices().nth(room) {
        text.truncate(idx);
    }
    format!("{seq:010} \x1b[{color}m{text}\x1b[0m")
}

/// Result of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    /// Sequenced lines written.
    pub lines: u64,
    /// Prompts answered.
    pub prompts: u64,
    /// Sequence number of the last line (0 if none).
    pub last_seq: u64,
}

impl Summary {
    /// The final report line.
    pub fn line(&self) -> String {
        format!(
            "agent-sim done lines={} prompts={} last_seq={}",
            self.lines, self.prompts, self.last_seq
        )
    }
}

/// Options of [`run`].
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Seed of the plan and line texts.
    pub seed: u64,
    /// Run length in seconds.
    pub duration_s: u64,
    /// Seconds between approval prompts.
    pub prompt_every_s: u64,
    /// Line width in columns.
    pub width: usize,
    /// Spawn a short-lived `tool-sim` child per work burst.
    pub tools: bool,
}

struct Sim<'a, W: Write, R: Read> {
    out: W,
    input: &'a mut R,
    stdin_closed: bool,
    seq: u64,
    prompts: u64,
    opts: Options,
    children: Vec<Child>,
}

impl<W: Write, R: Read> Sim<'_, W, R> {
    fn emit_line(&mut self, line: &str) -> io::Result<()> {
        writeln!(self.out, "{line}")?;
        self.seq += 1;
        Ok(())
    }

    fn sleep_flush(&mut self, d: Duration) -> io::Result<()> {
        self.out.flush()?;
        thread::sleep(d);
        Ok(())
    }

    fn think(&mut self, ms: u64, deadline: Instant) -> io::Result<()> {
        let end = (Instant::now() + Duration::from_millis(ms)).min(deadline);
        self.out.flush()?;
        while Instant::now() < end {
            thread::sleep(TICK.min(end - Instant::now()));
        }
        Ok(())
    }

    fn work(&mut self, ms: u64, lps: u64, tool_ms: u64, deadline: Instant) -> io::Result<()> {
        if self.opts.tools {
            if let Some(child) = spawn_tool(tool_ms) {
                self.children.push(child);
            }
        }
        let start = Instant::now();
        let end = (start + Duration::from_millis(ms)).min(deadline);
        let mut due = 0.0_f64;
        let mut last = start;
        while Instant::now() < end {
            let now = Instant::now();
            due += now.duration_since(last).as_secs_f64() * lps as f64;
            last = now;
            while due >= 1.0 {
                let line = work_line(self.opts.seed, self.seq, self.opts.width);
                self.emit_line(&line)?;
                due -= 1.0;
            }
            self.sleep_flush(TICK)?;
        }
        Ok(())
    }

    fn redraw(&mut self, deadline: Instant) -> io::Result<()> {
        write!(self.out, "\x1b[?1049h\x1b[2J")?;
        for frame in 0..REDRAW_FRAMES {
            if Instant::now() >= deadline {
                break;
            }
            for row in 1..=8u32 {
                let pct = (frame * 100 / REDRAW_FRAMES).min(100);
                write!(
                    self.out,
                    "\x1b[{row};1H\x1b[2Kagent-sim redraw frame {frame} row {row} [{pct:3}%]"
                )?;
            }
            self.sleep_flush(Duration::from_millis(50))?;
        }
        // Terminate the last row so the next sequenced line starts on a fresh line in the stream.
        write!(self.out, "\r\n\x1b[?1049l")?;
        self.out.flush()
    }

    /// Prints the approval prompt, then blocks until a line arrives on stdin.
    fn prompt(&mut self) -> io::Result<()> {
        self.prompts += 1;
        write!(
            self.out,
            "Proceed with step {}? [y/n] \x07\x1b]9;agent-sim waiting for approval\x07",
            self.prompts
        )?;
        self.out.flush()?;
        let approved = self.read_answer()?;
        let verdict = if approved { "approved" } else { "rejected" };
        let line = format!("\r\n{:010} {verdict}", self.seq);
        self.emit_line(&line)?;
        self.out.flush()
    }

    /// Reads a line from stdin (terminated by `\n` or `\r`); empty lines are skipped. Returns
    /// true for an answer starting with `y`/`Y`. At EOF, answers `n` immediately from then on.
    fn read_answer(&mut self) -> io::Result<bool> {
        if self.stdin_closed {
            return Ok(false);
        }
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            match self.input.read(&mut byte) {
                Ok(0) => {
                    self.stdin_closed = true;
                    break;
                }
                Ok(_) if byte[0] == b'\n' || byte[0] == b'\r' => {
                    if !line.is_empty() {
                        break;
                    }
                }
                Ok(_) => line.push(byte[0]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    self.stdin_closed = true;
                    break;
                }
            }
        }
        Ok(matches!(line.first(), Some(b'y' | b'Y')))
    }

    fn reap(&mut self, all: bool) {
        self.children.retain_mut(|c| {
            if all {
                let _ = c.wait();
                false
            } else {
                !matches!(c.try_wait(), Ok(Some(_)))
            }
        });
    }
}

/// Spawns `menel-bench tool-sim --ms <ms>` (this executable re-executed) with null stdio.
fn spawn_tool(ms: u64) -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    Command::new(exe)
        .args(["tool-sim", "--ms", &ms.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Lightly busy-loops for `ms` milliseconds (the `tool-sim` mode).
pub fn tool_sim(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        let spin = Instant::now() + Duration::from_millis(2);
        while Instant::now() < spin {
            std::hint::spin_loop();
        }
        thread::sleep(Duration::from_millis(8));
    }
}

/// Runs the simulated agent for `opts.duration_s` seconds, reading approvals from `input`.
pub fn run<W: Write, R: Read>(opts: Options, input: &mut R, out: W) -> io::Result<Summary> {
    let start = Instant::now();
    let deadline = start + Duration::from_secs(opts.duration_s);
    let prompt_every = Duration::from_secs(opts.prompt_every_s.max(1));
    let mut next_prompt = start + prompt_every;
    let mut sim = Sim {
        out,
        input,
        stdin_closed: false,
        seq: 0,
        prompts: 0,
        opts,
        children: Vec::new(),
    };
    let mut schedule = Schedule::new(opts.seed);
    while Instant::now() < deadline {
        if Instant::now() >= next_prompt {
            sim.prompt()?;
            next_prompt = Instant::now() + prompt_every;
            continue;
        }
        let Some(phase) = schedule.next() else { break };
        match phase {
            Phase::Think { ms } => sim.think(ms, deadline.min(next_prompt))?,
            Phase::Work { ms, lps, tool_ms } => {
                sim.work(ms, lps, tool_ms, deadline.min(next_prompt))?;
            }
            Phase::Redraw => sim.redraw(deadline.min(next_prompt))?,
        }
        sim.reap(false);
    }
    sim.reap(true);
    let summary = Summary {
        lines: sim.seq,
        prompts: sim.prompts,
        last_seq: sim.seq.saturating_sub(1),
    };
    let line = summary.line();
    writeln!(sim.out, "{line}")?;
    sim.out.flush()?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{find_gaps, parse_seq, strip_ansi};

    #[test]
    fn same_seed_same_plan() {
        let a: Vec<_> = Schedule::new(7).take(200).collect();
        let b: Vec<_> = Schedule::new(7).take(200).collect();
        assert_eq!(a, b);
        let c: Vec<_> = Schedule::new(8).take(200).collect();
        assert_ne!(a, c);
    }

    #[test]
    fn plan_is_within_bounds_and_alternates() {
        let plan: Vec<_> = Schedule::new(3).take(400).collect();
        assert!(matches!(plan[0], Phase::Think { .. }));
        for (i, p) in plan.iter().enumerate() {
            match *p {
                Phase::Think { ms } => assert!((1000..=4000).contains(&ms)),
                Phase::Work { ms, lps, tool_ms } => {
                    assert!((1000..=5000).contains(&ms));
                    assert!((200..=2000).contains(&lps));
                    assert!((500..=3000).contains(&tool_ms));
                }
                Phase::Redraw => assert!(i > 0),
            }
        }
        assert!(plan.iter().any(|p| matches!(p, Phase::Redraw)));
        assert!(plan.iter().any(|p| matches!(p, Phase::Work { .. })));
    }

    #[test]
    fn lines_are_deterministic_and_sequenced() {
        assert_eq!(work_line(1, 5, 100), work_line(1, 5, 100));
        assert_ne!(work_line(1, 5, 100), work_line(2, 5, 100));
        let lines: Vec<String> = (10..20).map(|s| work_line(9, s, 100)).collect();
        let seqs: Vec<u64> = lines
            .iter()
            .map(|l| parse_seq(&strip_ansi(l)).unwrap())
            .collect();
        assert_eq!(seqs, (10..20).collect::<Vec<_>>());
        assert!(find_gaps(seqs).is_empty());
        assert!(
            lines
                .iter()
                .all(|l| l.contains("\x1b[") && !l.contains('\n'))
        );
    }

    #[test]
    fn width_caps_visible_text() {
        for s in 0..50 {
            assert!(strip_ansi(&work_line(4, s, 30)).chars().count() <= 30);
        }
        assert!(strip_ansi(&work_line(4, 0, 1)).chars().count() >= 12);
    }

    #[test]
    fn run_answers_prompt_and_reports() {
        let opts = Options {
            seed: 1,
            duration_s: 2,
            prompt_every_s: 1,
            width: 80,
            tools: false,
        };
        let mut input = io::Cursor::new(b"y\r\nn\n".to_vec());
        let mut out = Vec::new();
        let sum = run(opts, &mut input, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(sum.prompts >= 1);
        assert!(
            text.contains(
                "Proceed with step 1? [y/n] \x07\x1b]9;agent-sim waiting for approval\x07"
            )
        );
        assert!(text.contains("approved"));
        assert!(text.trim_end().ends_with(&sum.line()));
        let seqs: Vec<u64> = strip_ansi(&text).lines().filter_map(parse_seq).collect();
        assert!(find_gaps(seqs.iter().copied()).is_empty());
        assert_eq!(seqs.len() as u64, sum.lines);
    }
}
