---
date: 2026-12-10
branch: chore/ci-macos-non-blocking
type: chore
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# macOS CI no longer blocks merges and releases

## What changes

- `ci.yml` (the PR check that `make merge` and `make release` wait on) now builds and tests on
  Windows and Linux only, with a 30-minute job timeout.
- macOS clippy and tests move to a new workflow, `ci-macos.yml`. It runs on every push to
  `develop` and `main`, daily at 06:00 UTC, and by hand on any branch:
  `gh workflow run ci-macos.yml --ref <branch>`. It is not a PR check.
- `make ci` is unchanged: it still cross-checks the workspace for macOS
  (`x86_64-apple-darwin`) locally.

## Why

Hosted macOS runners were unavailable for long stretches. Seven CI runs ended with "The job was
not acquired by Runner … capacity constraints" after 15 minutes of queueing. Each one blocked a
PR merge or, on `main`, `make release` for v0.1.4. MENEL ships Windows binaries only, so a
macOS runner outage must not stop a release. macOS stays covered, but it no longer gates.

## Files and areas

- `.github/workflows/ci.yml`: `macos-latest` removed from the build matrix; `timeout-minutes`.
- `.github/workflows/ci-macos.yml` (new).

## How to test

- `make ci`.
- After the merge, the push to `develop` starts both `CI` and `CI macOS`. The PR for this branch
  shows only `lint` and the Windows and Linux builds.
- `gh workflow run ci-macos.yml --ref develop` starts the macOS workflow by hand.

## Notes and follow-ups

- A red `CI macOS` no longer stops anything. Someone has to look at it: check it after each
  merge into `develop`, and run it by hand on branches that touch Unix code (`menel-pty`,
  `menel-proc`, `menel-ipc`).
- No branch protection requires the old `build (macos-latest)` check, so nothing else needs to
  change on GitHub.
