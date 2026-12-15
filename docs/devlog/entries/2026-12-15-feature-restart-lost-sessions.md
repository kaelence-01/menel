---
date: 2026-12-15
branch: feature/restart-lost-sessions
type: feat
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Restart a finished or lost session in place

## What changes

- `Enter` in a session that ended (`Exited`, `Killed`) or was lost starts it again: same name,
  project, kind, program and arguments, in the folder it was last in, in the same pane and tab
  position, with the focus. Its screen starts empty. The notes now say *… · Enter restarts it ·
  Ctrl+Shift+W removes it*.
- After the window connects to a host that lists lost sessions, one banner says how many and
  that *Restart lost sessions* in the palette restarts them all. The palette shows that command
  while there are any. Nothing restarts on its own.
- The host keeps how each session was started (program, arguments, spawn folder) in
  `state.json` (`launches`), so sessions lost by a previous host run can be restarted. The extra
  environment is never written to disk; it is reused only by the host that started the session.
- Protocol: `ClientMsg::Restart` and `HostMsg::SessionReplaced`, behind the host feature
  `"restart"` (no version bump). The WSL login-shell command moved to `menel_ipc` so the host and
  `menel-workspace` share it.

## Why

Reported on v0.3.0: after the host or WSL stopped (an update, Windows signing out, `wsl
--shutdown`), the window showed the old tabs as open but dead, and the only way out was closing
each one with Ctrl+Shift+W and opening a new one at the end of the tab bar. Closing the window
itself never ended sessions; the owner's host log shows the cases that do. Design and
alternatives: ADR-0018.

## Files and areas

- `docs/adr/0018-restart-finished-sessions.md` (new), ADR index, `docs/guide/alpha.md`.
- `crates/menel-ipc/src/msg.rs`: `Restart`, `SessionReplaced`, `FEATURE_RESTART`,
  `WSL_LOGIN_SHELL`.
- `crates/menel-host/src/registry.rs`: launch and in-memory env per session, `restart`,
  `replace` (children move to the new session, the old one is removed as `Forget` does),
  `spawn_session`; `state.rs`: `Launch` and `launches`.
- `crates/menel-workspace/src/lib.rs`: uses the shared login-shell command.
- `crates/menel/src/state.rs`: `SessionReplaced` swaps the pane, the tab order (written down so
  the new, higher id does not move to the end), the children and the focus; restart helpers and
  notes. `app.rs`: `Enter`, the banner, the palette action. `palette.rs`: the entry.

## How to test

- `make ci`.
- Host: `restart_replaces_a_finished_session_and_moves_its_children`,
  `restart_refuses_a_running_or_unknown_session`,
  `a_lost_session_restarts_with_the_launch_kept_in_state` (also checks the env is not on disk),
  `launches_round_trip_and_older_files_have_none`.
- UI: `a_restarted_session_takes_the_old_ones_pane_tab_and_focus`,
  `a_restarted_parent_keeps_its_children`, `enter_restarts_a_finished_session_only_when_the_host_can`,
  `restart_lost_covers_only_lost_sessions`.
- By hand on Windows: open a WSL tab, run `wsl --shutdown` in PowerShell, press Enter in the
  tab; or open tabs, update or restart the host, reopen MENEL and use the banner and the palette.

## Notes and follow-ups

- A session started by a host without launches (before this change) restarts only when it is a
  WSL session (as the login shell); a native one answers that its program is unknown. The first
  update to this version is that case: it stops the old host.
- A restarted child session goes after its siblings: children are ordered by id.
- `menel-cli` has no `restart` command yet.
- The update dialog could warn how many running sessions an update ends.
