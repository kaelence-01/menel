---
date: 2026-12-10
branch: feature/session-groups
type: feat
author: Marcos Ramos
agents: claude
pr: pending
version: unreleased
---

# Projects and tabs (session groups, phase 1)

## What changes

- ADR-0012 (proposed): sessions get `group`, `parent`, `declared` and `color` in the protocol,
  which moves to version 3. The `<workspace>/<session>` naming convention goes away.
- Sub-agents: `menel-cli spawn --parent "$MENEL_SESSION_ID"` opens a tab under the session that
  ran it, in its project and folder.
- Projects get a colour from a five-entry palette added to the design system, picked from the
  name or set with `color` in `menel.toml`.
- The sidebar becomes a tree of collapsible project blocks, with sub-agents below their parent
  and a "new tab here" action.

## Why

Groups existed only inside session names, so sessions opened outside `menel-cli up` could not
join a project, and an orchestrator's sub-agents appeared as unrelated sessions. The owner
validated the target design in the MENEL Feature Demo and accepted that the update to protocol
v3 ends the running sessions once.

## Files and areas

- `docs/adr/0012-projects-and-tabs.md`, `docs/adr/README.md`.

## How to test

- Review ADR-0012 before the implementation starts.

## Notes and follow-ups

- Implementation follows ADR approval: `menel-ipc` + `menel-host` (fields, rules, state
  migration), `menel-workspace` + `menel-cli` (`up`/`down`, `spawn --group/--parent`, `ls`),
  and the UI (sidebar tree, colours, new tab here).
- Phase 2 (per-project layouts) and phase 3 (Git) get their own ADRs.
