# ADR-0010 — In-app updates: a release manifest, a quiet version mark, sessions kept when possible

- **Status:** Accepted (built in v0.1.0); where the update state is shown superseded by [ADR-0017](0017-settings-tab.md)
- **Date:** 2026-12-06

## Context

ADR-0008 publishes MENEL as a GitHub Release built from a `vX.Y.Z` tag and planned a
`menel-cli update` that authenticates with a token, because the repository was private. Three
things have changed since then:

1. **The repository is public.** Release assets download without a token.
2. **The owner wants the app itself to say when a new version exists** and to install it from
   the window, and wants the running version to be visible. There is no settings screen yet, so
   both have to live in the existing chrome without taking space from the terminal.
3. **Ending every session on every update is avoidable.** Windows refuses to *overwrite* or
   *delete* a running `.exe`, but it lets one be *renamed*. A running host can keep running from
   its renamed file while the new one takes its place. Whether the new UI can still talk to that
   host is already decided at the handshake by `PROTOCOL_VERSION` (ADR-0007).

Two technical constraints shape the HTTP client:

- `make check-targets` runs `cargo check`/`clippy` for macOS from Linux. A crypto library with C
  in its build script (`ring`, `aws-lc-rs`) fails there without an Apple toolchain, so the
  quality gate would break.
- Corporate networks often inspect TLS with their own root certificate, installed in the
  operating system's store. A client that only trusts a bundled root list fails there.

## Decision

1. **Every release publishes a manifest next to the archive**: `menel-update.json`, generated
   by the release workflow:

   ```json
   { "version": "0.2.0", "tag": "v0.2.0", "protocol": 2,
     "assets": [ { "platform": "windows-x86_64", "name": "menel-v0.2.0-windows-x64.zip",
                   "sha256": "<hex>", "size": 25165824 } ] }
   ```

   The app reads it from `https://github.com/kaelence-01/menel/releases/latest/download/menel-update.json`:
   one request, no API call, no rate limit, no token. A 404 means "no release yet". The checksum
   in the manifest is what protects the download; the `SHA256SUMS` inside the archive cannot.
2. **A new crate, `menel-update`, owns the whole flow** and has no OS-specific code (ADR-0006):
   check, download with progress, verify size and SHA-256, extract, swap the binaries, install
   the guest, stop the host when needed. It uses `ureq` with **`native-tls`** (Schannel on
   Windows, Security Framework on macOS, OpenSSL on Linux) and the platform's certificate store.
   The UI and `menel-cli update` are thin callers of it.
3. **Swapping binaries is rename-then-copy, with rollback.** Each installed binary is renamed to
   `<name>.<stamp>.old`, the new one is copied in under a temporary name and renamed into place.
   If any step fails, the new files are removed and the old ones renamed back. `.old` files are
   deleted on the next start when nothing holds them. The update only proceeds when the folder
   of the running executable holds all three Windows binaries, so a development build run from
   `target/` is never touched.
4. **Sessions survive when the protocol is unchanged.** If the manifest's `protocol` equals this
   build's `PROTOCOL_VERSION`, the running host is left alone: it keeps serving from its renamed
   file and switches to the new binary the next time it starts. If the protocol differs, the
   host is stopped first, and the dialog says, before anything happens, that running sessions
   will end.
5. **The guest is installed into every WSL distro that already has it**
   (`~/.local/share/menel/bin/menel-guest`), or into the default distro when none has it,
   through `wsl.exe` with the console hidden. It is written next to the old one and renamed over
   it, which Linux allows while it runs. A guest failure does not undo the Windows update: it is
   reported, and the install README says how to copy the guest by hand.
6. **The UI shows the version and offers updates without interrupting.**
   - The version mark `v0.1.0` sits in a dim style right after the wordmark, at the top of
     the sidebar (in the window header until 2026-12-07).
   - When a newer release exists, that mark becomes `v0.1.0 → v0.2.0` with a cyan dot. Nothing
     opens by itself.
   - Clicking it opens a small dialog with the versions, what happens to the sessions, a link
     to the release notes and **Update / Later**. While installing, the mark shows the progress;
     when done, MENEL relaunches itself with the same arguments.
   - The command palette has *Check for updates* and *Update MENEL*.
   - The check runs on a background thread 5 s after start and every 6 hours, never on the UI
     thread. Automatic checks fail silently; a manual check reports its error in the banner.
7. **Checking can be turned off**: `[updates] check = false` in `config.toml`. The version mark
   stays.
8. **`menel-cli update [--check] [--yes] [--json]`** offers the same flow on the command line.

This supersedes points 3 and 4 of ADR-0008 (CLI-only self-update, token authentication). Its
release decisions (tagged GitHub Releases, one archive with the guest, no signing yet) stand.

## Consequences

- Users find out about new versions without looking, and an update usually keeps their sessions.
- After an update that keeps the host, the window runs the new version and the host the
  previous one until it restarts. The dialog says so. Both speak the same protocol by
  construction.
- `menel-update` brings `ureq`, `native-tls`, `sha2`, `zip` and `serde_json`. On Linux,
  `native-tls` links OpenSSL, so building the workspace there needs `libssl-dev` and
  `pkg-config` (CI installs them). Release builds are unaffected: the only Linux binary,
  `menel-guest`, does not depend on `menel-update`.
- The app makes one HTTPS request to GitHub at start and every 6 hours. It sends no data beyond
  the request itself, and it can be turned off.
- Downloads are still unsigned; integrity rests on HTTPS plus the manifest's checksum. A
  compromised release would be installed. Code signing remains an M6 question.
- The update works for the layout `install.md` describes (`%LOCALAPPDATA%\menel\bin`) and
  anywhere else the three binaries sit together; it never writes outside that folder and the
  guest's.

## Alternatives considered

| Alternative | Why not |
| --- | --- |
| `rustls` with `ring` or `aws-lc-rs` | Works on Windows (tried), but their C build scripts break `cargo check` for macOS from Linux, which `make ci` runs |
| Shell out to `curl.exe` | No TLS dependency, but Schannel `curl` fails hard when certificate revocation lists are unreachable, which is common behind corporate proxies; progress and errors would be parsed from text |
| GitHub REST API (`/releases/latest`) | Rate-limited to 60 requests an hour per IP without a token, and needs JSON scraping of asset lists; the manifest URL needs neither |
| Stop the host on every update | Simpler, and what ADR-0008 planned, but ends sessions even when nothing forces it |
| Open the dialog by itself when an update appears | Interrupts work in a terminal; the mark is enough, and the palette offers the action |
| An installer framework (MSI, Squirrel, `cargo-dist` updater) | Same reasons as ADR-0008: none places the WSL guest or knows about the host |

## Revisit if

- A settings screen exists: the version and the update switch move there, and the mark may stay.
- Releases are code-signed (M6): verify the signature before swapping.
- MENEL ships native Linux or macOS builds: the manifest gains their assets; the swap already
  works there.
- The host learns to hand its sessions to a new host process: protocol changes would stop
  ending sessions.
