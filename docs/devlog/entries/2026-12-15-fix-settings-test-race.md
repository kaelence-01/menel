---
date: 2026-12-15
branch: fix/settings-test-race
type: fix
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Give each Settings tree test its own temp folder

## What changes

- `tree_settings()` in the tests of `crates/menel/src/settings.rs` builds its folder from the
  process id plus a per-call counter. Before, the folder used only the process id.

## Why

- The four tests that use `tree_settings()` run in parallel.
- Each removes and recreates the same folder, so one test could delete `tree.toml` while
  another was opening it.
- This failed CI on Windows in PR #76 (develop → main for v0.3.0) with
  `a_press_on_the_handle_without_moving_is_a_click_on_the_row`: *The system cannot find the
  file specified*.
- Only the test is affected, not the app.

## Files and areas

- `crates/menel/src/settings.rs` (tests only)

## How to test

- `make ci`.
- `cargo test -p menel settings::` several times in a row.

## Notes and follow-ups

- The other temp-folder fixtures in `crates/menel` already take a per-test name, or are used
  by a single test.
