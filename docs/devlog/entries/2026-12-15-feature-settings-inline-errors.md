---
date: 2026-12-15
branch: feature/settings-inline-errors
type: feat
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Settings errors under their field, sentence-case titles

## What changes

- The workspace form in Settings writes a validation error in plain words under the field it is
  about, in red, and that row grows to make room. A name that breaks the rule gets a valid one
  to try: typing `Menel` says *Lowercase letters, digits and . _ - only. Try "menel".* Other
  messages: *Another session already has this name.*, *A session can't be its own parent.*,
  *Pick a shell or type a program.*, *"RUST_LOG" is set twice.* (beside *Environment*).
- The footer no longer repeats the file's wording (`workspace.name … must match [a-z0-9]…`). It
  says *Fix the field in red to save.*, or *Session "x" needs a fix before saving.* when the
  field is on another row. Errors the form cannot place keep the file's message.
- The TOML column says *last valid version* (WAITING mark) instead of *live* while the draft does
  not render, so a preview that still reads `name = "m"` no longer looks current.
- Section headings, form group titles and switcher headings are in sentence case (*Projects*,
  *Session*, *Local*). SECTION is 12 px Medium without tracking; a new PROMPT role keeps the
  palette's prompt in tracked capitals.
- `menel-workspace` exports `valid_name` and `slug` (the folder-name cleanup `suggest_name`
  already did).

## Why

Phase 2 of the quiet surfaces redesign (ADR-0019). The owner found the regex in the footer hard
to act on and far from the field, and the preview kept showing an old name while the field said
another. Capitals everywhere read as shouting next to the quieter surfaces.

## Files and areas

- `crates/menel/src/editor.rs`: `Problem` in `Marks`, plain messages (`name_help`,
  `session_problem`, `form_error`), footer text, `toml_stale`.
- `crates/menel/src/view/editor.rs`: messages under fields, `Grid` row growth, environment note.
- `crates/menel/src/view/{vm,settings,theme,switcher,palette}.rs`, `view/ui/mod.rs`.
- `crates/menel-workspace/src/{lib,edit}.rs`: `valid_name`, `slug`.
- `crates/menel/src/gallery.rs`: the workspace error scene shows the inline message.
- `docs/adr/0019-quiet-surfaces.md` (decisions 7 and 8), `docs/product/ui.md`.

## How to test

- `make ci`.
- `menel --gallery <dir>`: `window-workspace-error.png` shows the message under *Name* and the
  footer pointer; headings read *Projects*, *Workspaces*, *Attention*.
- In the app: Settings › Workspaces, type `Menel` as the project name; give two sessions the
  same name and switch to the workspace row; add a variable twice.

## Notes and follow-ups

- The custom title bar with the tabs in it is still pending and needs its own ADR: the vendored
  winit has no hook for the Windows 11 snap layouts (`WM_NCHITTEST`).
