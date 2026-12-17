# ADR-0020 — Integrated title bar

- **Status:** Accepted (2026-12-15). Built (2026-12-17): step 1, the snap layouts spike (passed
  on Windows 11) and step 2.
- **Date:** 2026-12-15
- **Follows:** [ADR-0019](0019-quiet-surfaces.md) (the title bar was left out of its phase 2)
- **Amends:** [ADR-0006](0006-cross-platform.md) (a new platform crate, `menel-window`)
- **Touches:** `vendor/winit` (a third patch)

## Context

The quiet surfaces of ADR-0019 stop at the window frame. Above MENEL's own top row (brand band,
tab bar, layout presets) the operating system draws its title bar:

- MENEL never sets a window theme (`app.rs` builds the window with `Window::default_attributes()`
  and no `with_theme`). On Windows in light mode the caption is a white bar over a dark app:
  the glare ADR-0019 set out to remove.
- It costs about 32 px of height and repeats what the tab bar already says (*MENEL*).
- Apps in the same family (herdr, Windows Terminal, VS Code, Warp) put their tabs in the title
  bar. The proposal the owner approved in the *MENEL Feature Demo* did the same.

What the stack allows today:

- MENEL uses `winit` 0.30.13 from `vendor/winit`, already patched twice (`MENEL-PATCH.md`).
- Portable winit API: `with_theme` / `set_theme` (dark caption on Windows through
  `DWMWA_USE_IMMERSIVE_DARK_MODE`, dark appearance on macOS, the CSD theme on Wayland),
  `with_decorations(false)`, `drag_window`, `drag_resize_window`, `show_window_menu`,
  `set_maximized`, `set_minimized`, `is_maximized`.
- Windows-only API (`WindowAttributesExtWindows`): caption colour, caption text colour and border
  colour through DWM (Windows 11), the undecorated shadow.
- macOS-only API (`WindowAttributesExtMacOS`): transparent title bar, hidden title and a
  full-size content view, which keep the native traffic lights over the app's content.
- An undecorated winit window on Windows keeps `WS_CAPTION`, `WS_SIZEBOX` and `WS_SYSMENU`, so
  Aero Snap, `Win+Arrow` and `Alt+Space` still work, but winit does not answer `WM_NCHITTEST`:
  the whole window is client area. The edges do not resize by themselves, and **Windows 11
  shows the snap layouts flyout only when `WM_NCHITTEST` returns `HTMAXBUTTON`** over the
  maximise button. No winit 0.30 API covers that.
- ADR-0006 keeps OS-specific code (`cfg(windows)`, `cfg(target_os = …)`) in a fixed list of
  crates; `crates/menel` is not one of them, and `scripts/check-portability.sh` enforces it.

## Decision

Two steps. Step 1 ships alone and first; step 2 starts only after its spike passes.

### Step 1 — A dark native title bar (portable)

- The window is created with `with_theme(Some(Theme::Dark))`. Windows draws a dark caption on
  Windows 10 (1809+) and 11, macOS uses the dark appearance, and Wayland frames drawn by winit
  follow it. MENEL has no light theme, so the window always asks for dark.
- No platform code and no change to the layout.

### Step 2 — The top row becomes the title bar (Windows and macOS)

"Integrated" means the operating system no longer draws a title bar: MENEL's own top row takes
its place and does its jobs (move the window, minimise, maximise, close). "Native" means the
system's title bar stays, dark since step 1, with MENEL's rows under it.

**Layout.** The top row spans the whole window at `size::TITLE_BAR_H` (36 px):
brand band · tabs · layout presets · free space · caption buttons. The sidebar and the right
column start under it. The free space and the brand band drag the window; tabs, presets and
buttons keep their own clicks. When the window is narrow, the tabs give way first (they already
collapse to `+N`); the caption buttons and a drag gap of at least `size::TITLE_DRAG_MIN` always
stay.

**Windows.**

- `with_decorations(false)` with the undecorated shadow; the DWM border colour is NEBULA.
- MENEL draws minimise, maximise/restore and close as `ui::caption_button`:
  `size::CAPTION_BUTTON_W` (46 px) wide, the row's height, glyphs from the built-in icon set in
  SILVER. Hover is a NEBULA fill. Close turns to the new `CAPTION_CLOSE` token (`#C42B1C`,
  Windows' own close red) with a STAR glyph: the one exception to the palette, as on every
  Windows app.
- **A third winit patch** (marked `MENEL patch` and documented in `MENEL-PATCH.md`) adds
  `WindowExtWindows::set_caption_regions`: the app sends, after every layout, the drag rects
  and the three button rects. `WM_NCHITTEST` then answers:
  - the resize band (`size::RESIZE_BAND`, not when maximised) → `HTTOP`, `HTLEFT`, `HTTOPLEFT` …;
  - the maximise button → `HTMAXBUTTON`, so Windows 11 shows the snap layouts flyout;
  - the drag rects → `HTCAPTION`, so dragging, double-click to maximise, the right-click
    system menu, snapping to edges and Aero Shake are Windows' own;
  - everything else, the minimise and close buttons included → `HTCLIENT`.
  Over the maximise button, the non-client mouse messages (`WM_NCMOUSEMOVE`,
  `WM_NCLBUTTONDOWN`, `WM_NCLBUTTONUP`, `WM_NCMOUSELEAVE`) are turned into the usual winit cursor
  and button events, and the patch does not pass the press to `DefWindowProc`, which would
  paint a classic button. The click is handled by the app, as for the other two buttons.
- The OS-specific calls live in a new platform crate, **`menel-window`**, added to ADR-0006's
  list and to `check-portability.sh`. It exposes portable functions; on other targets they do
  nothing or return the native attributes. `crates/menel` stays free of `cfg`.

**macOS.** Transparent title bar, hidden title, full-size content view. The native traffic
lights stay; the brand band moves right by `size::TRAFFIC_LIGHTS_W` and MENEL draws no caption
buttons. Dragging the free space calls `drag_window`; double-click follows the system setting.
The macOS part is written with step 2 but tested with M7 (ADR-0006).

**Linux.** The native title bar, dark through step 1, until M6.

**Configuration.** `[window] title_bar = "integrated" | "native"` in `config.toml`, also in
Settings › General. The default is `integrated` on Windows and macOS and `native` elsewhere.
`native` keeps the step 1 window: the way out for remote desktop sessions, screen readers or a
bug in the patch. Changing it applies on the next start (the frame is chosen when the window is
created).

**Full screen** hides the caption buttons and the drag space. The window title (`set_title`)
names the focused session (`MENEL — acl-financiero › main`) for the taskbar and `Alt+Tab`.

### Gate: the spike

Before any UI work for step 2, a spike proves on Windows 11 (100 % and 150 % scale, two
monitors) that, with the patch:

1. the snap layouts flyout opens over MENEL's maximise button, and the click maximises;
2. dragging, double-click, the system menu, `Win+Arrow` and edge resize behave as on a native
   window;
3. dragging between monitors of different scale keeps patch 2's fix (no bouncing);
4. maximised, the window covers the work area exactly and an auto-hide taskbar still appears.

If one fails and cannot be fixed inside the patch, step 2 stops at step 1 plus a DWM caption
coloured VOID (no tabs in the bar), and this ADR is amended.

## Owner decisions (2026-12-15)

1. **Step 1 ships first, on its own.**
2. **`integrated` is the default** on Windows and macOS as soon as step 2 ships; `native` stays
   in Settings › General as the way back.
3. **The close button turns red on hover** (`CAPTION_CLOSE`), as on every Windows app.
4. Development goes on one branch, `feature/titlebar`, after this documentation: step 1, the
   spike and step 2 land together.

## Alternatives considered

- **Do nothing.** Keeps a white bar in light mode and 32 px of chrome. Rejected: it undoes part
  of ADR-0019.
- **Step 1 only, or with a DWM caption coloured VOID.** Cheap and native, and step 1 alone
  already removes the glare. It does not put the tabs in the bar; kept as the fallback if the
  spike fails.
- **Frameless with winit's API only (`drag_window`, `drag_resize_window`), no patch.** Works and
  needs no vendor change, but loses the snap layouts flyout and the native drag behaviours that
  Windows 11 users expect from a maximise button. Rejected as the target; it is the fallback's
  fallback.
- **Move to `tao`** (Tauri's winit fork). A migration of the whole event loop for one feature,
  and its Windows hit-testing would still need checking. Rejected.
- **Hit-testing in `crates/menel` through a raw `HWND` subclass.** Puts Win32 code outside the
  platform crates (ADR-0006) and races winit's own window procedure. Rejected.

## Consequences

- `vendor/winit` carries a third patch, which must be reapplied on every 0.30.x update and is a
  candidate to send upstream.
- A new crate, `menel-window`; ADR-0006 and `check-portability.sh` list it.
- The layout changes: a full-width top row, the right column and the sidebar below it. Layout,
  hit and gallery tests cover the bar on Windows and with the macOS inset.
- New tokens: `size::TITLE_BAR_H`, `size::TITLE_DRAG_MIN`, `size::RESIZE_BAND`,
  `size::CAPTION_BUTTON_W`, `size::TRAFFIC_LIGHTS_W`, `CAPTION_CLOSE`; a new component,
  `ui::caption_button`.
- Manual Windows checks join the release guide: snap flyout, `Win+Arrow`, drag across
  monitors, remote desktop.

## Implementation plan

One branch (`feature/titlebar`), in this order. Each task ends with `make ci` green; the
devlog entry of the branch grows with each one.

### T1 — Step 1: dark native caption

- `crates/menel/src/app.rs`, `resumed`: add `.with_theme(Some(winit::window::Theme::Dark))` to
  the window attributes.
- Check by hand on Windows in light mode: the caption is dark.

### T2 — `menel-window` crate

- New `crates/menel-window` (workspace member, no dependency but `winit`):
  - `pub enum TitleBar { Integrated, Native }`;
  - `pub struct CaptionRegions { drag: Vec<Rect>, maximize: Option<Rect>, resize_band: f32 }` in
    physical pixels of the client area. As built: Windows needs only the drag areas, the maximise
    button (for the snap flyout) and the resize band; minimise and close are plain client clicks;
  - `pub fn attributes(attrs: WindowAttributes, bar: TitleBar) -> WindowAttributes`: dark theme
    always; for `Integrated`, no decorations, undecorated shadow and NEBULA border on Windows,
    transparent title bar / hidden title / full-size content view on macOS; unchanged elsewhere;
  - `pub fn set_caption_regions(window: &Window, bar: TitleBar, regions: Option<&CaptionRegions>)`:
    the patch's call on Windows with an integrated bar, nothing elsewhere; `None` clears them;
  - `pub fn draws_caption_buttons(bar: TitleBar) -> bool` and
    `pub fn leading_inset(bar: TitleBar) -> f32` (logical px: `TRAFFIC_LIGHTS_W` on macOS
    integrated, 0 elsewhere), so the view never asks which OS it runs on.
- `scripts/check-portability.sh`: add `menel-window` to `ALLOWED`.
- Unit tests for the portable parts (region maths, defaults).

### T3 — Spike: winit patch 3 (gate)

- `vendor/winit/src/platform/windows.rs`: `WindowExtWindows::set_caption_regions`.
- `vendor/winit/src/platform_impl/windows/window_state.rs`: store the regions.
- `vendor/winit/src/platform_impl/windows/event_loop.rs`: answer `WM_NCHITTEST`; map the
  non-client mouse messages over the maximise button to `CursorMoved`, `MouseInput` and
  `CursorLeft`.
- `vendor/winit/MENEL-PATCH.md`: section 3 from *planned* to applied.
- `crates/menel-window/examples/caption_spike.rs`: a bare window with a drawn bar, for the four
  gate checks above on Windows 11. Record the result in the devlog entry. If the gate fails,
  stop and amend this ADR.
- Result (2026-12-17): the owner ran the spike on Windows 11 and all four checks passed (snap
  flyout, native drag and resize, two monitors of different scale, maximised work area).

### T4 — Configuration

- `crates/menel/src/config.rs`: `[window] title_bar`, parsed with the unknown-key warning like
  the other sections; default from `menel-window` (integrated on Windows and macOS).
- Settings › General (`general.rs`, `view/general.rs`): a *Title bar* select (*Integrated*,
  *Native*) with the note *Applies the next time MENEL starts.*
- `docs/guide/alpha.md`: the key in the config file section.

### T5 — View

- `view/theme.rs`: the tokens listed in *Consequences*.
- `view/ui/mod.rs`: `caption_button(c, r, kind, maximized, hovered)` with `CaptionKind
  { Minimize, Maximize, Close }`. As built: restore is the maximise button drawn with two
  outlines when `maximized`, and the glyphs are drawn from rects and the "×" text, not icons.
- `view/vm.rs`: `ViewConfig` gets `title_bar: TitleBarView { integrated, buttons, leading_inset,
  maximized, fullscreen, hover }`; new hits `Hit::Caption(CaptionKind)` and `Hit::TitleDrag`.
- `view/mod.rs`: with an integrated bar, `tab_bar_rect` spans the window at `TITLE_BAR_H`, the
  sidebar and the right column start under it, `layout_area` follows. Native keeps today's
  layout.
- `view/tabbar.rs` and `view/sidebar.rs`: the brand band moves into the bar (after the leading
  inset); the tabs stop before the free space; the buttons sit at the right.
- `build` returns the drag rects and button rects so the app can send them (T6).
- Tests: layout (bar spans the window, panels below), narrow window keeps buttons and the
  drag gap, hits, close hover colour, macOS inset without buttons, native layout unchanged.
- Gallery: `window-titlebar.png`, `window-titlebar-narrow.png`, `window-titlebar-macos.png`.

### T6 — App

- `app.rs`: build the window with `menel_window::attributes`; after each frame whose layout
  changed, `menel_window::set_caption_regions` with the rects from T5.
- `Hit::Caption`: minimise (`set_minimized(true)`), maximise/restore (`set_maximized`), close
  (the same path as the window's close request). Track `is_maximized()` on `Resized` for the
  glyph.
- `Hit::TitleDrag` on press: `drag_window()` (macOS; on Windows the patch's `HTCAPTION` already
  takes the press); double-click toggles maximise on macOS when the system setting asks for it.
- Full screen: no buttons, no drag rects.
- `set_title` with the focused session's label.

### T7 — Documentation and release

- `docs/product/ui.md`: the *Title bar* section from planned to current.
- `docs/guide/releasing.md`: the manual Windows checks (snap flyout, `Win+Arrow`, drag across
  monitors of different scale, maximised work area, remote desktop, `native` fallback).
- `docs/roadmap.md`: tick the item.
- This ADR: the status line drops *not built yet*.
