---
date: 2026-12-17
branch: feature/titlebar
type: feat
author: Marcos Ramos
agents: claude:orchestrator, claude-sonnet:T2-menel-window, claude-sonnet:T3-winit-patch
pr: pending
version: unreleased
---

# Integrated title bar (ADR-0020)

## What changes

- **Step 1 — dark native caption.** The window asks for the dark theme
  (`with_theme(Some(Theme::Dark))`), so Windows in light mode no longer draws a white title bar
  over MENEL.
- **New platform crate `menel-window`** (ADR-0006 list and `check-portability.sh`): `TitleBar`
  (`integrated` / `native`, default integrated on Windows and macOS), `attributes` (dark always;
  integrated: undecorated with shadow and a NEBULA border on Windows, transparent title bar and
  full-size content on macOS), `set_caption_regions`, `draws_caption_buttons`, `app_starts_drag`
  and `leading_inset`. Physical-pixel rects are rounded outward to integers.
- **winit patch 3** (`vendor/winit`, `MENEL-PATCH.md`): `WindowExtWindows::set_caption_regions`.
  With regions set, `WM_NCHITTEST` answers the resize band, `HTMAXBUTTON` over the app's maximise
  button (the Windows 11 snap layouts flyout), `HTCAPTION` over drag areas and `HTCLIENT`
  elsewhere. Non-client mouse messages over the bar become the usual cursor and button events;
  the maximise press is not passed to `DefWindowProc`. Without regions nothing changes.
- **Caption spike** (`crates/menel-window/examples/caption_spike.rs`): a window with a drawn
  bar, a fake tab, minimise / maximise / close and the four gate checks on screen.

## Why

ADR-0020: the native caption is the last bright strip above the quiet surfaces, and the tabs
belong in the title bar. Step 1 ships first; the spike gates the UI work of step 2 (T4–T6).

## Files and areas

- `crates/menel/src/app.rs` (dark theme).
- `crates/menel-window/` (new crate, tests, spike example), `scripts/check-portability.sh`,
  `Cargo.lock`.
- `vendor/winit/src/platform/windows.rs`, `src/platform_impl/windows/{window,window_state,event_loop}.rs`,
  `vendor/winit/MENEL-PATCH.md`.

## How to test

- `make ci`.
- Windows 11: `cargo build -p menel-window --example caption_spike --target x86_64-pc-windows-gnu
  --release`, run it and go through the four checks it lists (snap flyout, native drag and
  resize, two monitors of different scale, maximised work area).
- Windows in light mode: MENEL's title bar is dark.

## Notes and follow-ups

- Agents: T2 (`menel-window`) and T3 (winit patch) by Claude Sonnet, one round each. The
  orchestrator wrote the winit API stub and T1, and changed T3 so non-client moves over the whole
  bar reach the app (the hover stuck when leaving the maximise button for the resize band) and
  the 1 px row of the undecorated shadow resizes.
- Gate pending: the owner runs the spike on Windows 11. Then T4 (config), T5 (view), T6 (app)
  and T7 (docs).
