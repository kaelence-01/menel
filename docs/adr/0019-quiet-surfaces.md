# ADR-0019 — Quiet surfaces: neutral palette, fewer borders, discreet focus

- **Status:** Accepted
- **Date:** 2026-12-15
- **Amends:** [ADR-0009](0009-ui-design-system.md) (token values and the card rule)

## Context

ADR-0009 put every colour and size in `view/theme.rs` and every shape in `view/ui/`. The chrome
built on it works, but in daily use it reads as busy and tiring:

- every region is a bordered card: the sidebar, each project block inside it, every pane, the
  attention card, the resources card, every Settings column. Status chips, `kbd`, buttons and the
  layout presets add their own outlines, so the window shows borders inside borders;
- the surfaces are blue-tinted (`OBSIDIAN #11151C`, `NEBULA #1B2230`) and the focused pane has a
  2 px CYAN ring even when it is the only pane, so the frame draws the eye before the terminal;
- an empty attention queue still takes 60 % of the right column.

The owner compared the current look with a quieter proposal in the *MENEL Feature Demo*
(Actual / Propuesta switch) and approved the proposal: it is easier on the eyes. The proposal
document also suggested a sage accent; the demo showed that sage sits 6° of hue from DONE and 21°
from WORKING, so focus would read as a status.

## Decision

1. **Neutral palette.** The surface and text tokens keep their names and roles and change value:
   VOID `#101113`, OBSIDIAN `#17191C`, NEBULA `#22262B`, NEBULA_2 `#2B3036`, STAR `#E5E7EB`,
   SILVER `#A1A6AD`, DIM `#80878F` (4.85:1 on OBSIDIAN, so inactive text stays readable). A new
   ELEVATED `#1D2024` is the fill of what floats: palette, switcher, popovers, dropdowns, sheets.
   The status colours, the project palette and CYAN do not change. The chip fills are the status
   colours at 18 % over the new OBSIDIAN.
2. **The terminal sits on its pane.** The pane and the terminal share OBSIDIAN; the terminal
   theme's background follows (`menel-core` `Theme::menel`).
3. **Separate by surface, not by outline.**
   - The sidebar and the right column are drawn on the window background, with no card.
   - A project block has no frame: the block of the focused tab gets an OBSIDIAN fill, every
     block keeps its project-coloured left edge.
   - Panes are OBSIDIAN with a NEBULA hairline; their header has no divider.
   - Section headings, the brand band, the tab bar and the command line lose their divider lines.
   - Cards (`ui::card`) are an OBSIDIAN fill with no border.
   - Controls are fills, not outlines: Secondary buttons, icon buttons and `kbd` are NEBULA with
     no border, the status chip is the status mark and its label in SILVER, and the segmented
     control is one OBSIDIAN track with the selected segment in NEBULA_2.
   - Borders remain only where they carry meaning: fields (CYAN focused, FAILED in error), the
     focus outline, the drop preview, error blocks and floating surfaces.
4. **Discreet focus, CYAN kept.** CYAN stays the accent of the brand and keeps its roles. The
   focused pane is outlined only when more than one pane is shown, with a 1 px CYAN line at
   about 60 % (`FOCUS_SOFT`); the other panes show their title in SILVER. A selected list row is a
   NEBULA fill with no CYAN edge. The bell flash keeps its 2 px WAITING ring.
5. **Radii** grow a little: CONTROL 6, CARD 8.
6. **An empty attention queue takes one line;** the resources section moves up under it.
7. **Section titles in sentence case** (phase 2, 2026-12-15). Section headings, form group
   titles and switcher headings are written as given (*Projects*, *Session*) in SECTION, now
   12 px Medium without tracking. Capitals stay only for the palette's prompt (`text::PROMPT`)
   and the wordmark.
8. **A form error sits under its field** (phase 2, 2026-12-15). The Settings form turns each
   validation error into plain words (*Another session already has this name.*), with a valid
   name to try when a name breaks the rule, and draws it in FAILED under the field it is about;
   its row grows to make room. The footer then says *Fix the field in red to save.*, or which
   session needs a fix when the field is on another row. An error the form cannot place keeps
   the file's wording in the footer. While the draft does not render, the TOML column says *last
   valid version* instead of *live*.

### Amendment: neutral grey (2026-12-24)

The surfaces above were still nearly black, with blue 3 to 11 points over red, and users read the
window as dark blue. The owner chose a lighter palette of pure greys with muted colours. Token
names, roles and rules 2 to 8 do not change; the values do:

| Tokens | Values |
| --- | --- |
| VOID, OBSIDIAN, ELEVATED, NEBULA, NEBULA_2 | `#292929`, `#303030`, `#383838`, `#444444`, `#4E4E4E` |
| STAR, SILVER, DIM | `#E3E3E3`, `#C0C0C0`, `#B2B2B2` |
| CYAN | `#8FBBC0` |
| WAITING, DONE, FAILED | `#CFAE74`, `#9DBD8E`, `#E8A59E` |
| WORKING | `#5DB5A8`, as before |

- Text, accent and status colours keep 4.5:1 on VOID, OBSIDIAN and ELEVATED.
- The chip fills are the status colours at 15 % over OBSIDIAN; at 18 % the chip text fell under
  4.5:1.
- The new DONE is yellower, 23° from the project colour Lime. No hue between WAITING and DONE is
  35° from both, so Lime moves to `#B4C266` and the rule of
  [ADR-0012](0012-projects-and-tabs.md) §5 becomes 30°.
- The other project colours get lighter with the same hue, and their tint goes from alpha 56 to
  40, so the initials of a monogram stay at 4.5:1 on it.
- The app icon keeps the brand's cyan.

## Consequences

- The whole window changes through tokens and a handful of components; screens keep their
  structure. The UI gallery is the before/after record.
- Tests that pinned the old outlines (the CYAN row edge, the chip border) change with them.
- `docs/product/ui.md` describes the new rules.
- Phase 2 added decisions 7 and 8. The custom title bar with the tabs in it is not in this
  decision: it needs its own ADR (window dragging, resizing and Windows 11 snap layouts).

## Alternatives considered

- **Sage accent (`#91B5A3`).** Calmer than CYAN, but too close to DONE and WORKING, and it moves
  the brand. Using CYAN less does the same work.
- **Keep the cards and only darken the borders.** Still one box per region; the comparison in the
  demo showed the calm comes from removing the boxes, not from their colour.

## Revisit if

- A light theme is requested: the roles stay, a second set of values replaces these.
- Users miss the stronger focus outline on wide multi-pane layouts.
