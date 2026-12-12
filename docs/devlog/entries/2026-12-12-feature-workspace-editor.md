---
date: 2026-12-12
branch: feature/workspace-editor
type: feat
author: Marcos Ramos
agents: claude (orchestrator)
pr: pending
version: unreleased
---

# Workspace editor in the window (ADR-0015)

## What changes

- A `menel.toml` can be created and edited from the window, without touching the file:
  - *Edit workspace…* in the palette opens the focused tab's workspace, or lists the known
    workspaces plus *Open workspace in folder…*;
  - *New workspace in folder…* opens the folder's `menel.toml`, or starts a new one named after
    the folder with the focused tab's shell;
  - a `⋯` button on the header of a declared project in the sidebar opens its workspace.
- The editor is a modal sheet over the layout area; the terminals keep running under it and get
  no input. It edits the project (name, colour, root, default shell) and its sessions (name,
  shell with the WSL distros, folder, shell/agent/command, environment), checks the file as you
  type and marks the field of the first error.
- `Ctrl+S` saves, keeping comments, order and the M5 keys; the write is atomic and a file changed
  on disk offers Reload or Overwrite. `Ctrl+Enter` (*Save and start*) also spawns the declared
  sessions that are not running, like `--workspace`, and never restarts running ones; the footer
  says how many running sessions keep their old settings.
- MENEL remembers the workspaces it opened (`--workspace` included) in `ui-state.toml`, at most
  20, and forgets the files that are gone, with a banner.
- `menel-workspace` gains an editing layer (`Document`, `Draft`, `DraftSession`, `Run`, `Saved`,
  `suggest_name`) on `toml_edit` that changes only what changed and validates with the parser.
- New form components in `view/ui` (`text_field`, `field_label`, `field_hint`, `field_error`,
  `select`, `swatches`, `key_value_row`, `sheet`), a "Form" card in the catalogue and the tokens
  `FIELD_H`, `SWATCH` and `FORM_LINE_H`.
- `menel_proc::wsl_distros()` lists the installed distros (`wsl.exe -l -q`, UTF-16LE output).
- Gallery scenes `window-workspace.png` and `window-workspace-error.png`.

## Why

Grouping sessions into a project that survives restarts required writing `menel.toml` by hand.
The editor makes it a form in the window while the file stays the single source of truth for
the UI, `menel --workspace` and `menel-cli up`.

## Files and areas

- `crates/menel-workspace/src/{edit.rs, edit_tests.rs, lib.rs}`, `Cargo.toml` (`toml_edit`).
- `crates/menel-proc/src/{lib.rs, platform.rs}`.
- `crates/menel/src/{editor.rs, editor_io.rs, editor_tests.rs, app.rs, palette.rs, config.rs,
  state.rs, workspace.rs, gallery.rs, main.rs}`.
- `crates/menel/src/view/{editor.rs, mod.rs, sidebar.rs, vm.rs, theme.rs, ui/}`.
- `docs/product/ui.md`, `docs/guide/alpha.md`.

## How to test

- `make ci`.
- `menel --gallery <dir>`: check `window-workspace.png`, `window-workspace-error.png` and the
  Form card of `catalogue.png`.
- In a real window (Windows):
  - `menel --workspace <dir>`, then the `⋯` of the project: the form opens with the file's values
    and the WSL distros in the shell selects;
  - change a session's command, `Ctrl+S`: the file keeps its comments; edit the file on disk and
    save again: Reload / Overwrite appear;
  - add a session, `Ctrl+Enter`: only the new session starts and the sheet closes;
  - *New workspace in folder…* on a folder without `menel.toml`, then save;
  - `Esc` with unsaved changes asks first; clicks and keys never reach the terminals.

## Notes and follow-ups

- The file work (open, save, reload, known list, WSL distros) runs on worker threads and comes
  back as events; an answer for a sheet that was closed in the meantime is dropped.
- `wsl_distros()` is only tested on its decoding; the call itself still needs a run on Windows.
- Renaming the project or a session and then *Save and start* spawns sessions under the new
  names next to the running ones with the old names (the same plan as `menel-cli up`).
- Four tests written before the app wiring had never run and were wrong (the palette count, the
  popup layer in the sheet's view tests, a shell select step count, the spacing of a TOML line);
  they were fixed to match the code and the spec.
