# ADR-0009 — UI design system: tokens, components, bundled fonts and vector marks

- **Status:** Accepted
- **Date:** 2026-12-03

## Context

ADR-0004 gave MENEL its own thin UI layer: the app builds a `Frame` of rectangles, text runs and
terminal grids, and `menel-render` draws it. After M4's daily-driver waves the chrome works, but:

- colours and sizes are written inline in each view file (`c.px(16.0)`, `Style::ui(SILVER, 11.0)`,
  radii of 6 and 8), so every new screen restyles from scratch and drifts;
- fonts come from the system. Without Inter and JetBrains Mono installed, MENEL falls back to Segoe
  UI and Consolas and no longer looks like the brand (*MENEL — Identidad de marca*, Notion);
- the renderer cannot draw what the identity needs: the symbol (orbital arc and star), rounded
  borders, status shapes that do not rely on colour alone, the brand typeface, or letter spacing.

The owner asked to settle the UI before more features land, in a way later work inherits without
effort. The approved target is the canvas *MENEL UI — propuesta de sistema de diseño*.

## Decision

1. **Design tokens live in one place: `crates/menel/src/view/theme.rs`.** It holds the colours,
   the spacing scale, radii, fixed chrome sizes, and the type roles (`BRAND`, `TITLE`, `BODY`,
   `LABEL`, `META`, `SECTION`, `DATA`). Every status has one colour and one shape (`Dot` → colour
   + shape + label).
2. **Components live in `crates/menel/src/view/ui/`:** card, section heading, status chip,
   button, badge, kbd, meter, sparkline, list row and brand lockup. Each one draws through
   `Canvas` and returns its rectangle and hit regions. Screens (`sidebar.rs`, `panes.rs`, …)
   compose components and do not draw raw primitives for something a component covers.
3. **The rule is enforced by a test.** View code outside `theme.rs` may not write a colour literal
   (`Rgba::hex`) or a pixel literal in a drawing call. Files not migrated yet are on an allowlist
   that may only shrink. `docs/product/ui.md` is the guide for adding a screen.
4. **Fonts are bundled in `menel-render`** (supersedes ADR-0004 §3, "Bundled fonts are an M6
   decision"):
   - Inter (Regular, Medium, SemiBold) for the UI;
   - JetBrains Mono (Regular, Bold, Italic, Bold Italic) for the terminal and data;
   - Space Grotesk Bold for the wordmark.

   All three are SIL OFL 1.1, and their licences ship next to them. System fonts are still
   loaded, for fallback (emoji, CJK) and for `font.family` in the config, which keeps overriding
   the terminal font.
5. **The renderer gains the primitives the identity needs:**
   - a third font role, `Brand`;
   - font weights (Regular, Medium, Semibold, Bold) instead of a bold flag;
   - letter spacing;
   - a border (width and colour) on rounded rectangles;
   - icons.
6. **Icons are vector shapes rasterised with `tiny-skia`** (pure Rust; Windows, Linux and macOS)
   at the exact physical size and colour, and cached by the renderer:
   - the brand symbol;
   - the status shapes (dot, ring, square, open square, triangle).

   The same rasteriser produces the window icon. Data-driven graphics (sparklines, meters) stay
   rectangles.
7. **A UI gallery** (`menel --gallery <dir>`) renders fixed scenes off screen to PNG files: the
   window in grid and focus layouts, and the component catalogue. Reviews of UI changes look at
   the gallery, not only at code.

## Consequences

- New screens are written against tokens and components; the visual language changes in one
  place.
- The binary grows by about 2.4 MB of fonts. Startup parses them once.
- `menel-render` adds `tiny-skia` (BSD-3-Clause; it is already in the dependency tree through
  `winit` on Linux). The `.exe` icon resource stays with the installer work (ADR-0008, M6).
- `TextRun::bold` becomes `weight`, and `RectPrim` gains `border`. These are breaking changes
  inside the workspace only.
- Light mode is not part of this decision. Tokens are named by role so a second palette can come
  later.

## Alternatives considered

- **Keep system fonts:** no size cost, but the brand depends on what each machine has installed.
- **SVG at runtime (`resvg`):** the symbol could load from the brand kit's SVG, but `resvg`'s
  parser and dependency tree buy nothing for six hand-drawn shapes.
- **Pre-rendered PNG icons:** blurry at fractional scales (1.25, 1.5), and one file per size and
  colour.
- **A widget framework (`egui`, `iced`):** rejected in ADR-0004 for the same reasons. Tokens and
  components keep the thin layer consistent without changing the rendering model.

## Revisit if

- The brand symbol's final vector differs from the concept paths (*Pendientes de identidad*).
  Update the path in `menel-render`'s icons, not the callers.
- A light theme or user themes are requested.
- The font size cost matters for distribution (subsetting is the first step).
