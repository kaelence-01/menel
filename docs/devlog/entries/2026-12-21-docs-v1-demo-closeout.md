---
date: 2026-12-21
branch: docs/v1-demo-closeout
type: docs
author: Marcos Ramos
agents: claude:orchestrator
pr: pending
version: unreleased
---

# Close V1: the feature demo shows the current build

## What changes

- The visual roadmap marks the last V1 item done: the *MENEL Feature Demo* artifact now shows
  v0.4.2 as *Actual*. It uses the `view/theme.rs` tokens and has the integrated title bar, the
  sidebar command line, Attention and Resources, the compact rail, Git refusing to stash (it
  offers a worktree tab) and ended sessions restarting with Enter.
- *Propuesta* is empty, ready for V2. The demo's ADR-0021 and sage-accent switches are gone,
  because those decisions are made.

## Why

V1 asks for the demo to start every later proposal from the real build. Until now its *Actual*
showed the look from before ADR-0019, so a proposal would have been compared with a picture the
app no longer has.

## Files and areas

- `docs/product/visual-roadmap.md` (V1 checklist).
- The artifact itself lives outside the repository.

## How to test

- Open the *MENEL Feature Demo* artifact next to `target/gallery/window-grid.png` and
  `window-switcher-error.png` (`make gallery`); layout, texts and colours match.
- `.claude/skills/devlog/scripts/verify.sh --base develop`.

## Notes and follow-ups

- V1 still waits for the owner's real screenshots at 100 % and 150 % scaling.
