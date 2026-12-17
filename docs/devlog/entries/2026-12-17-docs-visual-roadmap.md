---
date: 2026-12-17
branch: docs/visual-roadmap
type: docs
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Visual roadmap

## What changes

- New `docs/product/visual-roadmap.md`: the plan for the rest of the visual redesign. It scores
  the build against the proposal's ten acceptance criteria, splits what is left into phases V0–V8
  (close the title bar, before/after tooling, colour discipline, calmer sidebar, resizable and
  hideable panels, work area, Settings, keyboard and accessibility, refinement), and gives each a
  gate, the decision the owner has to take and a size.
- It also fixes the process every visual change follows: capture, propose in the Feature Demo,
  decide (ADR when a rule changes), plan, build, verify with the gallery and the real window, ship.
- `docs/roadmap.md` gains a *Track — visual polish* section that links to it: V0–V6 run alongside
  M4 without blocking its gate, V7–V8 finish before M6.

## Why

ADR-0019 and ADR-0020 covered the foundations of the redesign the owner asked for, but the rest
of the proposal had no plan. The gallery of 2026-12-17 still shows CYAN on routine actions, a
busy sidebar, a fixed 240 px sidebar that cannot hide, an empty column in Settings and no keyboard
or accessibility pass.

## Files and areas

- `docs/product/visual-roadmap.md` (new)
- `docs/roadmap.md`

## How to test

Read the two files; the links to ADR-0011, ADR-0018, ADR-0019, ADR-0020 and the *Manual checks*
section of `docs/guide/releasing.md` resolve.

## Notes and follow-ups

- Docs only; no code changes.
- Next step: V0 (the owner's Windows 11 run of the title bar) and V1 (`make gallery` and the
  before/after compare), which can run together.
