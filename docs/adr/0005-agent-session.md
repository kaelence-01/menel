# ADR-0005 — Session and agent model

- **Status:** Proposed (v1). Supersedes the v0 draft. To be finalised by the TL after the M2 spikes.
- **Date:** 2026-11-22

## Context

The [product vision](../product/vision.md) makes MENEL an agent-native terminal: declarative
workspaces, several agents and subagents in parallel (optionally one git worktree each), live
agent status with an attention queue, per-session and per-agent resources with budgets, and
sessions that persist in `menel-host`. Metrics, the IPC protocol, the CLI and the UI all depend on
a precise answer to "what is a session, what is an agent, and who owns them".

v0 of this ADR said: a session is one PTY plus its process tree and project, owned by
`menel-host`; an agent is a process detected inside a session; attribution is per session and
category; agent conversations are out of scope; detection is generic. **v1 keeps all of that** and
adds what M3-M5 need:

- identities and lifetimes (what survives a UI restart);
- the workspace, subagent and service concepts;
- explicit session and agent state machines and the signal behind each transition;
- the detection design, confidence levels and optional integrations;
- the attention queue, worktrees, budgets and enforcement;
- the `menel.toml` sketch and the protocol events this implies.

The two open questions of v0 are answered: a workspace grouping above sessions **is** needed (it
is the unit of `menel.toml`), and tmux/zellij inside a session is handled by degrading detection
(see [Detection](#4-detection-generic-first-no-private-apis)).

## 1. Decision summary

- Five concepts: **Workspace**, **Session**, **Agent**, **Subagent**, **Service**.
- A session is the unit of ownership, persistence and resource control. Tabs and panes are views.
- An agent is a *detected role of a process subtree* in a session, not a session and not a
  conversation. It is identified and tracked by observation only.
- Detection is generic (process tree, output, terminal escape sequences). Per-agent integrations
  are optional accelerators and never required.
- MENEL never types into a session unless the user explicitly confirms the action.
- Budgets are per session (and optionally per agent), warn first, and enforce only when the user
  opts in and the platform supports it.

## 2. Concepts and identities

| Concept | Definition | Created by | Owner |
| --- | --- | --- | --- |
| **Workspace** | A named set of declared sessions, services, agents, budgets and worktree rules, from one `menel.toml` | User (file) or `menel-cli workspace up` | `menel-host` (runtime state), file (declaration) |
| **Session** | One PTY, its process tree, cwd and env | Workspace launch, UI, or `menel-cli` | `menel-host` |
| **Agent** | A process subtree detected (or declared) in a session as a known agent | Detection or workspace template | `menel-host` |
| **Subagent** | An agent that is a descendant of another agent in the same session, see below | Detection | `menel-host` |
| **Service** | A long-running non-agent process (`cargo watch`, dev server) declared or promoted by the user | Workspace or user | `menel-host` |

### Identifiers

- `WorkspaceId`: stable string, the `name` in `menel.toml` plus the canonical path hash of the
  file. Survives restarts (derived, not allocated).
- `SessionId`: `u64`, monotonic, allocated by the host, persisted in the host's state file, never
  reused. Matches the existing `menel_ipc::SessionId`.
- `AgentId`: `u64`, monotonic per host, never reused. One `AgentId` per detected agent *instance*
  (one process subtree start). Restarting `claude` in the same session creates a new `AgentId`.
- `ParentAgentId`: optional, set for subagents.
- `ServiceId`: `u64`, same allocator as agents (they share the "tracked unit" space).
- Process identity is `(pid, start_time)`, never `pid` alone, to survive PID reuse.

### Subagents and tool processes

Attribution rule, evaluated on the process tree under a session leader:

1. An **agent root** is the topmost process in the tree that matches an agent template.
2. A matching process **below** an agent root is a **subagent** (`parent = nearest agent
   ancestor`). Whether the agent runs it as an OS process is agent-specific, so this is
   best-effort: subagents that run in-process are invisible and are accounted to their parent.
3. Every other descendant of an agent (compilers, test runners, language servers, shells the agent
   spawned) is a **tool process**. It is not an entity with its own state: it is aggregated into
   the nearest agent's resource totals and shown as "children" in the panel.
4. A process matching a service template or declared as a service is a **service**, even if it
   descends from an agent; it is shown separately and still counted towards the session.

### Lifetimes and what survives a UI restart

| Object | Lives while | UI closes or restarts | Host restarts or crashes |
| --- | --- | --- | --- |
| Session | Host runs and process tree alive or its scrollback retained | **Survives** (Continuity) | Processes die with the host (kill-on-close Job Object / process group); the session becomes `lost` on next start and only its metadata and last scrollback are kept |
| Agent / Subagent | Its process subtree lives, then kept as history | Survives | Lost with the session |
| Service | Its process lives | Survives | Lost |
| Attention items | Until acknowledged or expired | Survive | Persisted, marked stale |
| Workspace declaration | The file | n/a | n/a |

The host persists a small state file (sessions, ids, last known states, attention queue, scrollback
snapshot policy decided with ADR-0002 results). Restoring after a *host* crash re-runs the
declared workspace; it cannot resurrect processes.

## 3. State machines

### Session lifecycle

```
booting ──spawn ok──▶ running ──child exits──▶ exited(code)
   │                     │
   └─spawn fails──▶ exited(None, spawn_error)
running ──user/CLI kill──▶ killed
running / booting ──host restarted, process gone──▶ lost
```

| State | Meaning | Signal |
| --- | --- | --- |
| `booting` | PTY and process being created, workspace commands not yet run | Host spawn in progress |
| `running` | Session leader alive | Leader process handle alive |
| `exited(code)` | Leader exited on its own | Exit status from the PTY/process handle; `None` if the platform gave none |
| `killed` | Tree terminated on explicit request (start/stop/restart/close are explicit) | Host recorded the request, then confirmed tree empty |
| `lost` | State known from persistence but no process attached (host restart, WSL VM stopped) | Missing process at reconcile time |

`exited`, `killed` and `lost` are terminal; `restart` creates a **new** `SessionId` linked to the
old one (`restarted_from`) so history is not rewritten. Closing a session always terminates its
whole process tree and verifies no orphans remain (Reliability).

### Agent state

States: `starting`, `working`, `waiting_for_input`, `idle`, `done`, `failed`.

| Transition | Signal used |
| --- | --- |
| (none) → `starting` | Agent matcher hit on a new process (or workspace launched it) |
| `starting` → `working` | First sustained activity: output after the matcher hit, or CPU above the busy threshold in the window |
| `working` → `waiting_for_input` | Output quiet for `quiet_window` **and** (bell, OSC 9/777 notification, terminal title change, or an agent-specific prompt pattern or integration event) |
| `working` → `idle` | Output quiet for `idle_window` with low CPU and **no** waiting hint |
| `idle` / `waiting_for_input` → `working` | New output or CPU above threshold, or the user typed into the session |
| any → `done` | Agent root process exits with code 0 |
| any → `failed` | Agent root process exits non-zero or is killed by a signal / crashes; or an integration reports failure |
| `done` / `failed` | Terminal for that `AgentId`; a later run in the same session is a new agent |

Notes:

- `waiting_for_input` versus `idle` is the hard distinction and is a **heuristic** without
  integration (see confidence). Generic rule: an explicit hint wins; quiet alone is `idle`.
- Defaults (all configurable): sample window 1 s, `busy_cpu = 3 %` of one core, `quiet_window =
  2 s`, `idle_window = 10 s`. Values are starting points to calibrate in M3 with real agents.
- A session with no agent has no agent state; the session's own activity (output, CPU) is still
  shown.

## 4. Detection: generic first, no private APIs

### Matchers (templates)

Each known agent has a template in config (`[agent_template.<name>]`, section 8), overridable
per user and per workspace. A matcher
tests the process executable name and argv (including the script name when launched through
`node`, `python` or a shell wrapper).


Built-in defaults for `claude`, `codex`, `qwen` and `opencode` match on the executable name
and common wrapper forms. **Whether each agent ships as a native binary or a Node/Python script on
each OS, and what its argv looks like, is to verify per platform** before the defaults are
frozen; this is why matchers are data, not code. Users can add any other agent by adding a
template.

### Process-tree tracking

`menel-proc` walks the tree rooted at the session leader (cadence 500 ms to 1 s, adaptive;
cheaper for background sessions). New nodes are classified against templates (agent, subagent,
service, tool). Tracking uses `(pid, start_time)`.

- **Windows:** the tree under a ConPTY session is visible to the host. Processes inside WSL are
  **not** visible to Windows tools; the Windows-side leader is `wsl.exe`.
- **WSL2:** detection for processes inside the VM needs a guest-side component
  (`menel-guest`) or degrades to output/escape-sequence signals only. Which one is decided by
  ADR-0002 (see open questions).
- **tmux / zellij inside a session:** one PTY stream carries several agents. MENEL detects
  "multiplexer present" and reports a single session with reduced confidence; per-agent
  attribution is not promised in the MVP.

### State signals

| Signal | Source | Used for |
| --- | --- | --- |
| Output activity (bytes/s over a window) | PTY reader | `working` versus quiet |
| CPU over a window (agent subtree) | `menel-proc` | `working` versus quiet, busy children |
| Exit code / termination | Process handle | `done`, `failed` |
| Window title changes (OSC 0 / OSC 2) | VT parser in `menel-core` | Status hints, if an agent updates its title (to verify per agent) |
| Bell (BEL, 0x07) | VT parser | `waiting_for_input` hint |
| Desktop-notification sequences (OSC 9, OSC 777 `notify`) | VT parser | `waiting_for_input` / `done` hint; the text is shown only as a short, truncated label |
| Optional integration events | `menel-cli notify` | Explicit state, highest confidence |

The VT parser must expose these as typed events without altering the byte stream (output is
never dropped or rewritten). Which agents actually emit bell, title or OSC notifications, and in
which situations, is **to verify**.

### Optional per-agent integrations

Agents that support user-configured hooks or notification commands could call
`menel-cli notify --session $MENEL_SESSION_ID --state waiting_for_input --message "…"`. MENEL sets
`MENEL_SESSION_ID` and `MENEL_AGENT_HINT` in the session environment so the call needs no lookup.

| Agent | Hook or notify-command support | Status |
| --- | --- | --- |
| Claude Code | to verify | Not verified. Do not assume |
| Codex | to verify | Not verified. Do not assume |
| Qwen Code | to verify | Not verified. Do not assume |
| OpenCode | to verify | Not verified. Do not assume |

Rules: integrations are strictly opt-in (the user adds the hook, MENEL may print the snippet,
never edits the agent's own config files silently); the notify command is just another signal
source with the highest confidence; its absence changes nothing.

### Confidence and surfacing wrong guesses

Each agent carries `detection_confidence` and `state_confidence`: `high` (explicit integration
event or exit code), `medium` (matcher hit plus escape-sequence hint), `low` (activity heuristics
only, or multiplexer/WSL without guest data). The UI and CLI show low-confidence states with a
distinct marker (for example `working?`). Wrong guesses never block the user:

- the user can **relabel** a process as agent/not agent/service (stored in the workspace state or
  the template), and force a state until the next signal;
- misdetection only changes labels and notifications, never input handling, budget enforcement
  scope (per session unless the user scopes it to an agent) or process lifetime;
- low-confidence `waiting_for_input` raises a **quiet** attention item (no sound), not an alert.

## 5. Attention queue

`menel-host` owns a single ordered queue; UIs and `menel-cli attention` are views.

| Event type | Raised when | Default urgency |
| --- | --- | --- |
| `waiting_for_input` | Agent enters that state (confidence `medium`+ is loud, `low` is quiet) | high |
| `failed` | Agent `failed` | high |
| `done` | Agent `done` | normal |
| `budget_near` | Usage at the warn threshold (default 80 %) | normal |
| `budget_over` | Budget breached | high |
| `session_exited` | Session `exited`, `killed` or `lost` unexpectedly (not on user close) | normal |

- **Dedupe:** key = `(type, session, agent)`. While an item is open, repeats update its
  timestamp and count instead of adding rows. A new item appears only after the previous one was
  acknowledged or its source state changed and changed back.
- **Auto-resolve:** `waiting_for_input` resolves itself when the agent leaves that state (the
  user answered in the terminal). It stays in history as resolved, not as unread.
- **Ordering:** urgency (high, then normal), then oldest unacknowledged first. Items from the
  foreground session are shown inline rather than interrupting.
- **Acknowledgement:** explicit (UI action, `menel-cli attention ack <id>`) or implicit when the
  user focuses that session and interacts with it. Acknowledged items remain in a bounded history.
- **Notifications:** OS notifications are derived from high-urgency items, rate limited and
  suppressed for the focused session.

### What "Approve" can and cannot do

MENEL may offer a convenience action on a `waiting_for_input` item: it **shows the recent
terminal lines and a proposed input** (for example `y` + Enter, or text the user typed in a
reply box) and **sends it only after the user confirms that exact input**. It cannot:

- decide anything on its own, auto-approve, or "approve all";
- send input on a timer, a rule or a notification click without showing what will be sent;
- act on a session the user has not seen the prompt of (it jumps to the session instead).

There is no policy engine that approves on the user's behalf in this ADR; if ever proposed it
needs its own ADR.

## 6. Worktrees per agent

- MENEL creates a worktree **only** on explicit user intent: a `[[session]]` with
  `worktree = { ... }` in a workspace the user launches, or `menel-cli worktree add`. Never
  implicitly because an agent was detected.
- Creation is `git worktree add <path> -b <branch>` (or an existing branch) run by the host in the
  repository root, as a visible step in the session's boot log. Failure leaves the session
  `exited` with the git error shown; no fallback to the shared checkout.
- **Naming:** branch `menel/<workspace>/<session-name>` by default, directory
  `<repo>/../.menel-worktrees/<repo>-<session-name>` (outside the repo tree to avoid nested
  repos). Both are configurable; collisions get a numeric suffix, never reuse a dirty tree.
- **Mapping:** one worktree per session at most. The session's cwd is the worktree, and its
  `WorktreeInfo` (path, branch, base) is part of session metadata. Several agents in one session
  share it.
- **Cleanup policy:** closing a session never deletes its worktree by default
  (`on_close = "keep"`). `on_close = "remove_if_clean"` runs `git worktree remove` **only** when
  `git status --porcelain` is empty **and** the branch has no commits absent from its base or
  upstream; otherwise it keeps the tree and raises an attention item. MENEL **never** deletes a
  worktree with uncommitted changes, and never uses `--force`.
- **WSL:** worktrees on `/mnt/c` are slow ([benchmarks](../roadmap.md)); the template should
  prefer creating them inside the WSL filesystem and warn otherwise.

## 7. Resources and budgets

### Attribution

Every sampled process goes to exactly one bucket, reusing the
[methodology categories](../benchmarks/methodology.md#process-attribution), refined per session
and agent:

| Level | Content |
| --- | --- |
| MENEL | UI and `menel-host`, `menel-guest`. Shown once, not split across sessions, so overhead is visible |
| PTY layer / environment | `conhost`/`OpenConsole`, `wsl.exe`, `wslhost`, `vmmemWSL`. Shown separately, attributed to a session only when the mapping is unambiguous |
| Session | Shell and its non-agent descendants |
| Agent | The agent root plus all its tool processes and subagents that are not tracked separately |
| Service | Its own subtree |

A process is counted once. Rules from the methodology apply (Working Set and Private Bytes are
never summed; CPU percentage is derived from deltas, never from cumulative time). Per-agent
numbers are always labelled with their detection confidence.

### Budgets

Budgets are declared per session and optionally per agent or service: `cpu_cores` (a fractional
core count) and `memory_mb`. Optional later: I/O. Scope of enforcement is the session's process
tree.

| Platform | CPU limit | Memory limit | Kill whole tree |
| --- | --- | --- | --- |
| Windows | Job Object CPU rate control | Job Object memory limit (job or process) | Job Object kill-on-close |
| Linux | cgroups v2 `cpu.max` when delegated, else nice/priority only | cgroups v2 `memory.high`/`memory.max` when delegated | cgroup kill or process group |
| WSL2 guest | As Linux, inside the VM | As Linux | As Linux |

Availability differs (unprivileged cgroup delegation, nested jobs); if a limit cannot be applied
MENEL says so in the session info and falls back to warn-only. Exact Job Object semantics
(nested jobs under ConPTY, per-agent subjobs) are **to verify** in M5.

### Enforcement modes

| Mode | Behaviour |
| --- | --- |
| `observe` (default) | Measure and show only |
| `warn` | Raise `budget_near` / `budget_over`, change nothing |
| `throttle` | Apply CPU rate or `memory.high` style soft limits where available |
| `enforce` | Hard memory limit and kill on breach, only if explicitly set per budget |

Breach policy: warn first (`budget_near` at 80 %, `budget_over` at 100 %), then act per mode. A
kill always goes through the explicit-action rule: in `enforce` mode the user has pre-declared
it in config, and the kill is logged and queued as an attention item with the cause.

### Priority and background sessions

- The foreground (focused) session gets higher process priority (Windows priority class / Linux
  nice or cgroup weight where available) and the full frame budget. Switching focus re-applies it.
- Background sessions keep reading the PTY (never lose output; sequence numbers continue), feed
  `menel-core` and keep bounded buffers, but **do not render**. Detection continues on all
  sessions, with a slower sampling cadence for background ones.
- Backpressure applies per session: a flooding background session is throttled by its bounded
  buffer, never by dropping bytes.

## 8. `menel.toml` sketch

Illustrative only; keys are not final until M4.

```toml
[workspace]
name = "shop-api"
root = "."                       # session cwd default

[defaults]
shell = "pwsh"                   # pwsh | wsl:Ubuntu | ...
budget = { memory_mb = 4096, mode = "warn" }

[agent_template.claude]          # overridable matcher + launch command
command = ["claude"]
match   = { exe = ["claude"] }
[agent_template.codex]
command = ["codex"]
match   = { exe = ["codex"] }

[[session]]
name    = "api-fix"
shell   = "wsl:Ubuntu"
cwd     = "~/src/shop-api"
env     = { RUST_LOG = "debug" }
agent   = "claude"               # launches the template in this session
worktree = { branch = "menel/shop-api/api-fix", base = "main", on_close = "keep" }
budget  = { cpu_cores = 2.0, memory_mb = 6144, mode = "warn" }

[[session]]
name  = "api-tests"
agent = "codex"
worktree = { branch = "menel/shop-api/api-tests", on_close = "remove_if_clean" }

[[service]]                      # long-running, not an agent
name    = "watch"
session = "api-fix"
command = ["cargo", "watch", "-x", "check"]
budget  = { cpu_cores = 1.0 }

[attention]
notify = ["waiting_for_input", "failed", "budget_over"]
quiet_low_confidence = true
```

## 9. Protocol implications (`menel-ipc`)

Additions to the event stream, names and fields only. All carry `session` and the host
timestamp; output events keep their sequence numbers and are unaffected.

- `SessionState { session, state, exit_code?, restarted_from? }` replaces the implicit
  `Created`/`Exited` pair at the schema level (the existing variants can stay as aliases).
- `AgentDetected { agent, session, parent_agent?, template, root_pid, started_at, confidence }`.
- `AgentState { agent, state, confidence, reason (signal kind), since }`.
- `AgentGone { agent, outcome (done|failed), exit_code? }`.
- `Attention { item_id, kind, session, agent?, urgency, count, summary, state (open|resolved|
  acknowledged) }` plus a client request `AckAttention { item_id }`.
- `Metrics` per session and per agent: `{ scope (session|agent|service|menel), id, cpu_pct,
  working_set, private_bytes, io_read_bps, io_write_bps, proc_count, category, confidence }`;
  `budget` status fields `{ limit, used, mode, level }`.
- `WorktreeInfo { path, branch, base }` in session metadata.
- Requests: `ListSessions`, `Attach { session, from_seq }`, `Kill/Restart`, `Notify { session,
  state, message }` (what `menel-cli notify` sends), `Relabel { process, role }`,
  `SendInput` from a client **only** after a user-confirmed action in that client.

Versioning: the protocol carries a version number; unknown events are ignored by older clients.

## 10. Privacy and safety

- MENEL does not read agents' private state, configuration or conversations. It observes the
  process tree, terminal output it already hands to the user, escape sequences and exit codes.
- Output text is not parsed for semantic content beyond bounded prompt-pattern hints; hints are
  never uploaded or stored beyond the session's own scrollback.
- No input is ever sent to a session except user keystrokes and user-confirmed actions
  (section 5). No automatic approval, no timers typing.
- Integration snippets are shown to the user; MENEL does not modify agent configuration.
- All data stays local: state file, metrics and attention history are on the machine. No
  telemetry in this model.
- The host's IPC endpoint is local only (named pipe / Unix socket) with OS-level access control
  for the current user.

## 11. Consequences

- The host needs a persistent state store, a process-tree tracker with classification, and an
  event model richer than today's `SessionEvent`; this lands over M3 (core, host, detection v0),
  M4 (panel, workspaces) and M5 (worktrees, queue, budgets).
- Detection quality varies by agent and platform and is surfaced honestly through confidence
  levels instead of promised.
- Tabs and panes stay views, so UI work is decoupled from process lifetime.
- Budgets and worktrees add platform-specific code only inside `menel-proc`, `menel-pty`,
  `menel-guest` and `menel-ipc`, consistent with ADR-0006.

## Alternatives considered

| Alternative | Why not |
| --- | --- |
| Tab = session | Ties process lifetime to the UI; breaks Continuity and multi-view |
| Agent = conversation | Requires reading private agent state, a stated non-goal; not portable across agents |
| Integration-only detection | Depends on each agent's hooks (unverified), excludes new agents, fails for users who don't configure them |
| One session per agent (forbid several agents per session) | Does not match how people use shells and multiplexers; kept as the *recommended* workspace layout instead |
| Workspace as the unit of ownership | Too coarse for per-session metrics, restarts and budgets |
| Auto-approve policies | Safety risk; out of scope, needs its own ADR |

## Open questions (to close after the M2 spikes)

1. **WSL-side detection:** ConPTY exposes only `wsl.exe` to Windows. Is `menel-guest` (ADR-0002)
   the transport for WSL sessions, and does it also report the process tree and metrics? If the
   ConPTY path wins for WSL, detection there is signals-only with low confidence.
2. **Per-agent hooks and escape sequences:** which of `claude`, `codex`, `qwen`, `opencode`
   support hooks or notification commands, and emit bell, title or OSC 9/777 when waiting. Verify
   with real runs; fill the table in section 4.
3. **Detection thresholds** (windows, `busy_cpu`): calibrate against real agents in M3.
4. **Job Objects:** nested jobs under ConPTY and feasibility of per-agent limits in addition to
   per-session; cgroups v2 delegation inside WSL2 and native Linux.
5. **Scrollback persistence:** what is stored after host restart (none, bounded snapshot) and its
   privacy implications.
6. **Multiplexers:** whether any per-agent attribution inside tmux/zellij is worth doing after
   the MVP.
7. **Windows-side agents run from WSL paths and vice versa:** how templates select the right
   executable per shell.
8. **Worktree location default** on WSL (inside the Linux filesystem versus beside the repo).
