---
date: 2026-11-27
branch: chore/dev-run
type: chore
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# One-command dev install and run

## What changes

- **`make run`** builds, installs and opens the app, from WSL, in one command. It stops the
  running host first (the only way to replace a locked `menel-host.exe`; it says so, because
  that ends its sessions) and launches `menel.exe` detached.
- **`make run trace=1`** does the same with agent tracing on: it creates
  `%LOCALAPPDATA%\menel\traces`, exports `MENEL_AGENT_TRACE` and `MENEL_AGENT_TRACE_TEXT`
  through `WSLENV` so the Windows app sees them, and the host the app autostarts inherits them.
  No PowerShell and no `PATH` setup.
- **The install is faster.** Measured on the reference machine: a full install takes 10m41s, and
  re-installing with nothing rebuilt now takes **0.4 s** instead of minutes. Three changes:
  - the Windows `%LOCALAPPDATA%` lookup goes through `cmd.exe`, which takes **1m45s** here; it
    is now cached in `target/.localappdata`;
  - binaries are stripped into `target/win-install/` before copying: `menel.exe` goes from 27 MB
    to 17.8 MB, `menel-cli.exe` from 3.7 MB to 2.4 MB;
  - only binaries that changed are copied, so touching the UI no longer re-copies
    `menel-host.exe` and `menel-cli.exe`. "Changed" compares a checksum of the **build output**
    against the one recorded at install time, kept in `target/win-install/<bin>.installed`.
- **`make dev-build`** builds and strips without installing. `make run` uses it so a compile
  error cannot kill the running host's sessions before the install even starts.
- **`dev-install-check`** also looks for `x86_64-w64-mingw32-strip`, and `dev-install`'s error
  for a locked binary now points at `make run`.

## Why

Installing and running the dev build took five manual steps across two shells (shut the host
down, `make dev-install` in WSL, set the `PATH` in PowerShell, open the app, and for calibration
two more environment variables). The owner asked for something more practical. Copying through
`/mnt/c` with an antivirus scanning every `.exe` is minutes of the loop, so the install also
copies less.

## Files and areas

- `Makefile` (`run`, `dev-build`, `dev-install`, `dev-install-check`, the cached `win_bin_dir`
  snippet)
- `docs/guide/alpha.md` (install and start), `docs/guide/calibration.md` (section 1)

## How to test

```bash
make run              # opens the app
make run trace=1      # opens it and writes traces to %LOCALAPPDATA%\menel\traces
make dev-install      # a second run must say "copied nothing, 3 unchanged"
```

## Notes and follow-ups

- **Stripping happens in the Makefile, not in a cargo profile.** A `[profile.dist]` with
  `strip = "symbols"` is more idiomatic, but it builds in its own target directory: the whole
  Windows dependency tree (wgpu, winit) would be compiled a second time and kept on disk, and
  the bench scripts stay on `release`. The strip step gives the same size with one build tree.
  The cost is that an installed binary's panic has no function names; the unstripped build is
  still under `target/x86_64-pc-windows-gnu/release/`.
- **`x86_64-w64-mingw32-strip` is not deterministic:** stripping the same input twice gives
  different bytes. So neither the installed file nor the staged one can be compared to decide
  what to copy; the checksum is taken from the unstripped build output, which only changes when
  cargo rebuilds. A first attempt compared the files with `cmp` and re-copied everything every
  time (7m9s).
- A stripped `menel-cli.exe` installed on Windows was checked to still run (`--version`).
- `cmd.exe /c start` was tried to launch the app and never returned on this machine; `make run`
  launches the `.exe` directly from WSL with `setsid`.
- **Marks still need their own shell.** `menel-cli agents mark` reads `MENEL_AGENT_TRACE` from
  its own environment, so a PowerShell window used for marking must still set it (the
  calibration guide says so). Giving the CLI the directory from the host would need a protocol
  field; left for the calibration work.
