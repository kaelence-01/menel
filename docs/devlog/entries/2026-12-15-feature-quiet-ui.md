---
date: 2026-12-15
branch: feature/quiet-ui
type: feat
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Quiet surfaces: calmer UI

## What changes

- Neutral greys replace the blue-tinted surfaces: VOID `#101113`, OBSIDIAN `#17191C`, NEBULA
  `#22262B`, NEBULA_2 `#2B3036`, text STAR `#E5E7EB` / SILVER `#A1A6AD`, and DIM `#80878F`, now
  readable (4.5:1) on every surface. A new ELEVATED `#1D2024` fills the palette, the switcher,
  popovers, dropdowns and sheets. Radii are 6 (controls) and 8 (cards).
- Fewer boxes: the sidebar and the right column sit on the window background with no card,
  project blocks have no frame (the block of the focused tab is a surface), and the brand band,
  section headings, form group titles, the tab bar, the pane header and the command line lose
  their divider lines.
- Panes are the surfaces of the window, and the terminal shares the pane's colour (the terminal
  theme in `menel-core` follows).
- Focus is discreet: a lone pane has no ring; with several, the focused one has a 1 px CYAN line
  at about 60 % and the others show their name in SILVER. Selected rows are a fill with no CYAN
  edge. The bell flash keeps its WAITING ring.
- Controls are fills, not outlines: Secondary and icon buttons, `kbd`, the status chip (mark and
  word in SILVER) and the layout presets as one segmented control.
- An empty Attention list takes one line and Resources moves up under it.
- CPU never shows `-0.0%`.

## Why

The owner found the previous look tiring to read: every region was a bordered card, borders sat
inside borders, and the 2 px CYAN ring framed even a lone pane. The proposal was compared side by
side in the MENEL Feature Demo (Actual / Propuesta) and approved. The sage accent the proposal
document suggested was dropped: it sits 6° of hue from DONE and 21° from WORKING. Decision in
ADR-0019, which amends ADR-0009.

## Files and areas

- `docs/adr/0019-quiet-surfaces.md` (new), `docs/adr/README.md`, `docs/product/ui.md`.
- `crates/menel/src/view/theme.rs`: token values, ELEVATED, FOCUS_SOFT, SEGMENT_INSET, IDLE
  follows SILVER, `format_cpu`, contrast tests.
- `crates/menel/src/view/ui/mod.rs`: card, section heading, status chip, buttons, kbd, list row,
  segmented control, floating surfaces, group title.
- `crates/menel/src/view/{sidebar,panes,right,tabbar,palette,switcher,search,mod}.rs`.
- `crates/menel-core/src/grid.rs`: terminal theme background, black and bright black.
- `crates/menel/src/selftest.rs`: clear colour.
- Tests that pinned the old outlines now check the new rules.

## How to test

- `make ci`.
- `menel --gallery <dir>` and compare with the gallery of `develop`: no card borders, a single
  pane without a ring (`window-focus-palette.png`), the soft focus line in `window-grid.png`.
- In the app: open several panes and move the focus; open the palette, a select and the update
  popover; empty the attention queue.

## Notes and follow-ups

- Phase 2, separate branches: validation messages next to their field in Settings (instead of
  the regex in the footer), sentence-case section titles, and a custom title bar with the tabs
  in it (needs its own ADR).
- The app icon keeps its own background colour (`menel-render` `icons.rs`); it is brand artwork.
