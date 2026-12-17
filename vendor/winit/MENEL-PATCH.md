# winit 0.30.13 — MENEL patch

Copy of `winit` 0.30.13 from crates.io (Apache-2.0, see `LICENSE`), wired in through
`[patch.crates-io]` in the workspace `Cargo.toml`, with three Windows changes. Every changed spot
is marked `MENEL patch`.

## 1. No unconditional `ITaskbarList::AddTab`

Upstream calls `ITaskbarList::AddTab` on every new window in `InitData::on_create`
(`src/platform_impl/windows/window.rs`) and again on `TaskbarCreated`
(`src/platform_impl/windows/event_loop.rs`), even when the app never asked to change the
taskbar. The call runs while the window is still hidden.

The patch calls `ITaskbarList` only to hide the button (`skip_taskbar = true`), as `tao` (the
winit fork Tauri uses) does.

## 2. `WM_DPICHANGED` applies the rect Windows suggests

In `event_loop.rs`, upstream ignores the rect that comes with `WM_DPICHANGED` and computes its
own: the old logical size at the new scale, shifted to keep the cursor's horizontal ratio, then
nudged onto the new monitor. Dragging a window between monitors with different scale (100 % and
150 % here) made it bounce between them several times a second and shrink on each round trip.
With Windows set to show taskbar apps on the taskbar where the window is open, the burst of
monitor changes left the button on the other monitor's taskbar.

The patch applies the suggested rect, as Microsoft documents for per-monitor DPI and as
Chromium does. Upstream's computation still runs when the window is maximised or fullscreen, or
when the app writes another size in `ScaleFactorChanged` (MENEL does not).

## 3. Caption hit-testing ([ADR-0020](../../docs/adr/0020-integrated-title-bar.md))

MENEL's integrated title bar draws its own caption on an undecorated window. Upstream answers
`WM_NCHITTEST` with the default, so the whole window is client area: no edge resize, no native
caption drag, and no Windows 11 snap layouts flyout, which appears only when the hit test
returns `HTMAXBUTTON`.

The patch adds `WindowExtWindows::set_caption_regions` (`CaptionRegions`: drag rects, the
maximise rect and the resize band thickness, in physical pixels of the client area), stored in
the window state. With regions set on an undecorated, non-fullscreen window, `WM_NCHITTEST`
answers, in this order: the resize band (`HTTOP`, `HTLEFT`, ... and the corners; not when
maximised or not resizable), the maximise rect (`HTMAXBUTTON`), the drag rects (`HTCAPTION`) and
`HTCLIENT` elsewhere. Over the maximise rect Windows sends non-client mouse messages, which the
patch turns into the usual events: `WM_NCMOUSEMOVE` into `CursorEntered`/`CursorMoved` (with
`TrackMouseEvent` for the leave), `WM_NCMOUSELEAVE` into `CursorLeft` when the cursor really left
the client area, and `WM_NCLBUTTONDOWN`/`DBLCLK`/`UP` into `MouseInput` (the press captures the
mouse like `WM_LBUTTONDOWN`, and is not passed to `DefWindowProc`, which would paint a classic
button; a double click is two presses, never a system maximise). `WM_MOUSELEAVE` is ignored while
the cursor is over the maximise rect, and `WM_SETCURSOR` applies the app's cursor there.
Without regions (`None`, the default), every new arm falls through to the upstream behaviour.

Files: `src/platform/windows.rs`, `src/platform_impl/windows/window.rs`,
`src/platform_impl/windows/window_state.rs`, `src/platform_impl/windows/event_loop.rs`.

## Dropping it

Remove `vendor/winit`, the `[patch.crates-io]` entry and the `vendor/*` exclude once winit
releases these fixes, or when MENEL moves to a winit version without these behaviours. To move to
a newer 0.30.x before that, copy the new release here and reapply the changes marked
`MENEL patch`.
