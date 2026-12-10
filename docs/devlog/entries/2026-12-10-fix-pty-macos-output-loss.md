---
date: 2026-12-10
branch: fix/pty-macos-output-loss
type: fix
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Output of short-lived commands is no longer lost on macOS

## What changes

- The Unix PTY backend keeps one slave descriptor open in its waiter thread until the child has
  exited and the master has no unread output. Then it closes it, and the reader sees EOF as
  before. The wait is capped at 5 s, so a consumer that stopped reading cannot pin the
  descriptor forever.
- New test `short_lived_output_is_not_lost`: 50 `printf` runs in a row, each output checked
  whole. It turns an intermittent loss into a near-certain failure where the kernel drops
  output.

## Why

On macOS CI (`develop`, 2026-12-10), `utf8_output_is_intact` got `""` instead of the text
`printf` wrote. The parent closed its slave copies right after spawning, so the child's
descriptors were the last ones. macOS discards output still queued on the PTY when the last
slave descriptor closes, so a command that exits before the reader thread runs loses all its
output. Linux delivers it. In MENEL this means a short command on macOS could end with nothing
on screen.

## Files and areas

- `crates/menel-pty/src/backend/unix.rs`: held slave descriptor, `wait_until_read`, new test.
- `crates/menel-pty/Cargo.toml`: rustix `event` feature (`poll`). No new dependency.

## How to test

- `make ci`.
- `cargo test -p menel-pty --lib`.
- macOS: the `build (macos-latest)` job of this PR, or `gh workflow run ci-macos.yml --ref
  fix/pty-macos-output-loss` once `ci-macos.yml` is on `main`.

## Notes and follow-ups

- Only checked on Linux locally: macOS CI is the real test. If `short_lived_output_is_not_lost`
  still fails there, the loss comes from the session leader's exit revoking the terminal, not
  from the last close. That needs a different fix, such as not making the command the session
  leader.
- Background processes that keep the slave open after the command exits behave as before.
