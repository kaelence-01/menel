---
date: 2026-11-22
branch: feature/m2-transport-spikes
type: feat
author: Marcos Ramos Jacome
agents: claude:orchestrator, claude:sonnet (m2-t1-conpty, m2-t2-guest, m2-t3-adr0005), opencode:deepseek-v4.1-flash-free (runner)
pr: pending
version: unreleased
---

# M2 wave 1: ConPTY and menel-guest spikes, ADR-0002, ADR-0005 v1

## What changes

- **`menel-pty` gets a working Windows backend (`ConPty`).**
  - Sessions get two pipes and a pseudoconsole.
  - The child is created suspended, assigned to a kill-on-close Job Object, then resumed.
  - A reader thread feeds a bounded channel, which gives backpressure and never drops bytes.
    Writes go through a separate input pipe.
  - Resize, exit codes and kill are supported. Closing drains the output, so it cannot deadlock.
  - Pure helpers: Windows command-line quoting, the environment block, an incremental UTF-8
    decoder and a VT stripper.
  - The draft `Pty` trait was reshaped.
- **`menel-proc` gets a `JobObject` RAII wrapper (Windows).**
- **`conpty-spike` binary.** It holds the 10 acceptance tests (all pass on Windows 11 build 26300)
  and a `throughput` subcommand.
- **`menel-guest` spike.**
  - Native Linux PTYs through rustix, with the controlling terminal set and the process group
    killed after a grace period.
  - Per-session process-tree metrics from `/proc`.
  - A length-prefixed binary protocol over TCP that listens only on loopback: Hello, Spawn, Input,
    Resize, Kill, Output with seq, Exited and Metrics.
  - A client CLI and a 10-test `spike` harness. All 10 pass, including Windows reaching the guest.
- **ADR-0002 accepted.** WSL2 sessions go through `menel-guest` by default. Windows sessions use
  ConPTY, which is also the WSL fallback. The spike's unauthenticated TCP is not acceptable for
  the product: M3 picks stdio of `wsl.exe` first, then hvsocket, then TCP with a token.
- **ADR-0005 v1 proposed.** It defines workspace, session, agent, subagent and service, with
  their IDs and lifetimes, the session and agent state machines, generic detection, the attention
  queue (no auto-approve), worktrees (never `--force`), budgets and enforcement modes, a
  `menel.toml` sketch and the protocol events.
- The ADR index and the roadmap's M2 checklist are updated.

## Why

M2 had to prove that MENEL can host sessions correctly on Windows and in WSL2, and choose how WSL
sessions travel. That choice decides whether agents inside WSL are visible at all, which the
agent-native vision depends on.

## Files and areas

- `crates/menel-pty/`, `crates/menel-proc/`, `crates/menel-guest/`, `Cargo.lock`
- `docs/adr/0002-wsl-transport.md`, `docs/adr/0005-agent-session.md`, `docs/adr/README.md`,
  `docs/roadmap.md`

## How to test

```bash
make ci
cargo build --release -p menel-pty --target x86_64-pc-windows-gnu
./target/x86_64-pc-windows-gnu/release/conpty-spike.exe all
cargo build --release -p menel-guest && ./target/release/menel-guest spike
```

## Notes and follow-ups

- Spike results, for the same 200 000-line load:
  - ConPTY: ~235k lines/s with 0 gaps, the same through `wsl.exe` and for a native Windows process.
  - Native PTY in the guest: ~1.2M lines/s per session and ~2.8M with 4 sessions, with 0 gaps.
  - Guest echo latency: p50 0.11 ms.
  - Job Objects kill `wsl.exe -e` trees, including the Linux child, within ~0.2 s.
  - 1000 ConPTY cycles leak no handles.
- Pitfall: without `STARTF_USESTDHANDLES` and invalid std handles, a child spawned into a
  pseudoconsole inherits the host's redirected handles and bypasses ConPTY.
- The guest's TCP channel has no authentication. It is spike-only, and ADR-0002 requires a safe
  channel in M3.
- The guest's PTY and `/proc` code moves into `menel-pty` and `menel-proc` in M3.
- Not tested yet: long-lived interactive WSL shells and daemons through ConPTY, other WSL network
  modes, WSL idle shutdown.
- Rounds: t2 and t3 were accepted in one round. t1 took a second round that added a like-for-like
  throughput test.
