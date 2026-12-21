---
date: 2026-12-21
branch: feature/main-stack-tree
type: feat
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Main + stack follows the focused tree

## What changes

- **Main + stack** shows only the focused session's tree (ADR-0022):
  - the root is the main pane on the left, and its descendants (grandchildren too) stack on the
    right in sidebar order;
  - the project's other trees are hidden;
  - a root without children is shown alone;
  - focusing a tab of another tree, in the sidebar, the tab bar or a pane, rebuilds the layout
    around it.

  Before, the main pane was always the project's first tab. In a workspace such as
  `portal-cliente` (roots `portal-main` and `terminal-session`, with `api` and `web` under the
  second), focusing `terminal-session` showed `portal-main` as the main pane.
- Focus, Columns, Grid and Custom are unchanged. There is no protocol or file change.
- New gallery scene `window-main-stack` (and `@1.5`): the second tree of `acl-financiero` focused.
- ADR-0022 is marked accepted, and ADR-0013 notes the amendment. `ui.md` and the alpha guide
  describe the preset.

## Why

The owner uses Main + stack to watch one orchestrator with its sub-agents. With two trees in a
project, the preset only worked for the first one.

## Files and areas

- `crates/menel/src/state.rs`:
  - `State::focused_tree`, used by `preset_tree` for Main + stack;
  - six tests;
  - `focus_next_wraps_and_toggles_work` now expects one pane after cycling to Main + stack with
    three roots, and three panes at the next preset.
- `crates/menel/src/gallery.rs`: `main_stack_scene` and its test.
- `docs/adr/0022-…`, `docs/adr/0013-…`, `docs/adr/README.md`, `docs/product/ui.md`,
  `docs/guide/alpha.md`.

## How to test

- `cargo test -p menel -- main_stack other_presets_still`.
- `make gallery-diff`: `window-main-stack*.png` added; no other scene changes.
- In the app, open a workspace with two roots, choose Main + stack and focus each root and child
  in turn.
- `make ci`.

## Notes and follow-ups

- The *MENEL Feature Demo* artifact applies the same rule: in `acl-financiero`, focus `sub-api`,
  then `shell`.
- `layout::build` stays order-based. The state hands it the focused tree, so `build_fitting` still
  drops the last descendants first and keeps the focused tab.
