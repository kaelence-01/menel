# ADR-0025 — Folder picker, and sessions as cards in the workspace form

- **Status:** Accepted (2026-12-25)
- **Date:** 2026-12-25
- **Amends:** [ADR-0015](0015-workspace-editor.md) (the palette's folder prompt),
  [ADR-0017](0017-settings-tab.md) §2 (where the sessions of a workspace are shown)
- **Validated in:** the MENEL Feature Demo, *Propuesta* mode

## Context

Every folder in MENEL is typed by hand: **New session in folder…**, **New workspace in folder…**,
and the *Root folder* and *Folder* fields of Settings › Workspaces. The owner finds it tedious.

ADR-0015 rejected a native file dialog because it needs a dependency per platform. It also does
not know about WSL distros as MENEL does.

A workspace can mix systems, because the shell belongs to each session and not to the workspace.
So the folders to offer depend on the shell that will open there.

Checked on Windows 11 with a Debian distro (2026-12-25):

- PowerShell starts in `\\wsl.localhost\Debian\home\…`.
- `cmd.exe` does not support UNC folders: it prints a warning and starts in `C:\Windows`.
- Listing `\\wsl.localhost\Debian\home\…` from Windows takes milliseconds once the distro runs.
- Listing `\\wsl.localhost\Debian\mnt\c` is refused (*access denied*).

## Decision

### 1. A picker inside the palette

- A new mode of the palette card, like the branch switcher (ADR-0014): a filter, the system, the
  path as crumbs, shortcuts to known folders, the subfolders, and the folder that would be chosen.
- `Enter` opens a folder, `Backspace` on an empty filter goes up, `Ctrl+Enter` chooses, `Tab`
  changes the system, `Esc` goes back.
- A path can still be typed or pasted. A path of another system is converted when the current one
  can reach it (`C:\src` is `/mnt/c/src` in WSL); otherwise the picker offers to switch.
- The picker only lists folders of one system at a time: Windows or one distro. For a session of a
  workspace the system is fixed by its shell. On Linux and macOS there is only one system.

### 2. The UI lists the folders, on a worker thread

- The UI process reads the folders with `std::fs`, on a worker thread, as `editor_io` already does.
  The host protocol does not change.
- A distro is read through `\\wsl.localhost\<Distro>\…`, and its `/mnt/<drive>/…` through
  `<Drive>:\…`. Its home comes from one `wsl.exe` call in `menel-proc`.
- Answers carry a ticket, so a late one is dropped.

### 3. What is written to `menel.toml`

- A session folder inside the root is written relative to it, with `/`. Any other is absolute.
- A root chosen in WSL is written as `/home/…` while every shell of the workspace is that distro,
  and as `\\wsl.localhost\<Distro>\…` once another shell needs it.

### 4. Sessions are cards in the form

- The left column of Settings › Workspaces lists only workspaces. The form shows the workspace's
  fields and then one card per session: name, shell, folder with **Browse…**, and where it opens.
- The selected card also shows the rest of its fields (parent, what it runs, environment). Dragging,
  nesting, reordering and the running mark move from the tree rows to the cards.
- *Opens in …* is a note, not a validation: it turns FAILED when the shell cannot start in that
  folder, but saving is not blocked.

## Consequences

- Choosing a folder needs no typing, and a mixed workspace shows where each session will open.
- The first folder of a stopped distro takes as long as the distro takes to start; the picker says
  so and the window does not block.
- The form can be taller than the window, so it scrolls.

## Alternatives considered

| Option | Why not |
| --- | --- |
| A native file dialog | A dependency per platform (ADR-0015), and no notion of distros |
| List the folders in the host or the guest | A protocol change, for files the UI can already read |
| List a distro with `wsl.exe … ls` | A process per folder, about 0.6 s each |
| Limit the folders to those of the shell | A path under `/mnt/c` is valid in WSL and common |

## Revisit if

- MENEL gets sessions on other machines (SSH, Docker): the UI cannot read those folders.
