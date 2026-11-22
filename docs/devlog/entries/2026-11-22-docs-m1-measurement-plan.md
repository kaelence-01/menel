---
date: 2026-11-22
branch: docs/m1-measurement-plan
type: docs
author: Marcos Ramos Jacome
agents: claude:orchestrator
pr: pending
version: unreleased
---

# M1 measurement plan and Apache-2.0 license

## What changes

- New `docs/benchmarks/m1-measurement-plan.md`: the step-by-step guide for the owner to measure
  Windows Terminal, Warp and the VS Code terminal. It covers:
  - the fixed machine setup: cursor blinking off, same font and window, no other apps or WSL
    sessions, and the harness run from a classic `conhost` console so it is not counted as part
    of the terminal;
  - four sittings (~4.5 h): preparation, inventory, latency self-test and Suite C, then one
    sitting per terminal;
  - the exact `run-scenario.ps1` commands per scenario and repetition, standalone idle latency,
    and B6 run once per terminal;
  - known gaps, troubleshooting and how to hand over the data folder.
- ADR-0000 is accepted: MENEL is licensed under Apache-2.0. The workspace gains a `LICENSE` file
  with the full text, and every crate inherits `license = "Apache-2.0"`. The README and the ADR
  index are updated.
- The README links the plan, and the roadmap points the baseline item to it and ticks ADR-0000.

## Why

The M1 tools are complete. The baseline now depends on a run on the owner's desktop, which has
to be reproducible and identical across the three terminals. The license was the last open
decision of M0.

## Files and areas

- `docs/benchmarks/m1-measurement-plan.md`
- `LICENSE`, `Cargo.toml`, `crates/*/Cargo.toml`
- `docs/adr/0000-license.md`, `docs/adr/README.md`, `README.md`, `docs/roadmap.md`

## How to test

- `make ci` passes.
- `cargo metadata --format-version 1 --no-deps | grep -o '"license":"[^"]*"' | sort -u` shows only
  `Apache-2.0`.
- Follow the plan's sitting 0 on the reference machine.
