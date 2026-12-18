---
date: 2026-12-18
branch: feature/ctrl-tab-workspace
type: feat
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Ctrl+Tab stays inside the focused workspace

## What changes

- Ctrl+Tab and Ctrl+Shift+Tab now cycle only through the sessions of the focused session's
  workspace, in sidebar order, wrapping around inside it.
- Ungrouped sessions cycle among themselves.
- With no focused session, the shortcut still walks every session.

## Why

With several workspaces open, Ctrl+Tab jumped into other workspaces, so moving between the tabs
of the project at hand meant passing through unrelated sessions.

## Files and areas

- `crates/menel/src/state.rs`: `State::focus_next` filters the sidebar order by the active
  workspace; new test `focus_next_stays_inside_the_focused_workspace`.
- `docs/guide/alpha.md`: the shortcut table says Ctrl+Tab stays in the workspace.

## How to test

- `cargo test -p menel focus_next`
- Open two workspaces with several sessions each, focus one, press Ctrl+Tab repeatedly: the focus
  never leaves that workspace.
