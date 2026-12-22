---
date: 2026-12-22
branch: feature/agent-runs-screen
type: feat
author: Marcos Ramos
agents: claude:orchestrator, claude-sonnet:implementer
pr: pending
version: unreleased
---

# `menel-cli screen` (R2)

## What changes

- **`menel-cli screen ID [--lines N] [--json]`** prints a session's screen as plain text, with no
  escape codes, one line per terminal row (ADR-0023 §3, slice R2).
  - `--lines N` gives the last N rows, scrollback included, up to 2000.
  - `--json` prints `{"session","seq","cols","rows","lines"}`.
  - It exits 1 when the host is too old.
- **Protocol:** `FEATURE_SCREEN` and `MAX_SCREEN_LINES`, plus `ClientMsg::ScreenText { session,
  lines }` (index 19) and `HostMsg::ScreenText { session, seq, cols, rows, lines }` (index 23).
  Both are appended with pinned index tests, and `PROTOCOL_VERSION` stays 4.
- **Host:** it announces the feature and answers only the asking client, from the session's
  `TerminalEngine`.
  - An unknown session gets `UnknownSession`.
  - When the engine is gone, which happens 60 s after the end with no client attached, it gets
    `BadRequest`.
- **`menel-core`:** `TerminalEngine::tail_text(max)` returns the last rows up to the bottom of the
  screen, whatever the view's scroll position.
- **`menel` app:** an empty arm for `HostMsg::ScreenText`, which it never asks for.

## Why

An orchestrator agent can read another agent's screen without `dump` plus ANSI stripping.

## Files and areas

- `crates/menel-ipc/src/msg.rs`
- `crates/menel-core/src/{lib.rs,alacritty.rs,null.rs,alacritty/tests.rs}`
- `crates/menel-host/src/registry.rs`, `crates/menel-host/tests/host.rs`
- `crates/menel-cli/src/commands.rs`, `crates/menel-cli/tests/cli.rs`
- `crates/menel/src/state.rs`
- `docs/guide/alpha.md`, `docs/roadmap.md`

## How to test

- `cargo test -p menel-ipc -p menel-core -p menel-host -p menel-cli`: the `screen_*` tests in
  host and CLI, the `tail_text` test in core, and the pinned indexes in ipc.
- By hand: `menel-cli screen <id>` and `menel-cli screen <id> --lines 40 --json`.
- `make ci`.

## Notes and follow-ups

- The tests accept a prompt before the output, and ignore the echoed command.
- Not tested: the `BadRequest` answer once the engine is gone.
- To check: during a synchronized update (DECSET 2026), the parser may hold bytes back, so `seq`
  could be ahead of the text.
- The implementer ran in a MENEL child tab (`r2-screen`) and resumed the partial work of its first
  run. The orchestrator rebased it on `develop` with R1 and resolved the import conflict in
  `commands.rs`.
