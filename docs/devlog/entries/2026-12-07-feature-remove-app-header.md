---
date: 2026-12-07
branch: feature/remove-app-header
type: feature
author: Marcos Ramos
agents: claude:tl
pr: pending
version: unreleased
---

# No header band: the terminals start under the title bar

## What changes

- **The header band is gone.** The sidebar, panes and right panel start right under the window's
  title bar. On a 1120 × 620 window at 14 px, a pane gains 44 px, which is 3 terminal rows
  (26 → 29).
- **The sidebar opens with a brand band:** the MENEL lockup, the version mark (still clickable
  when an update is available) and the workspace name. The name is dropped when the version
  mark leaves no room for it. The download progress now reads `↓ v0.2.0 · 42%`, short enough to
  fit there.
- **The command line takes the rest:** *Run a command* on the left, banners (zoom, config
  errors, copied links) in the middle, and on the right the host status, MENEL's own CPU and
  memory, and the Grid/Focus and Panel buttons.
- **The list of shortcuts on the command line is gone.** Every shortcut is in the palette
  (Ctrl+Shift+P), so the bottom line no longer repeats them.

## Why

The owner found the top of the window crowded: Windows title bar, a 44 px header, the gap and
the pane header added up to 120 px above the first terminal line. The header held little that
needs a full-width band, and the command line already had a mostly empty right half. The owner
compared the options on mockups and chose to remove the header and the shortcut list.

## Files and areas

- `crates/menel/src/view/geometry.rs`: `Regions` has no header; the body starts at `size::GAP`.
- `crates/menel/src/view/sidebar.rs`: `brand_band` (lockup, version mark, workspace name).
- `crates/menel/src/view/mod.rs`: the header is removed. `command_line` draws the host status,
  overhead, buttons and banner. `version_mark` takes a right limit and ellipsizes before it.
- `crates/menel/src/view/theme.rs`: `size::HEADER_H` becomes `size::BRAND_H`.
- `crates/menel/src/view/tests.rs`: geometry, brand band, command line and version mark tests.
- Docs: `docs/product/ui.md` (new *Window layout* section), ADR-0010 point 6, doc comments in
  `vm.rs`, `state.rs` and `main.rs`.

## How to test

- `cargo test -p menel --bin menel view::`.
- `menel --gallery <dir>`: compare the window scenes with the previous ones.
- In MENEL:
  - Nothing is drawn above the cards.
  - The sidebar shows the lockup, `v0.1.x` and, with `--workspace`, the workspace name.
  - The command line shows *Run a command*, the host status, the usage and the Grid/Focus and
    Panel buttons, and each of them responds to a click.
  - Zoom (Ctrl+=) shows its banner in the middle of the command line.
  - With an update available, the version mark in the sidebar opens the dialog.

## Notes and follow-ups

- The mockups showed the bottom buttons a little smaller. They keep `size::CONTROL_H` (26 px),
  like the *Run a command* button next to them, so no new size token is needed.
