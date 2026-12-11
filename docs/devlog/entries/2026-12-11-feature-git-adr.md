---
date: 2026-12-11
branch: feature/git-adr
type: feat
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Git in the pane header (session groups, phase 3)

## What changes

- ADR-0014 (proposed): a Git chip in each pane header (branch, changed files, ahead and behind)
  and a branch and worktree switcher that opens from it. Git is never typed into a session's
  terminal: the host runs it for native sessions and `menel-guest` runs it for WSL sessions,
  with `GIT_OPTIONAL_LOCKS=0` so it never blocks an agent's own `git`.
- A switch over uncommitted changes is refused with an explanation and an offer to open the
  branch as a worktree tab. MENEL never stashes.
- Protocol v4, once: the host lists its features in `Hello`, and the host, clients and guest
  skip messages they do not know instead of dropping the connection. Later features add
  requests without a version bump. The update to v4 ends running sessions once.

## Why

Agents work on branches and worktrees, and the user had to type `git` into the same terminal an
agent uses to know or change a branch. The owner chose, on 2026-12-11, a single v4 bump with
tolerant decoding, Git for native and WSL sessions in this phase, and refusing a switch over
uncommitted changes.

## Files and areas

- `docs/adr/0014-git-in-panes.md`, `docs/adr/README.md`.

## How to test

- Review ADR-0014 before the implementation starts.

## Notes and follow-ups

- The implementation follows ADR approval: tolerant protocol and features first, then git in
  the host and the guest, then the chip, the switcher and the sidebar branch.
