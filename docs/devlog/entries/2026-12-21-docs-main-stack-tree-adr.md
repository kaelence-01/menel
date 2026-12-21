---
date: 2026-12-21
branch: docs/main-stack-tree-adr
type: docs
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# ADR-0022: Main + stack follows the focused tree

## What changes

- New ADR-0022, *Proposed*, amending ADR-0013. In **Main + stack**:
  - the main pane is the root of the focused session's tree;
  - the stack holds only that root's descendants;
  - the project's other trees stay hidden;
  - a root without children is shown alone;
  - focusing a tab of another tree switches the layout to that tree.
- Focus, Columns, Grid and Custom do not change. There is no protocol change and no file change.
- The ADR index lists 0022.

## Why

A project with two roots (the owner's `portal-cliente`: `portal-main`, and `terminal-session` with
`api` and `web`) always put its first tab on the left. Focusing `terminal-session` showed
`portal-main` as the main pane and stacked the rest, so the preset only worked for the first tree
of a project. Owner decisions, 2026-12-21: the stack holds only the children, only Main + stack
changes, and a root alone fills the area.

## Files and areas

- `docs/adr/0022-main-stack-follows-the-focused-tree.md`.
- `docs/adr/README.md`.

## How to test

- Read ADR-0022 next to ADR-0013 §2–§3 and `layout::build` / `State::preset_tree`.
- `.claude/skills/devlog/scripts/verify.sh --base develop`.

## Notes and follow-ups

- Implementation on its own `feature/*` branch once the ADR is accepted: a tree walk in
  `state.rs`, unit tests, a gallery scene, `ui.md`, and the same change in the feature demo.
