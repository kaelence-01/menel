---
date: 2026-12-18
branch: feature/sidebar-command-line
type: feat
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# The command line moves into the sidebar; compact sidebar

## What changes

- The bottom row is gone: the terminal area gains 30 px of height.
- *Run a command* is a button at the foot of the sidebar, with the host status and the update
  chip under it. *Panel* is an icon in the top row. Banners are a toast at the bottom of the work
  area. MENEL's own usage shows only in *Resources*.
- The layout presets are four drawn icons instead of text segments (about 100 px narrower).
- Tabs have `space::M` between them (was `space::XS`).
- The sidebar can be a 56 px compact rail (`Ctrl+Shift+E`, the icon in the *Projects* heading, or
  the palette): monogram and status marks per project, `›` for the palette and the host mark.
- New gallery scene `window-compact.png`; the component catalogue shows the icon segments.

## Why

The owner asked for more terminal area and calmer chrome (2026-12-18): tabs too tight, the
preset buttons and the bottom row took space, and the sidebar could not shrink. Criterion 8 of
the visual roadmap. Design in [ADR-0021](../../adr/0021-sidebar-command-line.md) (Proposed).

## Files and areas

- `docs/adr/0021-sidebar-command-line.md`, `docs/adr/README.md`, `docs/product/ui.md`.
- `crates/menel/src/view/`: `geometry.rs` (no status region, `panel_toggle`, compact width),
  `sidebar.rs` (foot, rail), `ui/mod.rs` (`Glyph`, `glyph_button`, `segmented_icons`),
  `tabbar.rs`, `mod.rs` (toast), `theme.rs`, `vm.rs`.
- `crates/menel/src/`: `state.rs` (`sidebar_compact`), `keys.rs`, `palette.rs`, `app.rs`,
  `gallery.rs`, `layout.rs` (`Preset::label` removed, unused).

## How to test

- `make ci`; `menel --gallery <dir>` and compare `window-grid.png`, `window-titlebar.png` and
  `window-compact.png`.
- In the real window: `Ctrl+Shift+E` toggles the rail; clicking a monogram focuses that
  project; the `›` button opens the palette; *Panel* still toggles the right column.

## Notes and follow-ups

- The owner checks the window on Windows (scale 100 % and 150 %) before the ADR is accepted.
- The icons have no tooltip yet (the app has none); the compact choice is not persisted.
- The rail hides the update chip, version mark and attention badges.
