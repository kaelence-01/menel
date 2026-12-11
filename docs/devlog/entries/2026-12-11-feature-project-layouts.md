---
date: 2026-12-11
branch: feature/project-layouts
type: feat
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Project layouts (session groups, phase 2)

## What changes

- ADR-0013 (proposed): each project gets its own layout, a split tree with four presets (Focus,
  Main + stack, Columns, Grid) and a custom mode. Panes can be docked by dragging, dividers can
  be dragged, and the PTY gets one resize when a divider is released, not on every pointer move.
- A project tab bar above the panes shows the project, its tabs (hidden ones dimmed), close and
  new-tab buttons, and the preset switcher.
- `Ctrl+Shift+D` splits the focused pane with an arrow-key direction picker. `Alt+arrows` moves
  the focus between panes and `Alt+Shift+arrows` resizes.
- Layouts are saved per project name in a local `layouts.json`. The protocol does not change, so
  this update keeps running sessions.

## Why

The centre only had Focus and a fixed 2×2 Grid. The user could not arrange parallel agents of a
project side by side or give one of them more room. Live PTY resizes during a drag made agent
TUIs reflow on every pointer move. The owner chose local layout files, `Ctrl+Shift+D` and the
tab bar on 2026-12-11.

## Files and areas

- `docs/adr/0013-project-layouts.md`, `docs/adr/README.md`.

## How to test

- Review ADR-0013 before the implementation starts.

## Notes and follow-ups

- The implementation follows ADR approval: the `layout.rs` tree module, then the tab bar and
  interactions, then saving.
