---
date: 2026-12-11
branch: feature/copy-on-select
type: feat
author: Marcos Ramos
agents: claude (orchestrator), claude-sonnet (implementer K)
pr: pending
version: unreleased
---

# Copy on select and Ctrl+Insert / Shift+Insert

## What changes

- A mouse selection is copied as soon as it is made, with the "Copied N lines" banner: on
  release after a drag, and at once for a word (double click) or a line (triple click). A plain
  click copies nothing, and a click that went to a program is not a selection. The selection
  stays highlighted.
- New setting `[selection] copy_on_select`, `true` by default, in the UI config file.
- `Ctrl+Insert` copies and `Shift+Insert` pastes, everywhere `Ctrl+Shift+C` and `Ctrl+Shift+V`
  work. Plain `Insert` still reaches the program.
- The Keys table of `docs/guide/alpha.md` is up to date:
  - `Ctrl+Shift+T` opens a new tab here;
  - `Ctrl+Shift+G` cycles the layout presets;
  - new rows for `Ctrl+Shift+D`, `Alt+arrows`, `Alt+Shift+arrows`, the Insert chords and copy
    on select.

## Why

On the owner's Windows machine another program holds `Ctrl+Shift+C` as a global hotkey, so
MENEL never received it and copying opened another terminal. Copy on select and the Insert
chords, the same as Windows terminals use, give copy and paste that do not collide.

## Files and areas

- `crates/menel/src/{app.rs, keys.rs, config.rs}`, `docs/guide/alpha.md`.

## How to test

- `make ci`.
- In a real window:
  - drag over text: the banner shows and the text is in the clipboard;
  - double click a word;
  - `Ctrl+Insert` and `Shift+Insert`;
  - with `copy_on_select = false` under `[selection]`, a selection is not copied.

## Notes and follow-ups

- A right click with a selection still copies and clears it, so with copy on select it copies
  the same text again and shows the banner twice.
- Palette hints show only `Ctrl+Shift+C` / `Ctrl+Shift+V`: an entry has one hint.
