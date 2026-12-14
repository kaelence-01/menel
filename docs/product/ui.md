# MENEL UI design system

How MENEL's interface is built, and how to add to it without drifting from the identity. The
decision is [ADR-0009](../adr/0009-ui-design-system.md); the brand itself is the Notion page
*MENEL — Identidad de marca*; the approved target is the canvas *MENEL UI — propuesta de sistema
de diseño*.

## Principles

1. **The terminal is the content.** The terminal sits on VOID. The chrome around it stays
   quiet, and the side panels can be hidden.
2. **Cyan is functional.** CYAN marks focus, the one main action, links and the symbol. It is
   never decoration.
3. **A status is colour + shape + label**, all derived from one `Dot`. Nothing relies on colour
   alone, and the UI must read in black and white.
4. **Words in Inter, numbers and identifiers in JetBrains Mono, only the wordmark in Space
   Grotesk.**
5. **No decorative stars, gradients or glows** (brand rules).

## Where things live

| Layer | Path | Holds |
| --- | --- | --- |
| Tokens | `crates/menel/src/view/theme.rs` | colours, `space`, `radius`, `size`, `text` roles, `status_color`, `status_icon` |
| Primitives | `crates/menel/src/view/canvas.rs` | `fill`, `fill_bordered`, `ring`, `icon`, `text`, `text_right`, `text_centred`, `set_popup`, hit regions |
| Components | `crates/menel/src/view/ui/` | `card`, `section_heading`, `status_mark`, `status_chip`, `button`, `icon_button`, `badge`, `kbd`, `monogram`, `meter`, `sparkline`, `list_row`, `lockup`, `tab`, `segmented`, `git_chip`, `error_block`, `wrap_lines`, `drop_preview`, `direction_picker`, `text_field`, `field_label`, `field_hint`, `field_error`, `select`, `swatches`, `key_value_row`, `sheet` |
| Screens | `crates/menel/src/view/*.rs` | sidebar (with the brand band and the version mark), panes, right panel, palette, search, update dialog, command line |
| Renderer | `crates/menel-render` | bundled fonts (`assets/fonts/`), weights and tracking, borders, vector icons (`icons.rs`) |

## Tokens

- **Colours:**
  - VOID, OBSIDIAN, NEBULA, NEBULA_2 for surfaces;
  - STAR and SILVER for text;
  - DIM for inactive marks;
  - CYAN as the accent;
  - WORKING, WAITING, DONE, FAILED and IDLE for status;
  - SCRIM behind dialogs;
  - the project palette (below).
- **Project palette** ([ADR-0012](../adr/0012-projects-and-tabs.md)): `PROJECT_PERIWINKLE`,
  `PROJECT_LILAC`, `PROJECT_VIOLET`, `PROJECT_ORCHID` and `PROJECT_LIME` identify a project by its
  monogram, the left edge of its sidebar block and the top edge of its pane headers. Each is at
  least 35° of hue away from CYAN and every status colour and has 4.5:1 contrast on OBSIDIAN (a
  test in `theme.rs` checks both). A project colour never replaces a status colour or shape, and
  focus stays CYAN. Fills and guide lines use it at low alpha (`project_tint`).
- **Spacing** (`space`): 4, 6, 8, 10, 16, 24.
- **Radius** (`radius`): CONTROL 4, CARD 6.
- **Text roles** (`text`): BRAND, TITLE, BODY, LABEL, META, SECTION and DATA. Change only the
  colour of a role (`text::META.color(WAITING)`); if no role fits, add one to `theme.rs`.

| Status | Colour | Shape |
| --- | --- | --- |
| Starting | CYAN | ring |
| Working | WORKING | dot |
| Waiting | WAITING | square |
| Idle | IDLE | ring |
| Done | DONE | dot |
| Failed | FAILED | triangle |
| Shell (no agent) | CYAN | small dot |
| Ended | DIM | open square |

## Window layout

There is no header band: the cards start right under the window's title bar, so the terminals
get the height.

- The sidebar opens with the **brand band** (`size::BRAND_H`): lockup, version mark and
  workspace name. The name is dropped when the version mark leaves no room for it.
- The **command line** at the bottom holds *Run a command* on the left, banners in the middle,
  and on the right the host status, MENEL's own usage and the Panel button. The Grid/Focus button left the command line: the tab
  bar replaces it.
- The **tab bar** (`size::TAB_BAR_H`) sits above the panes ([ADR-0013](../adr/0013-project-layouts.md))
  with a NEBULA line under it. From the left: the **project pill** (monogram tile and name in
  TITLE; *Sessions* without colour for the ungrouped project) and one **tab** per session of the
  project: status mark, name, `↳` before a sub-agent, STAR text and a CYAN underline when focused,
  SILVER otherwise. A tab that is not in the layout (hidden) is drawn in DIM, and keeps its status
  shape. The focused tab also shows `×`, which closes it like `Ctrl+Shift+W`. A `+` after the last
  tab opens a new tab in the project. On the right, the **preset switcher** (Focus, Main + stack,
  Columns, Grid) with the current preset bordered in CYAN; a layout the user shaped by hand shows
  a *Custom* mark before it and no preset selected. When the tabs do not fit, `+N` stands for
  those left out, earlier tabs first; the focused tab, the pill and the switcher always stay.
  `Ctrl+Shift+G` cycles the presets. Dragging a tab **along the bar** reorders the project's
  top-level tabs: a CYAN vertical mark shows where it will land, and no drop preview is shown
  over the panes meanwhile. Sub-agents move with their parent. The sidebar, the tab bar and the
  presets use the same order, and it is saved with the layouts.
- Shortcuts are listed in the palette, not on screen. `Ctrl+Shift+T` opens **New tab here**: a
  new shell in the project and folder of the focused tab.
- **Arranging panes.** Any of these turns the layout into Custom.
  - *Dock:* drag a pane header, or a tab of the tab bar, over another pane. A drop preview (CYAN
    at low alpha with a CYAN border) shows the result: the four edge bands, a quarter of the pane
    each, dock beside that pane and preview its half on that side; the centre swaps the two panes
    and previews the whole pane. A hidden tab dropped on an edge joins the layout, on the centre
    it takes the pane's place. Dropping anywhere else, or on the dragged pane itself, cancels. A
    press that moves less than 4 px is a plain click. Docking is refused when it would show more
    than six panes or push one below the minimum.
  - *Dividers:* the gap between two panes is a handle; the pointer becomes a resize arrow over
    it. The panes follow the pointer at once, but the terminals keep their size until the mouse
    button is released, then each changed pane resizes once. A pane never gets smaller than 20
    columns by 5 rows.
  - *Keyboard:* `Alt+←↑→↓` moves the focus to the neighbouring pane in that direction (nothing
    happens at an edge). `Alt+Shift+←↑→↓` moves the focused pane's divider on that side by one
    step, 2 columns sideways or 1 row vertically, and turns the layout into Custom. A key has no
    release, so the terminals are resized 300 ms after the last press. These chords no longer
    reach the program in the pane; every other `Alt` chord still does.
  - *Split:* `Ctrl+Shift+D` (also **Split pane** in the palette) covers the focused pane with a
    SCRIM and a pad of four arrows. The arrow keys or a click on an arrow open a new tab like
    **New tab here** on that side of the pane; `Esc` or a click elsewhere cancels, and no key
    reaches the terminal meanwhile.
- The sidebar is headed **Projects** (with `+ New` for an ungrouped session) and holds one
  **block** per project: a rounded card on a slightly lighter fill, with a NEBULA_2 border when
  it holds the focused tab and a left edge in the project colour. The block header has a chevron
  (`▾` open, `▸` collapsed), the monogram tile, the name with `N tabs` in META, and a `+` that
  opens a new tab in that project. A project with declared sessions (from a `menel.toml`) also
  has a `⋯` left of the `+` that opens its workspace editor. An open block shows a summary line (`2 working`, `1 waiting`,
  each with its status mark), led by the Git chip of the project's first top-level tab when it has
  one (`⎇ develop ●3 · 1 working`; the statuses that do not fit are dropped, never the branch), and
  its tabs as rows, with sub-agents indented under their parent
  and a thin guide line in the project colour. A collapsed block shows one status mark per tab
  (eight at most, then `+N`) and no rows. Sessions without a project form the last block,
  **Sessions**, without colour, monogram or `+`. `▲ N more` and `▼ N more` count only rows of
  open blocks.
- A **pane header** names its session from the fields: `group › name` in TITLE. A tab of a
  project also has a top edge in the project colour (under the focus ring, which stays CYAN) and
  a small monogram before the name. The window title a program sets (Claude Code puts a summary
  of its conversation there) follows in META and never replaces the name. Then come the folder,
  the **Git chip** ([ADR-0014](../adr/0014-git-in-panes.md)), the status chip, the agent and the
  metrics. A narrow pane drops the metrics first, then the agent, the program title, the Git chip
  and the folder; the monogram, the name and the status chip stay.
- The **Git chip** (`git_chip`) has no border and reads `⎇ develop ●3 ↑1 ↓2`. `⎇` and the branch
  are SILVER (the branch in DATA, ellipsized past `size::GIT_LABEL_MAX_W`; a detached HEAD shows
  the short commit hash). `●N` in WAITING counts changed and untracked files, `↑A` and `↓B` in
  SILVER count commits ahead of and behind the upstream; each counter is omitted at zero. There is
  no chip outside a repository, before the first answer, or when the host does not announce the
  `"git"` feature. The status refreshes when a pane appears, when its folder changes and every 5 s
  while MENEL has the focus; an unfocused window asks for nothing. A click on the chip, in a pane
  header or on a project's summary line, opens the branch switcher of that session.

### The branch and worktree switcher

A mode of the palette card ([ADR-0014](../adr/0014-git-in-panes.md) §3 and §5), not a second
popup: it keeps the palette's width, position, scrim and dismiss strips, and `Esc` or a click
outside closes it. It opens from the Git chip or from **Switch branch…** in the palette, which is
listed only when the focused session has Git info. It shows at once with *Loading branches…* and
fills when the host answers.

- **Title:** the repository folder's name in TITLE and the current branch as a Git chip.
- **Search** (CYAN `BRANCH` prompt): filters every row by a case-insensitive substring of its name
  or path.
- **Sections** in the SECTION role, hidden when empty:
  - *Local:* the branch the session is on has a CYAN dot and does nothing; a branch checked out in
    another worktree shows that path in DATA, and `Enter` opens a tab there instead of switching.
  - *Remote:* `origin/x` names. A remote branch with a local branch of the same name is hidden:
    the local row covers it.
  - *Worktrees:* the path (shortened like the pane folder) and its branch or short hash; the
    session's own worktree has the CYAN dot.
- **Keys:** `↑`/`↓` move over rows (headings are skipped), `Enter` acts, `Ctrl+Enter` opens the
  branch as a worktree tab, `Esc` closes. The selected Local or Remote row shows an **Open as tab**
  button on its right with the same effect as `Ctrl+Enter`; a click on a row acts like `Enter`.
  - `Enter` on a Local or Remote row switches the session's folder to the branch. `Ctrl+Enter`
    (or the button) opens the branch's worktree in a new tab and creates it first when the branch
    has none.
  - A **worktree tab** is **New tab here** from that session, in the same project, shell and
    distro, with the worktree as its folder.
- **While a request runs** the card shows *Switching to x…* (or *Opening a worktree for x…*) and
  only `Esc` works; closing it leaves the request running, and its result then shows as a banner.
  A result with no switcher waiting for it always shows as a banner. A successful switch closes
  the switcher with git's message in the banner (the host sends the new status itself).
- **Agents.** When an agent that is Working or Waiting runs in any session of the same repository,
  a switch first asks: *claude is working in this folder (api › main) +1 more. Switching
  branches changes the files under it.* with **Switch anyway** (`Enter`) and **Cancel** (`Esc`,
  back to the list). Opening a worktree tab never asks, since it leaves the files alone.
- **Refusals** appear in the card as an **error block** (FAILED on VOID, with a FAILED border
  and the Failed triangle) and the action that follows, selected, so `Enter` runs it. MENEL never
  stashes.

  | Refusal | Message | Action |
  | --- | --- | --- |
  | Uncommitted changes | *3 uncommitted changes in this folder. MENEL does not stash them.* | **Open `<branch>` as worktree tab** |
  | Checked out elsewhere | *`<branch>` is checked out in `<path>`.* | **Open that worktree** |
  | Not found, timeout, other failure | git's own message | none; `Esc` closes |

  `Esc` closes the card after a refusal.

### The workspace editor

A form over a `menel.toml` ([ADR-0015](../adr/0015-workspace-editor.md)), drawn with `sheet` over
the layout area below the tab bar. The terminals keep running under the SCRIM; the sheet is
**modal**, so no key, paste, click or wheel reaches them while it is open, and a click outside
it does nothing.

- **Opening.**
  - *Edit workspace…* in the palette opens the workspace of the focused tab when it is declared
    and its file is known. Otherwise the palette lists the known workspaces (name, path in META)
    and a last row, *Open workspace in folder…*.
  - *New workspace in folder…* asks for a folder: its `menel.toml` opens, or a new form starts
    there, named after the folder, with the focused tab's shell (or the default) as its default
    shell.
  - *New workspace…* asks only for a name and starts `<name>.toml` in the workspaces folder
    ([ADR-0016](../adr/0016-workspace-trees-and-home.md)), with the focused tab's folder as root.
    Nothing is written until the first save, which creates the folder.
  - *Save as workspace…* asks for a name and fills a new form from the open sessions: every
    running session of the focused tab's project, or the focused ungrouped tab and its running
    sub-agents. Names, folders, WSL shells and parents come from the sessions. Saving adopts
    them (`Adopt`, feature `adopt`) without restarting them; a host without the feature gets
    *Saved. This host cannot adopt open sessions: …*. A file that already exists is refused.
  - *Add to workspace…* picks a workspace and opens it with the focused tab appended as a new
    session; saving adopts it.
  - The `⋯` of a declared project's header opens that project's workspace.
  - The workspace list shows the files of the workspaces folder first, then the other known
    files. Known files that are gone are forgotten, with a banner. The file is read on a worker
    thread; the sheet shows *Loading…* until it arrives.
- **Header:** *Workspace* in TITLE, the name, the shortcuts on the right, the file's path in
  DATA, and *Kept, not editable here: …* when the file has keys the form does not edit (the M5
  keys).
- **Project:** Name, Colour (Auto and the project swatches), Root folder (placeholder `.`) and
  Default shell.
- **Sessions:** the list on the left marks each session *running* or *not running* in the host,
  children with `↳` indented by depth, with *+ Add session*, *Remove* and `↑`/`↓`. The selected
  session's detail on the right has Name and Parent (a select of `— (root)` and the sessions
  that would not make a cycle), Shell and Folder (placeholder `root`; *Inherit from <parent>*
  for a child), Runs (Shell, Agent or Command) and the agent (claude, codex, Other…), the command
  line, and Environment as key/value rows with *+ Add variable*. Renaming a session renames it in
  its children; removing one moves its children up to its parent.
- **Shell selects:** Default, WSL, one `wsl:<Distro>` per installed distro (listed in the
  background on Windows), PowerShell 7, PowerShell, Command Prompt and Other…, which shows a text
  field beside the select.
- **Footer:** the first validation error in FAILED, its field drawn in the error state (a parent
  error marks Parent and every session of a cycle); else the warnings in WAITING, else *Saved* or
  *Not saved*. A form filled from open sessions adds *Environment variables and agents of open
  sessions are not known: check them.* until its first save. Above it, *N running sessions keep their old
  settings until restarted.* when the edit touches running sessions. Buttons Save, Save and
  start (CYAN) and Close.
- **Keys:** `Tab`/`Shift+Tab` move the focus. Text fields edit in place; `←`/`→` cycle selects
  and the colour; `↑`/`↓` move in the session list. Paste (`Ctrl+V`, `Ctrl+Shift+V`,
  `Shift+Insert`) goes into the focused field, first line only. `Ctrl+S` saves, `Ctrl+Enter`
  saves and starts. `Esc` closes, and with unsaved changes first asks *Discard changes?*
  (Discard with `Enter`, Keep editing with `Esc`).
- **Mouse:** a click focuses a field, moves a select to its next value, acts on a button or
  selects a session.
- **Saving** runs on a worker thread: the footer shows *Saving…* and the sheet takes no input
  until it ends. A write keeps comments, order and the kept keys, and is atomic. When the file
  changed on disk since it was read, the footer says *menel.toml changed on disk.* with
  **Reload** and **Overwrite**.
- **Save and start** writes, then spawns the declared sessions that are not booting or running,
  like `--workspace`, shows a banner and closes the sheet. Running sessions are never restarted.
  Parents are spawned first; a child is sent when its parent's `SessionCreated` arrives. Adopted
  sessions count as running.

## Form components

Static drawing for forms such as the workspace editor ([ADR-0015](../adr/0015-workspace-editor.md));
the screen that uses them owns focus, keys and hit regions. Fields are `size::FIELD_H` high with a
VOID fill: border NEBULA, CYAN when focused, FAILED when in error (error wins over focus).

- `text_field`: value in BODY, or the placeholder in META; a focused field has a CYAN caret and
  shows the end of a long value behind `…`, an unfocused one its start.
- `field_label` (LABEL) above a field; `field_hint` (META, wrapped) and `field_error` (the same in
  FAILED) under it.
- `select`: a field with a `▾` at the right; it draws only the closed state.
- `swatches`: "Auto" and one `size::SWATCH` square per project colour, the selected one ringed in
  CYAN.
- `key_value_row`: two fields and an `×` icon button, for environment variables.
- `sheet`: the editor's frame. A SCRIM over the area, a card inset by `space::XXL`, and the content
  rectangle inside it.

## The version mark and the update dialog

The installed version sits right after the wordmark in DIM (`v0.1.0`), in the brand band at the
top of the sidebar. It is the only place the app talks about updates on its own ([ADR-0010](../adr/0010-in-app-updates.md)):
a newer release turns it into `v0.1.0 → v0.2.0` with a CYAN dot, progress (`↓ v0.2.0 · 42%`)
replaces it while installing, and a failure reads *Update failed* in FAILED. Nothing opens by itself; a click opens
the dialog, a small card on the popup layer with one Primary button.

## Adding or changing a screen

1. Lay it out with `size` and `space` tokens. Cards are separated by `size::GAP`.
2. Anything drawn on top of a terminal pane (a dialog, a bar over a pane) goes to the popup
   layer: `c.set_popup(true)` before drawing it. The chrome layer is drawn under the terminal
   grids.
3. Build it from components: a `card` with a `section_heading`, rows with `list_row`, states with
   `status_chip`, actions with `button` (one `Primary` per card at most), failures with
   `error_block`.
4. If you need something twice and no component covers it, add a component to `view/ui/` with a
   test and an entry in the catalogue (`ui::catalogue`).
5. Check the result in the gallery: `menel --gallery <dir>` writes PNGs of the window and the
   catalogue. Compare them before and after the change.
6. `make ci`. The test `view::lint::view_code_uses_tokens` fails on a colour literal or a raw
   pixel size in view code outside `theme.rs`. Its legacy allowlist is empty and stays empty.

## Not yet

- **Light theme.** Tokens are named by role, so a second palette can replace the values.
- **The `.exe` icon resource.** It comes with the installer (ADR-0008). The window icon is
  already drawn from the symbol.
