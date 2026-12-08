---
date: 2026-12-08
branch: fix/session-exit-reason
type: fix
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Host log of why sessions end

## What changes

- The host writes an event log, `%LOCALAPPDATA%\menel\logs\host-<name>.log`
  (`~/.local/state/menel/logs/` on Linux), with one timestamped line per event:
  - host start and stop, and how many sessions it found marked lost at start;
  - each session starting, running (pid) and ending: exit code, killed on request, or lost with
    the reason, plus how long it lived;
  - kill, forget and shutdown requests, with the client that sent them;
  - WSL guests starting, stopping and being lost, with the exit status of `wsl.exe` and every
    line it or `menel-guest` wrote on stderr.

  The log rotates to `.1` at 1 MB. Every line also goes to stderr.
- A session whose WSL guest dies now ends as **Lost** instead of "Exited" with no code, so
  `menel-cli ls` and the UI chip tell it apart from a shell that exited by itself.
- Typing into a finished session no longer sends input that the host refuses with a bare
  "session is not running". The status line says how the session ended instead: exit code,
  killed, or lost with a pointer to the host log.
- The pane note for lost sessions names both causes (WSL stopped or the host restarted).

## Why

Sessions were reported dying "after a while" (for example during a coffee break) with only
"session is not running" on screen. Nothing could be reconstructed afterwards. Clients start the
host windowless with stderr discarded, so its diagnostics went nowhere, including "guest
process ended", which the guest backend already printed. Every WSL session runs through one
`menel-guest` per distro, so a dying guest ends all of them at once, and that looked the same as
a shell exiting with no code.

## Files and areas

- `crates/menel-host/src/hostlog.rs` (new): log file, rotation, UTC timestamps, `hlog!`.
- `crates/menel-host/src/{lib,main}.rs`: open the log, start and stop lines.
- `crates/menel-host/src/backend.rs`: new `BackendEvent::Lost { session, reason }`.
- `crates/menel-host/src/guest.rs`:
  - stderr piped into the log (`WSL_UTF8=1` so `wsl.exe` writes UTF-8);
  - exit status captured before the kill (2 s grace);
  - sessions end with `Lost`.
- `crates/menel-host/src/registry.rs`: session lifecycle lines, client names on kill, forget and
  shutdown, `Lost` → `SessionState::Lost`.
- `crates/menel-host/src/{server,state,trace}.rs`: `eprintln!` → `hlog!`.
- `crates/menel/src/{app,state}.rs`: status-line note when typing into a finished session; Lost
  pane note.
- `docs/guide/alpha.md` ("When a session ends by itself"), `docs/guide/install.md` (the
  uninstaller keeps the logs).

## How to test

- `make ci`.
- Unit tests: `cargo test -p menel-host --lib hostlog`.
- Host test: `cargo test -p menel-host --test host backend_loss`, with a fake backend that loses
  its session.
- Guest tests: `MENEL_GUEST_PATH=<target>/debug/menel-guest cargo test -p menel-host --test guest`.
  The guest-death test checks the `Lost` reason carries the real exit status (`SIGKILL`).
- Manual: install, open a WSL session, run `wsl --terminate Ubuntu-24.04` from PowerShell and
  check:
  - the session shows **Lost**;
  - typing shows the note on the status line;
  - `host-default.log` has the guest line with what `wsl.exe` printed and its exit status.

## Notes and follow-ups

- No protocol change: `SessionState::Lost` already existed, only the guest backend did not
  use it.
- Timestamps are UTC; local time would need a time-zone dependency.
- The UI does not show the log path itself. The guide documents it; a palette command to open
  the log could come later.
