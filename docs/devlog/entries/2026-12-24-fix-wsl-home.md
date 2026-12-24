---
date: 2026-12-24
branch: fix/wsl-home
type: fix
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# WSL sessions start in the home

## What changes

A WSL session opened without a folder starts in the Linux home (`~`) instead of
`/mnt/c/Windows/System32`. This covers the sidebar and tab `+`, the palette and
`menel-cli spawn --wsl`. A session with a folder (`--cwd`, a profile, `menel.toml`, **New session
here**) still starts in that folder.

## Why

The app sends no folder for a new WSL session and relied on the guest to use its own home. The
guest did not: its sessions inherited its own folder, which is the Windows folder `wsl.exe` was
started from.

## Files and areas

- `crates/menel-guest/src/stdio.rs`: no folder means `$HOME`. When the home is not a folder, the
  session starts where it did before instead of failing.
- `crates/menel-guest/tests/stdio.rs`: two tests, with a home and with a missing one.
- `crates/menel-ipc/src/msg/guest.rs`: doc comment only; the protocol does not change.

## How to test

1. `cargo test -p menel-guest`, then `make ci`.
2. `make run`, open a WSL session from the `+` and run `pwd`: it prints
   `/home/<user>`.
3. Open **New session here** from a session in another folder: it keeps that folder.

## Notes and follow-ups

- The fix is in the guest: a distro keeps the old behaviour until its `menel-guest` is updated and
  the host restarts.
