---
date: 2026-12-14
branch: feature/settings-tab
type: feat
author: Marcos Ramos
agents: claude, sonnet (T5, T6, T7, T8, T9), opencode deepseek-v4.1-flash-free (T9 finish, T10)
pr: pending
version: unreleased
---

# A Settings tab with live TOML, and updates as a chip

## What changes

- **Settings tab** (T7).
  - `Ctrl+,` and the palette entries *Settings*, *Settings: Workspaces*, *Settings: Updates*
    and *Settings: General* open a `⚙ Settings` view tab after the session tabs, in every
    project's tab bar.
  - It has no PTY. While focused it replaces the panes: sessions keep running and PTYs are
    never resized.
  - A session tab, a sidebar row or `Ctrl+Tab` returns to the terminals and keeps the draft.
    `×` closes the tab and asks *Discard changes?* when the draft is dirty.
  - A segmented control switches between Workspaces, Updates and General.
- **Workspaces section** (T7, T9). It replaces the modal editor sheet, and every route that
  opened the sheet now opens it: *Edit workspace…*, `⋯`, *New workspace…*, *Save as
  workspace…*, *Add to workspace…*.
  - It has three columns:
    - the tree of workspaces (home folder first) with running counts and the open one's
      sessions;
    - the form;
    - a live, highlighted, read-only TOML of the draft, with the selected session's block
      marked.
  - Narrow windows hide the TOML column and show a *Form | TOML* switch instead.
  - **Tree editing**:
    - dragging a row's handle drops *into*, *before* or *after* another row, and drops that
      would make a cycle are refused;
    - `Alt+→` nests the selected session, and `Alt+←` moves it up one level.
  - **Restarts**: when a running session's declaration changed, the form offers **Restart now**
    and the footer **Restart changed (N)**. Nothing restarts without a click.
  - **Open in pane ↗** opens the file in a new session running `[editor] command`, else
    `$EDITOR`, else `nano` (WSL) or `notepad` (native). The path is converted for WSL.
  - **Following the file**: while Settings is open, the workspace file and `config.toml` are
    checked every second. A changed file with no unsaved edits is reloaded. With unsaved edits
    the footer offers **Reload** or **Overwrite**.
- **General section** (T5, T9). It covers font family and size, default shell, editor command,
  the paste warning, copy on select and update checks, next to a live `config.toml` panel.
  `ConfigDoc` (built on `toml_edit`) writes only changed keys and keeps comments and unknown
  tables. Settings the app cannot apply live are marked *Applies after restart*.
- **Updates** (T5, T8).
  - The modal dialog is gone. A chip in the command line shows the state: `vX ready`,
    `vX · restarts`, `↓ N%`, `✓ vX` for 10 s after the first start of a new version, or
    `Update failed`. It never opens anything by itself.
  - Its popover shows the release summary, which sessions keep running or end, and Update,
    Later, Details, *On close* (installs when the window closes) or Retry.
  - The version mark shows only the installed version and opens Settings › Updates.
  - Settings › Updates shows the version, the last check, Check now, the `[updates] check`
    switch, the available release and a link to all release notes.
  - `last_version` in `ui-state.toml` drives the Installed chip.
  - The update manifest gains `summary`. The release workflow fills it with up to five titles
    taken from the release card.
- **Components** (T6): `tree_row` (handle, indent, drop states), `chip_button` (five kinds),
  `popover`, `switch`, `select` with an error state, and `toml_view` with `highlight_toml`, plus
  theme tokens for them. The catalogue has three columns.

## Why

ADR-0017. The workspace editor was a modal sheet that hid the terminals. Owners could not see
the TOML they were writing, and nesting sessions meant picking a parent in a select. The update
dialog interrupted work, and the version mark carried too much state.

## Files and areas

- `crates/menel/src/{settings.rs,general.rs,config_edit.rs,open_pane.rs,follow.rs,restart.rs}` (new)
- `crates/menel/src/view/{settings.rs,general.rs,ui/toml.rs}` (new)
- `crates/menel/src/{app.rs,config.rs,editor.rs,editor_io.rs,editor_tests.rs,gallery.rs,keys.rs,main.rs,palette.rs,state.rs,update.rs}`
- `crates/menel/src/view/{editor.rs,mod.rs,vm.rs,theme.rs,tabbar.rs,update.rs,right.rs,sidebar.rs,tests.rs,ui/mod.rs,ui/catalogue.rs,ui/tests.rs}`
- `crates/menel/Cargo.toml` (`toml_edit`), `Cargo.lock`
- `crates/menel-update/src/manifest.rs`, `crates/menel-cli/src/update.rs`
- `.github/workflows/release.yml`
- `docs/product/ui.md`, `docs/guide/alpha.md`

## How to test

- `make ci`.
- `cargo run -p menel -- --gallery <dir>` renders the new scenes:
  - `window-settings`, `window-settings-narrow`, `window-settings-drag`;
  - `window-settings-general`, `window-settings-updates`;
  - `window-update-available`, `-restarts`, `-downloading`, `-failed`.
- By hand:
  - `Ctrl+,` opens Settings. Switching to a session tab and back keeps the draft.
  - *Save as workspace…* lands in Settings › Workspaces.
  - Dragging `worker-claudia` onto `tyt` sets `parent = "tyt"` in the TOML panel.
  - *Open in pane ↗* opens the file in `nano`. Saving there reloads the form.

## Notes and follow-ups

- Models and passes:
  - T5–T8: Claude Sonnet (medium effort), one pass each.
  - T7: its run was cut by an API error and was resumed.
  - T9: Sonnet wrote most of it, then was stopped at the owner's request to move work to
    opencode. `deepseek-v4.1-flash-free` finished it, adding a restart test and formatting the
    crate.
  - T10 (docs and `make ci`): `deepseek-v4.1-flash-free`.
- TL fixes:
  - the release workflow's `summary` extraction, made pipefail-safe;
  - reverted doc comments that the stopped T9 run had deleted from
    `crates/menel-host/src/registry.rs`, which was out of its scope.
- Limits:
  - the clicks, the popover keys and the *On close* flow in `app.rs` have no app-level tests,
    because `App` needs an event loop; the logic is tested on the models;
  - *On close* is not stored on disk;
  - quoting inside `[editor] command` is not supported;
  - the General section's left column holds only the section switch.
- CI on macOS still has the flaky `dropped_slow_client_is_cut_without_any_further_request` and
  no `timeout-minutes` in `setup.yml`. A `chore/ci-timeouts` branch is proposed.
