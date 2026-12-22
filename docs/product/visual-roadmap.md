# Visual roadmap

The plan for finishing MENEL's visual redesign: what is done, what is left, in which order, and
the process every visual change follows. Written 2026-12-17.

## Why

The owner found the boxed, blue-tinted UI tiring to look at. The redesign proposal (*MENEL —
Propuesta de evolución del sistema visual*, with herdr as the reference for calm) asks for one
thing: **every element earns its attention, everything else stays in the background**, without
losing density. [ADR-0019](../adr/0019-quiet-surfaces.md) (quiet surfaces) and
[ADR-0020](../adr/0020-integrated-title-bar.md) (integrated title bar) did the foundations. This
roadmap covers the rest of the proposal, checked against the gallery of 2026-12-17.

What stays fixed from those ADRs: CYAN is the accent (the sage of the proposal was rejected),
surfaces are the neutral greys of ADR-0019, and view code takes every colour and size from
`view/theme.rs`.

## Where we are

The proposal's ten acceptance criteria, against the current build:

| # | Criterion | State | What is left |
| --- | --- | --- | --- |
| 1 | No outline around every panel | Mostly | The TOML column in Settings keeps a border; attention items keep a coloured edge |
| 2 | The terminal is the visual focus | Done | — |
| 3 | Secondary elements weigh less, still readable | Partial | Every sidebar row shows memory, CPU % and a sparkline; project actions (`…`, `+`) are always visible |
| 4 | The accent only where it is justified | Partial | Each attention item has a CYAN *Open*; the MENEL row in Resources is CYAN; *Applies after restart* uses WAITING as decoration |
| 5 | Sessions and Settings share one language | Mostly | The Settings category column is mostly empty on *General* and *Updates* |
| 6 | Hover, selected, focused, disabled and error are consistent | Unchecked | No audit yet; disabled is only "DIM text" on buttons |
| 7 | Density is kept | Done | — |
| 8 | Side panels can shrink or hide | Partial | The right column hides (*Panel*); the sidebar is a fixed 240 px and cannot hide or resize |
| 9 | Readable, with a visible keyboard focus | Unchecked | No keyboard-only pass over Settings, the switcher, attention and the palette |
| 10 | No gradients, strong shadows, decorative borders or saturated colours | Done | — |

The proposal's own phases map to this as follows:

| Proposal phase | State |
| --- | --- |
| 1. Foundations (palette, type, radii, borders, contrast) | Done in ADR-0019; the type scale was never audited as a whole |
| 2. Application shell (sidebar, tabs, title bar, panel widths, states) | Title bar and tabs done; sidebar density, panel widths and states left |
| 3. Work area (no CYAN frame, pane header, status, ended sessions, layouts) | Frame and status done; header density and a layout pass left |
| 4. Settings and side panels | Inline errors and the empty attention line done; the rest left |
| 5. Refinement (density, monitors, keyboard, motion, before/after) | Not started |

## Phases

Each phase ends with a gate: the gallery before/after reviewed, `make ci` green, and the owner
checking the real window on Windows. A phase that changes a rule (a token's role, a component's
meaning, layout behaviour, a config key) needs an ADR or an ADR-0019 amendment before the code;
a phase that only applies existing rules does not.

### V0 — Close the title bar

Finish ADR-0020 before touching anything else in the chrome.

- [ ] The owner runs the full app on Windows 11 with the checklist in
  [releasing.md](../guide/releasing.md#manual-checks): snap layouts, drag, resize, two monitors
  with different scale, maximised work area, light system theme.
- [ ] Anything that fails is fixed on a `fix/*` branch.
- [ ] macOS: the double-click on the bar follows the system setting (follow-up of ADR-0020);
  can wait for M8.

**Gate:** the checklist passes on the owner's machine. **Decision needed:** none. **Size:** S.

### V1 — Baseline and tooling

Make "before and after" cheap, so every later phase is judged on the same pictures.

- [x] `make gallery` writes the gallery to a fixed folder (`target/gallery/`), at 1× and 1.5×
  (`<scene>.png` and `<scene>@1.5.png`).
- [x] A script compares two gallery folders and writes a side-by-side page (or lists the scenes
  that changed), so a review does not depend on opening PNGs one by one:
  `scripts/gallery-compare.sh BEFORE AFTER OUT`, and `make gallery-diff [base=<ref>]` for a
  branch against `develop` or any ref (`target/gallery-diff/index.html`).
- [ ] Real screenshots of the current build on the owner's monitor at 100 % and 150 % scaling,
  kept outside the repo next to the original evidence.
- [x] The *MENEL Feature Demo* artifact shows the current build as *Actual*, ready for the next
  proposals: v0.4.2 with its tokens, the integrated title bar, the sidebar command line, Attention
  and Resources, and Git refusing to stash; *Propuesta* is empty until V2.
- [x] Gallery scenes for the states later phases change and that no scene shows yet: a disabled
  button (`window-settings-disabled`), keyboard focus on a field (`window-settings-focus`), an
  ended session (`window-ended`). Hover on a sidebar row has no scene: the app has no hover
  state for sidebar rows yet, so V3 adds the state and its scene together.

**Gate:** one command gives the before/after of any branch. **Decision needed:** none. **Size:** S.

### V2 — Colour discipline

Apply ADR-0019's rule "CYAN marks focus and the one main action" where the build still breaks it.
No new rule, so no ADR.

- [ ] Attention: one main action per item at most. *Open* becomes Secondary; the item's status is
  its status mark and label, not a 3 px coloured edge.
- [ ] Resources: the MENEL row is STAR or SILVER, not CYAN; it is told apart by position and
  the divider above it.
- [ ] Settings: *Applies after restart* and *Changes apply when the session restarts* are SILVER
  hints; WAITING stays for real warnings (a font that is not installed).
- [ ] A test or lint that a view uses CYAN only through the allowed roles (focus, Primary, link,
  symbol), if it can be written without false positives.

**Gate:** in the gallery, CYAN appears only on focus, links, the symbol and at most one Primary
button per view. **Decision needed:** none. **Size:** S.

### V3 — Calmer sidebar

The sidebar is the busiest part of the window after ADR-0019.

- [ ] Project actions (`…`, `+`) show on hover or on the active block; keyboard and the palette
  keep reaching them.
- [ ] Per-row metrics: memory and CPU % stay; the sparkline shows only on hover, on the focused
  session or while the session is working (to be chosen in the demo).
- [ ] Metadata (shell, agent, `native`) in DIM, names in STAR, one alignment grid for icon, name
  and numbers.
- [ ] Hover, selected and focused rows reviewed together.

**Gate:** the owner approves the demo before the code, and the gallery matches it. **Decision
needed:** which metrics stay visible (an ADR-0019 amendment). **Size:** M.

### V4 — Panels that fit the work

The proposal's "adaptable" section: the user decides how much chrome is on screen.

- [ ] Hide and show the sidebar (shortcut and palette command), like *Panel* does for the right
  column.
- [ ] Drag to resize the sidebar and the right column, within a minimum and maximum, remembered
  across restarts.
- [ ] Resources follows Attention instead of being pinned to the bottom of the right column.
- [ ] *Focus* layout: decide whether it also hides the side panels.

**Gate:** widths and visibility survive a restart; the narrow-window scenes still fit. **Decision
needed:** shortcuts, where widths are stored (state or `config.toml`) and the *Focus* behaviour;
new ADR (panel layout). **Size:** M–L.

### V5 — Work area

- [ ] Pane header: name, folder and status always; branch, ahead/behind and agent drop first when
  the pane is narrow, in a fixed order.
- [ ] Grid and columns: check that the project-coloured top edge and the focus line do not add up
  to too many coloured lines; keep only one if they do.
- [ ] Ended sessions: the screen says what happened in one line and offers *Restart* and *Close*
  ([ADR-0018](../adr/0018-restart-finished-sessions.md)), with nothing else drawn.
- [ ] A pass over *Focus*, *Main + stack*, *Columns* and *Grid* at 1280×720 and 1920×1080.

**Gate:** gallery and real window at both sizes. **Decision needed:** the header drop order.
**Size:** M.

### V6 — Settings

- [ ] The category column is only as wide as its tabs on *General* and *Updates*, or the tabs move
  above the form; the free space goes to the form.
- [ ] The TOML column loses its border and sits on its surface like the other columns.
- [ ] One action zone: status on the left, buttons on the right, in the same place on every
  category.
- [ ] Inputs, selects and switches: same height, padding and focus treatment everywhere.

**Gate:** every Settings scene in the gallery, before/after. **Decision needed:** where the
category tabs go. **Size:** M.

### V7 — Keyboard and accessibility

Needed before the public beta (M6).

- [ ] Keyboard-only pass over Settings, the switcher, the palette, attention and dialogs: every
  control is reachable, the focus is always visible, Esc and Enter behave the same everywhere.
- [ ] A disabled state as a token role (text and fill), used by buttons, fields and rows.
- [ ] The contrast test also covers status colours on their chip fills and text on ELEVATED.
- [ ] UI scale at 100, 125, 150 and 200 %: nothing clipped, no text under 11 px at 100 %.
- [ ] Nothing relies on colour alone (already a principle; checked by looking at the gallery in
  greyscale).

**Gate:** the keyboard checklist passes on Windows; contrast tests green. **Decision needed:**
none, unless the pass finds missing shortcuts. **Size:** M.

### V8 — Refinement

- [ ] Type scale audit: body 13–14 px, metadata 11–12 px, titles 14–16 px; Regular and Medium for
  almost everything. Adjust the `text` roles, not single screens.
- [ ] Spacing and density pass with the owner on their monitor.
- [ ] Final before/after against the 2026-12-15 evidence, same window sizes.
- [ ] `docs/product/ui.md` and the Feature Demo updated to the final state.

**Gate:** the owner signs off the redesign as finished. **Size:** S–M.

### Later

- **Light theme.** Tokens are named by role, so it is a second set of values (ADR-0019, *Revisit
  if*). After M6, and only if requested.
- **Motion.** MENEL renders on demand; short transitions (120–180 ms) cost frames. Only for
  opening and closing floating surfaces, and only if they stay cheap.
- **The `.exe` icon.** Comes with the Windows setup ([ADR-0011](../adr/0011-windows-setup.md)).

## Order and milestones

| Phase | Milestone | Depends on |
| --- | --- | --- |
| V0 | M4 | — |
| V1 | M4 | — (can run with V0) |
| V2 | M4 | V1 |
| V3 | M4 | V1; demo approved |
| V4 | M4 or M5 | V3 (shares the sidebar); ADR |
| V5 | M4 | V1 |
| V6 | M4 | V1 |
| V7 | before M6 | V2–V6 |
| V8 | before M6 | V7 |

V2, V5 and V6 touch different files and can run as one wave. V3 and V4 both change the sidebar
and go one after the other. None of this blocks the M4 gate (two weeks as the owner's main
terminal); if a visual phase competes with a daily-driver fix, the fix goes first.

## Process for every visual change

1. **Capture.** `make gallery-diff` renders the base branch and the working tree and writes the
   comparison page; for anything the owner asked about, add a real screenshot.
2. **Propose.** Show the change in the *MENEL Feature Demo* (*Actual* / *Propuesta*) when it is a
   matter of taste; skip this for a change that only applies an existing rule.
3. **Decide.** The owner approves the proposal. If it changes a rule, write the ADR (or the
   ADR-0019 amendment) and get it accepted before the code.
4. **Plan.** Split the phase into tasks with their own files (`delegar`), tokens and components
   before screens.
5. **Build.** Colours and sizes only from `view/theme.rs`, shapes from `view/ui/`; new states get a
   gallery scene; comments follow the `comments` skill.
6. **Verify.** `make ci`; the TL reviews the gallery before/after; the owner checks the real window
   on Windows at their usual scaling.
7. **Ship.** Devlog entry; `ui.md` and this roadmap updated; the owner commits and runs
   `make ship`.

## Rules carried from the proposal

- No new card for a section, no border to fake separation, no accent on every icon.
- Do not trade CYAN for another strong colour; use it less.
- Lower contrast only on structure and decoration, never on information.
- Do not add empty space for its own sake; MENEL is a dense developer tool.
- Do not hide important actions behind hard-to-find gestures: hover-only actions also live in the
  palette or on the keyboard.
- No animation, glow or depth effect without a job.
- The reference app is inspiration for calm, not a template.
