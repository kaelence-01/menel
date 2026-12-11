---
date: 2026-12-11
branch: feature/workspace-editor-adr
type: feat
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Workspace editor for `menel.toml` (ADR)

## What changes

- ADR-0015 (proposed): a form in the window to edit and create `menel.toml` workspaces.
  - The form covers the project's name, colour, root and default shell, and its sessions: name,
    shell or WSL distro, folder, shell, agent or command, and environment variables.
  - It is checked against the same rules as `menel-cli up`.
  - Saving keeps the user's comments and formatting, through `toml_edit`, a new dependency of
    `menel-workspace`.
  - "Save and start" spawns the declared sessions that are not running. It never restarts
    running ones.
- It opens from the palette ("Edit workspace…", "New workspace in folder…") and from a declared
  project's block. The UI remembers the files it opened in `ui-state.toml`. The protocol does
  not change.

## Why

In v0.2.0 a session opened from the window always lands in the ungrouped block. Writing a
`menel.toml` by hand means knowing its keys and rules. On 2026-12-11 the owner chose declared
projects, configured from the UI, before ad-hoc grouping from the sidebar.

## Files and areas

- `docs/adr/0015-workspace-editor.md`, `docs/adr/README.md`.

## How to test

- Review ADR-0015 before the implementation starts.

## Notes and follow-ups

- Ad-hoc projects from the sidebar ("Move to project…", "New sub-tab") need their own ADR for
  a `SetGroup` request.
