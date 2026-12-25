# ADR-0012 — Projects and tabs: `group` and `parent` in the protocol (v3)

- **Status:** Accepted (built in v0.2.0)
- **Date:** 2026-12-10

## Context

MENEL groups sessions only by a naming convention: `menel-cli up` names a declared session
`<workspace>/<session>` (`menel-workspace`), the UI splits the name at the first `/`
(`split_name` in `crates/menel/src/state.rs`) and `Rename` is refused for any name holding a `/`.
That was enough for M4, but it falls short of the agent-native workflow in
[vision.md](../product/vision.md):

- A session opened from the UI or `menel-cli spawn` cannot join a project. It always lands in
  the ungrouped block, even when it runs in the same folder as a workspace.
- Sessions have no relationship. An orchestrator agent that starts sub-agents with
  `menel-cli spawn` gets flat, unrelated sessions, and the user cannot tell which agent started
  which.
- The owner validated the target UI in the *MENEL Feature Demo* artifact: each project is a
  collapsible block in the sidebar with its tabs, and sub-agents hang below the tab that started
  them. Each project has a colour that repeats on its pane headers.

This is phase 1 of the plan for projects, tabs, split layouts (phase 2) and Git (phase 3). Each
phase gets its own ADR.

The protocol is postcard, which is not self-describing: adding a field to `SessionSpec` or
`SessionInfo` changes their wire encoding and needs a new `PROTOCOL_VERSION`. Under
[ADR-0010](0010-in-app-updates.md), an update across protocol versions stops the host, and the
running sessions end; the update dialog says so before anything happens.

## Decision

### 1. Protocol version 3

`PROTOCOL_VERSION` becomes 3. `SessionSpec` and `SessionInfo` gain the same four fields:

| Field | Type | Meaning |
| --- | --- | --- |
| `group` | `Option<String>` | Project the session belongs to; `None` is ungrouped |
| `parent` | `Option<SessionId>` | Session that started this one (an orchestrator); `None` for a top-level tab |
| `declared` | `bool` | Started by `menel-cli up` from a `menel.toml` |
| `color` | `Option<ProjectColor>` | Project colour override; `None` lets the UI pick one |

`ProjectColor` is a new enum in `menel-ipc` naming the entries of the project palette (§5). New
variants are appended. No other message changes. `HostMsg::SessionCreated` and `Sessions`
already carry `SessionInfo`. The owner accepted ending the running sessions once, on the update
to v3 (2026-12-10).

### 2. Names

- `name` is now only the tab's name. The group lives in `group`, never inside the name.
- A group name follows the session-name rules (`check_session_name`: 1–64 characters once
  trimmed, no control characters, no `/`) and is checked on `Spawn`. `/` stays forbidden in both
  so names stay unambiguous in logs and CLI output.
- `Rename` is refused for declared sessions (their name comes from `menel.toml`) and for a name
  another session **of the same group** already has. It no longer looks for a `/`.
- `Spawn` still does not enforce unique names. That is unchanged from today.

### 3. Parent

- `parent` must name a session the host still knows (in any state, not forgotten). Otherwise
  `Spawn` fails with `UnknownSession`.
- A child always belongs to its parent's group. `group: None` in the spec inherits it. A
  different explicit group is a `BadRequest`.
- `parent` is fixed at spawn: no message changes it, so cycles cannot happen.
- Killing a parent does not touch its children. When a parent is forgotten (`Forget`), the host
  clears `parent` on its children, and clients do the same when they receive `SessionRemoved`. No
  new message is needed.
- The protocol does not limit depth. The sidebar indents up to three levels and shows anything
  deeper at the third level.

### 4. Host state migration

`state.json` keeps JSON with `#[serde(default)]` on the new fields, so a v2 file still loads.
On load, a session with `group: None` whose name holds a `/` is migrated: the part before the
first `/` becomes `group`, the rest becomes `name`, and `declared` becomes `true`. Those
sessions are `Lost` after the restart anyway. The migration keeps their history in the right
project.

### 5. Project colours

- The palette is added to the design system ([ADR-0009](0009-ui-design-system.md)) as tokens in
  `view/theme.rs`. Its five entries are `ProjectColor` variants:

  | Variant | Hex | Hue | Nearest reserved colour |
  | --- | --- | --- | --- |
  | `Periwinkle` | `#8A9CF0` | 229° | CYAN, 41° |
  | `Lilac` | `#A99BD6` | 254° | CYAN, 65° |
  | `Violet` | `#C08AE8` | 274° | FAILED, 83° |
  | `Orchid` | `#E58AC8` | 319° | FAILED, 39° |
  | `Lime` | `#A9C46A` | 78° | WAITING, 38° |

  Amended 2026-12-24 with the neutral grey palette of [ADR-0019](0019-quiet-surfaces.md): `Lime` is
  `#B4C266` (69°, WAITING at 31° and DONE at 32°) and the least distance below is 30°. The others
  keep their hue and get lighter: `#A2B0F3`, `#B7ABDD`, `#CDA2ED` and `#E899CF`.

- Rule, checked by a test: each entry is at least 35° of hue away from CYAN (focus and actions)
  and from every status colour, and has a contrast of at least 4.5:1 on OBSIDIAN. A project
  colour never replaces a status colour or shape: status dots and chips keep theirs.
- Choice: if any session in the group carries `color`, the oldest one's value wins. Otherwise
  the colour is a stable hash of the group name (FNV-1a modulo the palette size), so a project
  keeps its colour across restarts and machines. Ungrouped sessions have no project colour.
- `menel.toml` gains an optional `color = "<variant>"` under `[workspace]`; `menel-cli up` copies
  it into every declared session's spec. An unknown name is a `WorkspaceError::Invalid`.
- The colour appears on the project block's edge and monogram in the sidebar and on the pane
  header (monogram and a top edge). Focus stays CYAN.

### 6. UI (sidebar and "new tab here")

UI terms: **Project › tabs › sub-agents**. Code and protocol say `group` and `parent`.

- The sidebar becomes a tree. Each project is a block with a chevron, a two-letter monogram,
  the name, its tab count, a status summary (`2 working · 1 waiting`) and a `+` button. Its tabs
  are rows, with children indented under their parent. A collapsed block keeps one status dot
  per tab. Ungrouped sessions form a last block, without a colour.
- Collapsed blocks are UI state only, kept in memory for now. The host knows nothing about them.
- **New tab here** (the `+` on a block, a shortcut and a command palette entry) spawns the default
  shell in the focused tab's group, with its `kind` and its current `cwd` (`SessionInfo::cwd`,
  else the spawn's). It is a sibling: `parent: None`. The shortcut is chosen for Latin American
  keyboards as well (no AltGr) and recorded in `docs/product/ui.md`.
- The pane header uses `group › name` from the fields, no longer from `split_name`.
- Not in this phase: the per-project tab bar and layouts (phase 2) and the branch line on the
  project block (phase 3).

### 7. CLI

- `menel-cli spawn` gains `--group G` and `--parent ID`. With `--parent`, the CLI asks the host
  for the parent's `SessionInfo` (`List`) and uses its `kind` and current `cwd` unless `--wsl` or
  `--cwd` is given. An orchestrator only has to run:

  ```sh
  menel-cli spawn --parent "$MENEL_SESSION_ID" --name sub-api -- opencode
  ```

  From WSL, `MENEL_SESSION_ID` must be passed explicitly to `menel-cli.exe`, as for `notify`
  ([calibration.md](../guide/calibration.md)). The child then also runs in WSL, in the parent's
  folder.
- `menel-cli ls` shows the group and the parent. `--json` adds `group`, `parent`, `declared`
  and `color`.
- `menel-cli up` spawns with `group = <workspace>`, `declared = true` and `color` from the file,
  and its plan matches running sessions on `(group, name, declared)` instead of the full name.
  `menel-cli down` selects the sessions to stop the same way.

## Consequences

- On the update to v3 the running host stops and its sessions end, once. The release manifest
  says `"protocol": 3` and the dialog explains it (ADR-0010).
- The `<workspace>/<session>` convention disappears: `split_name`, the `/` check in `Rename` and
  the module docs of `menel-workspace` change with it.
- Orchestrator agents can open sub-agent tabs that the sidebar shows under them, with one
  command and no new integration.
- A project is still only a name shared by sessions: it exists while one of its sessions
  exists. A project with no tabs disappears from the sidebar.
- Five colours repeat once there are more than five projects. Ties are acceptable: the colour
  helps, the name and monogram identify.

## Alternatives considered

| Option | Why not |
| --- | --- |
| Stay on v2: keep the group in the name, carry `parent` in appended variants (`SetParent`, `SessionParent`) and `state.json` | No session ends on the update, but the model splits in two (half name, half side messages), and a new UI talking to an older host gets errors for the new variants. Rejected by the owner. |
| A host-side group entity with its own messages (`CreateGroup`, `GroupInfo`) | More protocol for data that is only a name and a colour today. It may come with phase 2 or 3 if projects need a root folder or a layout of their own. |
| Free hex colours in `menel.toml` | Breaks the design system: any colour could collide with CYAN or a status colour. |
| A child takes `parent` and anything else as given, with no group rule | A sub-agent could land in another project and the tree would cross blocks. |

## Revisit if

- Projects need state of their own (root folder, Git repository, saved layout): introduce a
  group entity, likely with the phase 2 or phase 3 ADR.
- More than five projects at once turns out to be common: extend the palette under the same
  rule.
- The host learns to hand its sessions to a new host process (ADR-0010): protocol bumps would
  stop ending sessions.
