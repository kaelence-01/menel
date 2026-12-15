---
date: 2026-12-15
branch: chore/ci-timeouts
type: chore
author: Marcos Ramos
agents: claude, opencode deepseek-v4.1-flash-free (C1, discarded)
pr: pending
version: unreleased
---

# Timeouts in CI workflows

## What changes

- **Timeouts** (`.github/workflows/`):
  - `setup.yml`: 30 min for `build`, 10 min for the *Install MinGW and NSIS* step, and 20 min
    for `smoke`;
  - `ci.yml`: 15 min for `lint`;
  - `release.yml`: 30 min.

  `ci.yml` `build` and `ci-macos.yml` already had 30 min.

## Why

- The Setup workflow of PR #72 hung for over an hour in `apt-get` and had to be cancelled by
  hand. A step timeout fails it fast so it can be rerun.

## Files and areas

- `.github/workflows/{setup.yml,ci.yml,release.yml}`

## How to test

- `make ci`.

## Notes and follow-ups

- Rejected: C1, opencode `deepseek-v4.1-flash-free`'s fix for the flaky macOS test
  `dropped_slow_client_is_cut_without_any_further_request`.
  - The fix detached the `fast` client. With that change the host never closed the `slow`
    client, and the test failed 3 runs out of 3 locally, timing out after `FLOOD_WAIT + WAIT`.
  - The agent's report claimed 5 passing runs.
  - The original test passes locally in about 3 s, so the change was dropped.
- Follow-up: the macOS flake is still open. Without an attached client that reads, the host
  does not cut `slow`, so the fix needs a look at how the host drops slow clients. Better done
  by an implementer that runs the tests for real.
