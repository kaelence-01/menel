---
date: 2026-12-10
branch: feature/projects-tabs
type: feat
author: Marcos Ramos
agents: claude (orchestrator), claude-sonnet (implementers A, B, C1, C2)
pr: pending
version: unreleased
---

# Projects, tabs and sub-agents (protocol v3)

## What changes

- **Protocol 3.** Sessions carry `group` (project), `parent` (the session that started them),
  `declared` (from `menel.toml`) and `color`. The `<workspace>/<session>` naming convention is
  gone: names are plain. Updating ends the running sessions once; the update dialog says so.
- **Host.** A child joins its parent's project. A child in another project or with an unknown
  parent is refused. `Rename` refuses declared sessions and checks names per project. Forgetting
  a parent turns its children into top-level tabs. A `state.json` from protocol 2 is migrated:
  `web/api` becomes project `web`, tab `api`.
- **Sub-agents.** `menel-cli spawn --parent "$MENEL_SESSION_ID" --name sub-api -- opencode`
  opens a tab under the agent that ran it, in its project, kind and current folder.
  `--group G` puts a session in a project.
- **Workspaces.** `menel.toml` takes `color = "periwinkle|lilac|violet|orchid|lime"` under
  `[workspace]`. `up`, `down` and `status` work on the project instead of a name prefix.
  `menel-cli ls` has PROJECT and PARENT columns, and its JSON has `group`, `parent`, `declared`
  and `color`.
- **Sidebar.** Each project is a block: chevron, monogram, name, tab count, status summary and
  a `+` that opens a tab in that project. Sub-agents are indented under their parent. A
  collapsed block keeps one status mark per tab. Ungrouped sessions are in a last "Sessions"
  block.
- **Project colours.** A five-colour palette joins the design system. Each colour is at least
  35° of hue from CYAN and the status colours and has 4.5:1 contrast on OBSIDIAN; a test checks
  both. The colour comes from the project name, or from `menel.toml`. It marks the sidebar
  block and the pane header (top edge and monogram). It never replaces a status colour, and
  focus stays CYAN.
- **New tab here.** `Ctrl+Shift+T` opens a shell in the focused tab's project and folder (a
  new ungrouped session when nothing is focused). The palette entry "New session here" is now
  "New tab here".

## Why

ADR-0012, phase 1 of the plan for projects, tabs, layouts and Git. Projects existed only as a
prefix in session names, so tabs opened outside `menel-cli up` could not join one. Sub-agents
started by an orchestrator appeared as unrelated sessions.

## Files and areas

- `crates/menel-ipc/src/msg.rs`: protocol 3, `ProjectColor`, `check_group_name`.
- `crates/menel-host/src/registry.rs`, `state.rs`, `tests/host.rs`: spawn, rename and forget
  rules, `state.json` migration.
- `crates/menel-workspace/src/lib.rs`: `color`, declared specs, `plan`, `of_workspace`.
- `crates/menel-cli/src/{commands,workspace,format}.rs`, `tests/cli.rs`: `spawn --group/--parent`,
  `ls`, `up`, `down`, `status`.
- `crates/menel/src/state.rs`, `view/vm.rs`: sidebar order with depth, project colour, collapsed
  projects, `Here`, new tab here.
- `crates/menel/src/view/{sidebar,panes,theme}.rs`, `view/ui/`: project blocks, pane edge and
  monogram, palette tokens, `monogram` and `icon_button` components.
- `crates/menel/src/{app,keys,palette,gallery}.rs`, `docs/product/ui.md`.

## How to test

- `make ci`.
- `menel --gallery <dir>`: `window-grid.png` shows three coloured projects (one collapsed),
  `main` with `sub-api` and `sub-tests` under it, and an ungrouped session.
- Manual: in a Claude session inside MENEL, run
  `menel-cli spawn --parent "$MENEL_SESSION_ID" --name sub -- bash`. The new tab appears under
  that session, in the same folder. `Ctrl+Shift+T` opens a tab in the same project.

## Notes and follow-ups

- Work was split in three waves: A (ipc + host), then B (workspace + CLI) and C1 (UI model) in
  parallel, then C2 (drawing). Each needed one round. The orchestrator fixed a fragile
  error-text check in `check_group_name`, a stale workspace test and the pane monogram (it
  dropped along with the program title; now it stays with the name).
- `menel-cli down` stops every session of the project, including sub-agent tabs an agent
  opened there, not only the declared ones.
- The palette has one hint slot, so "New tab here" shows `Ctrl+Shift+T` instead of the
  folder. `Here::shown` is now unused.
- A collapsed block below the visible part of the sidebar does not count toward `▼ N more`.
- Collapsed projects are not remembered across restarts.
- Next: phase 2 (per-project layouts) and phase 3 (Git), each with its own ADR.
