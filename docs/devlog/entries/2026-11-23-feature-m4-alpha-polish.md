---
date: 2026-11-23
branch: feature/m4-alpha-polish
type: feat
author: Marcos Ramos
agents: claude:orchestrator, claude:sonnet (a-core, b-mouse-copy, c-console, d-scroll)
pr: pending
version: unreleased
---

# M4: alpha polish (scrollback copy, mouse drag and motion, panel scrolling, console output)

## What changes

- **Copy includes the scrollback.** A selection that runs off the screen is copied whole.
  Soft-wrapped lines come back as one line. `menel-core` gains `TerminalEngine::text_range`,
  which reads any range of absolute lines, scrollback included, independent of the view offset.
- **Selections grow past the visible rows.** Dragging above or below a pane scrolls its view, up
  to 5 lines per pointer move (no timer: it stops when the mouse stops). The wheel during a drag
  extends the selection.
- **Drag and motion reports.** Programs that enable mouse modes 1002 or 1003 (vim, htop, TUI
  agents) receive motion while a button is held, or any motion. Both SGR and X10 encodings are
  supported, and Shift still selects. `Modes` gains `mouse_drag` and `mouse_motion`.
- **Scrolling side panels.** The mouse wheel scrolls the session list in the sidebar and the
  attention cards. `▲ N more` and `▼ N more` show what is hidden. Focusing a session above the
  visible rows scrolls it into view.
- **`menel.exe` prints in the console.** `--help`, `--version`, argument errors and `--selftest`
  attach to the terminal that started the app (`menel_proc::attach_parent_console`), with no
  console window for normal runs.
- **`make dev-install` checks its requirements first** (`dev-install-check`): MinGW-w64 and the
  Windows Rust target, with the command to install each one. `docs/guide/alpha.md` gains a
  Requirements section and notes on the slow copy to Windows and console output.

## Why

These are the M4 follow-ups that hurt daily use most during the gate:

- copies cut at the screen edge;
- sessions and attention items that could not be reached;
- TUIs that never got mouse drags;
- a `menel.exe` that was silent from PowerShell.

The new requirements check covers what blocked the owner's first `make dev-install` on this
machine (missing `mingw-w64`, and toolchain targets).

## Files and areas

- `crates/menel-core/src/` (`lib.rs`, `grid.rs`, `alacritty.rs`, `alacritty/render.rs`,
  `alacritty/tests.rs`, `null.rs`)
- `crates/menel/src/` (`app.rs`, `state.rs`, `selection.rs`, `input.rs`, `main.rs`, `view/vm.rs`,
  `view/mod.rs`, `view/sidebar.rs`, `view/right.rs`, `view/tests.rs`), `crates/menel/Cargo.toml`
- `crates/menel-proc/` (`lib.rs`, `platform.rs`, `platform/windows.rs`, `Cargo.toml`);
  `Cargo.lock`
- `Makefile` (`dev-install-check`), `docs/guide/alpha.md`, `docs/roadmap.md`
- `crates/menel-host/tests/host.rs` (deadline of the flood tests)

## How to test

```bash
make ci
make dev-install
```

By hand on Windows, in `menel.exe`:

- `seq 1 300` in a WSL session; drag from line 250 to above the pane until it scrolls; copy with
  a right click. Every line must be pasted.
- `htop` or `vim` with `:set mouse=a`: dragging moves or selects inside the program; with Shift,
  MENEL selects.
- More sessions than fit in the sidebar, and several attention items: the wheel scrolls both.
- From PowerShell: `menel.exe --version` and `menel.exe --bogus` print in the console.

## Notes and follow-ups

- **Process.** The TL planned two waves and wrote the Makefile and docs part. Four Sonnet tasks
  followed:
  - wave 1 in parallel: core, console, panel scroll;
  - wave 2: the app's copy and mouse work, built on the core API;
  - disjoint files, and none needed a second round.
- **CI on Windows.** The first PR run failed in `menel-host`
  `dropped_slow_client_is_cut_without_any_further_request`. That code was not touched here: the
  `cmd.exe` flood (20,000 lines of ~200 characters) did not finish within the shared 20 s deadline
  on the runner. Both flood tests now use their own 120 s deadline (`FLOOD_WAIT`); what they
  check is unchanged.
- **Moved to the calibration branch:** per-agent CPU and CPU as detector activity. Per-agent CPU
  needs per-process CPU in the guest protocol. Treating CPU as activity could mark an agent as
  working while it waits for a permission, which needs real traces to decide.
- **Known limits.**
  - Auto-scroll only runs on pointer moves.
  - Focusing a session below the visible sidebar rows does not scroll it into view: the state does
    not know how many rows fit.
  - Console output from `menel.exe` may start on the prompt's line, since the shell does not wait
    for window programs.
  - Not run on real Windows yet: console attach and mouse behavior in the window.
