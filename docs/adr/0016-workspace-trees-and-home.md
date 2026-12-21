# ADR-0016 — Workspace trees, a home for workspaces, and saving open sessions as a workspace

- **Status:** Accepted (built in v0.2.2)
- **Date:** 2026-12-14

## Context

The owner set up the first real workspace on v0.2.1:

- The `menel.toml` lives outside the repositories, in a personal folder,
  `C:\Users\…\menel-workspaces\echo\menel.toml`. Its `root` is the WSL folder that holds two
  repositories.
- The project is a tree. A parent session `tyt` runs in `~/tyt`. Two children run in the
  repositories, `api-financiero` and `worker-claudia`, marked `↳` in the sidebar.

It works, but three things are done by hand:

1. **Children cannot be declared.** `[[session]]` has no `parent`. The children were opened
   with `menel-cli spawn --parent <id>`, and `up` recreates only the parent after a host
   restart.
2. **Workspaces have no home.** The design of [ADR-0015](0015-workspace-editor.md) assumes one
   `menel.toml` per project folder. Putting it in a repository means committing it or ignoring
   it. The owner wants workspaces that belong to the user, not to the repositories.
3. **A setup made by hand cannot be kept.** To turn the four sessions that were already open
   into a workspace, the owner had to write the file, kill the sessions, and start them again.

This ADR covers the file format, the CLI and the host. The settings surface that edits
workspaces and updates in the window is chosen separately: the owner is comparing proposals,
and ADR-0017 will record the choice.

## Decision

### 1. `parent` in `[[session]]`

```toml
[[session]]
name = "tyt"

[[session]]
name   = "api-financiero"
parent = "tyt"
cwd    = "api-integracion-echo-financiero"
```

- `parent` names another session of the same file. Order in the file does not matter. Unknown
  names and cycles are errors that `load` reports, like every other rule. Any depth is allowed,
  as the sidebar already nests sub-agents.
- A child **without** `shell` takes its parent's shell (resolved), not `[defaults]`. Without
  `cwd` it takes its parent's folder. This is what `menel-cli spawn --parent` does today, so a
  child declared in the file behaves like one opened by hand.
- **Spawning order.** `plan` returns the sessions parents first. `menel-cli up`, `menel
  --workspace` and the editor's "Save and start" spawn a child only after its parent's id is
  known. That id is either the running declared parent, or the one `SessionCreated` returns,
  which the spawners already wait for.
  - If the parent fails to start, its children are not started and are reported as
    `skipped: parent failed`.
  - A running child whose parent was restarted keeps its old parent id. Nothing is moved.
- `menel-cli status` shows the tree (children indented with `↳`).

### 2. A home for workspaces

- **Home folder:** `<config dir>/workspaces/`, next to `config.toml` and `ui-state.toml`, for
  example `%APPDATA%\menel\workspaces\` on Windows.
- **File names:** a workspace there is `<name>.toml`. Any file name is valid; `find` already
  accepts a file path.
- **Lookup by name:** `menel-cli up|down|status NAME` looks for `NAME` as a path first. If no
  such path exists and `NAME` is a valid workspace name, it uses `<home>/NAME.toml`. So
  `menel-cli up echo` works from any folder.
- **The editor:**
  - It lists every file in the home folder, plus the known files outside it (`ui-state.toml`,
    ADR-0015).
  - "New workspace…" asks only for a name and creates `<home>/<name>.toml`. "New workspace in
    folder…" stays for files that belong in a repository.
- **Absolute paths:** `root` and `cwd` already accept them. The editor shows them as they are
  written, and its folder fields stop assuming a path relative to the root.

### 3. Save open sessions as a workspace, and adopt them

- **Starting point.** "Save as workspace…" starts from a project block, or from the ungrouped
  **Sessions** block with the tabs the user selects. It fills the editor from the running
  sessions:
  - names (made valid);
  - shell: `wsl:<Distro>` for WSL, `pwsh`, `powershell` or `cmd` for native, the program
    otherwise;
  - absolute folders: the reported `cwd`, else the spawn folder;
  - `agent` when the session's own program is a known agent;
  - `parent` from the parent ids.
- **What cannot be recovered.** Environment variables are not known to the UI and are left
  empty. The form says so.
- **Adopting instead of restarting.** Saving would leave the open sessions outside the new
  project, so `up` would start duplicates. A new client request, appended under protocol v4
  behind the feature `"adopt"`, avoids that:
  - The request is `ClientMsg::Adopt { session, group, name, parent }`. It marks a running
    session as `declared` in `group`, with that name and parent.
  - The host checks the same rules as `Spawn` (names, unique name in the group, parent in the
    same group, no cycle). It broadcasts the updated `SessionInfo`, and `plan` then sees the
    sessions as running.
  - Nothing restarts and no output is lost.
  - Without the feature (an older host), the form offers to restart the sessions instead.
- **Moving one tab by hand.** The same request lets a single tab join a declared project
  without restarting it ("Add to workspace…"). That covers the ad-hoc grouping that the
  ADR-0015 follow-up left open, but only towards declared projects.

## Consequences

- A workspace file describes the whole tree, and `up` rebuilds it after any restart.
- Workspaces can live with the user. `menel-cli up echo` and the editor find them by name,
  and repositories stay untouched.
- A setup arranged by hand becomes a workspace in one step, without losing running agents.
- Protocol v4 gains its first feature-gated request after Git (`"adopt"`). There is no version
  bump and no session ends on the update.
- `menel-workspace` validation grows: parent names, cycles, and inheritance of shell and
  folder.

## Alternatives considered

| Option | Why not |
| --- | --- |
| Keep children out of the file, opened by agents only | The owner's tree is a fixed layout, not agents spawning helpers. Rebuilding it by hand after every restart is the problem. |
| `parent` by position (nested `[[session.child]]` tables) | Deeper TOML nesting is harder to read and to edit in a form. A name reference is flat and matches `--parent`. |
| One folder per workspace in the home (`<home>/<name>/menel.toml`) | Extra folders for no gain. A single file per workspace is easier to list, copy and back up. |
| Restart the sessions after "Save as workspace" | Ends running agents and their conversations. Adoption keeps them. |
| A general `SetGroup` request for any project | Ad-hoc projects that exist in no file would come back as plain tabs after a restart. Adopting into a declared workspace keeps one source of truth. |

## Revisit if

- Users want children to inherit environment variables as well.
- Teams want a shared home (a folder synced between machines): the home path could become a
  setting.
- A non-declared project should become possible: that would be the general `SetGroup` left out
  here.
