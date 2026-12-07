# ADR-0008 — Distribution and updates: tagged releases, MENEL updates itself

- **Status:** Accepted; points 3 and 4 (how MENEL updates itself) superseded by [ADR-0010](0010-in-app-updates.md); point 5 (no installer) amended by [ADR-0011](0011-windows-setup.md)
- **Date:** 2026-11-27

## Context

The only way to install MENEL today is to build it: `make dev-install` needs Rust, the MinGW
toolchain and the Windows target, and spends about ten minutes copying through `/mnt/c`. That is
the developer's path, not a user's, and it is already a daily cost for the owner.

Four things make MENEL's distribution unlike a normal Windows app:

1. **It is not one binary.** `menel.exe`, `menel-host.exe` and `menel-cli.exe` run on Windows,
   and `menel-guest` is a **Linux** binary that must land inside the WSL distro. The guest speaks
   the host's IPC protocol, which is version-checked at the handshake (ADR-0007), so guest and
   host have to be the same build.
2. **The host outlives the UI on purpose** (ADR-0005): it holds the user's sessions. Windows
   cannot overwrite a running `.exe`, so any update has to stop the host, which ends those
   sessions.
3. **The repository is private.** Making it public is gated on the name, domain and trademark
   check the roadmap puts before M6, so release assets need authentication to download.
4. **Nothing is code-signed.** Unsigned downloads raise SmartScreen warnings, and a managed
   Windows machine may refuse them outright.

Off-the-shelf Rust packaging (`cargo-dist`) was considered seriously. Its MSI installs
per-machine into `%ProgramFiles%` and, by its own documentation, **defers updates to MSI or
winget**: self-update works with its shell and PowerShell installers, not the MSI. None of its
installers can place a Linux binary inside WSL.

## Decision

1. **A release is a GitHub Release built from a `vX.Y.Z` tag.** A workflow builds the binaries,
   packs them and publishes the release. Nothing is published from a developer machine.
2. **One archive per release**, `menel-vX.Y.Z-windows-x64.zip`, holding the three Windows
   binaries **and** the Linux `menel-guest`, plus `SHA256SUMS`. Guest and host ship together
   because their protocol is version-locked.
3. **MENEL updates itself**, through `menel-cli update`:
   - it asks the GitHub API for the newest release, compares versions and stops if it is current;
   - it downloads to a staging directory and verifies the checksum **before** touching anything
     installed;
   - it then stops the host, replaces the binaries, installs the guest into the distro, and says
     what to restart. It states that stopping the host ends its sessions and asks first, unless
     `--yes`;
   - if any step fails, the installed binaries are left as they were.
4. **Authentication uses a token the user already has**: `MENEL_UPDATE_TOKEN`, else the token
   from `gh auth token`. **No token is ever compiled into a binary or written to the repository.**
   Without one, the command explains how to provide it.
5. **No third-party installer framework, and no code signing, in this milestone.** Both are
   reconsidered for the public beta (M6), together with making the repository public.
6. **`make dev-install` stays** as the path for working on MENEL itself. Releases are for using
   it.

## Consequences

- Only someone with access to the repository can install or update. That is the owner today, and
  it is the honest consequence of a private repository; it is not a security boundary we are
  inventing.
- Downloads show SmartScreen warnings until there is a certificate. The release notes say so.
- An update ends the running sessions. That is unavoidable while the host is a running binary
  being replaced, and it is the same cost `make run` already pays.
- The guest cannot drift from the host, because one archive carries both.
- The version in `Cargo.toml` stops being `0.0.0` and becomes the real one, so `--version`,
  the release tag and the trace headers agree.

## Alternatives considered

| Alternative | Why not |
| --- | --- |
| `cargo-dist` MSI | No self-update (defers to MSI/winget), installs per-machine in `%ProgramFiles%`, cannot place the WSL guest |
| `cargo-dist` script installer + `axoupdater` | Self-update works, but still cannot place the WSL guest and assumes public release assets |
| A hand-written NSIS/Inno installer | Solves first install, not updates, and still needs the guest step written by hand |
| Zip only, update by hand | What we have minus the one thing the owner asked for: not re-downloading on every change |
| Make the repository public now | Gated on the name, domain and trademark check the roadmap puts before M6 |

## Revisit if

- The repository becomes public (M6): reconsider a signed installer, drop the token, and
  reconsider `cargo-dist` now that its assumptions hold.
- MENEL gains users who are not the owner: the token requirement stops being acceptable.
- The guest stops being version-locked to the host: the archive could then be split per platform.
- Windows gains a way to replace a running binary: the session-ending step could go.
