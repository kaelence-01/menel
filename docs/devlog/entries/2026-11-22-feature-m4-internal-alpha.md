---
date: 2026-11-22
branch: feature/m4-internal-alpha
type: feat
author: Marcos Ramos Jacome
agents: claude:orchestrator, claude:sonnet (m4-a-render, m4-c-core, m4-d-client, m4-f-host, m4-b-workspace, m4-e1-app, m4-e2-view, m4-g-app), opencode:deepseek-v4.1-flash-free (runner)
pr: pending
version: unreleased
---

# M4: first MENEL UI (internal alpha), workspaces and host autostart

## What changes

- **ADR-0004 accepted.** The UI uses `winit` 0.30, `wgpu` 30 and `glyphon` 0.12, with our own thin
  UI layer. It renders on demand, and only visible sessions are attached and drawn. The workspace
  `rust-version` rises to 1.88 (needed by `wgpu`). The new let-chain lints it enables were fixed
  across the workspace.
- **`menel-core`.** A renderable view of a terminal, contract in `grid.rs`:
  - `GridSnapshot`, with colours resolved through `Theme::menel()` (the demo palette, honouring
    OSC 4/10/11/12 redefinitions), plus the cursor, wide characters and attributes;
  - scrollback scrolling (`scroll_display`, `scroll_to_bottom`);
  - input `Modes`, and a `take_dirty` flag.
- **`menel-render`** (new). The only crate that depends on `wgpu` and `glyphon`. It draws a
  `Frame` made of rounded rects, chrome text and terminal grids:
  - to a window (`Renderer`) or off screen (`OffscreenRenderer`);
  - with a per-row shaping cache, ellipsis fitting, and cursor, underline and strikeout drawing;
  - hex colours come out exact on non-sRGB surfaces.
- **`menel-client`** (new). The shared host connection, used by `menel-cli` and the app:
  - handshake, reader thread with a wake-up callback, and `list`;
  - `HostLaunch` and `ensure_host`, which start `menel-host` in the background when it is not
    running;
  - `menel-proc::detach_background`;
  - `menel-cli start-host`.
- **`menel-host`.**
  - `HostMsg::SessionRemoved` is broadcast on `Forget`. It is appended as the last variant, and
    `PROTOCOL_VERSION` does not change.
  - The WSL guest can live at `~/.local/share/menel/bin/menel-guest`: `wsl_guest_args` resolves
    `~/` through `sh -c`, and that path is the default on Windows.
  - `--no-wsl`, and a clearer error that points to `make dev-install`.
  - The default ring drops from 8 to 4 MiB per session.
- **`menel-workspace`** (new). Implements `menel.toml` for M4:
  - `[workspace]`, `[defaults]` and `[[session]]` with `shell`, `cwd`, `env`, `command` and
    `agent`;
  - shells `wsl[:Distro]`, `pwsh`, `powershell`, `cmd` or any program;
  - Windows-to-WSL path conversion;
  - M5 keys accepted with a warning;
  - `plan` against the host's sessions.
  - Sessions are named `<workspace>/<session>`.
  - `menel-cli up`, `down [--forget]` and `status`: `up` starts the host if needed and is
    idempotent.
- **`menel`** (the app, no longer a placeholder):
  - **Window and connection:** a winit window. A connector thread starts or connects the host,
    and reconnects every 2 s.
  - **State:** sessions, agents, attention, metrics and CPU%. Only visible sessions are attached,
    each with a local engine, sequence-gap detection and a re-snapshot after a gap.
  - **Layout:** Focus layout, and Grid with up to four sessions.
  - **Chrome (MENEL identity):**
    - a header with the host status;
    - a sidebar grouped by workspace, with agent state dots, CPU and attention badges;
    - pane headers and focus borders;
    - an attention queue with Open and Dismiss (it never answers for the user);
    - resource meters;
    - a status line.
  - **Input:** xterm key encoding, bracketed paste with an injection guard, focus reports and the
    Ctrl+Shift shortcuts.
  - **Mouse:** selection by drag, double click and triple click; copy and paste with the right
    click; mouse and wheel reports to programs (SGR and X10); the wheel scrolls the pane under
    the cursor.
  - **Flags:** `--workspace` restores a `menel.toml` from the UI, and `--selftest` renders off
    screen.
- **`make dev-install`.** Builds release binaries and installs `menel.exe`, `menel-host.exe` and
  `menel-cli.exe` into `%LOCALAPPDATA%\menel\bin`, and `menel-guest` into the distro.
- **Docs.** ADR-0004, the M4 roadmap checklist, and `docs/guide/alpha.md` (install, daily use,
  `menel.toml`, keys, what to note during the gate).

## Why

M4's goal is an internal alpha the owner can use every day with 3–4 agents. That needs a real UI
with MENEL's identity, sessions and agents visible at a glance, an attention queue, and a
workspace restored in one command. It is built on the M3 host, so closing the window never ends
work.

## Files and areas

- `crates/menel-core/` (`grid.rs`, `alacritty/render.rs`), `crates/menel-render/` (new),
  `crates/menel-client/` (new), `crates/menel-workspace/` (new), `crates/menel/`,
  `crates/menel-cli/`, `crates/menel-host/`, `crates/menel-ipc/src/msg.rs`,
  `crates/menel-proc/`, lint fixes in `menel-agent`, `menel-bench` and `menel-pty`
- `Cargo.toml` (`rust-version`), `Cargo.lock`, `Makefile` (`dev-install`)
- `docs/adr/0004-ui-renderer.md`, `docs/adr/README.md`, `docs/roadmap.md`, `docs/guide/alpha.md`

## How to test

```bash
make ci
cargo run -p menel -- --selftest
make dev-install    # then, on Windows: %LOCALAPPDATA%\menel\bin\menel.exe
```

## Notes and follow-ups

- **Process:**
  - Eight Sonnet tasks across three waves, plus contracts written by the TL (`grid.rs`,
    `view/vm.rs`). No task needed a second round.
  - The renderer's off-screen test and `--selftest` ran on a software Vulkan adapter (llvmpipe)
    in WSL.
  - Long verification ran on the free runner only.
  - The first final runner found three Windows-only problems, fixed by the TL:
    - The background host inherited the caller's stdout/stderr pipes, so anything capturing
      `menel-cli start-host`/`up` output hung. `detach_background` now clears the inherit flag
      on the caller's std handles.
    - WSL `cwd`s joined on Windows got `\` separators.
    - The guest tests tried to run the Linux guest on Windows; they now run on Linux only.
    - A `menel-workspace` test expected `/` in a native path; it now uses the OS separator.
  - `menel.exe --selftest` passed on the reference machine's GPU (Intel RaptorLake, Vulkan).
- **Pending, for the gate and M5:**
  - two weeks of daily use by the owner;
  - calibrating agent detection with real agents;
  - copying beyond the visible screen;
  - mouse drag and motion reports;
  - scrolling for the sidebar and the attention list;
  - exact placement of wide characters from fallback fonts;
  - interactive `attach` in Windows consoles (CLI);
  - per-agent CPU.
