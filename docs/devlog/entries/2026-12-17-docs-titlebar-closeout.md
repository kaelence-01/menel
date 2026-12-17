---
date: 2026-12-17
branch: docs/titlebar-closeout
type: docs
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Title bar close-out

## What changes

- ADR-0020 now records the result of the Windows 11 spike: all four gate checks passed
  (snap layouts flyout, native drag and resize, two monitors of different scale, maximised work
  area). The devlog entry of the first wave still says *Gate pending*, because it was merged
  before the spike ran; this entry is where the result is recorded.
- The implementation plan of ADR-0020 describes what was built, not what was first planned:
  - `CaptionRegions` is `drag`, `maximize` and `resize_band`; minimise and close are plain
    client clicks.
  - `set_caption_regions` takes the bar and an `Option`, so `None` clears the regions.
  - Restore is the maximise button drawn with two outlines, not its own `CaptionKind`.
  - The button glyphs are drawn from rects and the "×" text, not from `menel-render` icons.
  - `TitleBarView` also carries `fullscreen` and `hover`.

## Why

The ADR is the reference for later work on the window frame. Left as planned, it described an
API the code does not have, and the spike result lived only in a conversation.

## Files and areas

- `docs/adr/0020-integrated-title-bar.md`.

## How to test

- Read the T2, T3 and T5 sections of the ADR next to `crates/menel-window/src/lib.rs` and
  `crates/menel/src/view/vm.rs`; they match.
- `.claude/skills/devlog/scripts/verify.sh --base develop`.

## Notes and follow-ups

- Still open: a run of the full app on Windows 11 and macOS (checklist in
  `docs/guide/releasing.md`), and the macOS double-click following the system setting.
