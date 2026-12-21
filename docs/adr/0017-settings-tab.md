# ADR-0017 — A Settings tab for workspaces and updates, with the TOML beside the form and an update chip

- **Status:** Accepted (built in v0.3.0)
- **Date:** 2026-12-14

## Context

Two parts of MENEL are configured from the window, and both have outgrown the surface they live
in:

- **Workspaces.** The editor of [ADR-0015](0015-workspace-editor.md) is a modal sheet over the
  layout. While it is open the terminals cannot be seen or used, a half-finished edit is lost
  when the sheet closes, and the file it writes stays hidden. [ADR-0016](0016-workspace-trees-and-home.md)
  adds trees (`parent`), a home folder with many workspaces, and "Save as workspace…". A sheet
  sized for one file and a flat session list does not fit that.
- **Updates.** [ADR-0010](0010-in-app-updates.md) put the update state in the version mark of the
  sidebar's brand band, and the choice in a dialog over a SCRIM. The mark is small and far from
  the rest of the status, which sits in the command line at the bottom. There is no place to see
  what a release changes, when MENEL last checked, or to turn the check off without editing
  `config.toml`.

The owner wants to configure both visually, and still be able to edit the TOML directly. On
2026-12-14 they compared three designs: a settings sheet (A), a side drawer (B), and a Settings
tab with the TOML live beside the form (C). Their choice was **C for workspaces and settings,
plus B's chip in the command line for updates**. The mock-ups are in the artifact
"MENEL — Propuestas de configuración", row *Combinación recomendada*.

Facts that shape the design:

- The tab bar shows the sessions of the focused project. Every tab today is a session with a
  PTY.
- The command line already holds banners in the middle and the host status on the right
  ([docs/product/ui.md](../product/ui.md), *Window layout*).
- The editor model (`editor.rs`) is pure state with workers in `editor_io.rs`, and it draws
  through `view/editor.rs` with the form components of ADR-0015. None of that depends on being
  inside a sheet.
- `menel_workspace::Document` (based on `toml_edit`) can render the file as it would be saved.
- The UI has no multi-line text widget.
- The update manifest (`menel-update.json`) is read with serde and does not reject unknown
  fields, so an optional field can be added without breaking older clients.

## Decision

### 1. Settings is a tab, not a sheet

- **Opening it.** `Ctrl+,`, the palette entries *Settings*, *Settings: Workspaces* and
  *Settings: Updates*, a click on the version mark, and *Details* in the update popover (§5).
  *Edit workspace…* and a project's `⋯` open *Settings › Workspaces* with that workspace
  selected.
- **Its tab.** Settings is a **view tab**: it has no session and no PTY.
  - Its tab (`⚙ Settings`, with `×`) sits after the session tabs. It stays in the tab bar of
    every project until it is closed, so switching projects does not lose it.
  - When it is focused it fills the layout area. The panes are not drawn, but their sessions
    keep running and their output is kept as usual.
  - Clicking a session tab, or `Ctrl+Tab`, goes back to the terminals. The Settings state stays
    as it was, unsaved draft included.
- **Input and closing.** Keys, paste, clicks and the wheel go to the Settings tab only while it
  is focused, as with any tab. There is no SCRIM and no modal lock. Closing it with unsaved
  changes asks *Discard changes?*, as the sheet does today.
- **Sections.** A segmented control at the top of its left column switches between
  **Workspaces**, **Updates** and **General**. A CYAN dot on *Updates* means a release is
  available.

### 2. Workspaces: tree, form and live TOML

The section has three columns:

- **Left: workspaces and their trees.**
  - Every workspace in the home folder and every known file (ADR-0016 §2), each with its colour
    swatch, its name, and *N running* or *stopped*.
  - The selected workspace unfolds into its session tree. Children are indented with `↳`, and
    each session has a status mark from the host.
  - Below the tree: *+ Add session*, *+ New workspace*, and *Save open tabs as workspace*
    (ADR-0016 §3).
- **Centre: the form.** It edits the selected session, or the workspace itself when its header
  row is selected. It has the fields of ADR-0015 §1, plus **Parent** (a select of the other
  sessions of the file, with *— (root)*). A child that leaves Shell or Folder empty shows
  *Inherit from tyt* as the placeholder.
  - When a running session's declaration changes, a WAITING notice under the form says it
    applies on restart, with a *Restart now* button for that session. The footer keeps *Save*,
    *Save and start* and *Restart changed (N)*. Nothing restarts without a click (ADR-0015 §5).
- **Right: the TOML, live.** The file exactly as *Save* would write it, rendered from the
  `Document` with the draft applied. It follows every keystroke, keeps comments and kept keys,
  and uses simple highlighting (comments, keys, strings, tables).
  - The block of the selected session is marked with a CYAN edge and scrolled into view.
  - A validation error marks its line in FAILED.
  - **The panel is read-only** in this ADR. To edit the text, *Open in pane ↗* opens the file in
    a new session tab running the user's editor (§3).
- **Building the tree by hand.**
  - Each row has a drag handle. Dropping a row **on** another session makes it that session's
    child. Dropping it **between** two rows moves it next to them at their level, and sets
    `parent` to their parent.
  - The drop target uses the drop-preview style of the layouts (ADR-0013).
  - The same change is possible from the keyboard and needs no drag: the *Parent* select, and
    `Alt+→` / `Alt+←` on a selected row to nest it under the session above or move it up a
    level.
- **Saving.** Saving is unchanged: it goes through `toml_edit`, is atomic, and checks
  *changed on disk* (ADR-0015 §2). Cycles and unknown parents are refused while typing, with
  the rules of ADR-0016 §1.

### 3. Direct edits to the file

- **The command.** *Open in pane ↗* spawns a session in the workspace's project. Its default
  shell runs `<editor> <file>`, with the path converted for WSL as `menel-workspace` already
  does. `<editor>` comes from a new `config.toml` key, `[editor] command`. Without it, MENEL
  uses `$EDITOR`, then `nano` in a WSL shell, and `notepad` in a native one.
  *Amended 2026-12-15 (v0.3.1):* the native default is a terminal editor, `edit` (Microsoft Edit)
  on Windows and `nano` elsewhere. `notepad` opened its own window and left the pane empty.
- **Following the file.** While the Settings tab is open, the selected file is checked for
  changes every second: its modification time first, then its content hash. This needs no
  watcher dependency, so it behaves the same on every OS.
  - With no unsaved form edits, the form and the TOML panel reload by themselves.
  - With unsaved edits, the footer shows *echo.toml changed on disk* with **Reload** and
    **Overwrite** (ADR-0015 §2).
- So the user can change any key in their own editor and see the form follow it, and the form
  can never silently overwrite the file.

### 4. General

The UI settings of `config.toml` get the same treatment, with the same components:

- font family and size;
- default shell and profiles;
- `[paste] warn_multiline`;
- `[selection] copy_on_select`;
- `[updates] check`;
- `[editor] command`.

The section has a live, read-only `config.toml` panel and *Open in pane ↗*. Writing goes
through `toml_edit`, so the user's comments survive. `toml_edit` is already a dependency of
`menel-workspace` and joins `menel` as well. Settings that the running window can apply
(copy on select, paste warning, update check) take effect on save. The others say *Applies
after restart*.

### 5. Updates: a chip in the command line and a section in Settings

- **The chip** sits in the command line, left of the host status. It is the only thing that
  talks about updates on its own, and it never opens anything by itself.

  | State | Chip | Popover |
  | --- | --- | --- |
  | Up to date | none | — |
  | Available, sessions kept | CYAN, `v0.2.2 ready` | *Update to v0.2.2*: the summary, *Your N sessions keep running*, **Update** · Later · Details |
  | Available, host restarts | WAITING, `v0.3.0 · restarts` | The sessions that will end (names, then *and N more*), **Update now** · On close · Details |
  | Downloading or installing | `↓ 61%` in CYAN on NEBULA | Progress and size |
  | Installed | DONE, `✓ v0.2.2`, for 10 s after the first start of a new version | *What's new* opens Settings › Updates |
  | Failed | FAILED, `Update failed` | The message, **Retry** · Details |

- **The popover** opens with a click on the chip. It sits on the popup layer, anchored above
  the chip, and replaces the dialog of ADR-0010. `Esc` or a click outside closes it.
- **The version mark** in the brand band goes back to being only the installed version in DIM.
  A click on it opens Settings › Updates. Its arrow, dot and progress move to the chip.
- **On close.** *On close* for a release that restarts the host closes the window first, then
  installs, so no agent is cut off in the middle of a task while the user is watching. A
  release that keeps sessions does not need it.
- **The Updates section** shows:
  - left column: the installed version, *checked N min ago*, **Check now**, and the
    `[updates] check` switch, which writes `config.toml` as in §4;
  - main area: the available release, with its summary, what it does to running sessions (the
    DONE badge *N sessions keep running*, or the WAITING badge *restarts the host*), its size,
    and **Update now**;
  - below: the installed version, a link to *All release notes* (the GitHub Releases page), and
    the inline progress while an update runs.
- **The manifest** gains an optional `summary`: at most five short lines, which the release
  workflow takes from the release card. It uses `#[serde(default)]`, so older clients ignore it
  and newer clients reading an older manifest show *See release notes*.
- **Telling a first start from the others:** `ui-state.toml` keeps `last_version`.

### 6. What stays

- The workspace model, the workers and the validation of ADR-0015 stay as they are. The model
  stops owning the "sheet" and becomes the Workspaces section. The `sheet` component remains
  for future modal dialogs.
- The update flow of ADR-0010 is unchanged: the manifest, checks, the swap with rollback, and
  sessions kept when the protocol matches. Only where it is shown changes.
- No protocol change. The update keeps running sessions.

## Consequences

- Configuration no longer hides the terminals. A draft survives switching to a session and
  back, so the user can check a path in a shell while editing.
- The TOML is visible while editing visually. It shows the format without requiring it, and any
  key can still be changed in the user's own editor without leaving MENEL.
- Updates are announced where the rest of the status lives. Before anything happens, the user
  sees which sessions an update would end.
- The tab bar gains its first tab that is not a session. Tab code that assumes "tab = session"
  (focus, close, `Ctrl+Tab`, layouts) needs a view-tab case.
- `config.toml` becomes editable from the window, through the same `toml_edit` path as the
  workspaces.
- New components for the catalogue: `tree_row` (handle, indent, status), `chip_button`,
  `popover`, `toml_view` (read-only highlighted text with a marked block), `switch`.

## Alternatives considered

| Option | Why not |
| --- | --- |
| Keep the modal sheet (A) | Hides the terminals and loses the draft on close. With trees and many workspaces it runs out of room. |
| A side drawer in the right panel (B) for workspaces | About 400 px wide, too narrow for the tree, the form and the TOML together. The right panel belongs to attention and resources. |
| An editable TOML panel synced both ways | Needs a multi-line text editor widget (selection, undo, IME), and re-parsing half-typed TOML on every key. The user's own editor in a pane does this better today. |
| A file-watcher dependency (`notify`) | A one-second poll of one file while Settings is open is enough, and needs no OS-specific backend. |
| Keep updates in the version mark only | It is easy to miss and far from the other status. It cannot say which sessions would end. |
| A release history fetched from the GitHub API | Rate limits, and a second endpoint beyond the manifest (ADR-0010 avoided the API). The link to the Releases page covers it. |
| A Stable / Preview channel switch | There are no preview builds yet. |

## Revisit if

- A multi-line text widget lands (for example for agent prompts): then the TOML panel can become
  editable, synced with the form.
- Preview builds are published: add the channel switch to the Updates section.
- Users want to cancel a download, or defer an update that keeps sessions: the chip's popover
  has room for both.
- More settings pages appear (keys, themes): they join the segmented control, or it becomes a
  list.
