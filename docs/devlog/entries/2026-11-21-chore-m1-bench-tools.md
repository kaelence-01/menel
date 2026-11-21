---
date: 2026-11-21
branch: feature/m1-bench-tools
type: feat
author: Marcos Ramos Jacome
agents: claude:orchestrator, claude:sonnet (t1-fixtures, t2-sampler, t3-suite-c), opencode:deepseek-v4.1-flash-free (runner)
pr: pending
version: unreleased
---

# M1 wave 1: benchmark fixtures, process sampler and Suite C

## What changes

- `menel-bench` produces four deterministic output loads, all carrying sequence numbers:
  - `plain`
  - `ansi`: SGR colours and styles
  - `tui`: alternate screen and full-screen redraws
  - `burst`: bursts of lines separated by pauses
- Each load is paced by lines or frames per second (`--rate`, `--fps`).
- New `strip_ansi` recovers the plain text, and therefore the sequence numbers, from styled
  output.
- New binary `menel-sample` samples a terminal's process tree plus the WSL processes at a fixed
  interval and writes raw cumulative counters to CSV: CPU time, working set, private bytes and I/O.
  - Each process falls into one attribution category from the methodology: terminal, pty-layer,
    environment, shell or agent.
  - `--summary` prints per-category totals.
  - Backends: Win32 (Toolhelp + psapi, through the `windows` 0.62.2 crate, Windows-only
    dependency) and Linux `/proc`.
  - Other platforms compile to a stub that exits with code 2.
- `bench/suite-c/` (scenario B5) generates an identical synthetic repo in `~/projects` and under
  `/mnt/c`. It times `git status` (clean and dirty), file enumeration, search and a clean
  `cargo build` with repetitions, and writes CSV plus a median summary with the Windows/Linux
  ratio. It never touches a directory without its `.menel-suite-c` marker.

## Why

M1 needs a reproducible baseline of Windows Terminal, Warp and the VS Code terminal before MENEL
claims anything. These tools generate equivalent loads in every terminal and separate the
terminal's own cost from the PTY layer, WSL, shells and agents. The filesystem cost is measured
apart, so it is never blamed on a renderer.

## Files and areas

- `crates/menel-bench/src/lib.rs`, `src/main.rs`, `src/fixtures/`
- `crates/menel-bench/src/bin/menel-sample/`, `crates/menel-bench/Cargo.toml`, `Cargo.lock`
- `bench/suite-c/`
- `docs/roadmap.md` (M1 checklist)

## How to test

```bash
make ci
cargo run -p menel-bench -- tui --frames 30 --rows 20 --cols 80 --fps 30
cargo build -p menel-bench --bin menel-sample --target x86_64-pc-windows-gnu
./target/x86_64-pc-windows-gnu/debug/menel-sample.exe --terminal WindowsTerminal.exe --duration-s 5 --out target/s.csv --summary
bash bench/suite-c/run.sh --reps 1 --files 300   # then: bash bench/suite-c/run.sh --clean
```

## Notes and follow-ups

- Built by three Sonnet implementers in parallel. t1 and t3 were accepted in one round. t2 needed
  a second round because the macOS build failed: the "unsupported platform" stub was missing,
  which was a gap in the task since it never asked for the darwin check. The opencode runner
  caught it in `make check-targets`.
- The Windows sampler cannot see processes inside the WSL VM, and `vmmemWSL` and `wslservice.exe`
  are protected, so they show up with no metrics. A full baseline runs the Linux build of
  `menel-sample` inside the distro as well. Wave 2 (the B0–B8 harness) handles this.
- Wave 2: `menel-latency` (input latency probe), the B0–B8 PowerShell harness and the version
  inventory scripts.
- The `/mnt/c` timings include Windows Defender real-time scanning. Record its state alongside
  published results.
