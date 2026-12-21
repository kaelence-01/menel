# ADR-0018 — Restarting a finished or lost session in place

- **Status:** Accepted (built in v0.3.1)
- **Date:** 2026-12-15

## Context

Closing the MENEL window does not end sessions: the host keeps them, and the next window attaches
to them again. Their processes still end when the process that holds them ends:

- the host stops: an update replaces it (ADR-0010, ADR-0014 §1), or Windows signs out, restarts
  or shuts down. The next host marks the sessions it finds in `state.json` as `Lost`;
- the WSL guest stops: `wsl --shutdown`, WSL's idle shutdown, or Windows ending it (the owner's
  log shows exit code `0x40010004` on sign-out). Its sessions become `Lost`;
- the program itself exits (`exit` in a shell, an agent that ends): `Exited`.

The tab stays with *Session lost … · Ctrl+Shift+W removes it* (or *Session ended*). Every key
only repeats the note. To get the session back the owner closes the tab and opens a new one,
and the new tab lands at the end, out of its place in the layout. The owner reported it on
v0.3.0 and asked for a fix (2026-12-15):

- `Enter` on such a tab starts it again in the same place;
- one notice after reopening, and a palette command to restart every lost session;
- nothing restarts on its own: a session that ran an agent or a command would run it again
  without being asked.

The host is the only one that knows what a session ran. `SessionInfo` carries the kind (native
or WSL, and the distro) but not the program, so a native `pwsh` cannot be told from `cmd`, nor a
command session from a shell. A session lost by a previous host run is only in `state.json`.

## Decision

### 1. The host remembers how each session was started

- Each session keeps its *launch*: program, arguments, the `cwd` of the spawn, and the extra
  environment variables.
- `state.json` gains `launches`, a map from session id to `{ program, args, cwd }`, written with
  the sessions and trimmed with them. It is optional, so older files load, and older hosts ignore
  it. **The environment is never written to disk**: `menel.toml` values may hold secrets. It is
  kept in memory only, so a restart by the host that started the session reuses it, and a
  restart after a host restart runs without it.
- A session from a `state.json` without its launch (started before this change) can be
  restarted only when it is a WSL session: it gets the user's login shell, as `wsl` does. A
  native one cannot, and the answer says so.

### 2. `ClientMsg::Restart { session }` (feature `"restart"`)

- Appended to `ClientMsg`, behind the host feature `"restart"` in `Hello::features`, with no
  version bump (ADR-0014 §1).
- Accepted for a finished session (`Exited`, `Killed`, `Lost`) whose launch is known and that is
  not already being restarted. Otherwise `Error { BadRequest }` with the reason.
- The host spawns a **new session with a new id** (ids are never reused): same name, kind,
  group, parent (when it still exists), `declared` and colour; the launch's program and
  arguments; the last folder the shell reported (`SessionInfo::cwd`), else the launch's `cwd`;
  the in-memory environment when there is one; the old session's terminal size.
- Only when the spawn succeeds, the host:
  1. broadcasts `SessionCreated(new)`, as for any spawn;
  2. broadcasts the new `HostMsg::SessionReplaced { old, new }`, appended at the end;
  3. moves the old session's children under the new one, and removes the old session as
     `Forget` does (`SessionRemoved { old }`, its agents and attention items).
  When the spawn fails, the old session stays and the requester gets `SpawnFailed`.
- `SessionReplaced` is a broadcast, so every window follows a restart asked by another client.
  A client that does not know the message skips it (tolerant decoding) and sees a new tab and a
  removed one, which is still correct.

### 3. The window

- On `SessionReplaced { old, new }`, the new session takes the old one's place: its pane in every
  layout, its position in the tab order, the focus when the old one had it, and the parent of
  the old one's children. `SessionRemoved { old }` then only drops the old metadata.
- With the feature, the note of a finished pane reads *… · Enter restarts it · Ctrl+Shift+W
  removes it*, and `Enter` in a focused finished session sends `Restart`. Other keys keep showing
  the note. Without the feature (an older host) nothing changes.
- When the window connects and finds lost sessions, one banner says *N sessions were lost when
  the host or WSL stopped · Enter restarts one, the palette restarts all*. The palette offers
  **Restart lost sessions** while there are any; it sends one `Restart` per lost session.
- Nothing is restarted without an explicit `Enter` or the palette command.

## Consequences

- `menel-ipc`: `ClientMsg::Restart`, `HostMsg::SessionReplaced`, `FEATURE_RESTART`.
- `menel-host`: the launch per session, `launches` in `state.json`, the restart path in the
  registry, tests for each refusal, the swap and the persisted launch.
- `menel` (UI): the swap in the layouts and the tab order, `Enter` on a finished pane, the
  banner and the palette command.
- A restarted session is a new process: its scrollback and screen start empty, and an agent
  starts again from its own state on disk.
- A restart after a host restart loses the extra environment of sessions that had one. A
  workspace session gets it back from *Save and start* or `menel-cli up`, which read
  `menel.toml`.

## Alternatives considered

- **Restart under the same id.** Keeps every reference but breaks the rule that ids are never
  reused, and the output sequence of an id would have to restart while windows hold the old
  screen and sequence. A new id with an explicit `SessionReplaced` is simpler to reason about.
- **The window rebuilds the spawn itself.** It does not know the program of a native session or
  of a command; only workspace sessions could be restarted that way, from `menel.toml`.
- **Restart every lost session when the window opens.** Re-runs agents and commands without
  being asked.
- **Remove lost sessions when the window opens.** Loses the layout and the reminder of what was
  running.
- **Write the environment to `state.json`.** Would copy secrets from `menel.toml` to another
  file.

## Revisit if

- A restart should follow the current `menel.toml` instead of the launch it was started with
  (today *Restart now* in Settings does that for running sessions).
- Sessions need to survive a host restart for real (a host that hands its PTYs to the next one).
