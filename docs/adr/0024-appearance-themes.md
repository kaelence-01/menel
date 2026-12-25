# ADR-0024 — Appearance: themes as data, chosen from Settings

- **Status:** Proposed (2026-12-22)
- **Date:** 2026-12-22
- **Amends:** [ADR-0009](0009-ui-design-system.md) (tokens become roles resolved at draw time),
  [ADR-0019](0019-quiet-surfaces.md) (the surface values and CYAN become the defaults of a
  theme instead of fixed constants)
- **Follows:** [ADR-0017](0017-settings-tab.md) (Settings tab and its sections)
- **Validated in:** the MENEL Feature Demo, *Propuesta* mode, Settings › Appearance

## Context

The owner finds that MENEL reads as navy blue. The numbers agree:

- Every surface in `view/theme.rs` is a cold grey. Blue is 3 to 11 points above red, from
  `VOID #101113` to `NEBULA_2 #2B3036`.
- The terminal selection is navy (`#2F3A52`), and the accent is CYAN.
- Projects with the periwinkle colour add more blue.

Slate with a cyan accent is the default look of developer tools. It is calm, but it does not set
MENEL apart. MENEL's product is telling the user when an agent needs them. A neutral base suits
that: colour is kept for meaning, so WAITING and FAILED stand out.

The owner asked for three things:

1. a more sober, neutral look that is still not dull;
2. the user chooses it **from the window**, without editing a file;
3. another agent can later propose new options **without large code changes**.

The demo tried three backgrounds and five accents:

- backgrounds: Slate (today), Carbon (pure neutral) and Warm graphite;
- accents: Cyan, Graphite, Steel, Sand and Copper.

Today every colour is a `pub const Rgba` in `view/theme.rs`:

- About 120 uses of `CYAN` alone, mostly through `use theme::*`.
- Text styles (`text::TITLE`, …) bake their colour into a `const Style`.
- The terminal colours are `menel_core::Theme::menel()`, called wherever a grid is built
  (`state.rs`, `selftest.rs`).
- `view/lint.rs` rejects raw colours outside `theme.rs`.

> **Note (2026-12-24).** The default palette changed since this was written: see the amendment of
> [ADR-0019](0019-quiet-surfaces.md). "Today's values", the `slate` base and the `cyan` accent now
> mean that neutral grey, and `carbon` and `warm` are darker than it. Review them before phase C.

## Decision

### 1. Principles

- **A theme is data, not code.** Adding or changing a theme never touches view code.
- **Views name roles, never colours.** The renderer resolves a role with the active theme on
  every frame. Changes apply live, with no restart.
- **Meaning stays fixed.** The status colours (WORKING, WAITING, DONE, FAILED, IDLE) and the
  project palette are not part of a theme. A theme cannot make an alert look like a normal state.
- **Bounded choice.** The user picks a *base* and an *accent*. Single greys cannot be edited
  one by one: each base is calibrated as a whole.

### 2. Roles

A **base** fills these roles. The names are the TOML keys; the current constants are in
brackets.

| Group | Roles |
|---|---|
| `surface` | `void` [VOID], `panel` [OBSIDIAN], `raised` [ELEVATED], `hover` [NEBULA], `active` [NEBULA_2] |
| `text` | `primary` [STAR], `secondary` [SILVER], `dim` [DIM] |
| `terminal` | `selection`, and optional `black` and `bright_black` (ANSI 0 and 8; default `hover` and `dim`) |

An **accent** fills one role, `accent` [CYAN]. The rest is derived from the roles:

- From the accent: `drop_fill` (accent, alpha 48), `focus_soft` (accent, alpha 150), and
  `on_accent`, the text on primary buttons. `on_accent` is `void` or `primary`, whichever
  contrasts more.
- The status fills (`WAITING_FILL`, `DONE_FILL`, `FAILED_FILL`) mix the status colour into
  `panel`, so they suit any base.
- The terminal background is `panel` and its foreground is `primary`. ANSI 1–7 and 9–15 keep
  today's values.
- `SCRIM` is `void` at alpha 140.

`CAPTION_CLOSE`, the status colours and the project colours stay constants.

### 3. Theme files

Each theme is a small TOML file. Built-in themes live in `crates/menel/themes/` and are compiled
in with `include_str!`. User themes live in a `themes/` folder next to `config.toml`:
`%APPDATA%\menel\themes` on Windows, `~/.config/menel/themes` elsewhere.

```toml
# themes/warm.toml
name = "Warm graphite"
kind = "base"

[surface]
void   = "#121110"
panel  = "#191817"
raised = "#1F1E1C"
hover  = "#262422"
active = "#2F2D2A"

[text]
primary   = "#EAE7E2"
secondary = "#AAA59E"
dim       = "#89847D"

[terminal]
selection = "#3B3833"
```

```toml
# themes/steel.toml
name   = "Steel"
kind   = "accent"
accent = "#9DB0C4"
```

- **Identity.** A theme's id is its file stem (`warm`, `steel`). A user file with the same stem
  as a built-in replaces it, the same rule as workspace templates in ADR-0023.
- **Built-in themes:**
  - bases: `slate` (today's values), `carbon` and `warm`;
  - accents: `cyan`, `graphite`, `steel`, `sand` and `copper`, with the demo's values.
- **When folders are read.** The folder is read at start-up, by **Reload** in Settings, and when
  Settings › Appearance opens. Files are not watched.
- **Unknown keys** are ignored with a warning, so a newer file still loads in an older MENEL.

### 4. Validation

A pure module (`theme/check.rs`, no I/O) checks every theme before it is offered. The
thresholds are WCAG contrast ratios. Today's Slate passes all of them: primary is at least
10.7, secondary 5.4, dim 3.7, and every accent at least 5.6.

| Rule | Threshold |
|---|---|
| Every role present and a valid `#RRGGBB` | — |
| Surfaces from dark to light: `void < panel < raised < hover < active` (relative luminance) | strict |
| `primary` on every surface and on `selection` | ≥ 7 : 1 |
| `secondary` on every surface | ≥ 4.5 : 1 |
| `dim` on `panel`, and on every surface | ≥ 4.5 : 1, ≥ 3 : 1 |
| Each status colour on every surface | ≥ 3 : 1 |
| `accent` on every surface | ≥ 3 : 1 |
| `accent` hue apart from each status colour, when its HSL saturation is above 0.35 | ≥ 16° |

- **Where the check runs.**
  - A theme that fails is listed in Settings, disabled, with the first failure in plain words,
    e.g. *secondary text is 2.9:1 on hover, needs 4.5:1*.
  - A custom accent that fails is not applied. The message appears under the field.
  - `menel --check-theme FILE` prints the same result and exits with code 1 on failure, so an
    agent or CI can run it.
- **Accent against bases.** Accent contrast depends on the base. An accent is checked against
  the base in use, and checked again when the base changes. If the pair fails, the accent falls
  back to the base's default accent, with a banner.
- **Built-in themes** are checked by a unit test.

### 5. `config.toml`

```toml
[appearance]
base   = "warm"      # a theme id
accent = "steel"     # a theme id, or "#RRGGBB"
```

- Settings writes these keys through `config_edit.rs`, keeping comments, like the General form.
- A missing or unknown id falls back to the default, with a warning in the log and a banner.
- The proposed default is `warm` + `steel`. Until the owner confirms it, `slate` + `cyan` stays
  the default, so nothing changes visually until the default is switched on purpose (§8).

### 6. Settings › Appearance and the palette

A fourth section, **Appearance**, joins Workspaces, Updates and General in the Settings tab's
segmented control.

- **Background:** one card per base, with a miniature of MENEL drawn in that base and the
  current accent: sidebar, tab bar, a pane and three status marks. The card shows the theme's
  name and its source (*Built-in* or the file name). A theme that fails the check is a disabled
  card with its reason.
- **Accent:** a row of swatches and **Custom…**. Custom opens a colour picker and a hex field,
  and checks the colour live (§4).
- **Themes folder:** the path, **Open folder ↗** and **Reload**, and one line on what MENEL
  checks.
- **Right column:** the `[appearance]` lines of `config.toml`, live and read-only. Below them,
  the chosen base's file, with **Duplicate as new theme…**. That button writes
  `themes/<id>-copy.toml` with a new name and selects it, ready to edit.
- **Footer:** *Changes apply at once and are saved to config.toml.* and **Reset to default**.
  There is no Save button: a choice applies and is written at once, like the switches in
  General.
- **Palette entries:** *Settings: Appearance*, *Appearance: Background…* and *Appearance:
  Accent…*. The last two list the options, each with its swatch.

### 7. How roles reach the frame

- **`Color` in the view layer.** View code uses a `Color` value in the view layer, either
  `Role(role, alpha)` or `Fixed(Rgba)`. The constants keep their names in `theme.rs` and become
  `const Color`, for example `pub const CYAN: Color = Color::role(Role::Accent)`. `const fn
  with_alpha` still works, and so does `text::TITLE`, whose `Style` holds a `Color`. Most view
  code does not change.
- **`Canvas` resolves colours.** `Canvas` gets the active `Palette` when it is created. It turns
  every `Color` into an `Rgba` as it writes the frame, so `menel-render` does not change.
- **Live switching.** The frame is rebuilt on every redraw, so switching themes only needs a
  redraw.
- **Terminal colours.** `menel_core::Theme` stops being `Theme::menel()` at call sites: `State`
  holds the terminal theme built from the palette. Grid caches carry colours, so a theme change
  invalidates them.
- **Lint.** `view/lint.rs` keeps rejecting raw colours. `Color::Fixed` is allowed only in
  `theme.rs`.

### 8. Phases

Each phase is one branch with its gallery check. A–C change no pixel: `make gallery-diff`
reports *0 changed*.

| Phase | Content |
|---|---|
| A | `Color`, `Role` and `Palette`; `Canvas` resolves colours; constants become roles. No visual change. |
| B | The terminal theme comes from the palette; the grid cache is invalidated on change. No visual change. |
| C | Theme files, the loader, `check.rs`, the built-in themes, `[appearance]` and `menel --check-theme`. The default stays `slate` + `cyan`. |
| D | Settings › Appearance and the palette entries; gallery scenes for the section. |
| E | `menel --gallery DIR --theme ID` and `make gallery theme=<id or file>`: the gallery of any theme, and `gallery-diff` between two themes. |
| F | The owner picks the default; one line in the defaults, with its gallery diff. |

## Alternatives considered

- **Keep constants and swap them per build** (a feature flag or a `const` table chosen at
  compile time). No live change and no user choice. Rejected.
- **Pass `&Palette` to every view function.** It works, but it touches every signature. Resolving
  in `Canvas` reaches the same result with far less churn.
- **Expose every role in Settings, as a colour editor.** Too easy to break hierarchy or
  legibility, and it turns Settings into a design tool. A file plus validation covers power
  users and agents.
- **Let themes recolour status and project colours.** Rejected: they carry meaning, and a theme
  could hide an alert. A high-contrast or colour-blind status set is a separate decision.
- **Use a light theme as one of the bases.** Out of scope: light surfaces need new status
  values and the terminal's ANSI set. The roles allow it later.

## Out of scope

- Light themes, and editing the ANSI 1–7 and 9–15 colours.
- Fonts and sizes (they stay in General).
- Per-workspace themes.
- Watching the themes folder for changes.

## Consequences

- **Agents.** Another agent proposes a theme by writing one file. It runs `menel --check-theme`
  and `make gallery theme=<file>`, and the owner compares the gallery. No view code changes.
- **Design system.** The ADR-0009 rule "no raw colours outside `theme.rs`" still holds. In
  addition, colour values now come from theme files, not from Rust.
- **Galleries.** They render the default theme unless asked otherwise, so `gallery-diff` stays
  meaningful.
- **Cost.** Phase A is a wide but mechanical change: a new type for the constants, and `Canvas`
  resolving colours. It must land alone, and its gallery diff must be empty.
- **ADR-0019.** Its values remain the `slate` + `cyan` theme. Its rules on where the accent may
  appear (V2 in the visual roadmap) apply to any accent.
