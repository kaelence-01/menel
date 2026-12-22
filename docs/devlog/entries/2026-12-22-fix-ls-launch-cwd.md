---
date: 2026-12-22
branch: fix/ls-launch-cwd
type: fix
author: Marcos Ramos
agents: claude:orchestrator, claude-sonnet:implementer
pr: pending
version: unreleased
---

# `ls` shows the launch folder (R3)

## What changes

- **The host starts `SessionInfo::cwd` with the spawn's folder when that path is absolute**
  (ADR-0023 §10, slice R3).
  - Absolute means `/…` for WSL, and a drive, UNC or host-absolute path for native sessions.
  - A relative, `~` or empty path stays `None` until the first report.
  - OSC 7 / OSC 9;9 still replaces it and broadcasts `SessionCwd`.
  - `Restart` goes through `spawn_session`, so it behaves the same.
  - The decision is a pure function, `launch_cwd(kind, cwd)`, with no `cfg`.
- **Visible effects:**
  - `menel-cli ls` shows the folder of agents and scripts that never report one, instead of `-`.
  - The pane header, **New tab here** and **Save as workspace…** use that folder too.
- **`menel-cli spawn --parent`** inherits the parent's folder only when the child runs on the same
  system (same kind and distro). A child on another one, with `--wsl` or another distro, starts
  in its default folder instead of failing with a path that does not exist there.
- The docs on `SessionInfo::cwd`, `new_workspace_root`, the `spawn` help and the alpha guide's
  *Session folder* section are updated.

## Why

Agents launched with `--cwd` showed `-` in `ls`. Their children spawned with `--parent` got no
folder at all, because the host only learned folders from OSC 7.

## Files and areas

- `crates/menel-host/src/registry.rs`: `launch_cwd`, `is_windows_absolute` and a table test.
- `crates/menel-host/tests/host.rs`:
  - a new test, `session_cwd_is_the_absolute_launch_folder_until_reported`;
  - `working_dir_reports_broadcast_only_on_change` now expects the launch folder `/`.
- `crates/menel-ipc/src/msg.rs`: doc only. The type and the order are unchanged.
- `crates/menel-cli/src/commands.rs`: `spawn --parent` folder inheritance and help.
- `crates/menel/src/app.rs`: doc of `new_workspace_root`.
- `docs/guide/alpha.md`, `docs/roadmap.md`

## How to test

The owner runs:

```sh
cargo test -p menel-host launch_cwd
cargo test -p menel-host --test host session_cwd_is_the_absolute_launch_folder_until_reported
cargo test -p menel-host --test host working_dir_reports_broadcast_only_on_change
make ci
```

By hand: `menel-cli spawn --cwd /tmp -- sleep 100`, then `menel-cli ls` shows `/tmp` in CWD.

## Notes and follow-ups

- When the first OSC 7 equals the launch folder, no `SessionCwd` is sent, because the host only
  announces changes. The folder is already in `SessionCreated`.
- Trade-off (ADR-0023 §10): in a shell without OSC 7, the folder stays the launch one after a
  `cd`.
- No integration test covers `Restart` with a launch folder.
- The implementer ran in a MENEL child tab (`r3-cwd`) without running tests, at the owner's
  request. The orchestrator added the same-kind rule for `spawn --parent`.
