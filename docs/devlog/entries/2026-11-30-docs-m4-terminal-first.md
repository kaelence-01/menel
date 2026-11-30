---
date: 2026-11-30
branch: docs/m4-terminal-first
type: docs
author: Marcos Ramos
agents: "claude:orchestrator"
pr: pending
version: unreleased
---

# M4 is a working terminal, calibration moves to M5, and comments only when needed

## What changes

**Roadmap**

- The roadmap gives M4 a new goal: a terminal that works for real daily use, with everyday
  utilities easy to reach. Its gate is now two weeks as the owner's main terminal with nothing
  blocking, plus a workspace that restores in one command. It no longer asks for 3–4 agents or
  calibrated detection.
- Calibrating agent detection with real agents moves to M5. M5's goal and gate now include it,
  and a new M5 checklist starts with it.
- The M4 checklist replaces the calibration item with two open items: fix what gets in the way
  during daily use, and make everyday utilities easy to reach. Both come from the owner's notes.
- The alpha guide describes the gate the same way. Its notes list now covers missing or awkward
  utilities, and says that notes on agent state feed the M5 calibration.
- The ADR index now says ADR-0005 becomes final with the M5 calibration.

**Comments**

- New `comments` skill (`.claude/skills/comments/SKILL.md`). Comment only what the code cannot
  say: why, invariants, units and edge cases, `// SAFETY:` on `unsafe`, and non-obvious public
  behaviour. No line-by-line narration. No doc comments on items whose name and type already say
  it all.
- `CLAUDE.md` gets a short *Comments* section that points to the skill. `.claude/delegar.json`
  adds the skill to the instructions every implementer reads.
- The workspace lint `missing_docs = "warn"` is removed from `Cargo.toml`. With clippy on
  `-D warnings`, it forced a `///` on every public item, down to each enum variant and field.
- Existing code and comments stay as they are. The rule applies to new and changed code.

## Why

The owner wants MENEL to work well as a plain terminal before spending time on agent features.
Capturing calibration traces takes about 20 minutes of manual scenarios per agent, and it does
nothing for an alpha that is not yet the owner's daily terminal. Agents still run in MENEL as
ordinary programs. The detector and the calibration tooling stay as they are.

The code had a comment on almost every item, and many only repeat the name, such as
"A message arrived." on `Recv::Msg`. That is reading noise, and those comments go stale when the
code changes. Agents don't need it either, because they read the code. What helps people and
agents alike is the reason behind a choice and the rules that must hold. The `missing_docs` lint
was what forced the noise, so a rule without removing it would have failed CI.

## Files and areas

- `docs/roadmap.md`: M4 and M5 rows, M3/M4 checklists, new M5 checklist
- `docs/guide/alpha.md`: gate description and the notes list
- `docs/adr/README.md`: ADR-0005 milestone column
- `.claude/skills/comments/SKILL.md` (new), `CLAUDE.md`, `.claude/delegar.json`
- `Cargo.toml`: `[workspace.lints.rust]`

## How to test

`make ci`. With the lint gone, the build has nothing new to warn about, and the existing docs
still compile. Read the M4 and M5 rows and checklists in `docs/roadmap.md`.

## Notes and follow-ups

- The "Known limits of the alpha" in `docs/guide/alpha.md` look out of date: copying with
  scrollback, mouse drag reports and sidebar scrolling shipped in the alpha polish branch.
  Check them against the app in the next M4 branch.
- The next M4 work is a list of problems and missing utilities from the owner's daily use.
- No clippy lint checks `// SAFETY:` comments yet (`clippy::undocumented_unsafe_blocks`). It
  could be turned on later if the existing `unsafe` blocks already follow it.
