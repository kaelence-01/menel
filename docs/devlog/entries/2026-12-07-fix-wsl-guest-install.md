---
date: 2026-12-07
branch: fix/wsl-guest-install
type: fix
author: Marcos Ramos
agents: claude:tl
pr: pending
version: unreleased
---

# WSL guest install from the Windows setup

## What changes

- **`MENEL-Setup.exe` installs the WSL guest again.** In v0.1.1 the setup finished with
  *"installing the guest into Ubuntu-24.04 failed: mkdir: cannot create directory '': No such
  file or directory"*. The guest never reached `~/.local/share/menel/bin`, so WSL sessions
  failed to start.
- The same fix covers the in-app updater and `menel-cli setup guest`. All three share
  `menel-update::guest`.

## Why

`guest_install_args` and `guest_probe_args` ran `wsl.exe … -- sh -c '<script>'`. With `--`,
`wsl.exe` hands the command line to the user's login shell. That shell expanded the script's
`$d`, `$src` and `$1` to empty strings before `sh -c` saw them, so the script ran
`mkdir -p ""`. Both now use `-e`, which runs `sh` directly with its arguments untouched. The
session host already starts the guest this way. The probe only worked by chance: its `$HOME`
expanded to the same value in the outer shell.

Checked on Windows 11 with Ubuntu-24.04: `wsl.exe -- sh -c 'd=x; echo $d'` prints an empty
line; `wsl.exe -e sh -c 'd=x; echo $d'` prints `x`.

## Files and areas

- `crates/menel-update/src/guest.rs`: `-e` instead of `--` in the install and probe arguments,
  plus their tests.

## How to test

- `cargo test -p menel-update --lib guest`
- On Windows: build the setup (`make setup`), run it, and check that no WSL warning appears and
  that `wsl.exe -e sh -c 'ls -l ~/.local/share/menel/bin'` lists `menel-guest`. Then open a WSL
  session in MENEL.
- Users already on v0.1.1 can install the guest without the new setup by running
  `menel-cli setup guest <path to menel-guest>` from a build that includes this fix.
