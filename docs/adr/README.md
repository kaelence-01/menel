# Architecture Decision Records

Each ADR records one decision: its context, the decision, its consequences and when to revisit
it. Accepted ADRs are not rewritten; a later ADR supersedes them.

| ADR | Title | Status | Milestone |
| --- | --- | --- | --- |
| [0000](0000-license.md) | License: Apache-2.0 | Accepted | M0 |
| [0001](0001-rust.md) | Core language: Rust | Accepted | M0 (confirmed by the M2 spike) |
| 0002 | WSL2 session transport: ConPTY vs `menel-guest` | Pending | End of M2 |
| [0003](0003-vt-parser.md) | VT parser: reuse `alacritty_terminal` | Accepted | M0 (confirmed by M3 snapshots) |
| 0004 | Window, UI and renderer: `winit` + `wgpu` vs GPUI | Pending | Start of M4 |
| [0005](0005-agent-session.md) | Definition of "agent session" | Draft (v0) | v0 in M0, v1 in M2 |
| [0006](0006-cross-platform.md) | Cross-platform: portable by design, Windows first | Accepted | M0 |

## Template

```markdown
# ADR-NNNN — Title

- **Status:** Proposed | Accepted | Superseded by ADR-XXXX
- **Date:** YYYY-MM-DD

## Context
## Decision
## Consequences
## Alternatives considered
## Revisit if
```
