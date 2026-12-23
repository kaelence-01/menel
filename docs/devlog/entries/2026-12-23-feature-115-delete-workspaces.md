---
date: 2026-12-23
branch: 115-implementar-opción-para-eliminar-workspaces
type: feat
author: Marcos Ramos
agents: claude:orchestrator, claude-sonnet:implementer
pr: pending
version: unreleased
---

# Delete a workspace from the UI

## What changes

Fixes #115. A workspace can be deleted from MENEL:

- **Where:**
  - **Delete workspace…** at the bottom of the workspace form in Settings › Workspaces;
  - **Delete workspace…** in the palette, which lists the known workspaces and opens the same
    confirmation.
- **The confirmation**, a card like *Discard changes?*, with **Delete** (`Enter`) and **Cancel**
  (`Esc`):
  - **A workspace in the workspaces folder:** its file goes to the system trash (the Recycle Bin
    on Windows), so it can be recovered.
  - **A `menel.toml` in a project folder:** only removed from the list; the file stays. The
    switch *Also delete menel.toml* (off) sends it to the trash too.
  - **Running sessions:** the switch *Stop its N running sessions* (on) kills them and removes
    them once they end. The workspace's sessions that had already ended are removed too.
  - **Unsaved changes:** the dialog says they are lost.
- **Order and errors:**
  1. The file goes to the trash.
  2. MENEL forgets the workspace.
  3. The sessions stop.

  It all runs on a worker thread. A trash failure leaves the list and the sessions as they were,
  with a banner giving the reason. On success the tree reloads and a banner confirms it.
- **New dependency:** `trash` 5.4.2 in `menel-proc` (Windows, Linux, macOS), behind
  `menel_proc::move_to_trash`. From 5.4.2 on, a file the Recycle Bin cannot hold, such as one on
  `\\wsl.localhost`, is left in place with an error instead of being deleted for good.

## Why

Issue #115: there was no way to remove a workspace from the UI. The owner decided:

- workspace files go to the trash, not deleted for good;
- a project's `menel.toml` is only forgotten unless asked;
- running sessions are stopped by default, behind a switch.

## Files and areas

- New: `crates/menel/src/delete.rs`, `crates/menel-proc/src/trash.rs`
- `crates/menel/src/{app.rs,settings.rs,editor.rs,palette.rs,restart.rs,main.rs,gallery.rs}`
- `crates/menel/src/view/{vm.rs,settings.rs,editor.rs,tests.rs}`
- `crates/menel-proc/{Cargo.toml,src/lib.rs}`, `Cargo.lock`
- `docs/product/ui.md`

## How to test

The owner runs:

```sh
cargo test -p menel-proc
cargo test -p menel
make ci
make gallery-diff
```

`make gallery-diff` adds the scene `window-settings-delete-workspace`.

By hand, on Windows:

1. Delete a workspace of the workspaces folder that has running sessions: the file is in the
   Recycle Bin and its tabs are gone.
2. Delete a project's `menel.toml` with the switch off: the file stays and the workspace leaves
   the list.
3. Repeat with the switch on for a file under `\\wsl.localhost\…`: the banner gives the error
   and the file is untouched.

## Notes and follow-ups

- On network shares such as `\\wsl.localhost`, *Also delete menel.toml* fails with a banner,
  because there is no Recycle Bin there. Hiding the switch for such paths is a follow-up.
- The dialog's switches and the form button are mouse only; the palette and `Enter`/`Esc` cover
  the keyboard.
- A workspace whose file does not parse cannot be deleted from the form.
- Sessions are matched by project name: two workspaces with the same name share their sessions.
- The implementer ran in a MENEL child tab (`ws-delete`) without building or testing. The
  orchestrator added forgetting the ended sessions.
