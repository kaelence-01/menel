---
date: 2026-12-08
branch: fix/taskbar-dpi-drag
type: fix
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Dragging between monitors of different scale keeps the window and taskbar button in place

## What changes

- Dragging MENEL between monitors with different scale (for example 100 % and 150 %) no longer
  makes the window bounce between them or shrink on each trip. It now keeps its logical size,
  like other apps.
- With Windows set to show taskbar apps on the taskbar where the window is open, the taskbar
  button now follows the window after such a drag. Before, it stayed on the other monitor's
  taskbar.

## Why

The `AddTab` patch from `fix/taskbar-monitor` was not enough: after installing it the button
still ended up on the wrong taskbar. Moving the window with `SetWindowPos` showed that Explorer
does follow monitor changes. A log of the shell-hook messages Explorer receives showed what
happens during a mouse drag:

- the window changed monitor about ten times in three seconds, alternating DPI 96 and 144;
- its width went from 1455 to 970 to 647 px over the round trips;
- after each burst, the button was on the taskbar of the monitor the window had just left.

winit ignores the rect Windows suggests with `WM_DPICHANGED` and computes its own. During a drag
that rect puts the window back on the old monitor, which triggers the next DPI change. The
second patch in `vendor/winit` applies the suggested rect, as Microsoft documents and Chromium
does.

## Files and areas

- `vendor/winit/src/platform_impl/windows/event_loop.rs`: `WM_DPICHANGED` applies the
  suggested rect unless the window is maximised or fullscreen, or the app wrote another size in
  `ScaleFactorChanged`. The change is marked `MENEL patch`.
- `vendor/winit/MENEL-PATCH.md`: documents both patches and when to drop them.

## How to test

- `make ci`.
- Install the build. With two monitors of different scale and taskbar apps shown where the
  window is open:
  - drag the restored window to the other monitor and back a few times with the mouse;
  - check that it does not bounce or shrink;
  - check that the taskbar button is on the monitor that holds the window after each drop;
  - repeat after maximising on each monitor.

## Notes and follow-ups

- Report both behaviours upstream to winit (`AddTab` and the `WM_DPICHANGED` rect) and drop
  `vendor/winit` once a release fixes them.
