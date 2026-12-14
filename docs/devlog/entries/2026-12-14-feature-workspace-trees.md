---
date: 2026-12-14
branch: feature/workspace-trees
type: feat
author: Marcos Ramos
agents: claude, sonnet (T1, T2, T3, T4a, T4b)
pr: pending
version: unreleased
---

# Workspace trees, a workspaces folder, and adopting open sessions

## What changes

- **`parent` in `[[session]]`** (`menel-workspace`, T1).
  - A session can be the child of another session of the file. Unknown parents, a session as its
    own parent, and cycles are errors.
  - A child without `shell` or `cwd` uses the nearest ancestor's; `command`, `agent` and `env`
    are not inherited.
  - `sessions()` and `plan()` list parents first. `DeclaredSession`, `PlanItem` and
    `DraftSession` carry the parent's name, and the editing layer writes and clears `parent`
    keeping comments.
- **A workspaces folder** (`<config dir>/workspaces/`, T1):
  - `home()`, `Workspace::locate()` (a path first, then `<home>/<name>.toml`) and `list_home()`;
  - `Document::create_at()` for any file path; `Document::save` now creates missing folders.
- **`Adopt`** (`menel-ipc`, `menel-host`, T2).
  - `ClientMsg::Adopt { session, group, name, parent, color }` and `HostMsg::SessionUpdated`,
    appended under protocol v4 behind the feature `"adopt"`.
  - The host checks the session, names, parent and cycles. It then marks the running session as
    declared, without restarting it, and broadcasts the new metadata. The UI replaces its copy.
  - `color` was added to the ADR's shape, so adopted sessions take the workspace colour.
- **CLI** (T3).
  - `menel-cli up|down|status` take a PATH or a NAME from the workspaces folder.
  - `up` spawns the tree with each parent's id, and reports `skipped: parent failed` (exit 1;
    `"action":"skipped"` in JSON) under a parent that failed.
  - `status` prints the declared sessions as a `↳` tree, and `down` stops children first.
- **Window**:
  - **Spawning trees** (T4a): `--workspace` and **Save and start** spawn parents first. A child
    waits in a pending list until its parent's `SessionCreated`.
  - **Workspaces folder** (T4a): *Edit workspace…* lists the folder's files first. **New
    workspace…** asks only for a name and uses the focused tab's folder as root.
  - **Editor** (T4b): the form gains a **Parent** select with only the parents that cannot make
    a cycle, and *Inherit from <parent>* placeholders. The session list shows `↳`. Renames and
    removals keep children linked.
  - **From open sessions** (T4b): **Save as workspace…** builds a workspace from the open
    sessions (a project, or an ungrouped tab and its sub-agents), and **Add to workspace…**
    appends the focused tab to a workspace. Saving sends a parents-first `Adopt` batch.
    **Save and start** then spawns only what is not already open. A host without `adopt` gets a
    banner explaining how to restart instead.

## Why

ADR-0016. The owner's first real workspace (`echo`) is a tree: `tyt` in `~/tyt`, with
`api-financiero` and `worker-claudia` as children. It lives outside the repositories. The
children had to be opened by hand, `up` recreated only the parent after a restart, and turning
open sessions into a workspace meant killing them, along with the agents' conversations.

## Files and areas

- `crates/menel-workspace/src/{lib.rs,edit.rs,tests.rs,edit_tests.rs}`
- `crates/menel-ipc/src/msg.rs`, `crates/menel-host/src/registry.rs`, `crates/menel-host/tests/host.rs`
- `crates/menel-cli/src/{workspace.rs,format.rs,commands.rs}`
- `crates/menel/src/{workspace.rs,app.rs,palette.rs,editor.rs,editor_io.rs,editor_tests.rs,state.rs,gallery.rs,view/editor.rs,view/vm.rs}`
- `docs/guide/alpha.md`, `docs/product/ui.md`

## How to test

- `make ci`.
- By hand, with a workspace in `%APPDATA%\menel\workspaces\echo.toml` that declares `tyt` and two
  children with `parent = "tyt"`:
  - `menel-cli up echo` from any folder starts `tyt`, then its children as sub-tabs.
  - `menel-cli status echo` shows the tree.
  - Stopping the host and running `up` again rebuilds the tree.
- In the window:
  - **Save as workspace…** on an ungrouped tab with sub-agents opens a form with the tree. Saving
    moves the tabs into the new project without restarting them.
  - **Add to workspace…** moves a single tab.

## Notes and follow-ups

- Models: the five tasks were done by Claude Sonnet (medium effort), one pass each.
- TL fixes during review:
  - its own refusal message for a self parent in `Adopt`;
  - `Document::create_at`, so a cancelled **New workspace…** leaves no file behind;
  - the banner shown when no config folder is found.
- Limits:
  - an adopted session whose parent in the form has no open session is adopted with no parent
    id;
  - `ui::select` has no error state, so the editor draws the ring itself;
  - the gallery has no scene for a form filled from open sessions.
- CI on Windows failed in `children_inherit_shell_and_cwd_but_not_env_or_agent`: the expected
  folder of a native session was written with `/`, while Windows joins with `\`. The test now
  builds it with `Path::join`.
- Next: ADR-0017 (Settings tab with the live TOML, update chip).
