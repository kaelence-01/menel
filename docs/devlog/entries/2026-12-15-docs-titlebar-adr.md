---
date: 2026-12-15
branch: docs/titlebar-adr
type: docs
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# ADR-0020: integrated title bar

## What changes

- New ADR-0020, accepted with the owner's decisions: the title bar in two steps.
  - Step 1, first and on its own: the window asks for the dark theme
    (`with_theme(Some(Theme::Dark))`), so the Windows caption is no longer white in light mode.
  - Step 2 (Windows and macOS): the top row spans the window and becomes the title bar, with
    tabs, presets and MENEL's own caption buttons (close turns Windows red on hover). On
    Windows a third `vendor/winit` patch answers `WM_NCHITTEST` from rects the app sends, which
    keeps the Windows 11 snap layouts, native dragging and edge resize. OS calls go in a new
    platform crate, `menel-window`. `[window] title_bar` defaults to `integrated`; `native` is
    the way back.
  - A spike on Windows 11 gates step 2; if it fails, the fallback is a DWM caption coloured VOID.
  - An implementation plan (T1–T7) with the files, tests and checks of each task.
- ADR-0006 lists `menel-window` and its row in the platform table.
- `docs/product/ui.md`: *The title bar (planned)* section; the layout intro no longer speaks of
  cards.
- `vendor/winit/MENEL-PATCH.md`: patch 3 described as planned.
- `docs/guide/alpha.md`: the `[window] title_bar` key, marked planned.
- `docs/roadmap.md`: quiet surfaces ticked, title bar item added.

## Why

ADR-0019 left the title bar for its own decision: removing it touches the window frame, the
vendored winit and ADR-0006's platform rule. The native caption is the last bright, redundant
strip above the quiet surfaces. The owner asked for the documentation first; the code follows on
this same branch.

## Files and areas

- `docs/adr/0020-integrated-title-bar.md` (new), `docs/adr/README.md`,
  `docs/adr/0006-cross-platform.md`.
- `docs/product/ui.md`, `docs/guide/alpha.md`, `docs/roadmap.md`.
- `vendor/winit/MENEL-PATCH.md`.

## How to test

- `make ci` (no code changes).

## Notes and follow-ups

- Next on this branch: T1 (dark caption), T2 (`menel-window` and the portability list), T3 (the
  spike, gate), then T4–T7.
