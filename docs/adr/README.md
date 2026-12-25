# Architecture Decision Records

Each ADR records one decision: its context, the decision, its consequences and when to revisit
it. Accepted ADRs are not rewritten; a later ADR supersedes them.

| ADR | Title | Status | Milestone |
| --- | --- | --- | --- |
| [0000](0000-license.md) | License: Apache-2.0 | Accepted | M0 |
| [0001](0001-rust.md) | Core language: Rust | Accepted | M0 (confirmed by the M2 spike) |
| [0002](0002-wsl-transport.md) | WSL2 transport: `menel-guest` first, ConPTY fallback | Accepted | M2 (channel confirmed in M3) |
| [0003](0003-vt-parser.md) | VT parser: reuse `alacritty_terminal` | Accepted | M0 (confirmed by M3 snapshots) |
| [0004](0004-ui-renderer.md) | Window, UI and renderer: `winit` + `wgpu` + `glyphon` | Accepted | M4 |
| [0005](0005-agent-session.md) | Session and agent model | Proposed (v1) | v1 in M2, final with M5 calibration |
| [0006](0006-cross-platform.md) | Cross-platform: portable by design, Windows first | Accepted | M0 |
| [0007](0007-local-ipc-security.md) | Local IPC security: same user, no network listeners | Accepted | M3 |
| [0008](0008-distribution-and-updates.md) | Distribution and updates: tagged releases, MENEL updates itself | Accepted; updates superseded by ADR-0010, installer by ADR-0011 | M4 |
| [0009](0009-ui-design-system.md) | UI design system: tokens, components, bundled fonts and vector marks | Accepted | M4 |
| [0010](0010-in-app-updates.md) | In-app updates: release manifest, quiet version mark, sessions kept when possible | Accepted; where updates are shown superseded by ADR-0017 | M4 (v0.1.0) |
| [0011](0011-windows-setup.md) | Windows setup for the first install: NSIS built on Linux, per user, MENEL does the Path and WSL steps | Accepted | M4 (v0.1.1) |
| [0012](0012-projects-and-tabs.md) | Projects and tabs: `group` and `parent` in the protocol (v3), project colours | Accepted | Session groups, phase 1 |
| [0013](0013-project-layouts.md) | Project layouts: split trees, presets, a tab bar, PTY resize on release | Accepted; Main + stack amended by ADR-0022 | Session groups, phase 2 |
| [0014](0014-git-in-panes.md) | Git in the pane header: host-run git, branch switcher, extensible protocol (v4) | Accepted | Session groups, phase 3 |
| [0015](0015-workspace-editor.md) | Workspace editor: edit and create `menel.toml` from the UI | Accepted; the sheet (§4) superseded by ADR-0017 | Projects from the UI |
| [0016](0016-workspace-trees-and-home.md) | Workspace trees (`parent`), a home folder for workspaces, saving open sessions as a workspace (`Adopt`) | Accepted | Projects from the UI |
| [0017](0017-settings-tab.md) | A Settings tab (workspaces tree + form + live TOML, General) and an update chip in the command line | Accepted | Projects from the UI |
| [0018](0018-restart-finished-sessions.md) | Restarting a finished or lost session in place (`Restart`, `SessionReplaced`, launches in `state.json`) | Accepted | Session lifecycle |
| [0019](0019-quiet-surfaces.md) | Quiet surfaces: neutral palette, fewer borders, discreet focus (amends 0009) | Accepted | UI |
| [0020](0020-integrated-title-bar.md) | Integrated title bar: dark native caption, then tabs in the title bar (amends 0006) | Accepted | UI (after phase 2 of 0019) |
| [0021](0021-sidebar-command-line.md) | The command line moves into the sidebar; compact sidebar; icon-only presets | Proposed | UI (visual roadmap V4) |
| [0022](0022-main-stack-follows-the-focused-tree.md) | Main + stack follows the focused session's tree (amends 0013) | Accepted | Session groups (follow-up) |
| [0023](0023-agent-runs.md) | Agent runs: `run`, `wait`, `screen`, launch templates, run worktrees | Accepted | M5 |
| [0024](0024-appearance-themes.md) | Appearance: themes as data, chosen from Settings (amends 0009, 0019) | Proposed | Visual roadmap |
| [0025](0025-folder-picker.md) | Folder picker for Windows and WSL paths; sessions as cards in the workspace form (amends 0015, 0017) | Accepted | Projects from the UI |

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
