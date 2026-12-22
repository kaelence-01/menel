---
date: 2026-12-22
branch: fix/close-keeps-project
type: fix
author: Marcos Ramos
agents: claude:orchestrator, claude-sonnet:implementer
pr: pending
version: unreleased
---

# Closing a tab keeps the focus in its project

## What changes

- When the focused session goes away, the focus moves to the next tab of the **same project** in
  sidebar order, or else to the previous one.
  - It goes away by closing the tab (`Ctrl+Shift+W` or `×`), by `menel-cli forget` or by
    `menel-cli down`.
  - Only when that project has no tab left does the focus go elsewhere, as before.
  - Ungrouped sessions follow the same rule inside the **Sessions** block.
  - A focused parent hands the focus to its first child.
- The same rule applies when the host resends the whole session list and the focused session is
  not in it.
- Removing a session that is not focused does not move the focus. A restart keeps the focus on
  the new session, as before.

## Why

With two projects open, closing a tab jumped to the other project. The new focus was the session
with the next id among *all* sessions, whatever its project.

## Files and areas

- `crates/menel/src/state.rs`: `focus_successors`, used by `remove_session` and the
  `HostMsg::Sessions` resync, and six tests.
- `docs/product/ui.md`: the rule, next to the tab's `×`.

## How to test

The owner runs:

```sh
cargo test -p menel state::
make ci
```

By hand: open two projects, focus the middle tab of one and close it. The focus stays in that
project.

## Notes and follow-ups

- After a resync the focus is not placed into a custom layout (`place_focus`), as before. The new
  focus could be a hidden tab.
- The implementer ran in a MENEL child tab (`fix-close`) without building or testing.
