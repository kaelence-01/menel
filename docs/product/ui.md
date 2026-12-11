# MENEL UI design system

How MENEL's interface is built, and how to add to it without drifting from the identity. The
decision is [ADR-0009](../adr/0009-ui-design-system.md); the brand itself is the Notion page
*MENEL — Identidad de marca*; the approved target is the canvas *MENEL UI — propuesta de sistema
de diseño*.

## Principles

1. **The terminal is the content.** The terminal sits on VOID. The chrome around it stays
   quiet, and the side panels can be hidden.
2. **Cyan is functional.** CYAN marks focus, the one main action, links and the symbol. It is
   never decoration.
3. **A status is colour + shape + label**, all derived from one `Dot`. Nothing relies on colour
   alone, and the UI must read in black and white.
4. **Words in Inter, numbers and identifiers in JetBrains Mono, only the wordmark in Space
   Grotesk.**
5. **No decorative stars, gradients or glows** (brand rules).

## Where things live

| Layer | Path | Holds |
| --- | --- | --- |
| Tokens | `crates/menel/src/view/theme.rs` | colours, `space`, `radius`, `size`, `text` roles, `status_color`, `status_icon` |
| Primitives | `crates/menel/src/view/canvas.rs` | `fill`, `fill_bordered`, `ring`, `icon`, `text`, `text_right`, `text_centred`, `set_popup`, hit regions |
| Components | `crates/menel/src/view/ui/` | `card`, `section_heading`, `status_mark`, `status_chip`, `button`, `icon_button`, `badge`, `kbd`, `monogram`, `meter`, `sparkline`, `list_row`, `lockup`, `tab`, `segmented`, `drop_preview`, `direction_picker` |
| Screens | `crates/menel/src/view/*.rs` | sidebar (with the brand band and the version mark), panes, right panel, palette, search, update dialog, command line |
| Renderer | `crates/menel-render` | bundled fonts (`assets/fonts/`), weights and tracking, borders, vector icons (`icons.rs`) |

## Tokens

- **Colours:**
  - VOID, OBSIDIAN, NEBULA, NEBULA_2 for surfaces;
  - STAR and SILVER for text;
  - DIM for inactive marks;
  - CYAN as the accent;
  - WORKING, WAITING, DONE, FAILED and IDLE for status;
  - SCRIM behind dialogs;
  - the project palette (below).
- **Project palette** ([ADR-0012](../adr/0012-projects-and-tabs.md)): `PROJECT_PERIWINKLE`,
  `PROJECT_LILAC`, `PROJECT_VIOLET`, `PROJECT_ORCHID` and `PROJECT_LIME` identify a project by its
  monogram, the left edge of its sidebar block and the top edge of its pane headers. Each is at
  least 35° of hue away from CYAN and every status colour and has 4.5:1 contrast on OBSIDIAN (a
  test in `theme.rs` checks both). A project colour never replaces a status colour or shape, and
  focus stays CYAN. Fills and guide lines use it at low alpha (`project_tint`).
- **Spacing** (`space`): 4, 6, 8, 10, 16, 24.
- **Radius** (`radius`): CONTROL 4, CARD 6.
- **Text roles** (`text`): BRAND, TITLE, BODY, LABEL, META, SECTION and DATA. Change only the
  colour of a role (`text::META.color(WAITING)`); if no role fits, add one to `theme.rs`.

| Status | Colour | Shape |
| --- | --- | --- |
| Starting | CYAN | ring |
| Working | WORKING | dot |
| Waiting | WAITING | square |
| Idle | IDLE | ring |
| Done | DONE | dot |
| Failed | FAILED | triangle |
| Shell (no agent) | CYAN | small dot |
| Ended | DIM | open square |

## Window layout

There is no header band: the cards start right under the window's title bar, so the terminals
get the height.

- The sidebar opens with the **brand band** (`size::BRAND_H`): lockup, version mark and
  workspace name. The name is dropped when the version mark leaves no room for it.
- The **command line** at the bottom holds *Run a command* on the left, banners in the middle,
  and on the right the host status, MENEL's own usage and the Panel button. The Grid/Focus button left the command line: the tab
  bar replaces it.
- The **tab bar** (`size::TAB_BAR_H`) sits above the panes ([ADR-0013](../adr/0013-project-layouts.md))
  with a NEBULA line under it. From the left: the **project pill** (monogram tile and name in
  TITLE; *Sessions* without colour for the ungrouped project) and one **tab** per session of the
  project: status mark, name, `↳` before a sub-agent, STAR text and a CYAN underline when focused,
  SILVER otherwise. A tab that is not in the layout (hidden) is drawn in DIM, and keeps its status
  shape. The focused tab also shows `×`, which closes it like `Ctrl+Shift+W`. A `+` after the last
  tab opens a new tab in the project. On the right, the **preset switcher** (Focus, Main + stack,
  Columns, Grid) with the current preset bordered in CYAN; a layout the user shaped by hand shows
  a *Custom* mark before it and no preset selected. When the tabs do not fit, `+N` stands for
  those left out, earlier tabs first; the focused tab, the pill and the switcher always stay.
  `Ctrl+Shift+G` cycles the presets. Dragging a tab **along the bar** reorders the project's
  top-level tabs: a CYAN vertical mark shows where it will land, and no drop preview is shown
  over the panes meanwhile. Sub-agents move with their parent. The sidebar, the tab bar and the
  presets use the same order, and it is saved with the layouts.
- Shortcuts are listed in the palette, not on screen. `Ctrl+Shift+T` opens **New tab here**: a
  new shell in the project and folder of the focused tab.
- **Arranging panes.** Any of these turns the layout into Custom.
  - *Dock:* drag a pane header, or a tab of the tab bar, over another pane. A drop preview (CYAN
    at low alpha with a CYAN border) shows the result: the four edge bands, a quarter of the pane
    each, dock beside that pane and preview its half on that side; the centre swaps the two panes
    and previews the whole pane. A hidden tab dropped on an edge joins the layout, on the centre
    it takes the pane's place. Dropping anywhere else, or on the dragged pane itself, cancels. A
    press that moves less than 4 px is a plain click. Docking is refused when it would show more
    than six panes or push one below the minimum.
  - *Dividers:* the gap between two panes is a handle; the pointer becomes a resize arrow over
    it. The panes follow the pointer at once, but the terminals keep their size until the mouse
    button is released, then each changed pane resizes once. A pane never gets smaller than 20
    columns by 5 rows.
  - *Keyboard:* `Alt+←↑→↓` moves the focus to the neighbouring pane in that direction (nothing
    happens at an edge). `Alt+Shift+←↑→↓` moves the focused pane's divider on that side by one
    step, 2 columns sideways or 1 row vertically, and turns the layout into Custom. A key has no
    release, so the terminals are resized 300 ms after the last press. These chords no longer
    reach the program in the pane; every other `Alt` chord still does.
  - *Split:* `Ctrl+Shift+D` (also **Split pane** in the palette) covers the focused pane with a
    SCRIM and a pad of four arrows. The arrow keys or a click on an arrow open a new tab like
    **New tab here** on that side of the pane; `Esc` or a click elsewhere cancels, and no key
    reaches the terminal meanwhile.
- The sidebar is headed **Projects** (with `+ New` for an ungrouped session) and holds one
  **block** per project: a rounded card on a slightly lighter fill, with a NEBULA_2 border when
  it holds the focused tab and a left edge in the project colour. The block header has a chevron
  (`▾` open, `▸` collapsed), the monogram tile, the name with `N tabs` in META, and a `+` that
  opens a new tab in that project. An open block shows a summary line (`2 working`, `1 waiting`,
  each with its status mark) and its tabs as rows, with sub-agents indented under their parent
  and a thin guide line in the project colour. A collapsed block shows one status mark per tab
  (eight at most, then `+N`) and no rows. Sessions without a project form the last block,
  **Sessions**, without colour, monogram or `+`. `▲ N more` and `▼ N more` count only rows of
  open blocks.
- A **pane header** names its session from the fields: `group › name` in TITLE. A tab of a
  project also has a top edge in the project colour (under the focus ring, which stays CYAN) and
  a small monogram before the name. The window title a program sets (Claude Code puts a summary
  of its conversation there) follows in META and never replaces the name. Then come the folder,
  the status chip, the agent and the metrics. A narrow pane drops the metrics first, then the
  agent, the program title and the folder; the monogram, the name and the chip stay.

## The version mark and the update dialog

The installed version sits right after the wordmark in DIM (`v0.1.0`), in the brand band at the
top of the sidebar. It is the only place the app talks about updates on its own ([ADR-0010](../adr/0010-in-app-updates.md)):
a newer release turns it into `v0.1.0 → v0.2.0` with a CYAN dot, progress (`↓ v0.2.0 · 42%`)
replaces it while installing, and a failure reads *Update failed* in FAILED. Nothing opens by itself; a click opens
the dialog, a small card on the popup layer with one Primary button.

## Adding or changing a screen

1. Lay it out with `size` and `space` tokens. Cards are separated by `size::GAP`.
2. Anything drawn on top of a terminal pane (a dialog, a bar over a pane) goes to the popup
   layer: `c.set_popup(true)` before drawing it. The chrome layer is drawn under the terminal
   grids.
3. Build it from components: a `card` with a `section_heading`, rows with `list_row`, states with
   `status_chip`, actions with `button` (one `Primary` per card at most).
4. If you need something twice and no component covers it, add a component to `view/ui/` with a
   test and an entry in the catalogue (`ui::catalogue`).
5. Check the result in the gallery: `menel --gallery <dir>` writes PNGs of the window and the
   catalogue. Compare them before and after the change.
6. `make ci`. The test `view::lint::view_code_uses_tokens` fails on a colour literal or a raw
   pixel size in view code outside `theme.rs`. Its legacy allowlist is empty and stays empty.

## Not yet

- **Light theme.** Tokens are named by role, so a second palette can replace the values.
- **The `.exe` icon resource.** It comes with the installer (ADR-0008). The window icon is
  already drawn from the symbol.
