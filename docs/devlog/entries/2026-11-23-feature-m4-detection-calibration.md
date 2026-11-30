---
date: 2026-11-23
branch: feature/m4-detection-calibration
type: feat
author: Marcos Ramos
agents: claude:orchestrator, claude:sonnet (t1-replay, t2-host-trace, t3-cli)
pr: pending
version: unreleased
---

# M4: detection calibration tooling (traces, replay, marks)

## What changes

- **Agent traces (`menel-agent::trace`).** A JSON Lines format with what the detector saw and
  concluded, per session:
  - a header with the host version, OS, detector windows, merged templates and next ids;
  - inputs: process trees (written on change), output chunk sizes, BEL/OSC 9/777/title signals,
    input, ticks, exit, and optional visible-text tails;
  - session metrics, human marks, and the detector's outputs.

  `Proc`, `Signal`, `DetectorConfig`, `AgentTemplate` and `Matcher` are now serializable.
  `DetectorConfig` fields default when missing.
- **Trace recorder in `menel-host`.** It is opt-in: `MENEL_AGENT_TRACE=<dir>` writes one
  `s<session>-<ms>.jsonl` per session, and `MENEL_AGENT_TRACE_TEXT=1` also records the last 256
  visible characters, at most every 250 ms.
  - Recording starts at a session's first process tree. Output, input and ticks are only written
    while an agent is tracked.
  - An I/O error disables tracing with one message and never stops the host.
  - With tracing off the cost is one `Option` check.
- **`MENEL_SESSION_ID`.** The host sets it in every session, local and WSL, unless the spawn
  already sets it. `menel-cli notify` uses it when `--session` is missing, so agent hooks can
  notify the right session.
- **Offline replay (`menel-agent::replay`).** It feeds a trace back into a `Detector`, optionally
  with other templates or windows, and checks it reproduces the recorded outputs. It scores the
  result against the marks (agreement over time, confusions, latency per mark) and prints a
  plain-text report.
- **`menel-cli`:**
  - `agents replay FILE [--marks] [--templates] [--set KEY=VALUE]... [--verbose]`;
  - `agents mark LABEL [--session] [--note]`, which appends to `marks.jsonl` in the trace
    directory;
  - the shared parser takes repeatable options.
- **Guide.** `docs/guide/calibration.md`: start a traced host, label with marks, ten scenarios per
  agent and platform, optional integrations to verify (Claude Code bell and hooks, Codex
  `notify`), and replay.

## Why

The M4 gate needs detection calibrated with real agents (claude, codex, qwen, opencode). Its
windows and hints were set without them: built-in `prompt_hints` are empty, a title change counts
as a waiting hint, and an agent that thinks without output looks idle. Tuning that by feel during
daily use does not converge. A trace of the detector's exact inputs, labels of what was really
happening, and an offline replay that scores any change make the calibration measurable and leave
regression fixtures behind.

## Files and areas

- `crates/menel-agent/src/trace.rs` (new, contract by the TL), `replay.rs` (new), `detector.rs`,
  `template.rs`, `lib.rs`
- `crates/menel-host/src/trace.rs` (new), `agents.rs`, `registry.rs`, `lib.rs`, `main.rs`,
  `tests/session_env.rs` (new)
- `crates/menel-cli/src/calibrate.rs` (new), `commands.rs`, `lib.rs`, `Cargo.toml`,
  `tests/calibrate.rs` (new); `Cargo.lock`
- `docs/guide/calibration.md` (new), `docs/roadmap.md` (M4 checklist)

## How to test

```bash
make ci
cargo test -p menel-agent -p menel-host -p menel-cli
```

By hand, inside WSL: start `menel-host serve --no-wsl` with `MENEL_AGENT_TRACE` set, spawn a
session whose `argv[0]` is `claude`, add a mark, shut the host down, and run
`menel-cli agents replay <file>`. It must print `recorded vs replayed: identical`.

## Notes and follow-ups

- **Process.** The TL wrote the format contract (`trace.rs`, with round-trip tests) and the guide.
  Three Sonnet tasks followed:
  - replay and host recorder in parallel, then the CLI;
  - disjoint files, and none needed a second round;
  - each ran fmt, clippy and its crate's tests in WSL.

  The owner ran the end-to-end smoke test (traced host, fake `claude`, mark, replay): the replay
  was identical to the live run. The runner (opencode `deepseek-v4.1-flash-free`) ran `make ci`:
  397 tests passed. `check-targets` first failed because the Windows and macOS targets were
  missing from the 1.97.1 toolchain; it passed once the owner installed them.
- **Known limits.**
  - With `prompt_hints` configured and text tails on, a replay is approximate: tails are throttled
    in the trace but fed per chunk live.
  - Integrations in the guide are starting points to verify; Claude and Codex settings were not
    tested here.
  - The Windows branch of the session-env test and a real WSL guest session were not run locally.
- **Found while planning, for phase B.**
  - The host never calls `Detector::on_cpu`, so CPU does not count as activity. Traces record
    session metrics to decide whether to wire it.
  - A Windows `claude.exe` started from WSL shows `argv[0] = /init` there; it matches by name.
- **Next (phase B, with the owner's traces).** Tune templates (Windows names and shims,
  `prompt_hints`), windows and title handling. Turn anonymised traces into fixtures. Close the
  roadmap item.
