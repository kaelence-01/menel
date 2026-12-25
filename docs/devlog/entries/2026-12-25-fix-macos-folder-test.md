---
date: 2026-12-25
branch: fix/macos-folder-test
type: fix
author: Marcos Ramos Jacome
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Folder listing test on macOS

## What changes

Nothing in the app. The test of the folder picker's listing passes on macOS.

## Why

The test creates `Alpha` and `alpha` and only skipped the second one on Windows. macOS ignores
case in names too, so the *CI macOS* run of `develop` failed and `make promote` stopped.

## Files and areas

- `crates/menel/src/folder_io.rs`: the test asks the disk whether both names can exist instead of
  looking at the system.

## How to test

1. `make ci`.
2. `TMPDIR=<a folder under /mnt/c> cargo test -p menel folder_io` from WSL: Linux code on a disk
   that ignores case, as on macOS.

## Notes and follow-ups

- `make ci` only compiles for macOS. To run its tests before merging:
  `gh workflow run ci-macos.yml --ref <branch>`.
