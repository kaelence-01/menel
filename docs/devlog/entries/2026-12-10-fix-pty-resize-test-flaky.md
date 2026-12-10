---
date: 2026-12-10
branch: fix/pty-resize-test-flaky
type: fix
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Stable PTY resize test on macOS

## What changes

- `backend::unix::tests::initial_size_and_resize` no longer drives an interactive
  `bash --norc`. It runs `sh -c 'stty size; read x; stty size'`, resizes the PTY while the child
  is blocked in `read`, then sends a newline and expects `30 100`. It still covers the initial
  size and `resize` (`tcsetwinsize` + SIGWINCH).
- When `read_until` times out, the panic message now includes the output received so far.

## Why

The release PR for v0.1.4 (#49) failed on `build (macos-latest)`. The branch only bumped
versions and docs. The test timed out waiting for `30 100`. It typed `stty size` into bash right
after the resize, so the SIGWINCH redraw of the line editor raced with the typed input. The old
timeout message did not show the output, so the failure could not be diagnosed from the log.

## Files and areas

- `crates/menel-pty/src/backend/unix.rs` (tests only).

## How to test

- `make ci`.
- Repeat the test: `for i in $(seq 20); do cargo test -q -p menel-pty --lib initial_size_and_resize; done`.
- The macOS job of the PR's CI must pass.
