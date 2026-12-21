# ADR-0013 — Project layouts: split trees, presets, a tab bar, and the PTY resize on release

- **Status:** Accepted (built in v0.2.0); the Main + stack preset (§2, and §3 for it) amended by
  [ADR-0022](0022-main-stack-follows-the-focused-tree.md)
- **Date:** 2026-12-11

## Context

After [ADR-0012](0012-projects-and-tabs.md), sessions belong to projects and the sidebar shows
them as a tree. The centre of the window still has two fixed modes (`LayoutMode::Focus` and
`LayoutMode::Grid`, `view/geometry.rs`). Grid shows the focused session and the ones after it by
id, at most four, in a 2×2 grid. The user cannot choose which tabs are side by side, give one
more room, or keep a different arrangement per project. Sessions that are not shown are detached
(`ClientMsg::Detach`), so they cost the UI nothing while they keep running in the host.

A pane's terminal size follows its rectangle: every change sends `ClientMsg::Resize`, and the
program redraws. A drag that sends a resize on every pointer move makes TUIs such as Claude Code
reflow dozens of times and garbles their output while the drag lasts.

The owner validated the target behaviour in the *MENEL Feature Demo* artifact and decided
(2026-12-11):

- layouts are saved in a local UI file, one per project name, with no protocol change;
- `Ctrl+Shift+D` splits the focused pane and opens a direction picker (`Ctrl+Shift+\` needs AltGr
  on Latin American keyboards);
- the project's tab bar above the panes is part of this phase.

This is phase 2 of the plan for projects, tabs, layouts and Git.

## Decision

### 1. One layout per project, in the UI only

- Each project (the ungrouped sessions count as one project, the empty name) has its own
  **layout**. The centre shows the layout of the **focused tab's project**. Focusing a tab of
  another project, from the sidebar or the keyboard, switches the centre to that project's
  layout.
- A layout is an **n-ary split tree**: a node is a leaf (one tab) or a split with a direction
  (row or column), two or more children and one weight per child (weights add up to 1). After
  every change the tree is normalised: a split with one child is replaced by the child, a child
  split in its parent's direction is merged into the parent, and weights are rescaled.
- The tree lives in a pure module, `crates/menel/src/layout.rs`, with no drawing and no I/O, so
  its operations are unit-tested: build from a preset, insert beside a leaf, remove, swap, move a
  divider, find the neighbour in a direction, and compute rectangles for an area.
- The host does not know about layouts. No protocol change: sessions are not ended by this
  update.

### 2. Presets and the custom layout

- **Presets:** Focus (the focused tab alone), Main + stack (the first tab on the left at 58 % of
  the width, the others stacked on the right), Columns (side by side), Grid (rows of two). Tabs
  are placed in tab order (§5).
- While a project uses a preset, the layout follows its tabs: new tabs and sub-agents are placed
  automatically, and a tab that closes leaves the layout.
- Splitting, docking, swapping or moving a divider turns the layout into **Custom**. A Custom
  layout keeps its shape. A tab opened from a pane (a split, "New tab here", or a sub-agent of a
  visible tab) is inserted next to its source: in the chosen direction for a split, below it
  otherwise. Other new tabs start hidden. Choosing a preset discards the custom layout.
- `Ctrl+Shift+G`, which toggles Focus and Grid today, cycles the four presets.
- At most **six panes** are shown at once. A pane is never smaller than **20 columns × 5 rows**:
  a preset that cannot give every tab that much shows fewer of them, and the rest stay hidden.

### 3. Hidden tabs

- A tab that is not in the layout is **hidden**: detached, as non-visible sessions are today.
  It keeps running and keeps its status in the sidebar and the tab bar.
- Clicking a hidden tab, in the tab bar or the sidebar, puts it **in the focused pane's place**,
  and that tab becomes hidden. Focus shows it alone. To show it beside other panes, drag it onto
  a pane (§4).

### 4. Interactions

- **Split:** `Ctrl+Shift+D` (also a palette command) opens a direction picker over the focused
  pane. The arrow keys or a click choose left, right, up or down, and `Esc` cancels. A new tab
  then opens as "New tab here" (ADR-0012), on that side of the focused pane.
- **Dock:** dragging a pane header, or a tab from the tab bar, over a pane shows a drop preview
  (CYAN at low alpha). The four edge bands of a pane (a quarter of its width or height each)
  dock the tab beside it, and the centre swaps the two tabs. Dropping outside every pane cancels.
- **Divider:** the `size::GAP` space between two panes is a divider. Dragging it shows the new
  rectangles at once. The terminal grids keep their size during the drag: a growing pane is
  padded and a shrinking pane is clipped. **On release**, each changed pane sends exactly one
  `Resize`. Dividers stop at the 20 × 5 minimum.
- **Keyboard:** `Alt+←↑→↓` moves the focus to the neighbouring pane in that direction, and
  `Alt+Shift+←↑→↓` moves the focused pane's divider on that side by one step (2 columns or 1
  row). With no release event, the keyboard resize is sent 300 ms after the last key press. These
  keys stop reaching the program in the pane. Today every `Alt` chord goes to the program
  (`keys.rs`), so `ui.md` lists them as MENEL's.
- A window resize keeps today's behaviour.

### 5. The tab bar

- A band above the panes (new token, about `size::PANE_HEADER_H` high) shows, from left to right:
  - the **project pill**: monogram and name in the project colour (ADR-0012);
  - one **tab** per session of the project: status mark, name, `↳` before a sub-agent, dimmed
    when hidden, a CYAN underline on the focused one, and `×` on hover;
  - `+` for "New tab here";
  - on the right, the **preset switcher** (Focus, Main + stack, Columns, Grid) and a Custom mark
    when the layout is custom.
- The Grid/Focus button in the command line goes away: the tab bar replaces it.
- **×** closes the tab the same way `Ctrl+Shift+W` does, including its confirmation for a
  running session.
- **Reordering:** dragging a tab along the bar reorders the project's top-level tabs. Sub-agents
  move with their parent. The same order is used by the sidebar, by the tab bar and by the
  presets, so the three never disagree. Without a saved order, tabs follow ADR-0012 (by id).

### 6. Saving

- `layouts.json` lives in the same folder as the saved zoom (`config::zoom_path`). It holds one
  entry per project name: the preset or the custom tree, its weights, and the tab order.
- A tab is saved as its session id **and** its name. On load, a leaf takes the session with the
  same id and name. Otherwise it takes the session of that project with that name, which
  restores a layout after a host restart (declared sessions keep their names). Otherwise the leaf
  is dropped. A layout with no leaf left falls back to its preset.
- The file is written atomically (temp file and rename), at most once a second while the layout
  changes, and when the app closes. An unreadable file is ignored and logged. A layout is a
  convenience, never a reason to fail.

### 7. Design system

New components in `view/ui/`, shown in the catalogue: tab, segmented control (the preset
switcher), drop preview, direction picker. They use the ADR-0009 tokens. Focus stays CYAN, and
status keeps its own colour and shape.

## Consequences

- Each project keeps its own arrangement, and agents working in parallel can sit side by side in
  the proportions the user wants.
- Programs redraw once per drag instead of once per pointer move.
- No protocol change: the update keeps the running sessions (ADR-0010).
- The centre loses one band of height to the tab bar.
- `Alt+arrows` and `Alt+Shift+arrows` no longer reach programs inside MENEL.
- Layouts are per machine: another UI on another machine starts from the presets.
- Window and pane geometry move from fixed cases in `geometry.rs` to the tree. The existing
  geometry tests become layout tests.

## Alternatives considered

| Option | Why not |
| --- | --- |
| Save layouts in the host and share them between UIs | Needs new protocol messages, and a protocol bump ends sessions; rejected by the owner. |
| Resize the PTY live while dragging (today's behaviour) | Programs reflow on every pointer move: wasted CPU and garbled agent output during the drag. |
| A binary split tree | Simpler arithmetic, but three equal columns need nested splits with 1/3 and 1/2 weights, which drift when dragged. |
| Only fixed presets, no docking or dividers | Simpler, but it does not let the user arrange parallel agents, the core of the product (vision.md). |
| `Ctrl+Shift+\` or `Alt+S` to split | The first needs AltGr on Latin American keyboards. The second collides with programs that use `Alt+letter`. |

## Revisit if

- More than six panes turn out to be needed (large monitors).
- Several MENEL windows arrive: layouts would belong to a window, not only to a project.
- A layout should follow the user across machines: move it to the host (a protocol change).
- Programs that need `Alt+arrows` (for example some editors) become a real complaint: make the
  modifier configurable.
