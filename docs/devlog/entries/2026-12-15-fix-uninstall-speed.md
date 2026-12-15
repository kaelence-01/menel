---
date: 2026-12-15
branch: fix/uninstall-speed
type: fix
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Faster uninstall

## What changes

- Uninstalling no longer stalls for several seconds while it removes MENEL from the user's `Path`:
  the `WM_SETTINGCHANGE` broadcast waits at most 300 ms per window instead of 5 s.
- With a MENEL window open, the uninstaller asks to close it before stopping the host, and stops
  if the user cancels; before, it stopped the host and the window started a new one.
- The uninstaller also deletes the `*.new` files an interrupted in-app update leaves in `bin`, so
  the `bin` folder is removed.
- The uninstall details show each step (stopping the host, updating the `Path`, removing files).

## Why

- An uninstall on Windows took about 11 s between stopping the host (45 ms in the host log) and
  deleting the binaries. `SendMessageTimeoutW(HWND_BROADCAST, …)` applies its timeout to each
  top-level window, so slow but responsive windows add up. Install over an existing copy skips
  the broadcast because the `Path` already holds the folder, which is why only uninstall was slow.
- An open window reconnects 2 s after losing the host and starts a new one: `menel-cli shutdown`
  then waits its whole 15 s and the binaries stay busy.
- A leftover `menel.exe.<stamp>.new` kept `%LOCALAPPDATA%\menel\bin` on disk after uninstall.

## Files and areas

- `crates/menel-proc/src/platform/registry.rs`: `BROADCAST_TIMEOUT_MS`.
- `packaging/windows/menel.nsi`: uninstall section (open-window check, step details, `*.new`).
- `packaging/windows/smoke-test.ps1`: leaves a `.new` file before the silent uninstall and still
  expects `bin` to be gone.

## How to test

- `make ci`.
- On Windows: build the setup, install it, open MENEL, run `uninstall.exe`: it asks to close the
  window; once closed it finishes in a couple of seconds and removes `bin`, the uninstall key and
  the Start menu shortcut.
- `packaging/windows/smoke-test.ps1` on a clean machine.

## Notes and follow-ups

- During the uninstall that showed the problem, the uninstaller stayed open after deleting the
  binaries and never removed `uninstall.exe`, the uninstall key or the shortcut; the cause was not
  found. The new step details should show where it stops if it happens again.
