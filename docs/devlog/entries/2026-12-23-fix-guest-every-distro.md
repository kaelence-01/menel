---
date: 2026-12-23
branch: fix/guest-every-distro
type: fix
author: Marcos Ramos
agents: claude:orchestrator, claude-sonnet:implementer
pr: pending
version: unreleased
---

# The WSL guest goes into every distro

## What changes

Fixes #114. The user no longer installs `menel-guest` by hand:

- **Setup and every update** install the guest into **every** WSL distro. Docker Desktop's own
  distros are skipped. One failing distro does not stop the others. The result names the
  distros installed and the ones that failed.
- **A copy of the guest stays on Windows** in `%LOCALAPPDATA%\menel\bin`. The setup places it,
  updates replace it (also into an older install that has none yet), and uninstall deletes it.
  `make dev-install` refreshes it too.
- **The host installs the guest on demand.** When a WSL session cannot start because its
  distro has no guest, for example a distro installed after MENEL, the host copies the guest
  from the install folder into that distro and tries once more.
- **The remaining error** names the distro and the reason, and suggests
  `menel-cli setup guest --distro <name>` instead of `make dev-install`.
- **`menel-cli setup guest [FILE] [--distro NAME]`:** `FILE` defaults to the installed copy.
- **Shared code:** the `wsl.exe` helpers moved to `menel-proc::wsl_guest`, shared by the host
  and `menel-update`.

## Why

Issue #114: a WSL session in `Ubuntu-26.04` failed with *menel-guest did not start*. It looked
like PowerShell and WSL clashing, but the WSL session failed on its own. The setup put the guest
only into the distros that already had it, or else into the default distro, and the guest file
was temporary. A distro that was not the default, or was installed later, never got it.

## Files and areas

- `crates/menel-proc/src/wsl_guest.rs` (new), `crates/menel-proc/src/lib.rs`
- `crates/menel-update/src/{guest.rs,install.rs,lib.rs}`
- `crates/menel-host/src/{guest.rs,main.rs}`, `crates/menel-host/examples/guest_throughput.rs`
- `crates/menel-cli/src/{setup.rs,commands.rs}`, `crates/menel-cli/tests/cli.rs`
- `packaging/windows/{menel.nsi,smoke-test.ps1}`, `Makefile` (`dev-install`)
- `docs/adr/0008-distribution-and-updates.md` (amendment), `docs/guide/install.md`

## How to test

The owner runs:

```sh
cargo test -p menel-proc -p menel-update -p menel-host -p menel-cli
make ci
```

The `Setup` CI workflow runs `smoke-test.ps1`, which now expects `bin\menel-guest`.

By hand, on Windows with two distros:

1. Run the setup and check that each distro has `~/.local/share/menel/bin/menel-guest`.
2. Delete it in one distro and open a WSL session there.
3. The session starts, and the host log says the guest was installed.

## Notes and follow-ups

- The first in-app update from v0.5.0 or older is run by the old updater, which does not place
  the Windows copy. Until the next update or a setup run, a distro without the guest still
  fails. `setup guest` then says to run the setup again.
- The host looks for the copy once, at start. A running host does not see a copy added later
  until it restarts.
- The implementer ran in a MENEL child tab (`fix-guest`) without building or testing.
