---
date: 2026-12-21
branch: docs/adr-status
type: docs
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Mark built ADRs as accepted

## What changes

- ADRs 0010 to 0018 now say **Accepted**, each with the version it shipped in: 0010 (v0.1.0),
  0011 (v0.1.1), 0012, 0013 and 0014 (v0.2.0), 0015 (v0.2.1), 0016 (v0.2.2), 0017 (v0.3.0) and
  0018 (v0.3.1). The supersede notes of 0010 and 0015 stay.
- ADR-0014 points to the devlog entry that lists where the code differs from it (the start
  folder used when a shell sends no OSC 7, no stale mark on `GitInfo`, worktrees next to the
  main repository).
- The index in `docs/adr/README.md` matches.
- ADR-0005 stays **Proposed** (it is finalised with the M5 calibration) and ADR-0021 stays
  **Proposed** until the owner checks the window on Windows at 100 % and 150 %, as its devlog
  entry asks.

## Why

These ADRs were built and released but still read as proposals, so the index did not say which
decisions the code follows. Accepted ADRs are not rewritten; later changes need a new ADR.

## Files and areas

- `docs/adr/0010-in-app-updates.md` to `docs/adr/0018-restart-finished-sessions.md` (status line
  only).
- `docs/adr/README.md`.

## How to test

- `grep -n '^- \*\*Status' docs/adr/*.md`: only 0005 and 0021 say Proposed.
- The index table agrees with each ADR's status line.
- `.claude/skills/devlog/scripts/verify.sh --base develop`.
