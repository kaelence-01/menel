# ADR-0015 — Workspace editor: edit and create `menel.toml` from the UI

- **Status:** Accepted (built in v0.2.1); §4 (the sheet) superseded by [ADR-0017](0017-settings-tab.md)
- **Date:** 2026-12-11

## Context

A project in MENEL ([ADR-0012](0012-projects-and-tabs.md)) is either declared in a `menel.toml`
and started with `menel-cli up` or `menel --workspace`, or made by hand with
`menel-cli spawn --group`. The UI cannot make one. The owner found this while using v0.2.0:

- A PowerShell tab and a WSL tab opened from the window both land in the ungrouped **Sessions**
  block, and nothing in the window separates them.
- Writing a `menel.toml` means knowing its keys from `docs/guide/alpha.md`, the shell values
  (`wsl`, `wsl:<Distro>`, `pwsh`…), the path rules for WSL and the name rules
  (`[a-z0-9][a-z0-9._-]{0,31}`). An error only shows when `up` runs.

The owner chose (2026-12-11) to build a view that configures `menel.toml` **before** creating
and moving projects from the sidebar. A declared project is stable: it comes back with `up`
after a restart, keeps its colour, and its tabs keep their names.

Facts that shape the design:

- `menel-workspace` parses the file with `serde` and `toml`, with `deny_unknown_fields`, and
  validates it in `Workspace::load`. Writing the file back with `toml` would drop the user's
  comments and key order.
- The host does not know where a workspace's file lives. A declared session carries `group`
  (the workspace name) and `declared`, but no path.
- The UI is a Windows program. A `menel.toml` inside a WSL distro is reachable at
  `\\wsl.localhost\<Distro>\…`, and `menel-workspace` already converts paths for WSL sessions.

## Decision

### 1. A form, not a text editor

The view is a form over the file's model. A text editor would need a TOML editor widget, and
the user would still meet the same errors. The form has three parts:

- **Project:** name (checked as typed), colour (the five project colours and "Auto", shown as
  swatches), root folder, default shell.
- **Sessions:** a list, with an add button, and up/down buttons for the order. Each row has:
  - the name;
  - the shell: the same choices as the palette's "New session: …" entries, a WSL distro picker
    filled from `wsl.exe -l -q`, and "Other…" for any program;
  - the folder, relative to the root;
  - what runs: the shell, an agent (`claude`, `codex`) or a command;
  - environment variables as key/value rows.
- **Status line:**
  - warnings, such as keys planned for M5 that are kept but ignored;
  - errors, using the same validation as `up`;
  - for each session, whether it is running (from the plan of `menel-workspace::plan`).

Keys the form does not edit (the M5 keys: `worktree`, `budget`, `[[service]]`, `[attention]`,
`[agent_template.*]`) are kept as they are and listed as "kept, not editable here".

### 2. Saving keeps the user's file

- `menel-workspace` gains an editing layer built on `toml_edit`. It is a new direct dependency:
  pure Rust, it works on Windows, Linux and macOS, and it is from the same project as `toml`,
  which the crate already uses. It changes only the keys the user changed, and keeps comments, order and
  formatting.
- Before writing, the result is parsed and validated with `Workspace::load`'s rules, so the form
  can never write a file that `up` rejects.
- The write is atomic: a temporary file, then a rename.
- If the file changed on disk since the form opened (another editor, or git), saving asks
  whether to reload or overwrite. It compares the modification time and the content hash.

### 3. Opening and creating

- **Palette:**
  - "Edit workspace…" opens the workspace of the focused tab when it is declared, or the list
    of known workspaces;
  - "New workspace in folder…" asks for a folder (the palette's folder prompt) and opens an
    empty form whose name is taken from the folder and whose shell is the focused tab's.
- **Sidebar:** the header of a declared project gets an "Edit" entry (a small `⋯` menu, or the
  palette while the block is focused).
- **Known workspaces:** the UI remembers the files it opened or created in `ui-state.toml`,
  most recent first, at most 20. A missing file is dropped from the list on open. The host
  protocol does not change.

### 4. Where the form appears

- The form opens as a **sheet** over the centre area, below the tab bar, the size of the
  layout. The terminals keep running under a SCRIM. It is not a session and has no PTY. `Esc`
  closes it and asks first if there are unsaved changes.
- Keyboard:
  - `Tab` and `Shift+Tab` move between fields;
  - `Enter` on a list row edits it;
  - `Ctrl+S` saves;
  - `Ctrl+Enter` saves and starts.
- Built with the design-system components ([ADR-0009](0009-ui-design-system.md)). New ones
  (text field, select, swatch picker, key/value row) go to `view/ui/` and the catalogue.

### 5. Applying changes

- **Save** writes the file only.
- **Save and start** writes and then runs the same plan as `up`: it spawns the declared sessions
  that are not running. Running sessions are never restarted by the editor. The status line
  shows which running sessions differ from their declaration, and the user restarts them by
  hand, so an agent never ends because a form was saved.
- Renaming the project or a session changes only the file. Running sessions keep their old name
  until they are restarted, and the status line says so.

## Consequences

- A user can group sessions into projects without learning the file format. The project then
  survives restarts and can be started from the window, `menel --workspace` or `menel-cli up`.
- `menel-workspace` gains an editing API and one dependency. Its validation stays the single
  source of truth for the CLI and the UI.
- The UI gains form components (text field, select, swatches, key/value rows), which later
  views can reuse (UI settings, profiles).
- No protocol change, so the update keeps running sessions.

## Alternatives considered

| Option | Why not |
| --- | --- |
| A text editor for the raw TOML | Needs a multi-line editor widget. The user still has to know the keys, and errors appear only after saving. |
| Rewrite the file with `toml` | Loses comments, order and formatting of a file the user owns and may keep in git. |
| Store workspaces in the host instead of `menel.toml` | Projects would stop being files that can be shared, versioned and started from the CLI. |
| Create and move projects from the sidebar first | Owner's choice: declared projects first. Ad-hoc grouping (a `SetGroup` request) stays possible later on top of protocol v4. |
| Restart changed sessions automatically on save | It could end an agent's work in the middle of a task. The user decides. |
| A native file dialog to pick the folder | Needs a new dependency per platform. The palette's folder prompt already exists. |

## Revisit if

- Users ask to edit their UI settings (font, shell, profiles) the same way: reuse the form
  components for `config.toml`.
- Ad-hoc projects from the sidebar ("Move to project…", "New sub-tab") are wanted. That needs
  an ADR for a `SetGroup` request; this one does not cover it.
- Saving a workspace should restart the sessions whose declaration changed, once there is a
  safe way to tell an agent is idle.
