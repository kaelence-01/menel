---
date: 2026-12-08
branch: fix/taskbar-monitor
type: fix
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Taskbar button follows the window across monitors

## What changes

- On Windows with several monitors, MENEL's taskbar button now sits on the taskbar of the
  monitor that holds the window and moves with it, like other apps.
- MENEL builds against a patched copy of winit 0.30.13 in `vendor/winit`, wired in with
  `[patch.crates-io]`. The patch is two lines in winit's Windows backend.

## Why

With Windows set to show taskbar apps on the taskbar where the window is open, MENEL's button
always showed on the other monitor's taskbar. Windows placed the window on the right monitor
(`MonitorFromWindow` agreed), but Explorer kept the button in `Shell_SecondaryTrayWnd` while the
window was maximised on the primary monitor. Edge in the same spot was on the right taskbar.

winit calls `ITaskbarList::AddTab` on every new window while it is still hidden, and again on
`TaskbarCreated`, even when the app never asked to change the taskbar. tao, the winit fork that
Tauri apps use, only calls `ITaskbarList` to hide the button, and Tauri apps behave correctly
on the same machine. The patch does what tao does.

## Files and areas

- `vendor/winit/`: winit 0.30.13 from crates.io; changes marked `MENEL patch` in
  `src/platform_impl/windows/window.rs` (`InitData::on_create`) and `event_loop.rs`
  (`TaskbarCreated`); `MENEL-PATCH.md` explains the change and when to drop it.
- `Cargo.toml`: `[patch.crates-io]` for winit and `exclude = ["vendor/*"]` so the vendored crate
  is not linted or formatted as ours.
- `Cargo.lock`: winit now comes from the path, not the registry.
- `scripts/check-portability.sh`: skips `vendor/`, whose platform code is third-party.

## How to test

- `make ci`.
- Install the build (`make dev-install`), set Windows to show taskbar apps on the taskbar where
  the window is open, open MENEL on one monitor and check the button is on that monitor's
  taskbar; drag or `Win+Shift+Arrow` it to the other monitor and check the button follows.

## Notes and follow-ups

- Report the unconditional `AddTab` upstream to winit and drop `vendor/winit` once a release
  fixes it.
