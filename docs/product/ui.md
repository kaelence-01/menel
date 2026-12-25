# MENEL UI design system

How MENEL's interface is built, and how to add to it without drifting from the identity. The
decision is [ADR-0009](../adr/0009-ui-design-system.md), with the quiet surfaces of
[ADR-0019](../adr/0019-quiet-surfaces.md); the brand itself is the Notion page
*MENEL — Identidad de marca*; the approved target is the canvas *MENEL UI — propuesta de sistema
de diseño*.

## Principles

1. **The terminal is the content.** Panes are the only surfaces in the window; the terminal
   shares its pane's OBSIDIAN. The chrome around it stays quiet, and the side panels can be
   hidden.
2. **Separate by surface and space, not by outline.** The sidebar and the right column sit on
   VOID with no card. Borders are kept for what needs them: fields, the focus outline, the drop
   preview, error blocks and floating surfaces. Controls are fills, not outlines.
3. **Cyan is functional.** CYAN marks focus, the one main action, links and the symbol. It is
   never decoration, and it is used sparingly: a lone pane has no focus outline, and among
   several the focused one has a 1 px `FOCUS_SOFT` line.
4. **A status is colour + shape + label**, all derived from one `Dot`. Nothing relies on colour
   alone, and the UI must read in black and white.
5. **Words in Inter, numbers and identifiers in JetBrains Mono, only the wordmark in Space
   Grotesk.**
5. **No decorative stars, gradients or glows** (brand rules).

## Where things live

| Layer | Path | Holds |
| --- | --- | --- |
| Tokens | `crates/menel/src/view/theme.rs` | colours, `space`, `radius`, `size`, `text` roles, `status_color`, `status_icon` |
| Primitives | `crates/menel/src/view/canvas.rs` | `fill`, `fill_bordered`, `ring`, `icon`, `text`, `text_right`, `text_centred`, `set_popup`, hit regions |
| Components | `crates/menel/src/view/ui/` | `card`, `section_heading`, `status_mark`, `status_chip`, `button`, `text_button`, `icon_button`, `badge`, `kbd`, `monogram`, `meter`, `sparkline`, `list_row`, `lockup`, `tab`, `segmented`, `git_chip`, `error_block`, `wrap_lines`, `drop_preview`, `direction_picker`, `text_field`, `field_label`, `field_hint`, `field_error`, `select`, `dropdown`, `swatches`, `key_value_row`, `group_title`, `grip`, `drop_mark`, `chip_button`, `popover`, `toml_view`, `switch`, `sheet` |
| Screens | `crates/menel/src/view/*.rs` | sidebar (with the brand band and the version mark), panes, right panel, palette, search, the Settings tab (`settings.rs`, with the General form in `general.rs`), update chip and popover, command line |
| Renderer | `crates/menel-render` | bundled fonts (`assets/fonts/`), weights and tracking, borders, vector icons (`icons.rs`) |

## Tokens

- **Colours:**
  - VOID (window, `#292929`), OBSIDIAN (panes, cards, the active project block, `#303030`),
    ELEVATED (palette, switcher, popovers, dropdowns, sheets, `#383838`), NEBULA (hairlines,
    selected rows, Secondary fills, `#444444`) and NEBULA_2 (the selected segment, switch
    tracks, `#4E4E4E`): pure greys, no tint;
  - STAR and SILVER for text;
  - DIM for inactive marks, still 4.5:1 on every surface (a test checks STAR, SILVER and DIM on
    VOID, OBSIDIAN and ELEVATED);
  - CYAN as the accent (`#8FBBC0`, a muted cyan), and FOCUS_SOFT (CYAN at about 60 %) for the focused pane's line;
  - WORKING, WAITING, DONE, FAILED and IDLE for status;
  - SCRIM behind dialogs;
  - the project palette (below).
- **Project palette** ([ADR-0012](../adr/0012-projects-and-tabs.md)): `PROJECT_PERIWINKLE`,
  `PROJECT_LILAC`, `PROJECT_VIOLET`, `PROJECT_ORCHID` and `PROJECT_LIME` identify a project by its
  monogram, the left edge of its sidebar block and the top edge of its pane headers. Each is at
  least 30° of hue away from CYAN and every status colour and has 4.5:1 contrast on OBSIDIAN (a
  test in `theme.rs` checks both). A project colour never replaces a status colour or shape, and
  focus stays CYAN. Fills and guide lines use it at low alpha (`project_tint`).
- **Spacing** (`space`): 4, 6, 8, 10, 16, 24.
- **Radius** (`radius`): CONTROL 6, CARD 8.
- **Text roles** (`text`): BRAND, TITLE, BODY, LABEL, META, SECTION, PROMPT and DATA. Change only
  the colour of a role (`text::META.color(WAITING)`); if no role fits, add one to `theme.rs`.
  Titles are in sentence case (*Projects*, *Session*): SECTION draws them as given. Only the
  palette's prompt (PROMPT) and the wordmark are in capitals.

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

There is no header band. With the integrated title bar (the default on Windows and macOS) MENEL's
top row *is* the title bar: brand band, tab bar and caption buttons share it, and the sidebar, the
panes and the right column start under it. With the native title bar they start right under the
system's bar. See *The title bar* below ([ADR-0020](../adr/0020-integrated-title-bar.md)).

- The sidebar opens with the **brand band** (`size::BRAND_H`; in the title bar row when the bar
  is integrated): lockup, version mark (the
  installed version only, in DIM) and workspace name. The name is dropped when the version mark
  leaves no room for it.
- There is no bottom row ([ADR-0021](../adr/0021-sidebar-command-line.md)). The foot of the
  sidebar holds *Run a command* and under it the host status with the update chip (when there is
  something to say). The **Panel** button is an icon in the top row, after the tabs. Banners are
  a toast at the bottom of the work area. MENEL's own usage is only in *Resources*.
- The layout presets are four drawn icons (focus, main + stack, columns, grid), not labels.
- The sidebar has a **compact rail** (56 px): monogram and status marks per project, the `›`
  button and the host mark. `Ctrl+Shift+E` or the icon in the *Projects* heading switches it.
- The **right column** sits on VOID with no card: *Attention* on top, *Resources* below. The
  attention list takes at most 60 % of the column, its items are OBSIDIAN with a left bar in the
  item's colour; an empty list is one line (*Nothing needs you right now.*) and Resources moves up
  under it.
- The **tab bar** (`size::TAB_BAR_H`, or the title bar row when integrated) sits above the panes ([ADR-0013](../adr/0013-project-layouts.md))
  with no line under it. From the left: the **project pill** (monogram tile and name in
  TITLE; *Sessions* without colour for the ungrouped project) and one **tab** per session of the
  project: status mark, name, `↳` before a sub-agent, STAR text and a CYAN underline when focused,
  SILVER otherwise. A tab that is not in the layout (hidden) is drawn in DIM, and keeps its status
  shape. The focused tab also shows `×`, which closes it like `Ctrl+Shift+W`. Closing the focused tab moves the
  focus to the next tab of the same project in sidebar order, else the previous one; another
  project takes it only when the closed tab was the last of its own. After the session
  tabs, the **Settings tab** (`⚙ Settings`, when open) is a view tab with no session (see
  [The Settings tab](#the-settings-tab)); a `+` after it opens a new tab in the project, with the
  default shell when one is set. On the
  right, the **preset switcher** (Focus, Main + stack,
  Columns, Grid) as one segmented control: an OBSIDIAN track with the current preset on
  NEBULA_2 in STAR; a layout the user shaped by hand shows
  a *Custom* mark before it and no preset selected. When the tabs do not fit, `+N` stands for
  those left out, earlier tabs first; the focused tab, the pill and the switcher always stay.
  `Ctrl+Shift+G` cycles the presets. Focus, Columns and Grid use every tab of the project; **Main +
  stack** uses only the focused session's tree: its root on the left, its sub-agents stacked on
  the right, the other trees hidden, and a root without sub-agents alone
  ([ADR-0022](../adr/0022-main-stack-follows-the-focused-tree.md)). Dragging a tab **along the bar** reorders the project's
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
- The sidebar is headed **Projects** (with a `+` for an ungrouped session; on Windows it opens
  a `dropdown` of the WSL distros and PowerShell, on the default shell) and holds one
  **block** per project, with no frame: the block that holds the focused tab is an OBSIDIAN
  surface, and a coloured project has a left edge in its colour. The block header has a chevron
  (`▾` open, `▸` collapsed), the monogram tile, the name with `N tabs` in META, and a `+` that
  opens a new tab in that project, like the one of the tab bar. A project with declared sessions (from a `menel.toml`) also
  has a `⋯` left of the `+` that opens its workspace in Settings › Workspaces. An open block shows
  a summary line (`2 working`, `1 waiting`, each with its status mark), led by the Git chip of the
  project's first top-level tab when it has one (`⎇ develop ●3 · 1 working`; the statuses that do
  not fit are dropped, never the branch), and its tabs as rows, with sub-agents indented under
  their parent and a thin guide line in the project colour. A collapsed block shows one status
  mark per tab (eight at most, then `+N`) and no rows. Sessions without a project form the last
  block, **Sessions**, without colour, monogram or `+`. `▲ N more` and `▼ N more` count only rows
  of open blocks.
- A **pane** is an OBSIDIAN surface with a NEBULA hairline; the terminal shares the surface and
  the header has no divider. When more than one pane shows, the focused one has a 1 px
  FOCUS_SOFT outline and the others show their name in SILVER; a lone pane has no outline. The
  bell flash is a 2 px WAITING ring on any pane.
- A **pane header** names its session from the fields: `group › name` in TITLE. A tab of a
  project also has a top edge in the project colour and a small monogram before the name. The window title a program sets (Claude Code puts a summary
  of its conversation there) follows in META and never replaces the name. Then come the folder,
  the **Git chip** ([ADR-0014](../adr/0014-git-in-panes.md)), the status chip, the agent and the
  metrics. The status chip has no border or fill: the status mark and its word in SILVER. A
  narrow pane drops the metrics first, then the agent, the program title, the Git chip
  and the folder; the monogram, the name and the status chip stay.
- The **Git chip** (`git_chip`) has no border and reads `⎇ develop ●3 ↑1 ↓2`. `⎇` and the branch
  are SILVER (the branch in DATA, ellipsized past `size::GIT_LABEL_MAX_W`; a detached HEAD shows
  the short commit hash). `●N` in WAITING counts changed and untracked files, `↑A` and `↓B` in
  SILVER count commits ahead of and behind the upstream; each counter is omitted at zero. There is
  no chip outside a repository, before the first answer, or when the host does not announce the
  `"git"` feature. The status refreshes when a pane appears, when its folder changes and every 5 s
  while MENEL has the focus; an unfocused window asks for nothing. A click on the chip, in a pane
  header or on a project's summary line, opens the branch switcher of that session.

### The title bar

[ADR-0020](../adr/0020-integrated-title-bar.md); `[window] title_bar` or Settings › General,
applied at the next start. Gallery: `window-titlebar*.png`.

- **Native** (`[window] title_bar = "native"`, and every window on Linux until M6): the system's
  title bar, always dark (`Theme::Dark`), with today's layout under it.
- **Integrated** (the default on Windows and macOS): no system title bar. The top row spans the
  window at `size::TITLE_BAR_H` and the sidebar and right column start under it. From the left:
  the leading inset (`menel_window::TRAFFIC_LIGHTS_W` for the macOS traffic lights, 0 on Windows), the
  brand band, the project pill and tabs, the layout presets, the free space and, on Windows, the
  caption buttons.
- **Dragging.** The brand band and the free space move the window; at least
  `size::TITLE_DRAG_MIN` of free space always stays. On Windows they behave as a native caption
  (double-click maximises, right-click opens the system menu); on macOS MENEL starts the drag
  and a double-click maximises (the system's double-click setting is not read yet). Tabs, presets and buttons keep their own clicks.
- **Caption buttons** (`caption_button`, Windows only): minimise, maximise or restore, close.
  `size::CAPTION_BUTTON_W` wide, the row's height, glyphs in SILVER, no border. Hover is a NEBULA
  fill; close turns `CAPTION_CLOSE` (Windows' close red, the only colour outside the palette)
  with a STAR glyph. Hovering maximise opens the Windows 11 snap layouts.
- **Edges.** A `size::RESIZE_BAND` band around the window resizes it, except when maximised.
- **Narrow windows.** The tabs collapse to `+N` first; the buttons and the drag space stay.
  The project pill takes at most a quarter of the room left of the presets.
- **Full screen** hides the buttons and the drag space.
- The window title names the focused session (`MENEL — acl-financiero › main`) for the taskbar
  and `Alt+Tab`.

### The folder picker

A mode of the palette card ([ADR-0025](../adr/0025-folder-picker.md)). It opens from *New session
in folder…*, *New workspace in folder…*, the last row of the workspace list and every **Browse…**
of Settings › Workspaces.

- **From top to bottom:** the filter (prompt FOLDER), the system switch with the path as crumbs,
  shortcuts to known folders, the subfolders, and a footer with the folder that would be chosen
  and the primary button (*Open session here*, *Open workspace here*, *Use as root*, *Use this
  folder*).
- **One system at a time.** The switch lists Windows and each distro. For the folder of a
  session of a workspace a chip replaces it: the system is the one of the session's shell. On
  Linux and macOS there is no switch.
- **Keys.** `Enter` opens the selected folder, or chooses the current one when it has no
  subfolders. `Backspace` on an empty filter goes up and selects the folder it left.
  `Ctrl+Enter` chooses, `Tab` changes the system, `Esc` goes back.
- **Typing.** Plain text filters the subfolders and also finds known folders elsewhere. A path is
  followed as it is typed or pasted. One of another system is converted when this one can reach it
  (`C:\src` is `/mnt/c/src`), with a note under the target; otherwise a FAILED note says where it
  is and a row offers to switch. Names that start with `.` or `$` show only when the filter does.
- Folders are listed on a worker thread. While a distro boots the card says *Starting WSL
  <distro>…*. When a folder cannot be listed, a typed path can still be chosen.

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

### The Settings tab

A **view tab** that configures workspaces and the app ([ADR-0017](../adr/0017-settings-tab.md)).
It has no session and no PTY, and it fills the layout area below the tab bar. Its view code
is `crates/menel/src/view/settings.rs` (the tab, the tree and the Updates section) and
`view/general.rs` (the General form).

- **Opening.** `Ctrl+,`; the palette entries *Settings*, *Settings: Workspaces*, *Settings:
  Updates* and *Settings: General*; and a click on the version mark. *Settings* and *Settings:
  Workspaces* land on Workspaces. Every old route lands there too: *Edit workspace…* and a
  project's `⋯` open the workspace selected, and *New workspace…*, *New workspace in folder…*,
  *Save as workspace…* and *Add to workspace…* start or open their workspace in the section
  instead of a sheet. *Delete workspace…* opens its workspace there with the question asked.
  - *New workspace…* asks for a name and starts `<name>.toml` in the workspaces folder, with the
    focused tab's folder as root. *New workspace in folder…* opens the folder's `menel.toml` or
    starts one there. *Save as workspace…* asks for a name and fills the form from the open
    sessions; *Add to workspace…* picks a workspace and appends the focused session. Saving
    adopts open sessions without restarting them.
- **The tab.** `⚙ Settings` sits after the session tabs, before `+`, and stays in the tab bar of
  every project until it is closed. When focused it fills the layout area: the panes are not
  drawn, but their sessions keep running and their output is kept. A click on a session tab or a
  sidebar row, or `Ctrl+Tab`, returns to the terminals with the draft as it was. `×` closes it,
  asking *Discard changes?* with **Discard** and **Keep editing** when there are unsaved changes.
  There is no SCRIM and no modal lock; keys, paste, clicks and the wheel reach the tab only while
  it is focused.
- **Sections.** A segmented control at the top of the left column switches between
  **Workspaces**, **Updates** and **General**. A CYAN dot on *Updates* means a release is
  available.

#### Workspaces

Three columns: the workspaces, the form and the live TOML.

- **Left: workspaces.** Every workspace in the home folder, then the other known
  files, with its colour swatch, its name and *N running* or *stopped*. Below:
  *+ New workspace* and *Save open tabs as workspace*. Known files that
  are gone are forgotten, with a banner; the selected file is read on a worker thread and shows
  *Loading…* until it arrives.
- **Centre: the form.** The workspace's fields, then one card per session, then *+ Add session*
  and *Delete workspace…*. It scrolls with the wheel and follows the keyboard focus;
  *▲ More* and *▼ More* say that a part is out of view.
  - Workspace: Name, Colour (Auto and the project swatches), Root folder (placeholder `.`) with
    **Browse…**, and Default shell. When its sessions are in more than one system, a note says
    how the root is shared.
  - Session card: the drag handle, the running mark, the name, the shell, the folder with
    **Browse…**, and *Opens in <path>*. That line is a note: it turns FAILED when the shell cannot
    start there (Command Prompt in a WSL folder, a folder of another distro) or the folder does
    not exist yet, and saving is not
    blocked. Children are indented.
  - The selected card also shows the rest of its fields: Name, Parent (a select of *— (root)* and the sessions that would not make a cycle),
    Shell, Folder (placeholder `root`; *Inherit from <parent>* for a child), Runs (Shell, Agent
    or Command), the agent (claude, codex, Other…), the command line, and Environment as
    key/value rows with *+ Add variable*. *Remove* and `↑`/`↓` are in the form. Renaming a
    session renames it in its children; removing one moves its children up to its parent.
  - Shell selects: Default, WSL, one `wsl:<Distro>` per installed distro (listed in the
    background on Windows), PowerShell 7, PowerShell, Command Prompt and Other…, which shows a
    text field beside the select.
  - The header says *Workspace* in TITLE with the name, the file's path in DATA, and *Kept, not
    editable here: …* when the file has keys the form does not edit (the M5 keys).
- **Errors.** The first validation error is written in plain words under the field it is about,
  in FAILED (`field_error`), and the field is drawn in the error state (a parent error marks
  Parent and every session of a cycle). The row grows to fit the message. A name that breaks the
  rule gets a valid one to try (*Lowercase letters, digits and . _ - only. Try "menel".*). An
  environment error is written beside *Environment*.
- **Footer.** *Fix the field in red to save.* in FAILED when the error's field is on the form,
  *Session "x" needs a fix before saving.* when it is on a card that is not open (its name is in
  FAILED), or the file's own message when no field is named; else the warnings in WAITING, else
  *Saved* or *Not saved*. **Save** (`Ctrl+S`) and **Save and start** (`Ctrl+Enter`, Primary). When a
  running session's declaration changed: *N running session keeps its old settings until
  restarted.* with **Restart now** for that session and **Restart changed (N)**; nothing restarts
  without a click.
- **Right: the TOML, live.** The file exactly as *Save* would write it, rendered from the
  `Document` with the draft applied. It follows every keystroke, keeps comments and kept keys,
  and highlights comments, keys, strings and tables. The selected session's block is marked with
  a CYAN edge and scrolled into view; a validation error marks its line in FAILED. The header
  shows the file name, *live* and **Open in pane ↗**; while the draft does not render, the panel
  keeps the last text that did and says *last valid version* with a WAITING mark. The panel is
  read-only.
- **A narrow window** hides the TOML column and shows a `Form | TOML` switch above the centre
  column.
- **Building the tree.** Drag a session by its handle (six dots) onto another card: the middle
  makes it that card's child, the top or bottom edge places it before or after at that level. The
  target uses the drop preview of the layouts. A drop that would make a cycle is refused, and
  `Esc` cancels. From the keyboard, the *Parent* select makes the same change, and with the cards
  focused `Alt+→` nests the selected session under the one above it and `Alt+←` moves it up one
  level.
- **Deleting.** **Delete workspace…**, a text button at the end of the workspace's form, and the palette entry of the same name, which lists the known workspaces and
  opens the picked one with the question already asked. A workspace without a file yet has no
  button. The question is a card like *Discard changes?*, titled *Delete workspace "<name>"?*,
  with **Delete** (`Enter`) and **Cancel** (`Esc`).
  - A file in the workspaces folder goes to the system trash (*The file goes to the Recycle Bin.*
    on Windows, *…to the trash.* elsewhere), so it can be recovered.
  - A file outside it is only removed from the list (*MENEL forgets it. <path> stays on disk.*).
    The switch *Also delete menel.toml*, off, sends it to the trash too.
  - With unsaved changes it adds *Unsaved changes are lost.*
  - With running or booting sessions in the workspace's project, the switch *Stop its N running
    sessions*, on, kills them and removes them once they end; the workspace's sessions that
    had already ended are removed too. Off, they keep running.
  - The work runs on a worker thread. On success the tree reloads, the form closes and a banner
    says *Workspace "<name>" deleted* or *…removed from the list*. On failure a banner gives the
    reason (*Could not move <file> to the Recycle Bin: …*) and the list and the sessions stay as
    they were. Where there is no trash, such as a network share on Windows, the file is left in
    place.
- **Saving** runs on a worker thread: the footer shows *Saving…* and the tab takes no input until
  it ends. A write goes through `toml_edit`, keeps comments, order and the kept keys, and is
  atomic. When the file changed on disk since it was read, the footer says *menel.toml changed on
  disk.* with **Reload** and **Overwrite**.
- **Save and start** writes, then spawns the declared sessions that are not booting or running,
  like `--workspace`, and shows a banner. Running sessions are never restarted. Parents are
  spawned first; a child is sent when its parent's `SessionCreated` arrives. Adopted sessions
  count as running.
- **Following the file.** While the tab is open, the workspace file and `config.toml` are checked
  every second (modification time, then content hash). Changed on disk with no unsaved edits: the
  form and the TOML reload silently. With unsaved edits: *<file> changed on disk* with
  **Reload** and **Overwrite**.
- **Open in pane ↗** opens the file in a new session running the editor: `[editor] command` when
  set, else `$EDITOR`, else a terminal editor that runs in the pane: `edit` (Microsoft Edit) in a
  native Windows shell, `nano` in WSL, Linux and macOS. A windowed editor such as `notepad` is
  never the default: it opens its own window and leaves the pane empty. The command is split on
  spaces; quoting inside it is not supported.
- **Keys.** `Tab`/`Shift+Tab` move the focus. Text fields edit in place; `←`/`→` cycle selects
  and the colour; `↑`/`↓` move in the session list. A click, `Enter`, `Space` or `↑`/`↓` opens a
  select's list on its value: `↑`/`↓`, `PageUp`/`PageDown` and `Home`/`End` move, `Enter`,
  `Space` or a click choose, `Esc` and `Tab` close it without a change. While it is open it takes
  every key, and a click outside it only closes it. The colour has no list: a click steps it. `Ctrl+S` saves, `Ctrl+Enter` saves and
  starts. `Esc` closes, and with unsaved changes first asks *Discard changes?*.

#### General

The UI settings of `config.toml`, with the same components and a live, read-only `config.toml`
panel with **Open in pane ↗**.

- **Interface:** Font family, Font size, Default shell (with Other… and its field) and Editor
  command. Font family, font size and the default shell say *Applies after restart*.
- **Behaviour:** switches *Warn before pasting several lines*, *Copy on select* and *Check for
  updates*. They take effect when saved.
- **Saving** writes only the keys that changed and keeps the comments: `[font] family` and
  `size`, `[shell] default`, `[paste] warn_multiline`, `[selection] copy_on_select`,
  `[updates] check` and `[editor] command`. The footer shows the status, **Save**, and
  **Reload** / **Overwrite** when the file changed on disk.

#### Updates

The left column shows the installed version, *checked N min ago* (or *not checked yet*, *checked
just now*), **Check now**, and the *Check for updates* switch, which writes `[updates] check`.
The main area shows the release on offer: version, a badge for *N sessions keep running* or
*restarts the host*, its summary lines (or *See release notes*), the download size, and **Update**
or **Update now**; progress while it downloads or installs, and an error block with **Retry**
when it failed. Below: *Installed vX* and **All release notes ↗**.

## Form components

Static drawing for forms such as the Settings tab ([ADR-0017](../adr/0017-settings-tab.md));
the screen that uses them owns focus, keys and hit regions. Fields are `size::FIELD_H` high with a
VOID fill: border NEBULA, CYAN when focused, FAILED when in error (error wins over focus).

- `text_field`: value in BODY, or the placeholder in META; a focused field has a CYAN caret and
  shows the end of a long value behind `…`, an unfocused one its start.
- `field_label` (LABEL) above a field; `field_hint` (META, wrapped) and `field_error` (the same in
  FAILED) under it.
- `select`: a field with a `▾` at the right, the closed state.
- `dropdown`: the open list of a `select`, on the popup layer: an ELEVATED card with a NEBULA
  border, as wide as the select and `space::XS` under it (above it when more rows fit there). One
  `size::FIELD_H` row per option in BODY; the highlighted one on a `list_row`, the select's value
  in CYAN. When the rows do not fit, the ones shown follow the highlight. The Settings tab draws
  it after the TOML column, so its rows are on top for drawing and for hits.
- `swatches`: "Auto" and one `size::SWATCH` square per project colour, the selected one ringed in
  CYAN.
- `key_value_row`: two fields and an `×` icon button, for environment variables.
- `switch`: a track and knob; CYAN with a VOID knob at the right when on, NEBULA_2 with a STAR
  knob at the left when off, and a CYAN ring when focused.
- `grip` and `drop_mark`: the six-dot drag handle in DIM, and the preview of a drop: *into* with
  `drop_preview`, *before* / *after* with a CYAN line on the top or bottom edge.
- `toml_view`: read-only highlighted TOML lines, scrolled, with the selected session's block
  marked by a CYAN edge and a validation error line in FAILED.
- `sheet`: the modal frame, still available for future modal dialogs. A SCRIM over the area, an
  ELEVATED card inset by `space::XXL`, and the content rectangle inside it. The Settings tab does not use
  it.

## The version mark and the update chip

The installed version sits right after the wordmark in DIM (`v0.1.0`), in the brand band at the
top of the sidebar. It shows only the installed version, and a click on it opens Settings ›
Updates. The update state lives in a **chip** at the foot of the sidebar, right of the host status, and
it never opens anything by itself ([ADR-0017](../adr/0017-settings-tab.md) §5):

| State | Chip |
| --- | --- |
| Up to date | none |
| Available, sessions kept | CYAN, `v0.2.3 ready` |
| Available, host restarts | WAITING, `v0.3.0 · restarts` |
| Downloading or installing | `↓ 61%` or `Installing…`, CYAN on NEBULA |
| Installed | DONE, `✓ v0.2.3`, for 10 s after the first start of a new version |
| Failed | FAILED, `Update failed` |

A click opens a **popover** on the popup layer, anchored above the chip; `Esc` or a click outside
closes it. It shows the release summary, which sessions keep running or will end, and the actions:
**Update**, *Later* and *Details* when sessions are kept; **Update now**, *On close* and *Details*
when the release restarts the host; **Retry** and *Details* when it failed. *On close* installs
the update when the window closes. The old modal update dialog is gone.

## Adding or changing a screen

1. Lay it out with `size` and `space` tokens. Regions are separated by `size::GAP`; a `card` is
   an OBSIDIAN surface with no border, so do not add one to separate it.
2. Anything drawn on top of a terminal pane (a dialog, a bar over a pane) goes to the popup
   layer: `c.set_popup(true)` before drawing it. The chrome layer is drawn under the terminal
   grids.
3. Build it from components: a `card` with a `section_heading`, rows with `list_row`, states with
   `status_chip`, actions with `button` (one `Primary` per card at most), failures with
   `error_block`.
4. If you need something twice and no component covers it, add a component to `view/ui/` with a
   test and an entry in the catalogue (`ui::catalogue`).
5. Check the result in the gallery: `menel --gallery <dir>` writes PNGs of the window and the
   catalogue at 1× and 1.5×. `make gallery` writes them to `target/gallery/`; `make gallery-diff`
   renders `develop` (or `base=<ref>`) too and writes `target/gallery-diff/index.html` with the
   scenes that changed side by side. The gallery is deterministic, so an unchanged scene is
   byte-identical.
6. `make ci`. The test `view::lint::view_code_uses_tokens` fails on a colour literal or a raw
   pixel size in view code outside `theme.rs`. Its legacy allowlist is empty and stays empty.

## Not yet

- **Light theme.** Tokens are named by role, so a second palette can replace the values.
- **The `.exe` icon resource.** It comes with the installer (ADR-0008). The window icon is
  already drawn from the symbol.
