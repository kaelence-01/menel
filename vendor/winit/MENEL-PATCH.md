# winit 0.30.13 — MENEL patch

Copy of `winit` 0.30.13 from crates.io (Apache-2.0, see `LICENSE`), wired in through
`[patch.crates-io]` in the workspace `Cargo.toml`, with two Windows changes. Every changed spot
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

## 3. Caption hit-testing — planned, not applied yet ([ADR-0020](../../docs/adr/0020-integrated-title-bar.md))

MENEL's integrated title bar draws its own caption on an undecorated window. Upstream answers
`WM_NCHITTEST` with the default, so the whole window is client area: no edge resize, no native
caption drag, and no Windows 11 snap layouts flyout, which appears only when the hit test
returns `HTMAXBUTTON`.

The patch will add `WindowExtWindows::set_caption_regions` (drag rects and the minimise, maximise
and close rects, in physical pixels of the client area), stored in the window state. With
regions set, `WM_NCHITTEST` answers the resize band (`HTTOP`, `HTLEFT`, … unless maximised), the
maximise rect (`HTMAXBUTTON`), the drag rects (`HTCAPTION`) and `HTCLIENT` elsewhere. Over the
maximise rect the non-client mouse messages become the usual `CursorMoved`, `MouseInput` and
`CursorLeft` events, and the press is not passed to `DefWindowProc` (it would paint a classic
button). Without regions, nothing changes.

Files: `src/platform/windows.rs`, `src/platform_impl/windows/window_state.rs`,
`src/platform_impl/windows/event_loop.rs`. When applied, this section loses *planned* and the
patch count at the top becomes three.

## Dropping it

Remove `vendor/winit`, the `[patch.crates-io]` entry and the `vendor/*` exclude once winit
releases both fixes, or when MENEL moves to a winit version without these behaviours. To move to
a newer 0.30.x before that, copy the new release here and reapply the changes marked
`MENEL patch`.
