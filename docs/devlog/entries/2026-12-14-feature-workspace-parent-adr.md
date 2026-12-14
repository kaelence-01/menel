---
date: 2026-12-14
branch: feature/workspace-parent-adr
type: feat
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Workspace trees, a home for workspaces, adopting open sessions, and a Settings tab (ADRs)

## What changes

- ADR-0016 (proposed):
  - **`parent` in `[[session]]`.** A child without its own `shell` and `cwd` takes its
    parent's, as `menel-cli spawn --parent` does. `up` starts parents first and skips the
    children of a parent that failed.
  - **A home folder for workspaces**, `<config dir>/workspaces/<name>.toml`. It allows
    `menel-cli up NAME` and lets the editor list the workspaces by name.
  - **"Save as workspace…" from the open sessions**, with a feature-gated v4 request,
    `Adopt`. It marks running sessions as declared in the new workspace, so nothing restarts.
- ADR-0017 (proposed), the owner's pick among three mock-ups (C, with B's chip):
  - **Settings becomes a tab** (`Ctrl+,`), not a modal sheet. It has three sections:
    Workspaces, Updates and General.
  - **Workspaces** has three columns: the workspace and session tree (drag to nest, or the
    keyboard), the form, and the file as it would be saved, read-only and live. *Open in pane*
    edits the file in the user's editor, and the form reloads when the file changes.
  - **General** edits `config.toml` the same way, through `toml_edit`.
  - **Updates** move to a chip in the command line. A popover there replaces the dialog and
    names the sessions an update would end. A Settings section shows the release summary (a
    new optional `summary` in the manifest), the last check, and the `[updates] check`
    switch.
  - ADR-0015 §4 and the update display of ADR-0010 are marked as superseded.

## Why

The owner's first real workspace (`echo`) lives outside the repositories, and its two children
had to be opened by hand with `menel-cli spawn --parent`. After a restart, `up` recreated only
the parent. Turning sessions that were already open into a workspace meant killing them.

The modal editor sheet hides the terminals and loses its draft when it closes. The update state
was easy to miss in the version mark. The owner wants to configure things visually without
losing direct access to the TOML.

## Files and areas

- `docs/adr/0016-workspace-trees-and-home.md`, `docs/adr/0017-settings-tab.md`,
  `docs/adr/README.md`; status lines of `docs/adr/0010-in-app-updates.md` and
  `docs/adr/0015-workspace-editor.md`.

## How to test

- Review ADR-0016 and ADR-0017 before the implementation starts.

## Notes and follow-ups

- Mock-ups: artifact "MENEL — Propuestas de configuración", row *Combinación recomendada*.
- Not covered yet: an editable TOML panel (it needs a multi-line text widget), a release
  history, and a Stable/Preview channel. These are listed under "Revisit if" in ADR-0017.
- `docs/product/ui.md` changes together with the implementation.
