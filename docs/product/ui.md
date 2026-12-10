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
| Components | `crates/menel/src/view/ui/` | `card`, `section_heading`, `status_mark`, `status_chip`, `button`, `badge`, `kbd`, `meter`, `sparkline`, `list_row`, `lockup` |
| Screens | `crates/menel/src/view/*.rs` | sidebar (with the brand band and the version mark), panes, right panel, palette, search, update dialog, command line |
| Renderer | `crates/menel-render` | bundled fonts (`assets/fonts/`), weights and tracking, borders, vector icons (`icons.rs`) |

## Tokens

- **Colours:**
  - VOID, OBSIDIAN, NEBULA, NEBULA_2 for surfaces;
  - STAR and SILVER for text;
  - DIM for inactive marks;
  - CYAN as the accent;
  - WORKING, WAITING, DONE, FAILED and IDLE for status;
  - SCRIM behind dialogs.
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
  and on the right the host status, MENEL's own usage and the Grid/Focus and Panel buttons.
- Shortcuts are listed in the palette, not on screen.
- A **pane header** names its session the way the sidebar does: `group › name` in TITLE. The
  window title a program sets (Claude Code puts a summary of its conversation there) follows in
  META and never replaces the name. Then come the folder, the status chip, the agent and the
  metrics. A narrow pane drops the metrics first, then the agent, the program title and the
  folder; the name and the chip stay.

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
