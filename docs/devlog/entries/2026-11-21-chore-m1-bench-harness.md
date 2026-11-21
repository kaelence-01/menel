---
date: 2026-11-21
branch: feature/m1-bench-harness
type: feat
author: Marcos Ramos Jacome
agents: claude:orchestrator, claude:sonnet (t4-latency, t5-harness, t6-inventory), opencode:deepseek-v4.1-flash-free (runner)
pr: pending
version: unreleased
---

# M1 wave 2: latency probe, scenario harness and inventory

## What changes

- New binary `menel-latency` (Windows) measures keystroke-to-echo latency from outside any
  terminal:
  - Method: `SendInput` sends the key, a DPI-aware GDI `BitBlt` capture detects the echo and
    `QueryPerformanceCounter` timestamps it.
  - Calibration: types `x`, diffs the window to find the echo cell, then sends a backspace.
  - Output: CSV with p50/p95/p99 (nearest rank).
  - Guards:
    - It aborts if the foreground window changes, so it never types into another window
      (exit 3).
    - A pre-flight check refuses a screen that is not static, such as a blinking cursor (exit 5).
    - Each sample is checked for stability and unstable samples are discarded.
  - `--self-test` measures the probe's own floor against its own window. Other platforms get a
    stub.
- New `bench/harness/run-scenario.ps1` (Windows PowerShell 5.1, operator-assisted) runs one
  scenario × terminal × repetition from `scenarios.json` (B0–B8):
  - It prints the exact commands and steps for the operator and can launch Windows Terminal on its
    own.
  - It runs the Windows sampler and the Linux sampler inside WSL together. The Linux one is
    rooted at `init` and `SessionLeader`.
  - B8 logs the minimise and restore events; latency is optional.
  - It writes `meta.json` without personal data.
  - Loads are sized to the run's duration, WSL fixtures carry a `timeout`, and tabs close when
    the load ends (except B7).
  - `bench/harness/build.sh` builds both sides in release mode.
- New `bench/inventory/inventory.ps1` and `inventory.sh` write a read-only JSON inventory of the
  Windows and WSL sides: OS and build, CPU/GPU/RAM, displays and refresh rate, power scheme,
  Defender, WSL and distros, terminals, shells, runtimes and agents. There are no usernames,
  hostnames, home paths or serials (checked by grep).
- `docs/benchmarks/methodology.md` documents the real input-latency method (GDI instead of
  Windows Graphics Capture), the cursor-blink requirement, the tools table and the need for both
  samplers. The roadmap M1 checklist is updated.

## Why

These are the last tools needed to measure the M1 baseline on the reference machine. The harness
makes every run of Windows Terminal, Warp and the VS Code terminal identical and keeps its
metadata. The inventory ties results to exact versions. The latency probe produces the input
latency figures the MVP thresholds are based on.

## Files and areas

- `crates/menel-bench/Cargo.toml` (`menel-latency` bin, extra `windows` features),
  `crates/menel-bench/src/bin/menel-latency/`
- `bench/harness/`, `bench/inventory/`
- `docs/benchmarks/methodology.md`, `docs/roadmap.md`

## How to test

```bash
make ci
bash bench/harness/build.sh
./target/x86_64-pc-windows-gnu/release/menel-latency.exe --self-test --iterations 60 --out target/l.csv --summary
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(wslpath -w bench/harness/run-scenario.ps1)" -Terminal WindowsTerminal -Scenario B1 -DryRun
bash bench/inventory/inventory.sh --out-dir /tmp/inv
```

## Notes and follow-ups

- Three Sonnet implementers worked in parallel.
  - t6 was accepted in one round.
  - t4 took two rounds: the second added the static-screen checks after t4 itself flagged the
    cursor-blink risk.
  - t5 took two rounds: the first version sized the loads for ~83 minutes and kept tabs open, so
    test fixtures outlived the run. That gap came from the task.
- Self-test floor: p50 7.2 ms in the first round and 13.4 ms in the second. The second run
  happened while two leaked 20 000 lines/s fixtures were still running. Repeat it on a quiet
  system before measuring.
- Not yet exercised: `-Latency` inside the harness, B8's `events.csv`, and the blink checks
  against a real blinking cursor.
- The inventory did not detect Warp on this machine. Confirm that it is installed before the
  baseline.
- The `wsl --version` keys and `os.architecture` come out in the system's display language.
