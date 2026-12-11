---
date: 2026-12-11
branch: feature/layouts
type: feat
author: Marcos Ramos
agents: claude (orchestrator), claude-sonnet (implementers A, B, C, E, D1, D2)
pr: pending
version: unreleased
---

# Project layouts, tab bar and pane arrangement

## What changes

- **One layout per project.** The centre shows the layout of the focused tab's project: a split
  tree with four presets (Focus, Main + stack, Columns, Grid) or a custom arrangement. The fixed
  Focus/Grid modes are gone. The default preset is Grid, so a project shows up to six panes
  side by side. A pane is never smaller than 20 × 5 cells. Tabs left out of the layout are
  hidden: detached, still running.
- **Tab bar** above the panes. It shows the project (monogram and colour), its tabs (sub-agents
  marked `↳`, hidden ones dimmed), `×` on the focused tab, `+` for a new tab, and the preset
  switcher with a "Custom" mark. The Grid/Focus button left the command line. `Ctrl+Shift+G`
  cycles presets.
- **Arranging panes:**
  - Drag a pane header or a tab onto a pane: the edges dock it there and the centre swaps the
    two.
  - Drag a divider. The terminals are resized **once, on release**, not on every pointer move.
  - `Ctrl+Shift+D` (or "Split pane" in the palette) opens a direction picker and a new tab
    opens on that side.
  - `Alt+arrows` moves the focus between panes. `Alt+Shift+arrows` moves a divider, and the
    resize is sent 300 ms after the last key.
  - Dragging a tab along the bar reorders the tabs. The sidebar and the presets use the same
    order.
  - Clicking a hidden tab puts it in the focused pane's place.
- **Saving.** Each project's preset, custom tree and tab order are saved in `layouts.json`, next
  to `ui-state.toml`. The file is written at most once a second, again a second after the last
  change, and on exit. On load, each tab is found by id and name, or by name when the host
  restarted. The protocol does not change, so this update keeps the running sessions.

## Why

ADR-0013, phase 2 of the plan for projects, tabs, layouts and Git. The user could not arrange
an orchestrator and its sub-agents side by side or give one of them more room. Live resizes
during a drag made agent TUIs reflow on every pointer move.

## Files and areas

- `crates/menel/src/layout.rs` (new): split tree, presets, docking, dividers, neighbours,
  drop zones.
- `crates/menel/src/layout_store.rs` (new), `config.rs`: `layouts.json`.
- `crates/menel/src/state.rs`: layouts per project, hidden tabs, placement of new tabs, frozen
  resizes, tab order.
- `crates/menel/src/app.rs`, `keys.rs`, `palette.rs`: divider, dock and tab drags,
  `Ctrl+Shift+D` picker, `Alt+arrows`, deferred resize and save.
- `crates/menel/src/view/{tabbar.rs (new), geometry.rs, mod.rs, vm.rs, theme.rs, ui/}`: tab bar,
  tree geometry, drop preview, direction picker, `tab` and `segmented` components.
- `crates/menel/Cargo.toml`: `serde_json`, already used by other crates of the workspace.
- `crates/menel/src/gallery.rs`, `docs/product/ui.md`.

## How to test

- `make ci`.
- `menel --gallery <dir>`: `window-grid.png` shows the tab bar above four panes, with one hidden
  tab dimmed. `catalogue.png` has the Tabs and Docking cards.
- Manual, in a real window (the mouse and keyboard flows have no automated test):
  - drag a divider: the content reflows once, on release;
  - drag a pane header onto another pane's edge, then onto its centre;
  - `Ctrl+Shift+D` then `→`;
  - `Alt+→` and `Alt+Shift+→`;
  - drag a tab along the bar;
  - close and reopen MENEL: the layout comes back.

## Notes and follow-ups

- Built in five waves, each task needing one round. A was the tree, then B (state and geometry),
  then C (tab bar) with E (saving) in parallel, then D1 (mouse and split picker), then D2
  (keyboard and reordering). The orchestrator removed an unused hit variant and stale
  dead-code allows.
- `Alt+arrows` and `Alt+Shift+arrows` no longer reach the program in a pane, for example word
  movement in some shells. If that becomes a complaint, make the modifier configurable
  (ADR-0013).
- Docking refuses, with a banner, when it would make more than six panes or a pane smaller than
  20 × 5. A split does not check the minimum for the new pane.
- `×` shows on the focused tab only: the view model has no hover state.
- The divider is grabbed on the 8 px gap. Widen it if it is hard to hit.
- Next: phase 3 (Git chip and branch/worktree switcher) with its own ADR.
