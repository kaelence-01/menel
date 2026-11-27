---
date: 2026-11-27
branch: feature/release-pipeline
type: feat
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Tagged releases: ADR-0008 and the release workflow

## What changes

- **ADR-0008 (proposed): distribution and updates.** MENEL is published as GitHub Releases built
  from a `vX.Y.Z` tag, and updates itself through `menel-cli update` instead of an installer
  framework. The reasons are in the ADR; the short version is that MENEL is four binaries, one of
  which is a **Linux** program that belongs inside WSL, the host must be stopped before it can be
  replaced, and the repository is private.
- **The workspace has a real version**, `0.1.0` instead of `0.0.0`, so `--version`, the release
  tag and the trace headers agree.
- **`.github/workflows/release.yml`.** Pushing a `v*` tag (or running the workflow by hand with a
  tag) builds everything on Linux — cross-compiling the Windows binaries with MinGW, the same way
  `make dev-install` does locally — and publishes
  `menel-vX.Y.Z-windows-x64.zip`: the three Windows binaries, the Linux `menel-guest`, an install
  README and `SHA256SUMS`, about 25 MB. It refuses a tag that disagrees with the workspace
  version, and uses the devlog release card as the release notes when one exists.
- **`docs/guide/install.md`**, shipped inside the archive: where each file goes, how to put the
  guest inside WSL, how to update, and how to check the download when SmartScreen complains that
  nothing is signed.

## Why

Installing MENEL meant building it: Rust, the MinGW toolchain and about ten minutes of copying
through `/mnt/c`. The owner asked for a tagged release to download, and for the app to update
itself rather than being downloaded again on every change.

`cargo-dist` was the obvious candidate and was rejected on its own documentation: its MSI
installs per-machine and **defers updates to MSI or winget**, self-update being a property of its
shell and PowerShell installers, and none of its installers can place a Linux binary inside a WSL
distro. Writing the updater ourselves is a few hundred lines and it is the only option that knows
about the guest, about stopping the host first, and about a private repository.

## Files and areas

- `docs/adr/0008-distribution-and-updates.md` (new), `docs/adr/README.md`
- `.github/workflows/release.yml` (new), `docs/guide/install.md` (new)
- `Cargo.toml` (workspace version), `Cargo.lock`

## How to test

```bash
make ci
```

The packing steps were run locally against the current build: the version check passes, the
archive holds the four binaries plus `README.md` and `SHA256SUMS` (~25 MB), and the packed
`menel-cli.exe` still runs after being stripped. The workflow itself is only exercised by
pushing a tag.

## Notes and follow-ups

- **Phase 2 is `menel-cli update`**, not in this branch: read the newest release, verify the
  checksum into a staging directory, stop the host (saying that it ends the sessions), swap the
  binaries, install the guest into the distro, and leave the old binaries untouched if anything
  fails. It authenticates with `MENEL_UPDATE_TOKEN` or `gh auth token`.
- Releasing by hand is still several steps (bump the version, run the devlog's
  `close-release.sh`, commit, tag, push). A `make release` that chains them is worth adding once
  the first release has been made and the steps are known to be right.
- Nothing is code-signed, so downloads warn. Revisited at M6 with making the repository public.
- The release is built with the GNU toolchain, like the local builds, not MSVC.
