---
date: 2026-11-22
branch: docs/m1-plan-without-warp
type: docs
author: Marcos Ramos Jacome
agents: claude:orchestrator
pr: pending
version: unreleased
---

# M1 plan without Warp

## What changes

- The M1 measurement plan now covers Windows Terminal and the VS Code terminal only. It has three
  sittings (~3 h) instead of four.
- The Warp steps are removed: the installation check, the cursor setting, its sitting and its
  process name in the notes.
- A scope note explains why Warp is out of M1 and how to add it later with `-Terminal Warp`.

## Why

Warp is not installed on the reference machine. The MVP thresholds are set against Windows
Terminal, so the M1 gate does not need Warp. The owner chose to skip it rather than install an
app they no longer use. The harness still supports Warp for a later comparison.

## Files and areas

- `docs/benchmarks/m1-measurement-plan.md`

## How to test

- `grep -n Warp docs/benchmarks/m1-measurement-plan.md` shows only the scope note.
