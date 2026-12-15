---
date: 2026-12-15
branch: fix/settings-v0-3-0
type: fix
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Settings: real drop-down selects, Linux workspace roots, in-pane editor

## What changes

- The selects of the Settings tab (Default shell, a session's Parent, Shell, Runs and Agent, and
  General's Default shell) open a list of their options instead of jumping to the next value.
  A click, `Enter`, `Space` or `↑`/`↓` opens it on the current value; `↑`/`↓`,
  `PageUp`/`PageDown`, `Home`/`End` move; `Enter`, `Space` or a click choose; `Esc` and `Tab`
  close it without a change. While open it takes every key, and a click outside only closes it.
  `←`/`→` still step through the values; the colour keeps its swatches.
- A workspace whose `menel.toml` sits on a Windows drive and whose `root` is a Linux path
  (`root = "/home/me/code"` or `~/code`) now starts its WSL sessions there. Before, the session
  ended at once and the pane stayed empty.
- When the guest cannot start a session because its folder does not exist, the host log says
  `cannot start in folder "/x": not found` instead of `cannot spawn "sh": No such file or
  directory`.
- *Open in pane ↗* without `[editor] command` or `$EDITOR` opens `edit` (Microsoft Edit) in a
  native Windows session and `nano` on Linux, macOS and WSL, inside the pane. It used to start
  `notepad`, which opened its own window.

## Why

Reported on v0.3.0:

- The selects only drew their closed state; a click cycled the value, which does not read as a
  select.
- On Windows `Path::join("C:\\…\\workspaces", "/home/me/code")` keeps the drive, so the root
  became `C:\home\me\code` and the WSL session got `/mnt/c/home/me/code`. The missing folder
  failed the spawn with the same ENOENT as a missing program, which is why the log blamed `sh`,
  while a session made with `+` (no folder) worked.
- `notepad` is a windowed program: the pane it was given stayed empty.

## Files and areas

- `crates/menel/src/dropdown.rs` (new): the open list's state and keys.
- `crates/menel/src/editor.rs`, `general.rs`, `settings.rs`, `app.rs`: open, choose and close the
  list; a press while it is open goes to it first; it closes when the form changes, on leaving
  the tab and before the discard question.
- `crates/menel/src/view/ui/mod.rs` (`dropdown` component), `view/editor.rs`, `view/general.rs`,
  `view/settings.rs` (drawn after the TOML column, so it is on top for drawing and hits),
  `view/vm.rs`, `gallery.rs` (new scene `window-settings-select.png`).
- `crates/menel-workspace/src/lib.rs`: an absolute-like `workspace.root` is kept as written.
- `crates/menel-guest/src/stdio.rs`: checks the folder before spawning.
- `crates/menel/src/config.rs`, `open_pane.rs` callers: terminal-editor fallback.
- `docs/product/ui.md` (`dropdown` component, keys, editor default) and ADR-0017 (amended
  editor default).

## How to test

- `make ci`.
- New tests: `dropdown::tests`, the list tests in `editor_tests.rs` and `general.rs`,
  `an_open_select_list_is_on_top_and_its_rows_take_the_click` (view),
  `a_linux_root_is_kept_for_a_file_on_a_windows_drive` (menel-workspace),
  `a_missing_folder_is_named_in_the_spawn_error` (menel-guest),
  `editor_command_for_picks_config_then_env_then_platform`.
- `menel --gallery <dir>` and look at `window-settings-select.png`.
- On Windows: a `menel.toml` under `%APPDATA%\menel\workspaces\` with
  `root = "/home/<you>/<repo>"` and `shell = "wsl:<distro>"` starts its sessions in that folder.
  Settings › General › Open in pane ↗ with an empty config opens `edit` in the pane.

## Notes and follow-ups

- A guest spawn failure still reaches the UI only as "exited (no exit code)"; its message stays
  in the host log. Forwarding it as a banner is a protocol change for another branch.
- `edit` ships with recent Windows 11. Where it is missing, the host reports the failed spawn and
  `[editor] command` (Settings › General) picks another editor.
- While a list is open, the mouse wheel does not scroll it; the rows shown follow the keyboard
  highlight.
