# winit 0.30.13 — MENEL patch

Copy of `winit` 0.30.13 from crates.io (Apache-2.0, see `LICENSE`), wired in through
`[patch.crates-io]` in the workspace `Cargo.toml`, with one Windows change.

## The change

Upstream calls `ITaskbarList::AddTab` on every new window in `InitData::on_create`
(`src/platform_impl/windows/window.rs`) and again on `TaskbarCreated`
(`src/platform_impl/windows/event_loop.rs`), even when the app never asked to change the
taskbar. The call runs while the window is still hidden. With Windows set to show taskbar apps
on the taskbar where the window is open, Explorer then keeps the button on one monitor's taskbar
and does not move it when the window changes monitor.

The patch calls `ITaskbarList` only to hide the button (`skip_taskbar = true`), as `tao` (the
winit fork Tauri uses) does. Both spots are marked `MENEL patch`.

## Dropping it

Remove `vendor/winit`, the `[patch.crates-io]` entry and the `vendor/*` exclude once winit
releases the same fix, or when MENEL moves to a winit version that no longer calls `AddTab`
unconditionally. To move to a newer 0.30.x before that, copy the new release here and reapply
both changes.
