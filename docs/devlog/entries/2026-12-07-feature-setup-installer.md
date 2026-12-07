---
date: 2026-12-07
branch: feature/setup-installer
type: feat
author: Marcos Ramos Jacome
agents: claude:orchestrator, claude-sonnet:T1-setup-rust, claude-sonnet:T2-setup-nsis, opencode-deepseek:runner
pr: pending
version: unreleased
---

# Windows setup: MENEL-Setup.exe, a double-click first install

## What changes

- **Every release publishes `MENEL-Setup.exe`** (ADR-0011). Users download it from a permanent
  link (`releases/latest/download/MENEL-Setup.exe`), click **Install**, and get MENEL:
  - in `%LOCALAPPDATA%\menel\bin`, per user, with no administrator prompt;
  - with a Start menu entry and an optional desktop shortcut;
  - with `menel-cli` on their `Path` and the WSL guest in place;
  - registered under *Settings → Apps*.

  The wizard is in English or Spanish after the Windows language. At the end it launches MENEL
  through Explorer, so the first sessions already see the new `Path`. The zip and
  `menel-update.json` stay: the in-app updater uses them.
- **A missing WSL does not fail the install**: the setup finishes, shows why the WSL part could
  not be installed and says to run it again once WSL exists.
- **Running the setup again upgrades in place.** If a host is running it asks first (its
  sessions end), then moves each program aside to `<name>.setup.old`, which works even while a
  window runs it.
- **Uninstalling** stops the host and removes the programs, shortcuts, `Path` entry and
  uninstall key. It keeps `state.json`, `config.toml` and the guest inside WSL.
- **`menel-cli setup`**, the steps the setup runs:
  - `setup path add|remove DIR` edits `HKCU\Environment\Path`, keeps it `REG_EXPAND_SZ`, never
    duplicates an entry (case, quotes, trailing `\`, `%VAR%` forms) and broadcasts the change;
  - `setup guest FILE` installs the guest with the updater's code.
- **`menel-proc` gains `HKCU` registry access**: `user_path`, `set_user_path` and
  `set_user_string_if_key_exists`.
- **In-app updates now refresh `DisplayVersion`** in the uninstall key when it exists, so
  *Settings → Apps* shows the version actually installed.
- **`make setup`** builds `target/MENEL-Setup.exe` from WSL. The Release workflow builds the
  setup with NSIS on its Linux job and uploads it. A new `Setup` workflow builds one from a real
  `menel-cli` and stub programs, then installs it, installs it again and uninstalls it on a
  clean Windows runner, checking files, the uninstall key, the shortcut and the `Path`.
- Docs:
  - `install.md` starts with the setup and keeps the zip as the manual way;
  - `releasing.md` lists the three assets;
  - `alpha.md` adds `nsis` to the requirements;
  - ADR-0008's point 5 is marked as amended, and the roadmap and the ADR index are updated.

## Why

Installing from the zip meant unpacking it, copying three programs, editing the `Path` by hand
and pasting a `wsl.exe` command — too much for a user. The updater (ADR-0010) already handles
every later version, so only the first install was missing. The NSIS script calls MENEL for the
`Path` and the guest, for three reasons:

- NSIS strings stop at 1024 characters and would truncate a long `Path`;
- PowerShell may be blocked on corporate machines;
- the guest step already exists, tested, in `menel-update`.

NSIS was chosen over Inno Setup because it builds on Linux, in the existing release job and
from WSL; Inno Setup's compiler only runs on Windows and is no longer preinstalled on GitHub's
Windows images.

## Files and areas

- `docs/adr/0011-windows-setup.md` (new), `docs/adr/0008-distribution-and-updates.md` (status), `docs/adr/README.md`
- `packaging/windows/menel.nsi`, `packaging/windows/smoke-test.ps1`, `scripts/build-setup.sh` (new)
- `crates/menel-proc/src/platform.rs`, `crates/menel-proc/src/platform/registry.rs` (new), `crates/menel-proc/Cargo.toml`
- `crates/menel-update/src/setup.rs` (new), `crates/menel-update/src/lib.rs`
- `crates/menel-cli/src/setup.rs` (new), `crates/menel-cli/src/commands.rs`, `crates/menel-cli/src/lib.rs`, `crates/menel-cli/tests/cli.rs`
- `.github/workflows/release.yml`, `.github/workflows/setup.yml` (new), `Makefile` (`setup`)
- `docs/guide/install.md`, `docs/guide/releasing.md`, `docs/guide/alpha.md`, `docs/roadmap.md`

## How to test

```bash
make ci
make setup            # needs: sudo apt install nsis
```

The `Setup` workflow runs the install, upgrade and uninstall on GitHub's Windows runner when the
PR is opened. To try the real thing by hand on Windows, run `target\MENEL-Setup.exe`. It
installs into your own profile, as any user would; uninstall from *Settings → Apps*.

Verified here:

- `make ci` passed (runner; see the PR).
- The `menel-proc` and `menel-update` tests passed on Windows through WSL interop. The registry
  tests only read, or use a key that does not exist.
- The setup compiled from stub programs with `makensis` 3.11, without warnings.
- `smoke-test.ps1` passed the PowerShell parser.

The installer itself was **not run on this machine**, to leave the owner's profile alone. Its
first real run is the `Setup` workflow.

## Notes and follow-ups

- Team: T1 (Rust, Sonnet) and T2 (NSIS, Sonnet), one round each, no corrections. The TL changed
  the finish page to launch MENEL through Explorer (two lines).
- MENEL has no icon yet: the programs, the shortcuts and the setup show Windows' default one.
- Neither the setup nor the programs are code-signed: SmartScreen warns on first run until they
  are.
- The release notes' *Install* section now points to `MENEL-Setup.exe`; the zip stays as the
  manual alternative.
