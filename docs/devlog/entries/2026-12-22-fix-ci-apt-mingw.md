---
date: 2026-12-22
branch: fix/ci-apt-mingw
type: fix
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Slimmer and retrying MinGW install in CI

## What changes

- The **Install MinGW and NSIS** step of `setup.yml` and `release.yml` installs only the x86_64
  cross toolchain: `gcc-`, `g++-` and `binutils-mingw-w64-x86-64`, plus `nsis` (and `zip` for the
  release), with `--no-install-recommends`.
  - Before, it installed the `mingw-w64` metapackage, which also pulls the i686 toolchain: 28
    packages and 279 MB.
- `apt-get` now runs with `Acquire::Retries=5` and a 30 s HTTP timeout, so a stalled mirror
  connection is retried instead of eating the whole step.
- The release step gets a 15-minute limit; it had none.

## Why

On 2026-12-22 the Setup run of the R2 pull request (`feature/agent-runs-screen`) timed out after
10 minutes in this step, while downloading from `azure.archive.ubuntu.com`. The download of the
i686 packages, which MENEL never uses, was still going on.

## Files and areas

- `.github/workflows/setup.yml`, `.github/workflows/release.yml`

## How to test

- The Setup workflow of this pull request goes past the step and builds `MENEL-Setup.exe`.
- The package names were checked with `apt-cache` on Ubuntu 24.04. CI runs a newer Ubuntu with
  the same packages.

## Notes and follow-ups

- The **CI macOS** run on `develop` after #104 failed without running anything ("job was not
  acquired by Runner", macOS arm64 capacity). It needs a rerun, not a fix.
