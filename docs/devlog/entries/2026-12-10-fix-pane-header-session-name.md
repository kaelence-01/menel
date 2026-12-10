---
date: 2026-12-10
branch: fix/pane-header-session-name
type: fix
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Pane headers name their session

## What changes

- A pane header now starts with the session's name as the sidebar shows it: `group › name`
  (`web › api`), or just the name outside a group.
- The window title a program sets (OSC 0/2) moves next to it, in smaller grey text, and no
  longer replaces the name. It is hidden when it is blank or only repeats the session name.
- In a narrow pane the program title is dropped after the metrics and the agent, before the
  folder. The name and the status chip always stay.

## Why

The header showed the program's window title instead of the session name whenever a program set
one. Claude Code sets it to a summary of its conversation, so two Claude sessions that both
started with a greeting read "Saludo y conversación" side by side. Neither the session nor the
project could be told from the header, while the sidebar used different names for the same
panes.

## Files and areas

- `crates/menel/src/view/vm.rs`: `PaneView::program_title`, `session_label`.
- `crates/menel/src/state.rs`: the pane title is the session label; the program title is kept
  apart and filtered.
- `crates/menel/src/view/panes.rs`: header layout and drop order.
- `crates/menel/src/gallery.rs`: sample program title.
- `docs/product/ui.md`: pane header rule.

## How to test

- `make ci`.
- `cargo test -p menel --bin menel panes` and
  `cargo test -p menel --bin menel pane_keeps_the_session_name`.
- `menel --gallery <dir>`: in `window-grid.png` the first pane reads
  `web › api ✳ Review the PTY fix ~/kaelence/menel`.
- Manual: open two Claude Code sessions in a workspace. Each header shows its own
  `workspace › session` first, then Claude's title.

## Notes and follow-ups

- First step of the plan for session groups, tabs, split layouts and Git (phases 1–3). Those
  need ADRs first.
