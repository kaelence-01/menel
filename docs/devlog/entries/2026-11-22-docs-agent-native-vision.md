---
date: 2026-11-22
branch: docs/agent-native-vision
type: docs
author: Marcos Ramos Jacome
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Agent-native product vision and roadmap v0.3

## What changes

- New `docs/product/vision.md` records the product direction:
  - MENEL is an agent-native terminal: declarative `menel.toml` workspaces, several agents and
    subagents in parallel, agent status and an attention queue, per-session and per-agent
    resource observability and control, and persistent sessions, all on an efficient core;
  - the problem, the pillars (Control, Clarity, Continuity, Performance, Reliability,
    Extensibility), six feature themes, non-goals, how value is measured, and a landscape that
    now includes herdr.
- The roadmap is reorganised (v0.3):
  - M1 becomes "Measurement tools" and is done;
  - running the baseline of other terminals moves to an **optional track** that never blocks a
    milestone;
  - M3 adds the persistent session host and agent detection v0;
  - M4 adds the sessions/agents panel and `menel.toml` workspaces;
  - the new **M5 — Multi-agent workflows** covers per-agent worktrees, the attention queue,
    agent templates, and resource budgets and priorities;
  - the public beta moves to M6, Linux to M7 and macOS to M8;
  - gates no longer depend on baseline thresholds.
- `README.md` uses the agent-native description, adds a principle and links the vision.
  `CLAUDE.md` gains a "Product direction" section.
- The benchmark methodology and the measurement plan are marked as an optional track.
- `scripts/github-bootstrap.sh` lists milestones M0–M8. The GitHub milestones were renamed to
  match, and M8 was created.

## Why

The owner set the product direction. MENEL is not only a more stable and efficient terminal: it
is a modern tool built for how developers now work with AI agents. That means configuring the
environment clearly, running agents and subagents in parallel, and optimising resources to avoid
bottlenecks. Resource benchmarks stay useful for comparing MENEL with other terminals, but they
should not hold development back.

## Files and areas

- `docs/product/vision.md`, `docs/roadmap.md`, `README.md`, `CLAUDE.md`
- `docs/benchmarks/methodology.md`, `docs/benchmarks/m1-measurement-plan.md`
- `scripts/github-bootstrap.sh`

## How to test

- `make ci` passes; `bash -n scripts/github-bootstrap.sh`.
- The GitHub milestones list M0–M8 with the new titles.

## Notes and follow-ups

- ADR-0005 (agent session) v1 in M2 must cover the agent model the vision needs: detection,
  status, and per-agent worktrees.
- The Notion planning pages (Project Home, 02 and 03) are updated to the same direction.
