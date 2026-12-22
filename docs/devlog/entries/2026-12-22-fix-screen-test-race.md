---
date: 2026-12-22
branch: fix/screen-test-race
type: test
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Screen test no longer races the tty echo

## What changes

`screen_text_returns_the_screen_and_the_scrollback` (in `crates/menel-host/tests/host.rs`) now
types `echo screen-line-0`, waits until its output is on screen, and only then types the other 40
commands. The screen polling moved into a `wait_screen` helper. The host code does not change.

## Why

The test failed in CI. It typed all 41 commands at once. The tty echoed the typed-ahead commands
while the shell was printing the first output, so `screen-line-0` shared a line with
`echo screen-line-…`. `is_output` rejects any line that contains `echo`, so the test never found
it. The later outputs come after every echo and were not affected.

## Files and areas

- `crates/menel-host/tests/host.rs`: the test and the new `wait_screen` helper.

## How to test

The owner runs:

```sh
cargo test -p menel-host --test host screen_text
make ci
```

## Notes and follow-ups

- The failure depends on timing: a CI rerun can pass without this change.
