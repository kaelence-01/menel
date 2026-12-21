# ADR-0014 — Git in the pane header: host-run git, a branch switcher, and an extensible protocol (v4)

- **Status:** Accepted (built in v0.2.0); where the code differs from this ADR is recorded in [its devlog entry](../devlog/entries/2026-12-11-feature-git.md)
- **Date:** 2026-12-11

## Context

Phase 3 of the plan for projects, tabs, layouts and Git ([ADR-0012](0012-projects-and-tabs.md),
[ADR-0013](0013-project-layouts.md)). Agents work on branches and worktrees. Today the user finds
out which branch a pane is on by typing `git status` into it, and switches branch by typing into
the same terminal an agent may be using. The owner validated a Git chip in the pane header, with
a branch and worktree switcher, in the *MENEL Feature Demo* artifact.

Three constraints shape the design:

1. **The UI must ask the host for something new.** Until now, new protocol variants were only
   sent by the host (`Bell`, `SessionCwd`). Git needs client requests. The host decodes every
   frame strictly: an unknown `ClientMsg` variant fails `read_frame` and the host drops the
   connection. Under [ADR-0010](0010-in-app-updates.md), an update that keeps the protocol
   number keeps the old host running, so a new UI would send it requests that end the
   connection.
2. **Most of the owner's sessions run in WSL.** Their folders are paths in the distro and `git`
   is the distro's own. `menel-guest` only runs PTY sessions today (ADR-0002).
3. **Git must never fight an agent.** It cannot be typed into a session's terminal. Background
   status calls must not take the index lock an agent's own `git` needs.

The owner decided (2026-12-11):

- bump the protocol once, to v4, and make it tolerant and self-describing so later features need
  no bump;
- support native and WSL sessions in this phase;
- refuse a branch switch over uncommitted changes, explain why, and offer the branch as a
  worktree tab instead. MENEL never stashes.

## Decision

### 1. Protocol v4: tolerant decoding and capabilities

- `PROTOCOL_VERSION` becomes 4. `HostMsg::Hello` gains `features: Vec<String>`, the optional
  abilities of this host. The first one is `"git"`. A client sends a request that belongs to a
  feature only when the host listed it.
- **Unknown messages are skipped, not fatal.** `read_frame` already reads a whole length-prefixed
  frame before decoding it, so a payload that fails to decode can be skipped safely. The codec
  returns a distinct "unknown message" result for that case. The host answers an unknown client
  request with `Error { code: BadRequest, message: "unknown request" }` and keeps the
  connection. Clients (`menel-client`) and the guest skip unknown frames the same way. An I/O
  error or an oversize frame still ends the connection.
- From v4 on, a new request or event is appended at the end of its enum, behind a feature name
  when clients must know whether the host has it. That needs no version bump. `PROTOCOL_VERSION`
  changes only when an existing message changes shape.
- The update to v4 stops the host and ends running sessions once. The update dialog says so
  (ADR-0010).

### 2. Where git runs

- **Native sessions:** the host runs `git` itself, with `std::process::Command`, an argument
  vector and no shell, and with `menel_proc::hide_console_window`.
- **WSL sessions:** the host asks the session's guest with a new guest request,
  `Exec { id, argv, cwd, timeout_ms, max_output }`. The guest answers with
  `ExecDone { id, code, stdout, stderr, timed_out }`. The guest runs only `git` (any other
  `argv[0]` is refused), in the given folder, with no PTY.
- Every call sets `GIT_OPTIONAL_LOCKS=0` (status does not take the index lock),
  `GIT_TERMINAL_PROMPT=0` (never waits for credentials) and `LC_ALL=C` (stable output for
  parsing). The timeout is 5 s for status and branch listings and 30 s for a switch or
  `worktree add`. Output is capped at 1 MiB.
- Git work runs off the host's core loop, on a worker as `Spawn` does today, with at most one
  call in flight per session. Requests that arrive meanwhile are coalesced into one.
- The parsing of `git status --porcelain=v2 --branch -z`, `git for-each-ref` and
  `git worktree list --porcelain` is pure code in `menel-host`, unit-tested on recorded outputs.
  No new dependency.

### 3. Requests and answers (feature `"git"`)

Appended to `ClientMsg` and `HostMsg`:

| Client asks | Host answers | Git commands |
| --- | --- | --- |
| `GitStatus { session }` | `GitStatus { session, info: Option<GitInfo> }` | `status --porcelain=v2 --branch -z` in the session's current folder |
| `GitBranches { session }` | `GitBranches { session, local, remote, worktrees }` | `for-each-ref refs/heads refs/remotes`, `worktree list --porcelain` |
| `GitSwitch { session, branch }` | `GitDone { session, result }`, then a fresh `GitStatus` | `status` (re-check), then `switch <branch>` (a remote branch: `switch --track <remote>/<branch>`) |
| `GitWorktree { session, branch }` | `GitDone { session, result }` with the worktree path | `worktree add <path> <branch>` |

- `GitInfo` holds `root` (the repository folder), `branch` (`None` when detached), `head` (short
  hash), `upstream`, `ahead`, `behind`, `changed` (the number of changed or untracked files) and
  `linked` (a linked worktree). `None` means the folder is not in a repository, or the session
  has not reported its folder yet (`SessionInfo::cwd`).
- `GitDone.result` is `Ok(message)` or `Err { kind, message }`. `kind` is one of
  `Uncommitted`, `CheckedOutElsewhere { path }`, `NotFound`, `Timeout` and `Failed`, so the UI
  can offer the right next step.
- **Switch rules (owner decision):** the host re-checks the status right before switching. If
  there are uncommitted changes, it answers `Uncommitted` and does not switch. If the branch is
  checked out in another worktree, it answers `CheckedOutElsewhere` with that path. Branch names
  are passed as their own argument and checked with `git check-ref-format --branch`. A name that
  starts with `-` is refused.
- **Worktree path:** `<repo parent>/<repo name>.worktrees/<branch>`, with `/` in the branch
  replaced by `-`. It sits next to the repository, never inside it, so `git status` stays clean.
  If the branch already has a worktree, its path is returned without creating anything.

### 4. When the status refreshes

There are no file watchers; watching a repository is costly and different on every platform.
The UI asks for `GitStatus`:

- when a pane becomes visible;
- when its session reports a new folder (`SessionCwd`);
- after a switch or a worktree;
- every 5 s for the visible panes while the window has focus.

The host answers from a cache younger than 1 s instead of running git again.

### 5. UI

- **Chip** in the pane header, after the folder: `⎇ branch`, then `●N` (changed files, WAITING),
  `↑A` and `↓B` (SILVER). It shows the short hash when detached. There is no chip outside a
  repository, and none until the first answer arrives. It drops before the folder in a narrow
  pane.
- **Switcher**, opened by clicking the chip:
  - a popup with a search field and three sections: Local, Remote and Worktrees;
  - `Enter` switches to the selected branch, and `Ctrl+Enter` (or the row's "Open as tab"
    button) opens it as a worktree tab;
  - a branch that already has a worktree opens a tab there.
- **Errors** appear inside the switcher, in FAILED on VOID as in the demo:
  - `Uncommitted` explains that the folder has N uncommitted changes and offers "Open as
    worktree tab";
  - `CheckedOutElsewhere` offers "Open that worktree".
- **Agents.** Before a switch, if a session whose folder is inside the same repository root has
  an agent that is Working or Waiting, a confirmation dialog names the agent and the session:
  "claude is working in this folder. Switching branches changes the files under it."
- **Worktree tabs** open as "New tab here" (ADR-0012), in the same project, in the worktree's
  folder.
- **Sidebar.** The project block's second line shows the branch of the project's first
  top-level tab (`⎇ develop ●3 · 5 tabs`), as ADR-0012 deferred to this phase.
- **Capability.** Without `"git"` in the host's features, nothing Git-related is drawn or
  requested.

### 6. CLI

`menel-cli git SESSION [--json]` prints the session's `GitInfo`. It is a debugging aid and uses
the same request. Switching stays in the UI.

## Consequences

- One more protocol bump, with its one-time cost: the running sessions end on the update to v4.
  After it, new requests no longer force bumps, and a newer UI degrades gracefully against an
  older host.
- WSL sessions get Git through the guest, so the guest must be reinstalled. The in-app update
  already installs it in every distro that has it (ADR-0010).
- Agents and the user no longer type git into shared terminals to know or change a branch, and
  background status calls never block an agent's `git`.
- Polling costs one `git status` per visible pane every 5 s. On a very large repository status
  can take seconds: the timeout keeps the last answer and marks it stale.
- `menel-host` and `menel-guest` gain process execution for `git` only.

## Alternatives considered

| Option | Why not |
| --- | --- |
| Type `git switch` into the session's terminal | It collides with whatever runs there (an agent, an editor) and depends on the shell. Excluded by the plan. |
| Append the git variants without a bump (v3) | An old host kept alive by an update drops the connection on the first git request. The UI has no way to know which host it talks to. |
| Run `wsl.exe -d <distro> --cd <dir> -e git …` from the host for WSL | No guest change, but every call starts a `wsl.exe` (hundreds of ms on each 5 s poll per pane) and adds a console process per call. |
| A generic `Exec` in the guest | More power than needed. The guest only needs `git`; an allow-list keeps it least-privileged. |
| File watchers (`notify`) instead of polling | Platform differences, a new dependency, and watches inside WSL are unreliable from Windows. Polling visible panes is cheap enough. |
| Offer a stash on uncommitted changes | The owner chose never to touch the user's work. |
| Worktrees inside the repository (`.worktrees/`) | They would show as untracked files unless ignored, and agents may scan them. A sibling folder is cleaner. |

## Revisit if

- Polling shows up in MENEL's own CPU usage, or large repositories need watchers: consider
  watchers for the focused pane only.
- Users want more git actions in the switcher (create branch, pull): each one gets its own
  request behind the `"git"` feature, with no protocol bump.
- The guest needs to run other tools: widen its allow-list one program at a time, never to a
  generic exec.
