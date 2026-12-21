# ADR-0022 — Main + stack follows the focused session's tree

- **Status:** Accepted (2026-12-21); built on `feature/main-stack-tree`
- **Date:** 2026-12-21
- **Amends:** [ADR-0013](0013-project-layouts.md) §2 (the Main + stack preset) and §3 for that
  preset
- **Follows:** [ADR-0012](0012-projects-and-tabs.md) (`parent`), [ADR-0016](0016-workspace-trees-and-home.md)
  (`parent` in `menel.toml`)

## Context

A project can hold several trees of sessions: roots, each with its children (`parent`, from
`menel-cli spawn --parent` or `parent = "…"` in `menel.toml`). The owner's workspace
`portal-cliente` has two roots:

```toml
[[session]]
name = "portal-main"

[[session]]
name = "terminal-session"

[[session]]
name = "api"
parent = "terminal-session"

[[session]]
name = "web"
parent = "terminal-session"
```

With `terminal-session` focused, **Main + stack** puts `portal-main` on the left and stacks
`terminal-session`, `api` and `web` on the right. That is what ADR-0013 §2 says ("the first tab on
the left, the others stacked on the right"), but it is not what the preset is for: the owner
picks Main + stack to see one orchestrator beside its sub-agents. Today that only works for the
first tree of a project.

## Decision

1. **Main + stack shows one tree: the focused session's.** Its root is the focused tab's top
   ancestor inside the project: follow `parent` while the parent is a tab of the same project.
   - The root is the main pane, on the left at 58 % of the width (`MAIN_SHARE`).
   - The stack, on the right, holds the root's descendants in sidebar order (depth first, as the
     sidebar and the tab bar list them). Grandchildren count.
   - The project's other trees are **hidden** (ADR-0013 §3): they keep running and keep their
     status in the sidebar and the tab bar.
2. **A root without children is shown alone**, as Focus would show it.
3. **The pane limits stay** (ADR-0013 §2): at most six panes and none smaller than 20 × 5. When
   the tree does not fit, the last descendants in sidebar order are left out, except the focused
   tab, which is always shown (it takes the last pane's place, as today).
4. **Focus picks the tree.** Focusing a tab of the same tree, in a pane, the tab bar or the
   sidebar, keeps the layout. Focusing a tab of another tree (or a hidden tab of the same tree)
   rebuilds the layout around that tab's tree. For this preset this replaces ADR-0013 §3's "puts
   it in the focused pane's place".
5. **The tree follows its tabs** like any preset: a sub-agent spawned under the root or a
   descendant joins the stack; a tab that closes leaves it. If the root ends and is closed, its
   children become roots of their own trees (their parent is no longer a tab of the project).
6. **Unchanged:** Focus, Columns and Grid still use every tab of the project in sidebar order.
   Custom layouts keep their shape. Ungrouped sessions (*Sessions*) follow the same rule with
   their own `parent`.
7. **No protocol or file change.** `parent` is already on `SessionInfo`; the saved layout stores
   only the preset name, so saved layouts load as before.

## Consequences

- In `portal-cliente`, focusing `terminal-session`, `api` or `web` with Main + stack shows
  `terminal-session` | `api` / `web`; focusing `portal-main` shows `portal-main` alone.
- `layout::build` stays pure and order-based: the state passes it the focused tree's tabs, root
  first, instead of all of the project's tabs. The tree walk lives next to `project_tabs` in
  `state.rs`, with unit tests for two roots, grandchildren, a root alone, a closed root and a
  tree larger than six panes.
- A project with a single tree behaves as today, since its first tab is its root.
- The tab bar still lists every tab of the project; the other trees' tabs show as hidden (dimmed).
- Gallery: a Main + stack scene with two trees, the second one focused (`make gallery-diff`).
- `docs/product/ui.md` and the guide describe the preset as "the focused tree"; the *MENEL
  Feature Demo* changes its Main + stack the same way.

## Alternatives considered

- **Main = focused root, stack = its children, then the other roots if they fit.** Rejected by the
  owner: the point is to see one orchestrator with its sub-agents only.
- **Make Columns and Grid follow the tree too.** Rejected: they stay the way to see the whole
  project at once, and with Main + stack the owner has both views.
- **Main = the focused tab itself, stack = its children.** Focusing a sub-agent would then show
  it as the main pane with no stack, and the layout would jump while moving between the
  orchestrator and its sub-agents.

## Revisit if

- Trees get deeper than two levels in practice and the stack needs grouping by sub-tree.
- A project needs two trees side by side often enough to deserve its own preset.
