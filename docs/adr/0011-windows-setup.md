# ADR-0011 — A Windows setup program for the first install

- **Status:** Accepted (built in v0.1.1)
- **Date:** 2026-12-06

## Context

ADR-0008 publishes each release as a zip, and its point 5 left out any installer framework for
the milestone. Installing from that zip means unpacking it, copying three programs into
`%LOCALAPPDATA%\menel\bin`, putting them on the path by hand and running a `wsl.exe` command to
place the guest. The owner wants the usual Windows experience: download one file, double-click,
done. ADR-0010 already handles every later update from inside the app, so the missing piece is
only the **first install** (and a clean uninstall).

The objections ADR-0008 recorded against installers still hold for *updates*: no framework
knows about the WSL guest or the session host. They do not block a first install, because the
setup can call MENEL itself for those two steps.

Constraints:

- The release pipeline builds everything on Linux and has no Windows job (ADR-0008).
- No administrator rights: the install is per user, in the folder the updater already updates.
- Corporate machines may restrict PowerShell; the setup must not depend on it.
- The binaries are not code-signed yet (ADR-0008, ADR-0010).

## Decision

1. **Every release also publishes `MENEL-Setup.exe`**, built with **NSIS 3** (`makensis`) on the
   same Linux job that builds the zip. The stable name lets
   `https://github.com/kaelence-01/menel/releases/latest/download/MENEL-Setup.exe` always point
   to the newest setup. The zip and `menel-update.json` stay as they are: the updater uses them.
   The script lives in `packaging/windows/menel.nsi`; `scripts/build-setup.sh` builds it, and
   `make setup` builds it locally from WSL.
2. **Per-user, fixed location, no admin prompt.** The programs go to `%LOCALAPPDATA%\menel\bin`
   and the uninstaller to `%LOCALAPPDATA%\menel`. There is no folder page: it is the layout
   `install.md` and the updater expect. The wizard is *Welcome (Install) → progress → Finish*,
   in English or Spanish after the Windows display language.
3. **What the setup does**:
   - copies `menel.exe`, `menel-host.exe` and `menel-cli.exe`;
   - registers MENEL under *Settings → Apps* (per-user uninstall key `MENEL`);
   - adds a Start menu shortcut, and a desktop shortcut when the user ticks it on the last page;
   - puts the `bin` folder on the user's `Path`;
   - installs the WSL guest;
   - offers to launch MENEL at the end.
4. **MENEL does the system steps, not the setup script.** The setup runs the `menel-cli` it just
   installed, with its console hidden:
   - `menel-cli setup path add|remove <dir>` edits `HKCU\Environment\Path` keeping it a
     `REG_EXPAND_SZ` value, without length limits, and announces the change to running programs.
   - `menel-cli setup guest <file>` installs the guest with the same code the updater uses
     (ADR-0010 point 5).

   NSIS strings stop at 1024 characters, so editing `Path` in the script could truncate it.
   PowerShell may be blocked. Keeping both steps in Rust means they are tested once and shared.
5. **A missing WSL does not fail the install.** If the guest step fails, the setup finishes,
   shows the reason and says that WSL sessions need it: install WSL and run the setup again.
   Windows sessions work without it.
6. **Running the setup over an existing install upgrades it in place.** If a host is running
   (`menel-cli ls` answers), the setup asks before stopping it, because its sessions end. Each
   program is renamed to `<name>.setup.old` before the new one is copied. Windows allows that
   even while a window still runs it, and the updater's start-up cleanup removes the `.old`
   files.
7. **Uninstalling** stops the host, takes the folder off `Path`, and removes the programs, the
   shortcuts and the uninstall key. It keeps the user's data: `state.json` in
   `%LOCALAPPDATA%\menel` and `config.toml` in `%APPDATA%\menel`. It also leaves the guest
   inside WSL, a single file in `~/.local/share/menel/bin`.
8. **The updater keeps *Settings → Apps* truthful.** After an update, `menel-update` writes the
   new `DisplayVersion` into the uninstall key when that key exists (best effort; a zip install
   has none).
9. **One icon for the program and the setup.** `crates/menel/assets/menel.ico` is generated from
   the same drawing as the window icon (`menel_render::icons::app_icon`, `make icon`) and
   committed; a test fails when it no longer matches the drawing. `menel.exe` embeds it through
   a `build.rs` with `embed-resource` (MinGW's `windres` from Linux, `rc` on Windows, nothing
   on other targets, so no OS-specific code in `menel`), and the setup uses it as its own icon.
   Explorer, shortcuts and *Settings → Apps* take it from `menel.exe`. `menel-host.exe` and
   `menel-cli.exe` have no window and keep the default icon.

This amends ADR-0008 point 5 (no installer framework); its other points stand.

## Consequences

- First install is one download and two clicks; the zip remains for people who prefer it, and
  `install.md` keeps both ways.
- SmartScreen still warns on first run ("Windows protected your PC" → *More info* → *Run
  anyway*) until releases are code-signed. Signing remains an M6 question; the setup and the
  three programs are what would be signed.
- `menel-cli` gains a `setup` command group meant for the installer; it is documented but not
  something users need.
- `menel-proc` gains Windows registry access (`HKCU` only) for the `Path` and the uninstall key.
  It is the crate ADR-0006 allows to hold that code.
- Release and local builds need `nsis` on Linux (`sudo apt install nsis`); CI installs it. CI
  also installs and uninstalls a setup built from stub programs on a Windows runner, so a broken
  script is caught before a release.
- Building `menel` for Windows needs a resource compiler: `x86_64-w64-mingw32-windres` (part of
  `mingw-w64`, already required) or the Windows SDK's `rc`. Without one the build warns and the
  program ships with the default icon.

## Alternatives considered

| Alternative | Why not |
| --- | --- |
| Inno Setup | Nicer scripting and wizard, but `ISCC` runs only on Windows: no longer preinstalled on GitHub's Windows images, it would need a Windows job and an install step on every release, and could not be built from WSL |
| MSI (WiX) | Suits fleet deployment by IT, which MENEL does not need yet; per-user MSIs are awkward and WiX also needs Windows |
| winget / Scoop manifests | Good later as *extra* channels; they still need a setup or zip to point to, and winget wants signed installers for a smooth experience |
| Keep only the zip | What the owner asked to replace: too many manual steps for a user |
| Edit `Path` from NSIS or PowerShell | NSIS truncates long values; .NET's `SetEnvironmentVariable` rewrites `Path` as `REG_SZ`, breaking `%VAR%` entries; PowerShell may be restricted |
| Have the updater download and run the setup | The setup stops the host, so every update would end the sessions that ADR-0010's swap keeps alive |

## Revisit if

- Releases are code-signed: sign `MENEL-Setup.exe` and the programs in the release job.
- Organisations ask for managed deployment: add an MSI or a winget manifest next to the setup.
