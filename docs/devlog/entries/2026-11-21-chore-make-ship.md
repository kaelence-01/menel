---
date: 2026-11-21
branch: chore/make-ship
type: chore
author: Marcos Ramos Jacome
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Git workflow on develop and make ship

## What changes

- `develop` is now the integration branch. Every branch starts from it and returns to it through a
  PR with a merge commit. `main` only receives `develop`.
- New git targets in the `Makefile`, adapted from draco-hq:
  - `sync` and `start` (`feature|fix|docs|chore`) set up an up-to-date branch from `develop`.
  - `push`, `pr`, `merge`, `finish` and `prune` cover the trip back to `develop`.
  - `push-pr`, `push-pr-merge` and `merge-finish` chain those steps, and `ship` runs all of them.
- `make ship` runs `check` → `push` → `pr` → `merge` → `finish` and stops at the first step that
  fails.
- New `make check` runs `make ci` plus the devlog entry check against `develop` (`make devlog`).
  Unlike draco-hq, `ship` runs it before pushing.
- `make push` refuses to run with uncommitted changes, because they would silently stay behind.
- `scripts/merge.sh` waits for the PR's CI checks and refuses to merge if any fails, since CI runs
  on three operating systems. `nowait=1` skips the wait and `yes=1` skips the confirmation.
- CI also runs on pushes to `develop`.
- Release commands (`promote`, `release`) are deliberately not included yet.

## Why

The project owner makes every commit, push and merge. A single command has to take a committed
branch to `develop` safely: checks first, nothing left uncommitted, and no merge while CI is red.

## Files and areas

- `Makefile`
- `scripts/merge.sh`
- `.github/workflows/ci.yml`
- `CLAUDE.md`, `README.md`

## How to test

```bash
make help
make check
make push   # with uncommitted changes: must refuse and list them
```

With a committed branch: `make ship` must open the PR into `develop`, wait for the three-OS CI,
ask for confirmation, merge with a merge commit, and leave you on an up-to-date `develop` with the
branch deleted locally.

## Notes and follow-ups

- `prune` only deletes local branches. Enable "Automatically delete head branches" on GitHub to
  clean up the remote ones.
- `promote` (develop → main) and `release` will come with the first release.
