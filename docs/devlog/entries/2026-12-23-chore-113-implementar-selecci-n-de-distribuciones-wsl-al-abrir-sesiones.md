---
date: 2026-12-23
branch: 113-implementar-selección-de-distribuciones-wsl-al-abrir-sesiones
type: feat
author: Jordano Alvarado
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Choose the WSL distribution when opening a session

## What changes

- With two or more WSL distributions, a `▾` next to **+ New** lists them and opens a session in
  the chosen one (mouse or keyboard).
- The command palette adds one **New session: WSL \<distro\>** entry per distribution.
- **+ New**, **New session: WSL** and **New tab here** behave as before.

## Why

A session with no distribution named opens in the Windows default one, which may not be the one
the work needs (for example `Ubuntu` and `Ubuntu-26.04` side by side).

## Files and areas

- `crates/menel/src/app.rs`: distro list read on a worker thread, menu state and input handling.
- `crates/menel/src/palette.rs`: per-distro entries; `docker-desktop*` is left out.
- `crates/menel/src/view/`: `▾` and dropdown in the sidebar, `WslPicker` view model, tests.
- `docs/guide/alpha.md`.

No change to the host, the protocol or the CLI, which already took a distribution.

## How to test

1. `make run` on Windows with two or more distributions.
2. Click `▾`, pick a distribution, and check `echo $WSL_DISTRO_NAME` in the new session.
3. Repeat from `Ctrl+Shift+P` → *New session: WSL \<distro\>*.

## Notes and follow-ups

- A distribution without `menel-guest` is listed and fails to start with the host's message;
  installing it on demand is left out of this change.
- The `▾` is not in the compact sidebar; the palette covers that case.
- The list is refreshed after the palette or the menu opens, so a distribution installed while
  MENEL runs shows up from the second time.
