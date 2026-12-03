---
date: 2026-12-03
branch: feature/ui-system
type: feat
author: Marcos Ramos
agents: "claude:orchestrator, claude:implementer-A, claude:implementer-B, claude:implementer-C, claude:implementer-D"
pr: pending
version: unreleased
---

# UI design system: bundled fonts, tokens, components, vector icons and the UI gallery

## What changes

- **ADR-0009** settles how MENEL's UI is built. It supersedes ADR-0004's "bundled fonts are an
  M6 decision". `docs/product/ui.md` is the guide for any new screen, and `CLAUDE.md` points to
  both.
- **Bundled fonts** (`crates/menel-render/assets/fonts/`, SIL OFL 1.1, sources and checksums in
  its README):
  - Inter Regular, Medium and SemiBold for the UI;
  - JetBrains Mono Regular, Bold, Italic and Bold Italic for terminals and data;
  - Space Grotesk Bold for the wordmark.
  - System fonts stay loaded for fallback and for `font.family`.
- **Renderer primitives** (`menel-render`):
  - `FontRole::Brand`;
  - `FontWeight` instead of a bold flag, clamped per family to the faces it ships;
  - letter spacing (`TextRun::tracking`, through cosmic-text's `letter_spacing`);
  - a rounded border on `RectPrim`;
  - `Frame::icons`, vector icons drawn with `tiny-skia` and cached per size and colour: the brand
    symbol, dot, ring, square, open square and triangle;
  - `icons::app_icon` and `encode_png`.
- **Tokens** (`view/theme.rs`):
  - colours, including the new DIM and SCRIM;
  - spacing, radius and fixed chrome sizes;
  - the text roles BRAND, TITLE, BODY, LABEL, META, SECTION and DATA;
  - each status mapped to a colour and a shape (`status_color`, `status_icon`).
- **Components** (`view/ui/`): card, section heading, status mark, status chip, button, badge,
  kbd, meter, sparkline, list row and brand lockup, plus a catalogue sheet.
- **A test keeps view code on the system.** `view::lint::view_code_uses_tokens` rejects colour
  literals, numeric `px(…)` sizes and the old text-style constructors outside `theme.rs`. The
  screens not yet migrated are on an allowlist that only shrinks.
- **UI gallery:** `menel --gallery <dir>` renders the window (grid, focus with the palette,
  empty, and grid at scale 1.5) and the component catalogue off screen to PNG files.
- **The window and taskbar icon** is the symbol on Obsidian.

## Why

The owner asked to settle the UI before more features land, so later work inherits it instead of
restyling each screen. Colours and sizes were scattered over the view files, and the brand fonts
depended on what each machine had installed. The approved target is the canvas *MENEL UI —
propuesta de sistema de diseño*. This branch lays the foundation; `feature/ui-restyle` applies it
to every screen.

## Files and areas

- `docs/adr/0009-ui-design-system.md` (new), `docs/adr/README.md`, `docs/product/ui.md` (new),
  `CLAUDE.md`, `docs/roadmap.md`
- `crates/menel-render/assets/fonts/` (new), `src/fonts.rs` (new), `src/icons.rs` (new),
  `src/icon_pipeline.rs` (new), `src/engine.rs`, `src/rect_pipeline.rs`, `src/types.rs`,
  `src/renderer.rs`, `src/layout.rs`, `src/lib.rs`, `Cargo.toml`, `tests/offscreen.rs`
- `crates/menel/src/view/theme.rs`, `view/canvas.rs`, `view/ui/` (new), `view/lint.rs` (new),
  `view/mod.rs`, `view/tests.rs`, `gallery.rs` (new), `main.rs`, `app.rs`, `selftest.rs`

## How to test

- `make ci`.
- `cargo run -p menel -- --gallery /tmp/menel-gallery`, then open the PNGs.
  - `catalogue.png`: the three typefaces, every status chip with its shape, buttons, meters,
    rows, and the symbol at 16 and 32 px.
  - The window scenes still use the old layout (wave 2), but with the bundled fonts.
- `make run`: the window and taskbar show the MENEL icon, and the chrome text is Inter even
  where Inter is not installed.

## Notes and follow-ups

- Work split:
  - The TL wrote the contract first: ADR, guide, tokens, the renderer types, the component
    signatures and the font files.
  - Four Sonnet implementers then worked in parallel: A on fonts, weights and tracking; B on
    borders, icons, the icon pipeline and PNG; C on canvas primitives, components, the catalogue
    and the token lint; D on the gallery and the window icon.
  - The TL wired the icon pipeline into the frame and reviewed the gallery images.
  - Every task passed on the first round. C's files came back with CRLF line endings, and the TL
    converted them to LF.
- Weights:
  - cosmic-text does not fall back to the nearest weight: Inter at 700 picked a different, wider
    font. So `fonts::weight` asks each family only for weights it ships.
  - Space Grotesk ships no static SemiBold, so the wordmark is Bold.
- The border and icon shaders ran for the first time in the gallery, on WSL's software adapter.
  The owner's smoke run on Windows checks a real GPU.
- Wave 2 (`feature/ui-restyle`):
  - empty the lint's legacy allowlist and drop `Style::ui`/`mono`/`bold` and `Canvas::button`;
  - remove the `dead_code` allows on `theme::space`, `theme::size` and `view::ui`;
  - rebuild every screen from the components, following the canvas.
