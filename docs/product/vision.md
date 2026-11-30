# Product vision

**MENEL — The Developer Terminal.** *One environment. Infinite possibilities.*

## The problem

Developers now work *with* AI agents, not just next to them. A normal day runs Claude Code,
Codex, Qwen Code or OpenCode in parallel: several agents on different tasks, subagents spawned by
those agents, builds, tests and dev servers, across Windows and WSL2. Today's terminals were
designed for one person typing into one shell, and that shows in four places:

- **Setting up the environment by hand, every time.** Opening the right tabs, shells, directories,
  environment variables and agents is manual and not reproducible.
- **No overview.** Nothing shows which agent is working, which is waiting for an answer, which
  finished and which is stuck. You find out by cycling through tabs.
- **No resource control.** Four agents with their builds and tool processes compete for CPU,
  memory and disk. When the machine slows down, nobody can tell which session caused it. Hidden
  tabs keep rendering output nobody is looking at.
- **Fragile sessions.** Closing a window, a crash or a restart loses the work in progress.

## What MENEL is

A modern terminal built for that way of working. It is **agent-native**: it understands sessions,
agents and their processes, and helps run many of them in parallel, clearly and efficiently. It
is **not** another terminal with a chat box. It does not replace the agents; it is the environment
they run in.

## Pillars

The brand promise is *Control, clarity and continuity across every development session*. In the
product it becomes:

| Pillar | What it means in MENEL |
| --- | --- |
| **Control** | Declarative workspaces (`menel.toml`). Launch a whole multi-agent setup in one command. Each session is explicit (start, stop, restart, close its whole process tree). Resource budgets per session |
| **Clarity** | A live overview of every session and agent: working, waiting for input, done or failed. Resource use per session and per agent, MENEL's own overhead included |
| **Continuity** | Sessions live in a host process separate from the UI. Closing or restarting the window does not kill them, and workspaces restore |
| **Performance** | Input stays responsive under heavy output. Background sessions buffer instead of rendering. Bounded buffers and backpressure. Output is never lost |
| **Reliability** | No deadlocks, no lost output, no orphaned processes |
| **Extensibility** | A documented session protocol and configuration, open to integrations and extensions |

## Feature themes

1. **Workspaces.** A `menel.toml` per project declares sessions, shells (PowerShell, WSL, later
   Docker), working directories, environment, layout and agents to launch. Restore with one
   command.
2. **Multi-agent sessions.** Run N agents in parallel from a profile, each in its own session and,
   optionally, its own git worktree so they don't step on each other. Agent templates for
   Claude Code, Codex, Qwen Code and OpenCode.
3. **Agent awareness.** Detect agents and their subprocesses generically, from process trees and
   output, never through private APIs. Status per agent (working, waiting for input, idle,
   finished, failed), plus an attention queue and notifications when an agent needs you.
4. **Resource observability and control.** Per-session and per-agent CPU, memory and I/O. Limits
   and priorities: Job Objects on Windows, cgroups on Linux. The foreground session takes
   priority, and the cost of background sessions is shown and capped.
5. **Efficient terminal core.** Separate host, core and UI. A non-blocking UI thread. Rendering
   only what is visible. Frames are dropped under pressure, never bytes.
6. **Persistent sessions.** Reattach after closing the UI. A CLI (`menel-cli`) to list, attach to
   and close sessions.

## Non-goals (for now)

- Building its own shell, its own AI agent or a chat panel.
- Reading agents' private state or conversations.
- Docker sessions, Linux and macOS before the Windows + WSL2 MVP (the code stays portable,
  [ADR-0006](../adr/0006-cross-platform.md)).

## How we measure value

- **Agent workflow:** time to bring up a full multi-agent workspace, attention events surfaced,
  sessions restored after a UI restart. Measured by daily use (dogfooding) from M4.
- **Resources:** `menel-bench`, `menel-sample` and `menel-latency` measure MENEL against other
  terminals on equal loads. The baseline of existing terminals
  ([methodology](../benchmarks/methodology.md), [plan](../benchmarks/m1-measurement-plan.md)) is
  an **optional** track. It runs whenever there is time and feeds comparisons, published
  benchmarks and optimisation work, but it does not block development.

## Landscape

| Product | What it does well | What MENEL adds |
| --- | --- | --- |
| Windows Terminal | Native Windows, ConPTY, compatibility | Sessions and agents as first-class objects, per-session resources, persistence |
| Warp | Agentic UX inside its own terminal | Works with any CLI agent you already use; resource transparency and control |
| VS Code terminal | Lives next to the editor | Independent of the editor, multi-agent overview, lower overhead |
| tmux / zellij | Persistent multiplexing inside Linux | Native Windows + WSL2, per-session resource attribution, agent status |
| herdr | Agent-aware multiplexer with agent status | Built into the terminal itself, with resource control and Windows-native sessions |
| WezTerm / Alacritty / Ghostty | Fast emulation, multiplexing (WezTerm) | Agent-native workflows on Windows + WSL2 |
