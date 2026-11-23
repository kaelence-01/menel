//! Agent templates: data that says which processes are which agent.

use serde::{Deserialize, Serialize};

/// One way of recognizing an agent process.
///
/// Comparisons are case-insensitive and a trailing `.exe` is ignored on both sides. Path
/// separators of both styles are understood so Windows argv works on any host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matcher {
    /// The executable name equals this (`.exe` stripped).
    Name(String),
    /// The basename of `argv[0]` equals this (`.exe` stripped).
    Argv0(String),
    /// Some argv element, ignoring options (elements starting with `-`), has a basename that
    /// equals or ends with this. Covers agents launched as `node <script>`.
    ArgvContains(String),
}

/// Detection template of one agent kind (a future `[agent_template.<name>]` of `menel.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTemplate {
    /// Agent kind, for example `"claude"`.
    pub kind: String,
    /// The process matches when any of these matches.
    pub match_any: Vec<Matcher>,
    /// Plain substrings (no regex) that, when seen in recent terminal text, hint the agent is
    /// waiting for the user. Empty by default: nothing verified yet.
    #[serde(default)]
    pub prompt_hints: Vec<String>,
}

impl AgentTemplate {
    /// Returns true if a process with this name and argv matches the template.
    pub fn matches(&self, name: &str, argv: Option<&[String]>) -> bool {
        self.match_any.iter().any(|m| match m {
            Matcher::Name(n) => normalize(name) == normalize(n),
            Matcher::Argv0(a) => argv
                .and_then(<[String]>::first)
                .is_some_and(|a0| normalize(basename(a0)) == normalize(a)),
            Matcher::ArgvContains(s) => {
                let want = normalize(s);
                !want.is_empty()
                    && argv.is_some_and(|v| {
                        v.iter().filter(|e| !e.starts_with('-')).any(|e| {
                            let base = normalize(basename(e));
                            base == want || base.ends_with(&want)
                        })
                    })
            }
        })
    }
}

fn basename(s: &str) -> &str {
    s.rsplit(['/', '\\']).next().unwrap_or(s)
}

/// Lowercases and strips a trailing `.exe`.
fn normalize(s: &str) -> String {
    let l = s.to_lowercase();
    l.strip_suffix(".exe").map(str::to_owned).unwrap_or(l)
}

/// Name of the environment variable `menel-host` reads extra templates from.
pub const TEMPLATES_ENV: &str = "MENEL_AGENT_TEMPLATES";

/// Parses a JSON array of templates, for example
/// `[{"kind":"aider","match_any":[{"name":"aider"},{"argv_contains":"aider"}],"prompt_hints":["(Y)es/(N)o"]}]`.
///
/// Matchers are `{"name": ..}`, `{"argv0": ..}` or `{"argv_contains": ..}`; `prompt_hints` is
/// optional. A template needs a non-empty `kind` and at least one matcher.
pub fn parse_templates(json: &str) -> Result<Vec<AgentTemplate>, String> {
    let list: Vec<AgentTemplate> =
        serde_json::from_str(json).map_err(|e| format!("invalid agent templates JSON: {e}"))?;
    for t in &list {
        if t.kind.trim().is_empty() {
            return Err("invalid agent template: empty `kind`".into());
        }
        if t.match_any.is_empty() {
            return Err(format!(
                "invalid agent template `{}`: `match_any` is empty",
                t.kind
            ));
        }
    }
    Ok(list)
}

/// Merges extra templates with the built-in ones: the extras come first (earlier templates win
/// when several match a process) and a built-in of the same `kind` as an extra is replaced.
pub fn merge_templates(extra: Vec<AgentTemplate>) -> Vec<AgentTemplate> {
    let mut all = extra;
    for b in builtin_templates() {
        if !all.iter().any(|t| t.kind == b.kind) {
            all.push(b);
        }
    }
    all
}

/// Built-in templates for `claude`, `codex`, `qwen` and `opencode`.
///
/// What was verified on the Linux/WSL2 development machine (2026-11-22, read-only inspection:
/// `command -v`, `readlink -f`, ELF magic, `head`, `ps`, `/proc/<pid>/comm|cmdline`):
///
/// | Agent | Install on this machine | comm / argv seen | Status |
/// | --- | --- | --- | --- |
/// | claude | `~/.local/bin/claude` -> `versions/2.1.330`, a native ELF | running process: comm `claude`, argv `claude --resume <id>` (basename of the exe is `2.1.330`, so `comm`/`argv[0]` are what match) | verified |
/// | opencode | `~/.opencode/bin/opencode`, a native ELF | running process: comm `opencode`, argv `/home/.../.opencode/bin/opencode serve --service` (a daemon, not an interactive session) | verified |
/// | codex | npm global `bin/codex` -> `@openai/codex/bin/codex.js`, a node script (`#!/usr/bin/env node`) that `spawn`s a native binary `vendor/.../bin/codex` and forwards argv | not running during inspection; shim and native child read from the files | argv `node .../bin/codex` (npm symlink, unresolved) and the native child `codex` are derived from the shebang and `codex.js`, not observed |
/// | qwen | `~/.local/bin/qwen` is a `#!/usr/bin/env sh` script that `exec`s `node lib/cli-entry.js` | not running during inspection; `cli-entry.js` read from the launcher text | argv `node .../lib/cli-entry.js` inferred from the launcher, not observed |
///
/// To verify: Windows-side invocations (`claude.exe`, `node.exe <script>`, `.cmd` shims), macOS,
/// WSL processes seen from Windows (only `wsl.exe` is visible there), and whether Windows
/// `codex.exe`/`opencode.exe` use these exact names.
///
/// Notes: a matching direct child of the same kind (the `codex` native binary below its node
/// shim) is a wrapper of the same agent, not a subagent. `cli-entry.js` is generic: it may match
/// unrelated programs, which is why templates are data users can override.
pub fn builtin_templates() -> Vec<AgentTemplate> {
    use Matcher::{Argv0, ArgvContains, Name};
    let t = |kind: &str, m: Vec<Matcher>| AgentTemplate {
        kind: kind.to_owned(),
        match_any: m,
        prompt_hints: Vec::new(),
    };
    vec![
        t(
            "claude",
            vec![Name("claude".into()), Argv0("claude".into())],
        ),
        t(
            "codex",
            vec![
                Name("codex".into()),
                ArgvContains("codex".into()),
                ArgvContains("codex.js".into()),
            ],
        ),
        t(
            "qwen",
            vec![
                Name("qwen".into()),
                Argv0("qwen".into()),
                ArgvContains("qwen".into()),
                ArgvContains("cli-entry.js".into()),
            ],
        ),
        t(
            "opencode",
            vec![Name("opencode".into()), Argv0("opencode".into())],
        ),
    ]
}
