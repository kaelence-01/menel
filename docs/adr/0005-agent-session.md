# ADR-0005 — Definition of "agent session"

- **Status:** Draft (v0)
- **Date:** 2026-11-21

## Context

"Agent session" can mean a CLI process, a child process, a terminal session, a project or
worktree, or an agent conversation. Metrics, the session event protocol and the UI all depend
on which one MENEL uses.

## Decision (v0, to be validated in M2)

- A **session** is one PTY, the process tree started in it, and its working directory/project.
  Sessions are owned by `menel-host`, not by windows or tabs.
- An **agent** is a process detected inside a session (for example `claude`, `codex`, `qwen`,
  `opencode`). A session may contain zero, one or several agents over its lifetime.
- Resource attribution happens per session and per category (see the
  [benchmark methodology](../benchmarks/methodology.md)): MENEL, PTY layer, environment, shell,
  agent and descendants.
- Agent conversations are out of scope: MENEL does not read agent-private state.

## Consequences

- Tabs and panes are views over sessions; closing a view does not end its session (Continuity).
- Agent detection must be generic (process names and trees), never dependent on private APIs.

## Open questions for v1

- How to attribute resources when several agents run inside tmux/zellij in WSL2 (one PTY stream).
- Whether a project/worktree grouping above sessions is needed in the MVP.
