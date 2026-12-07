---
date: 2026-12-06
branch: fix/release-pipeline
type: fix
author: Marcos Ramos Jacome
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Release workflow installs the pinned toolchain's Windows target; host cwd test race

## What changes

- **The Release workflow builds the Windows binaries again.** It installed Rust `stable` with
  the Windows target, but `rust-toolchain.toml` pins `1.97.1`, so cargo built with a toolchain
  that had no `x86_64-pc-windows-gnu` and failed with `can't find crate for core`. The workflow
  now reads the channel from `rust-toolchain.toml` (of the checked-out tag) and installs that
  toolchain with the Windows target. This is what stopped the first `make release` of v0.1.0.
- **`working_dir_reports_broadcast_only_on_change` no longer races.** Its script printed the
  OSC 7 sequences as soon as it started; under load the host could read them before sending
  `SessionCreated`, so the session arrived with a cwd already set and the test's
  `info.cwd == None` failed. The script now waits a second first. Test only; the host is
  unchanged.

## Why

The v0.1.0 tag is pushed but its release could not be built. The tag does not need to move:
`gh workflow run release.yml -f tag=v0.1.0` runs the workflow from `main` against the tag's
code, so the fix only has to reach `main`. The test failure blocked the `make ship` of the
release branch once (it passed on the second run).

## Files and areas

- `.github/workflows/release.yml` (toolchain step)
- `crates/menel-host/tests/host.rs` (`working_dir_reports_broadcast_only_on_change`)

## How to test

```bash
make ci
```

After this reaches `main`: `gh workflow run release.yml -f tag=v0.1.0`, then check that the
release has `menel-v0.1.0-windows-x64.zip` and `menel-update.json`.

The race could not be reproduced on demand here (18 parallel runs passed with and without the
fix); the fix follows from the order of events, not from a reproduction. The workflow step was
checked for YAML validity and for reading `1.97.1` from `rust-toolchain.toml`; it only runs on
GitHub.

## Notes and follow-ups

- Local builds never hit the toolchain problem because the owner had already added the Windows
  target to `1.97.1`.
