---
date: 2026-11-21
branch: chore/m0-foundations
type: chore
author: Marcos Ramos Jacome
agents: claude:orchestrator, claude:sonnet-scaffolding
pr: pending
version: unreleased
---

# M0 foundations: workspace, CI and ADRs

## What changes

- New Cargo workspace with nine crates: `menel`, `menel-core`, `menel-host`, `menel-cli`,
  `menel-pty`, `menel-proc`, `menel-ipc`, `menel-guest` and `menel-bench`. All are placeholders or
  draft APIs marked `DRAFT(Mx)`, except `menel-bench`. That crate already produces
  sequence-numbered fixture lines (`menel-bench plain --lines N --width W`) and detects gaps.
- `scripts/check-portability.sh` fails when OS-specific `cfg` code appears outside `menel-pty`,
  `menel-proc`, `menel-ipc`, `menel-bench` and `menel-guest`. This includes nested forms such as
  `cfg(any(windows, unix))` and `cfg_attr`.
- CI on GitHub Actions: format and portability checks on Linux, and clippy `-D warnings` plus
  tests on Windows, Linux and macOS.
- `make ci` runs the same checks locally, plus `cargo check`/clippy for the Windows, Linux and macOS
  targets.
- Docs:
  - ADR-0001 (Rust), ADR-0003 (`alacritty_terminal` behind `TerminalEngine`) and ADR-0006
    (portable by design, Windows first) are accepted. ADR-0000 (Apache-2.0) is proposed.
    ADR-0005 ("agent session") is a v0 draft.
  - Benchmark methodology v0.2 with scenarios B0–B8 and process attribution.
  - Roadmap and README.
- `scripts/github-bootstrap.sh` creates the M0–M7 milestones and the area/platform/type labels once
  the GitHub repository exists.

## Why

M0 sets up the structure, the rules and the checks before any terminal functionality is written.
This keeps the later spikes (M2) and the headless core (M3) from rebuilding the base. The main
risk for a cross-platform product built Windows-first is Windows-only code leaking into shared
crates, so the portability check and the three-OS CI exist from the first commit.

## Files and areas

- `Cargo.toml`, `rust-toolchain.toml` (1.97.1), `rustfmt.toml`, `clippy.toml`, `Makefile`
- `crates/*`
- `.github/workflows/ci.yml`
- `scripts/check-portability.sh`, `scripts/github-bootstrap.sh`
- `docs/adr/`, `docs/benchmarks/methodology.md`, `docs/roadmap.md`
- `README.md`, `CLAUDE.md`

## How to test

```bash
rustup target add x86_64-pc-windows-gnu x86_64-apple-darwin
make ci
cargo run -p menel-bench -- plain --lines 3 --width 40
```

To check that the portability script catches a violation, add `#[cfg(windows)]` to
`crates/menel-core/src/lib.rs`. `make portability` must then fail.

## Notes and follow-ups

- The license is not set in `Cargo.toml` until ADR-0000 is accepted.
- ADR-0004 (UI framework) is still open, so the `menel` crate has no GUI dependency.
- The first real CI run on GitHub's Windows and macOS runners is still pending. The cross-target
  `cargo check` passes locally.
- `.devlog.conf`, the devlog folder and the vendored skill in `.claude/skills/devlog/` were
  initialised on this branch.
