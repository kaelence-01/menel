---
name: comments
description: MENEL rule for code comments and doc comments — write one only when it says something the code cannot. Use it ALWAYS when writing or reviewing Rust code in this repository, when delegating implementation tasks, and when asked about comments, doc comments, `///`, `//!` or documentation in code.
---

# Comments: only when they are needed

A comment has to tell the reader something the code does not already say. If it repeats a
name, a type or the next line, leave it out. A comment that repeats the code costs reading time,
and once the code changes it goes stale and starts to mislead.

This also applies to agents. Agents read the code itself, so they don't need line-by-line
narration. What helps them is the same thing that helps a person: why the code is the way it
is, and what must stay true.

## Write a comment for

- **Why**, when the reason is not obvious: a workaround, a choice between options, a
  performance trade-off, a platform quirk (ConPTY, WSL, `/init` as `argv[0]`).
- **Invariants and contracts** that the types do not enforce: "never drops output bytes",
  "called with the lock held", "seq numbers are contiguous per session".
- **Units, ranges and edge cases** that the name and type leave open: milliseconds or
  seconds, inclusive or exclusive, what `0` or `None` means.
- **`unsafe` blocks**: a `// SAFETY:` line on why the call is sound. Always.
- **Module headers** (`//!`): one short paragraph on what the module is responsible for and
  which ADR it follows, when that is not obvious from the crate layout.
- **Public API whose behaviour is not obvious**: errors returned, panics, blocking,
  side effects (it stops the host, it ends sessions).
- **Links** to an ADR, an issue or an external spec (a VT sequence, an OS API doc) when the
  code follows it.

## Do not write a comment for

- An item whose name and type already say it all: a getter, `new`, a `Timeout` variant, a
  `message: String` field.
- Each line or step of a function. If a block needs a heading, extract a function with a
  good name.
- What the code did before, who changed it, or a task number. That belongs in git and the
  devlog.
- Code that is commented out. Delete it.
- `TODO` with no owner or follow-up. Write the follow-up in the devlog entry instead.

## Example

Too much:

```rust
/// Result of waiting for the next host message.
pub enum Recv {
    /// A message arrived.
    Msg(Stamped),
    /// Nothing arrived in time.
    Timeout,
    /// The host closed the connection.
    Closed,
}
```

Enough:

```rust
/// Result of waiting for the next host message.
pub enum Recv {
    Msg(Stamped),
    Timeout,
    Closed,
}
```

Worth keeping, because the code cannot say it:

```rust
// The host keeps the ring after a client drops, so a reattach replays from `last_seq + 1`
// instead of taking a snapshot. Taking a snapshot here would lose the scrollback.
```

## Scope

- New and changed code follows this rule. Existing comments stay as they are. Don't open a
  branch just to remove comments. When you rewrite a function anyway, you may trim the
  comments in it.
- The `missing_docs` lint is off. Leaving a doc comment off a public item is a choice, so
  choose by the rules above.
- Comments are in English, like the rest of the code.

## Review

When reviewing a diff, flag new comments that only repeat the code, and missing comments where
the lists above require one (`SAFETY`, invariants, units, non-obvious why).
