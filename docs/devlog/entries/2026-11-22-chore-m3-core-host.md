---
date: 2026-11-22
branch: feature/m3-core-host
type: feat
author: Marcos Ramos Jacome
agents: claude:orchestrator, claude:sonnet (m3-a-ipc, m3-b-platform, m3-c-core, m3-d1-host, m3-d2-guest, m3-e-agent, m3-f1-host-agents, m3-f2-cli, m3-g-soak), opencode:deepseek-v4.1-flash-free (runners)
pr: pending
version: unreleased
---

# M3: headless core, persistent session host, agent detection and menel-cli

## What changes

- **`menel-ipc` protocol v1.**
  - Typed client↔host and host↔guest messages, sent as length-prefixed postcard frames with a
    16 MiB cap.
  - Same-user local transport: a Unix socket in a 0700 directory, or a Windows named pipe with an
    owner-only DACL and remote clients rejected (ADR-0007).
  - `Connection::shutdown`.
- **`menel-pty` / `menel-proc`.**
  - `UnixPty` with the same behaviour as `ConPty`.
  - `Pty::take_output` replaces an unsound `unsafe impl Sync`.
  - `spawn_native` returns the PTY and its output receiver separately.
  - Cross-platform process snapshots with argv (on Windows through `NtQueryInformationProcess`),
    per-process samples and tree metrics.
  - `hide_console_window`.
- **`menel-core`.** `AlacrittyEngine` (alacritty_terminal 0.26.0) behind `TerminalEngine`, with:
  - screen snapshots as VT, so clients can reattach;
  - title and bell events;
  - replies to terminal queries (DA, CPR, colour, size);
  - a streaming scanner for BEL and OSC 9/777.
- **`menel-host`.** The persistent session host:
  - a single-threaded core;
  - per-session output ring (8 MiB) with sequence numbers, and an engine;
  - attach by replay from `from_seq` or by snapshot;
  - query replies written to the PTY only while no real terminal is attached;
  - bounded per-client queues, so slow clients are cut and never block the host;
  - atomic `state.json` persistence: sessions are `Lost` after a host restart, and ids are never
    reused;
  - finished sessions retained for 60 s, then `Forget`;
  - the local backend, and `--wsl-guest` / `--guest-direct`.
- **`menel-guest`.**
  - Speaks the guest protocol over the stdio of `wsl.exe` and uses `menel-pty` / `menel-proc`.
  - The spike's unauthenticated TCP mode is removed.
  - `GuestBackend` in the host runs one guest per distro, started lazily and restarted after a
    crash.
- **`menel-agent`.**
  - Generic detection: templates verified on this machine for claude, codex, qwen and opencode,
    root agents, subagents and wrapper shims, and `(pid, start_time)` identity.
  - A state machine: starting, working, waiting for input, idle, done and failed. It has
    confidence levels and a 500 ms grace for the bell-then-redraw pattern.
  - An attention queue that never auto-approves.
  - Extra templates through `MENEL_AGENT_TEMPLATES`.
  - Wired into the host with a 500 ms tick. Late clients receive the current sessions, agents and
    open attention items.
- **`menel-cli`.** `ls`, `spawn`, `attach` (Ctrl+] d to detach), `dump`, `send`, `kill`, `forget`,
  `agents`, `attention`, `ack`, `notify`, `watch` and `shutdown`, with `--json` / NDJSON and exit
  codes 0/1/2/3.
- **`menel-bench agent-sim`.** A deterministic synthetic agent with work bursts, redraws, tool
  child processes, and approval prompts that ring BEL, send OSC 9 and block on stdin.
- **`bench/soak/run.sh`.** The M3 gate harness: a Windows host with 2 native and 2 WSL synthetic
  agents. It answers prompts through the attention queue, checks reconnection, sequence
  contiguity and host memory, and writes a report.
- **Docs.**
  - ADR-0002 records the stdio confirmation; ADR-0007 is new (local IPC security).
  - The ADR index and the roadmap's M3 checklist are updated.

## Why

M3 had to deliver the part of MENEL that everything else stands on. Sessions live in a host process
separate from the UI (Continuity), WSL agents become visible through the guest (ADR-0002), and
agent state and attention are computed generically (ADR-0005). That is the base the M4 UI (the
concept demo) is built on.

## Files and areas

- `crates/menel-ipc/`, `crates/menel-pty/`, `crates/menel-proc/`, `crates/menel-core/`,
  `crates/menel-host/`, `crates/menel-guest/`, `crates/menel-agent/` (new), `crates/menel-cli/`,
  `crates/menel-bench/`, `Cargo.lock`
- `bench/soak/`
- `docs/adr/0002-wsl-transport.md`, `docs/adr/0007-local-ipc-security.md`, `docs/adr/README.md`,
  `docs/roadmap.md`

## How to test

```bash
make ci
bash bench/soak/run.sh --minutes 2          # gate harness (60 for the full gate)
cargo build --release -p menel-host -p menel-cli --target x86_64-pc-windows-gnu
# Windows host + CLI from WSL:
./target/x86_64-pc-windows-gnu/release/menel-host.exe serve --name dev --wsl-guest "$PWD/target/release/menel-guest" &
./target/x86_64-pc-windows-gnu/release/menel-cli.exe --host dev spawn -- cmd.exe
./target/x86_64-pc-windows-gnu/release/menel-cli.exe --host dev ls
```

## Notes and follow-ups

- **Gate, 60-minute soak** (free runner):
  - 28/28 checks;
  - 281 approval prompts detected as waiting-for-input and answered (70–71 per agent);
  - 64 reconnections with 0 gaps;
  - every session exited 0;
  - the host stopped cleanly;
  - host memory rose from 101 to ~200 MB in the first ~5 minutes, while rings and engines filled,
    then stayed flat (195–205 MB) for the remaining 50 minutes. That is a plateau, not a leak.
- **Other measurements:**
  - WSL sessions through `wsl.exe` stdio: ~1.06M lines/s, 0 gaps.
  - Engine feed: 133–160 MiB/s.
  - `conpty-spike`: 10/10; `menel-guest spike`: 9/9.
- **Process:**
  - Nine Sonnet tasks across three waves.
  - Second rounds: m3-c-core (terminal query replies), and m3-g-soak, which was stopped because it
    iterated long soak runs. That breaks the team rule, which is now recorded in the delegar
    lessons: long tests always go to free runners.
- **macOS CI:** `menel-proc` does not inspect processes on macOS yet (M8), so agent detection
  cannot run there, nor the guest or session metrics. The tests that need it
  (`menel-host/tests/agents.rs`, `guest.rs` and the metrics test in `host.rs`) print `SKIP` when
  process inspection is unsupported, as the Windows-only skips already do.
- **Pending:**
  - calibrate detection windows and prompt hints with real agents (M4 dogfooding);
  - per-agent CPU (`on_cpu`) is not wired;
  - append `HostMsg::SessionRemoved` for `Forget`;
  - install and update the guest inside the distro, and the ConPTY fallback for WSL;
  - test interactive `attach` in Windows consoles;
  - consider a smaller default ring (memory is ~25 MB per busy session).
