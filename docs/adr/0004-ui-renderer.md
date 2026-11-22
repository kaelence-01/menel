# ADR-0004 — Window, UI and renderer: `winit` + `wgpu` + `glyphon`

- **Status:** Accepted
- **Date:** 2026-11-22

## Context

M4 builds the first MENEL UI on top of the M3 host. It has to:

- render terminal grids fast and only for visible sessions (background sessions are not rendered,
  ADR-0005 §7);
- draw MENEL's own chrome: session sidebar, agent state, attention queue and resources, with the
  MENEL identity (the concept demo);
- run on Windows first and later on Linux (X11, Wayland) and macOS with the same code
  (ADR-0006), without `cfg` in the UI crates;
- never block on I/O: the host connection lives on its own thread.

The candidates were `winit` + `wgpu` (with a text renderer) and GPUI (Zed's UI framework).

## Decision

1. **Window and input: `winit` 0.30** (latest stable line; 0.31 is still in beta).
2. **GPU: `wgpu` 30** (Direct3D 12 on Windows, Vulkan/OpenGL on Linux, Metal on macOS, as
   ADR-0006's table already assumed).
3. **Text: `glyphon` 0.12** (built on `cosmic-text` 0.19: shaping, font fallback and a glyph
   atlas for `wgpu`). Fonts come from the system in M4, with a preference list that follows the
   identity (JetBrains Mono, then Cascadia Mono, Consolas, DejaVu Sans Mono, Menlo for terminals;
   Inter, then Segoe UI and the system UI font for chrome). Bundled fonts are an M6 decision.
4. **Our own thin UI layer** instead of a widget framework. The renderer (`menel-render`) draws a
   `Frame` made of rectangles, text runs and terminal grids. The app (`menel`) builds the frame
   from its model each time something changed, and keeps hit regions for the mouse. The chrome is
   a few fixed panels, so a framework would cost more than it saves.
5. **Rendering on demand.** The app redraws only when the model or a visible grid changed, and
   coalesces bursts of output into one frame per display refresh. Under pressure it drops frames,
   never bytes (CLAUDE.md).
6. **Only visible sessions are streamed.** The UI attaches (by snapshot) to the sessions it shows
   and detaches from the others. Their output stays in the host's ring and engine, so switching to
   a session is a snapshot away.

## Consequences

- `menel-core` exposes a renderable grid (`GridSnapshot`, resolved colours, cursor, modes); the
  renderer never sees `alacritty_terminal` (ADR-0003).
- `menel-render` is the only crate that depends on `wgpu` and `glyphon`. The app crate `menel`
  depends on `winit` and `menel-render`. Both are OS-agnostic: no `cfg` (ADR-0006).
- Widgets (text input, menus, scroll views) are written by us as needed. M4 needs few of them.
- GPU-less machines rely on `wgpu`'s fallback adapters. A headless self-test (`menel --selftest`)
  renders off screen to check the adapter and the text pipeline.
- The workspace `rust-version` rises to 1.88 because `wgpu` 30 needs 1.87.

## Alternatives considered

- **GPUI:** fast and complete, but distributed mainly through Git with frequent breaking changes,
  a large dependency tree, and Windows support that is still young. Tying the product to another
  editor's release cadence is a risk for a small team.
- **A widget framework on `wgpu` (`egui`, `iced`):** quick chrome, but terminal grids would still
  need a custom path, and two rendering models in one window add complexity and frame cost.
- **A web view (Tauri + xterm.js):** quickest to build, but a browser engine per window goes
  against the resource goals that define MENEL.

## Revisit if

- The hand-written chrome grows past what a small layer can hold (forms, rich lists, editors).
- `glyphon` cannot keep terminal text aligned or fast enough. The fallback is our own glyph atlas
  on `swash`.
- GPUI publishes stable releases with mature Windows support.
