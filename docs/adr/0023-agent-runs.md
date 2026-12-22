# ADR-0023 — Agent runs: `run`, `wait`, `screen`, launch templates and run worktrees

- **Status:** Accepted (2026-12-21). R1–R3 are being built; R4–R9 come later.
- **Owner decisions (2026-12-21):**
  - User templates live in `config.toml`; a workspace's `menel.toml` wins on the same name.
  - The task file is `<worktree>/.menel/task.md`, excluded through `info/exclude`.
  - `worktree remove` refuses a branch with commits on no remote.
  - `ls` shows the launch folder until the first OSC 7.
  - Run sessions raise attention whatever their depth.
- **Date:** 2026-12-21
- **Milestone:** M5 (parallel agents, per-agent worktrees, agent templates)
- **Amends:** [ADR-0005](0005-agent-session.md) §6 (worktree path and branch naming) and §8
  (`agent_template` keys); [ADR-0014](0014-git-in-panes.md) §3 (worktree from a new branch)
- **Follows:** [ADR-0012](0012-projects-and-tabs.md) (`parent`), [ADR-0016](0016-workspace-trees-and-home.md),
  [ADR-0018](0018-restart-finished-sessions.md) (`FEATURE_*` additions)

## Context

The owner already runs parallel agents from MENEL by hand. An orchestrator (Claude in a session)
runs a script for each task:

1. `git worktree add -b <branch> <path> <base>`;
2. copy a `TAREA.md` into the worktree and exclude it from Git;
3. a `lanzar.sh` with the agent's command line (model, permissions);
4. `menel-cli spawn --parent "$MENEL_SESSION_ID" --cwd <worktree> -- bash lanzar.sh`;
5. `menel-cli dump` and a script that strips ANSI codes, to read the agent's screen;
6. a loop that waits for a `REPORTE.md`, to know when the agent is done.

MENEL already has most of the parts:

- `parent` and `group` in `SessionSpec`.
- `GitWorktree`, but only for a branch that already exists (`git/run.rs::worktree`).
- Agent states (`AgentState`) and the attention queue.
- A `TerminalEngine` per session in the host, which already has `snapshot_text`.
- The keys `worktree`, `budget` and `agent_template` reserved in `menel.toml`.

What is missing:

- a new branch from a base;
- launch templates;
- the screen as plain text;
- a way to wait for a set of states;
- the one command that ties these together.

Two problems found while doing this by hand:

- **`ls` shows `-` in CWD for sessions spawned with `--cwd`.** It is by design. The host sets
  `SessionInfo::cwd` only from OSC 7 / OSC 9;9 (`registry.rs`, the doc on `SessionInfo::cwd`).
  An agent never reports one, so its CWD stays `-`. A child spawned with `--parent` from such a
  session also gets no cwd, because the CLI copies only the parent's *reported* folder.
- **`UtilAcceptVsock:273: accept4 failed 110` from WSL.** Reproduced on 2026-12-21 (WSL2,
  kernel 6.18, `menel-cli.exe` 0.4.2). The error is WSL's interop relay timing out (`110` =
  `ETIMEDOUT`) before the Windows program starts:

  | Run | Failures |
  |---|---|
  | 20 × `menel-cli.exe ls </dev/null`, in sequence | 0 |
  | 8 × `menel-cli.exe ls` with a pipe as stdin, in sequence | 1 |
  | 9 × `menel-cli.exe ls </dev/null`, three at a time | 1 |
  | 9 × `menel-cli.exe ls` with a pipe as stdin, three at a time | 0 |
  | 20 × `cmd.exe /c ver </dev/null`, in sequence (no MENEL) | 1 |

  `cmd.exe` fails the same way. The cause is not MENEL, and an inherited stdin is not
  required. A pipe or several programs at once make it more likely; `</dev/null` lowers the odds
  but does not remove them. `menel-cli` cannot catch the error, because it never starts. The
  orchestrator must retry, so a retried `run` must not launch a second agent.
- **`spawn` can return the wrong id.** `cmd_spawn` takes the first `SessionCreated` it receives,
  and every client receives every one. Two `spawn`s at once, or a UI opening a tab, can swap the
  ids. This matters as soon as several agents start in parallel.

## Decision

### 1. Principles

- **MENEL launches and watches; the agent does the work.** MENEL never commits, pushes or
  merges. It never reads an agent's private state (vision, non-goals). It knows nothing of
  Claude Code or any other agent in the host: everything agent-specific is template data.
- **Composable steps.** `run` is the CLI chaining public steps (`worktree add`, the task file,
  `spawn`), each available on its own. If a step fails, `run` stops, keeps what it created and
  reports it. Nothing is rolled back or deleted.
- **Protocol:** new messages go at the end of `ClientMsg` and `HostMsg`, behind new `FEATURE_*`
  constants. No existing message changes, so `PROTOCOL_VERSION` stays 4. Postcard has no
  optional trailing fields, so adding a field to `SessionInfo` would need a new version; this
  design avoids it.

### 2. `menel-cli wait`, with no protocol change

```
menel-cli wait ID... [--until STATES] [--any] [--file PATH] [--timeout SECS] [--json]
```

- **Events, not polling.** The host already sends a client, on connect, `Sessions`, `Agents` and
  the open `Attention`, then every `AgentState` and `SessionState`. `wait` keeps that state and
  checks the condition after each event.
- **States:** `working`, `waiting`, `idle`, `done`, `failed` and `exited`.
  - The first five come from the agent of the session.
  - A session whose process ended counts as `done` with code 0 and as `failed` otherwise, even
    when no agent was detected. `exited` matches any end.
  - The default `--until` is `waiting,idle,done,failed`, meaning "needs me or stopped".
- **`--any`** ends at the first session that reaches a state. Without it, `wait` ends when every
  session has reached one.
- **`--file PATH`** (R6, with run worktrees; R1 ships `wait` without it): a session also counts as finished when that file exists. Detection is not
  calibrated yet (M5), so an agent can be told to write a report. A relative path is relative to
  the session's run worktree. The file is checked once a second; this is the only polling and it
  is one `stat`. For a WSL session the CLI checks it through the host (§5, `FileExists`), because
  `menel-cli.exe` cannot see the Linux path.
- **Exit codes:**

  | Code | Meaning |
  |---|---|
  | 0 | Condition met |
  | 1 | Error |
  | 2 | Usage |
  | 3 | No host |
  | 4 | Timeout |
  | 5 | A session is gone (removed, or `Lost`) |

- **`--json`** prints one object for each session, with its last state, its exit code and
  whether `--file` triggered.

### 3. `menel-cli screen`: `FEATURE_SCREEN`

```
menel-cli screen ID [--lines N] [--json]
```

- `ClientMsg::ScreenText { session, lines: u32 }` (new, at the end).
- The host answers `HostMsg::ScreenText { session, seq, cols, rows, lines: Vec<String> }`
  (new, at the end).
  - The text comes from the host's `TerminalEngine` (`snapshot_text`, or the last `lines` of the
    scrollback with `text_range`).
  - Trailing spaces are trimmed.
  - It contains no escape codes, so no ANSI stripping is needed.
- `lines = 0` means the visible screen. `lines = N` means the last N lines, including scrollback
  and ending with the bottom of the screen. `lines` is capped at 2,000.
- An ended session answers as long as its engine is kept (60 s with no client attached).
  Afterwards the host answers `BadRequest` ("no longer retained").
- The text is the screen the user sees, nothing more. It respects the non-goal on private
  agent state.

### 4. Worktree from a new branch: `FEATURE_WORKTREE_ADD`

```
menel-cli worktree add ID --branch B [--base REF] [--reuse] [--json]
```

- `ClientMsg::GitWorktreeAdd { session, branch, base: Option<String>, reuse: bool }` (new).
- The answer reuses `HostMsg::GitDone { session, result }`, with the worktree path in `Ok`.
- `session` supplies the repository and the kind, native or a WSL distro, as `GitWorktree` does.
  It is usually the orchestrator.
- **Path:** the ADR-0014 rule is kept, `<repo parent>/<repo name>.worktrees/<branch>` with `/`
  replaced by `-`. ADR-0005 §6's `.menel-worktrees/<repo>-<session>` and `menel/<ws>/<session>`
  branch names are dropped.
- **New branch** (`base` given):
  - The host runs `git worktree add -b <branch> <path> <base>`, without `--force`.
  - It checks `<base>` with `git rev-parse --verify <base>^{commit}` first.
  - If `<branch>` already exists, it answers `GitErrorKind::BranchExists` (new, at the end). A
    branch that exists only on a remote counts too: `-b` would start a diverging local one.
  - If `<path>` already exists, it answers `GitErrorKind::PathExists { path }` (new). An empty
    folder counts too.
    - The host checks the folder before running git, with `git -C <path> rev-parse`, so the check
      also works for a WSL folder.
    - `git worktree add -b` creates the branch before it looks at the folder (git 2.43), so a
      folder git finds taken would leave the new branch behind.
  - Without `base`, a branch that does not exist answers `NotFound`, as before.
- **`reuse`:**
  - If the branch exists, it is checked out in the new worktree (today's `GitWorktree`).
  - If it already has a worktree, wherever it is, that path is returned.
  - A folder at `<path>` that is not that branch's worktree is always an error.
  - Nothing is ever overwritten, reset or deleted.
- The new error kinds are only sent in answer to `GitWorktreeAdd`. An older client never asks
  for it, so it never receives them.

### 5. The task file and run metadata: `FEATURE_RUNS`

- **Writing the task:** `ClientMsg::PutTask { session, worktree, text }` (new).
  - The host writes `<worktree>/.menel/task.md`, refusing a `worktree` that is not a linked
    worktree of the session's repository.
  - It adds the line `/.menel/` to `<git-common-dir>/info/exclude` if it is missing, so the
    file never shows in `git status`. `info/exclude` is local and never committed.
  - The answer is `GitDone` with the file's path.
  - For a WSL session, the host asks the guest. A new `GuestRequest::WriteTask { id, worktree,
    text }` is limited to that one file name. The guest still refuses every other program but
    `git`.
- **Existence check:** `ClientMsg::FileExists { session, path }` → `HostMsg::FileExists { session,
  path, exists }` (new). It is used by `wait --file` for WSL sessions. The path must be inside
  the session's run worktree.
- **Run metadata:**
  - The host remembers `RunInfo { session, worktree, branch, base, template }` for sessions
    started by `run`.
  - It persists it with the session state and sends it in `HostMsg::SessionRun(RunInfo)` (new):
    on connect, after `Sessions`, and when it changes.
  - The UI and `ls --json` take the branch from there. `SessionInfo` is not changed.
  - `ClientMsg::SetRun(RunInfo)` (new) records it; `run` sends it after the spawn.
  - Killing or forgetting a session drops its `RunInfo` and never touches the worktree.

### 6. Launch templates

A template is data: the program, its arguments, its environment and how it receives the task.

```toml
[agent_template.claude-sonnet]
command = ["claude", "--model", "sonnet", "--permission-mode", "acceptEdits", "{task}"]
env = { }
task = "arg"            # "arg" | "file" | "none"
kind = "claude"         # optional hint for detection (menel-agent)
```

- **Placeholders, expanded by the CLI:**
  - `{task}`: the task text, as one argument.
  - `{task_file}`: the absolute path of `.menel/task.md`.
  - `{branch}`, `{base}` and `{name}`.

  Each placeholder replaces one whole element of `command`; nothing is parsed or split.
- **`task`:**
  - `arg`: the template must contain `{task}` or `{task_file}`.
  - `file`: the file is written and the agent is told nothing.
  - `none`: no task.

  In every mode with a task, the file is also written so it can be re-read.
- **No `stdin` mode.** The agents are interactive TUIs on a PTY, so "stdin" would mean typing the
  task once the TUI is ready, and that point cannot be detected reliably. Claude Code, Codex, Qwen
  Code and OpenCode all accept an initial prompt as an argument.
- **Permissions are visible arguments of the template.** MENEL never adds, removes or widens a
  flag. `run --dry-run` prints the final command line. `run` always prints the template's
  arguments to stderr.
- **Where templates live:**
  - In the user's `config.toml` (`[agent_template.<name>]`, next to `[[profile]]`).
  - In a workspace's `menel.toml` (the reserved `agent_template` key, now implemented).
  - The workspace wins on the same name.
  - The schema and parsing live in `menel-workspace`, shared by the CLI and the app.
- **`kind`:** optional. The host passes it to the detector, the same as `MENEL_AGENT_TEMPLATES`,
  so the agent is known from its start. Detection still works without it.
- **The name** is `agent_template`, as in ADR-0005 §4 and §8. In code the type is `LaunchTemplate`,
  so it is not confused with `menel_agent::AgentTemplate`, the detection template.

### 7. `menel-cli run`

```
menel-cli run --name N --template T --branch B [--base REF] [--reuse] \
  (--task FILE | --task-text TEXT) [--parent ID] [--wsl DISTRO] [--dry-run] [--json]
```

1. **Repository session:** `--parent`, or else `$MENEL_SESSION_ID`.
2. **Retry safety:** a session that already exists with the same `--name` under the same parent
   and the same `RunInfo.branch` is returned with `"existing": true`, and nothing is launched.
   This lets an orchestrator retry after a WSL interop failure without launching a second agent.
3. **Steps:** `GitWorktreeAdd`, then `PutTask`, then `Spawn`.
   - `Spawn` uses `cwd = worktree`, `parent`, and the parent's kind unless `--wsl` is given.
   - The program and arguments come from the template.
   - The template's environment is added, plus `MENEL_RUN_BRANCH` and `MENEL_RUN_TASK`.
4. **`SetRun`.**
5. **Output:** `--json` prints `{ "id", "name", "worktree", "branch", "base", "task_file",
   "command", "existing" }`.
6. **On failure:** the output lists what was created, with `"created": ["worktree",
   "task_file"]`, and exits with 1. Nothing is deleted.

`spawn` also gains `--json` and `--env K=V`, and both `spawn` and `run` take as their answer only
the `SessionCreated` whose name, parent and group match the request (§Context).

### 8. Removing a run worktree

```
menel-cli worktree remove ID|PATH [--json]
```

- `ClientMsg::GitWorktreeRemove { session, path }` (new) → `GitDone`.
- **The host refuses when:**
  - the worktree has uncommitted or untracked changes (`Uncommitted`);
  - the branch has commits that are on no remote: the branch has no upstream and
    `git rev-list --count <branch> --not --remotes` is greater than 0, or it is ahead of its
    upstream. The answer is `GitErrorKind::Unpushed { ahead }` (new);
  - a running session still has it as its folder.
- **Otherwise** it runs `git worktree remove <path>`, without `--force`. The branch stays.
- **In the UI** it is a separate action with a confirmation dialog. Killing a session, closing a
  tab or `menel-cli down` never removes a worktree.

### 9. UI

- **Child rows** started by `run` show the branch on line 2, after the status chip, as a small
  `GitChip` (the existing component). Rows without `RunInfo` stay as they are.
- **The palette** gains **Launch agent…**, a dialog built from `view/ui/`:
  - fields: template, name, branch, base (default: the parent's current branch), task (a file, or
    text);
  - it shows the final command line before **Launch**;
  - it runs the same steps as `run`.
- **Attention:** when a run session reaches `done`, `failed` or `waiting`, the queue shows it with
  the branch in its text. Today the detector only raises attention for top-level agents. Run
  sessions get it whatever their depth, because the user started them to be told.
- **Remove worktree…** appears in the row's menu and in the palette for an ended run session. It
  opens the §8 checks in a confirmation dialog.
- The tokens and components follow ADR-0009. Changes are checked with `make gallery-diff`.

### 10. The CWD in `ls` (no protocol change)

- The host sets `SessionInfo::cwd` to the spawn's `cwd` when the session is created, if that
  path is absolute: `/…` for WSL, or a drive or UNC path for native sessions. A relative or `~`
  path stays `None` until the first report, because only the shell knows what it resolves to.
- OSC 7 replaces it as before.
- The doc on `SessionInfo::cwd` changes to "the folder last reported, or the launch folder until
  the first report".
- `spawn --parent` then gets a folder from a parent that never reported one.
- **Trade-off:** in a shell without OSC 7, the column keeps the launch folder after a `cd`. That
  is still better than `-`, and the UI already uses this fallback for "New tab here"
  (ADR-0012).

## Alternatives considered

- **One host message `Run { spec, worktree, task }`.** It would be atomic and need fewer round
  trips. It was rejected because it puts the orchestration in the host, hides the steps from
  scripts, and makes "report what was created" harder. The CLI already does this kind of
  chaining for `up`.
- **The CLI writes the task file itself.** It was rejected because `menel-cli.exe` cannot write
  to a Linux path without translating it to `\\wsl.localhost\…`, and that path is fragile across
  distros and users.
- **The task file outside the worktree.** It was rejected because agents ask for permission to
  read outside their folder, and the task belongs with the branch.
- **`[[agent_template]]` with a `name` field.** It was rejected because ADR-0005 already uses
  `[agent_template.<name>]`, which keeps names unique by construction and lets a workspace
  override one by name.
- **A `stdin` task mode.** It was rejected for the reason in §6.
- **`wait` polling `ls`.** It was rejected: the event feed already exists, and polling would hide
  short states.
- **Adding `worktree`/`branch` to `SessionInfo`.** It would need `PROTOCOL_VERSION` 5 (postcard).
  `SessionRun` adds the same data as a new message.

## Out of scope

- Budgets and priorities (`budget`, M5, a later ADR).
- `worktree = {...}` on `[[session]]` in `menel.toml`, so that `up` creates worktrees. It can
  reuse §4 and §5 later.
- Merging, pushing, opening PRs, or reviewing an agent's diff.
- Deleting branches.
- Calibrating detection (M5, its own track). `--file` covers the gap.
- Fixing the WSL interop relay; only retry safety (§7.2) is in scope.
- Reading an agent's private state or logs.
- A native Linux `menel-cli` talking to a Windows host from WSL.

## Consequences

- `menel-ipc`:
  - `FEATURE_SCREEN`, `FEATURE_WORKTREE_ADD` and `FEATURE_RUNS`;
  - nine messages appended: `ScreenText`, `GitWorktreeAdd`, `PutTask`, `FileExists`, `SetRun`
    and `GitWorktreeRemove` from the client; `ScreenText`, `FileExists` and `SessionRun` from
    the host;
  - three `GitErrorKind` variants and one `GuestRequest`.
- `menel-host`: git jobs for add and remove, the screen text, `RunInfo` in the persisted state,
  and attention for run sessions.
- `menel-guest`: `WriteTask`, and a file existence check.
- `menel-workspace`: `LaunchTemplate`; the reserved key `agent_template` is no longer a warning.
- `menel-cli`: `wait`, `screen`, `worktree add|remove`, `run`; `spawn --json --env`, and the
  matched `SessionCreated`.
- `menel`: the run branch on rows, **Launch agent…**, **Remove worktree…**, and new gallery
  scenes.
- ADR-0005 §6 and §8 are partly replaced by this ADR. Its README row notes it.
- The roadmap's M5 checklist gets these items.
