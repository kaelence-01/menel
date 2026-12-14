//! Pure helpers: names of enum values, tables, JSON rows, escapes, ages and CPU math.

use std::time::Instant;

use menel_ipc::msg::{
    AgentInfo, AgentState, AttentionItem, AttentionKind, Confidence, GitInfo, SessionInfo,
    SessionKind, SessionState,
};
use serde_json::{Value, json};

/// `native` or `wsl:<distro>`.
pub fn kind_str(k: &SessionKind) -> String {
    match k {
        SessionKind::Native => "native".into(),
        SessionKind::Wsl { distro } => format!("wsl:{distro}"),
    }
}

/// Session state as a word; an exit code is shown as `exited(0)`.
pub fn state_str(s: &SessionState) -> String {
    match s {
        SessionState::Booting => "booting".into(),
        SessionState::Running => "running".into(),
        SessionState::Exited(Some(c)) => format!("exited({c})"),
        SessionState::Exited(None) => "exited".into(),
        SessionState::Killed => "killed".into(),
        SessionState::Lost => "lost".into(),
    }
}

/// True while the session's process may still produce output.
pub fn is_active(s: &SessionState) -> bool {
    matches!(s, SessionState::Booting | SessionState::Running)
}

/// Agent state as a snake_case word.
pub fn agent_state_str(s: AgentState) -> &'static str {
    match s {
        AgentState::Starting => "starting",
        AgentState::Working => "working",
        AgentState::WaitingForInput => "waiting_for_input",
        AgentState::Idle => "idle",
        AgentState::Done => "done",
        AgentState::Failed => "failed",
    }
}

/// Confidence as a word.
pub fn confidence_str(c: Confidence) -> &'static str {
    match c {
        Confidence::High => "high",
        Confidence::Medium => "medium",
        Confidence::Low => "low",
    }
}

/// Attention kind as a snake_case word.
pub fn attention_kind_str(k: AttentionKind) -> &'static str {
    match k {
        AttentionKind::WaitingForInput => "waiting_for_input",
        AttentionKind::Done => "done",
        AttentionKind::Failed => "failed",
        AttentionKind::BudgetNear => "budget_near",
        AttentionKind::BudgetOver => "budget_over",
        AttentionKind::SessionExited => "session_exited",
    }
}

/// Renders an aligned, space-separated table with a header row.
pub fn render_table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for r in rows {
        for (i, c) in r.iter().enumerate() {
            widths[i] = widths[i].max(c.chars().count());
        }
    }
    let mut out = String::new();
    let mut line = |cells: Vec<&str>| {
        let mut s = String::new();
        for (i, c) in cells.iter().enumerate() {
            if i + 1 == cells.len() {
                s.push_str(c);
            } else {
                s.push_str(&format!("{c:<w$}  ", w = widths[i]));
            }
        }
        out.push_str(s.trim_end());
        out.push('\n');
    };
    line(headers.to_vec());
    for r in rows {
        line(r.iter().map(String::as_str).collect());
    }
    out
}

/// Depth-first order of `(name, parent)` entries: `(index, depth)` with each child right after its
/// parent and siblings in input order. A parent that is not listed makes the entry a root, and
/// entries on a parent cycle are left out.
pub fn tree_order(items: &[(&str, Option<&str>)]) -> Vec<(usize, usize)> {
    fn visit(
        items: &[(&str, Option<&str>)],
        i: usize,
        depth: usize,
        out: &mut Vec<(usize, usize)>,
    ) {
        out.push((i, depth));
        for (j, (_, parent)) in items.iter().enumerate() {
            if *parent == Some(items[i].0) && !out.iter().any(|(k, _)| *k == j) {
                visit(items, j, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for (i, (_, parent)) in items.iter().enumerate() {
        if parent.is_none_or(|p| !items.iter().any(|(n, _)| *n == p)) {
            visit(items, i, 0, &mut out);
        }
    }
    out
}

/// `name` prefixed with `↳ ` for a child, plus two spaces of indent per extra level.
pub fn tree_label(name: &str, depth: usize) -> String {
    match depth {
        0 => name.to_string(),
        d => format!("{}↳ {name}", "  ".repeat(d - 1)),
    }
}

/// Human age such as `5s`, `3m`, `2h`, `1d`.
pub fn age(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        3600..=86399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86400),
    }
}

/// `HH:MM:SS.mmm` (UTC) of a Unix timestamp in milliseconds.
pub fn hms(ts_ms: u64) -> String {
    let d = ts_ms % 86_400_000;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        d / 3_600_000,
        d / 60_000 % 60,
        d / 1000 % 60,
        d % 1000
    )
}

/// Bytes as `512B`, `1.5K`, `12.0M`, `3.2G`.
pub fn bytes_str(b: u64) -> String {
    const U: [&str; 4] = ["K", "M", "G", "T"];
    if b < 1024 {
        return format!("{b}B");
    }
    let mut v = b as f64 / 1024.0;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < U.len() {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1}{}", U[i])
}

/// CPU percentage between two `(time, accumulated cpu ms)` samples; `None` when the samples are
/// less than 200 ms apart (too noisy) or the counter went backwards.
pub fn cpu_percent(first: (Instant, u64), last: (Instant, u64)) -> Option<f64> {
    let dt = last.0.checked_duration_since(first.0)?.as_secs_f64() * 1000.0;
    if dt < 200.0 || last.1 < first.1 {
        return None;
    }
    Some((last.1 - first.1) as f64 / dt * 100.0)
}

/// Interprets `\r`, `\n`, `\t`, `\\` and `\xHH` in `s`; any other escape is an error.
pub fn unescape(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match it.next() {
            Some('r') => out.push(b'\r'),
            Some('n') => out.push(b'\n'),
            Some('t') => out.push(b'\t'),
            Some('\\') => out.push(b'\\'),
            Some('x') => {
                let hex: String = it.by_ref().take(2).collect();
                if hex.len() != 2 {
                    return Err("`\\x` needs two hex digits".into());
                }
                out.push(
                    u8::from_str_radix(&hex, 16).map_err(|_| format!("bad escape `\\x{hex}`"))?,
                );
            }
            Some(o) => return Err(format!("unknown escape `\\{o}`")),
            None => return Err("trailing backslash".into()),
        }
    }
    Ok(out)
}

/// JSON of an agent (shared by `agents` and `watch`).
pub fn agent_json(a: &AgentInfo) -> Value {
    json!({
        "id": a.id.0,
        "session": a.session.0,
        "kind": a.kind.0,
        "state": agent_state_str(a.state),
        "confidence": confidence_str(a.confidence),
        "pid": a.pid,
        "parent": a.parent.map(|p| p.0),
    })
}

/// JSON of an attention item; `now_ms` gives the age.
pub fn attention_json(i: &AttentionItem, now_ms: u64) -> Value {
    json!({
        "id": i.id.0,
        "kind": attention_kind_str(i.kind),
        "session": i.session.0,
        "agent": i.agent.map(|a| a.0),
        "text": i.text,
        "ts_ms": i.ts_ms,
        "age_ms": now_ms.saturating_sub(i.ts_ms),
    })
}

/// Base JSON of a session (state split into `state` and `exit_code`).
pub fn session_json(s: &SessionInfo) -> Value {
    let (state, code) = match s.state {
        SessionState::Exited(c) => ("exited".to_string(), c),
        ref o => (state_str(o), None),
    };
    json!({
        "id": s.id.0,
        "name": s.name,
        "kind": kind_str(&s.kind),
        "state": state,
        "exit_code": code,
        "cols": s.size.cols,
        "rows": s.size.rows,
        "pid": s.pid,
        "cwd": s.cwd,
        "group": s.group,
        "parent": s.parent.map(|p| p.0),
        "declared": s.declared,
        "color": s.color.map(|c| c.name()),
    })
}

/// Key/value lines of `menel-cli git`, keys padded to the longest one.
pub fn git_text(g: &GitInfo) -> String {
    let branch = g
        .branch
        .clone()
        .unwrap_or_else(|| format!("detached at {}", g.head));
    let rows = [
        ("branch", branch),
        ("head", g.head.clone()),
        ("upstream", g.upstream.clone().unwrap_or_else(|| "-".into())),
        ("ahead", g.ahead.to_string()),
        ("behind", g.behind.to_string()),
        ("changed", g.changed.to_string()),
        ("root", g.root.clone()),
        ("worktree", if g.linked { "linked" } else { "main" }.into()),
    ];
    let w = rows.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    rows.iter()
        .map(|(k, v)| format!("{k:<w$}  {v}\n"))
        .collect()
}

/// The `GitInfo` as one JSON line; `null` when there is none.
pub fn git_json(g: Option<&GitInfo>) -> String {
    let v = serde_json::to_value(g).unwrap_or(Value::Null);
    format!("{v}\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn tree_order_is_depth_first_with_child_listed_before_parent() {
        let items = [
            ("grand", Some("child")),
            ("child", Some("root")),
            ("other", None),
            ("root", None),
            ("child2", Some("root")),
        ];
        let got: Vec<(&str, usize)> = tree_order(&items)
            .into_iter()
            .map(|(i, d)| (items[i].0, d))
            .collect();
        assert_eq!(
            got,
            [
                ("other", 0),
                ("root", 0),
                ("child", 1),
                ("grand", 2),
                ("child2", 1)
            ]
        );
    }

    #[test]
    fn tree_order_roots_unknown_parents_and_drops_cycles() {
        let items = [("a", Some("ghost")), ("b", Some("c")), ("c", Some("b"))];
        assert_eq!(tree_order(&items), [(0, 0)]);
    }

    #[test]
    fn tree_label_indents_per_level() {
        assert_eq!(tree_label("a", 0), "a");
        assert_eq!(tree_label("a", 1), "↳ a");
        assert_eq!(tree_label("a", 2), "  ↳ a");
        assert_eq!(tree_label("a", 3), "    ↳ a");
    }

    use super::*;
    use std::time::Duration;

    #[test]
    fn escapes() {
        assert_eq!(unescape("y\\r").unwrap(), b"y\r");
        assert_eq!(unescape("a\\n\\t\\\\").unwrap(), b"a\n\t\\");
        assert_eq!(unescape("\\x1b[A\\x00").unwrap(), b"\x1b[A\0");
        assert_eq!(unescape("é").unwrap(), "é".as_bytes());
        assert!(unescape("\\q").is_err());
        assert!(unescape("\\x4").is_err());
        assert!(unescape("\\xzz").is_err());
        assert!(unescape("end\\").is_err());
    }

    #[test]
    fn table_aligns() {
        let t = render_table(
            &["ID", "NAME"],
            &[
                vec!["1".into(), "alpha".into()],
                vec!["10".into(), "b".into()],
            ],
        );
        assert_eq!(t, "ID  NAME\n1   alpha\n10  b\n");
    }

    #[test]
    fn cpu_math() {
        let t0 = Instant::now();
        assert_eq!(
            cpu_percent((t0, 100), (t0 + Duration::from_secs(1), 600)),
            Some(50.0)
        );
        assert_eq!(
            cpu_percent((t0, 100), (t0 + Duration::from_millis(50), 120)),
            None
        );
        assert_eq!(
            cpu_percent((t0, 100), (t0 + Duration::from_secs(1), 50)),
            None
        );
    }

    #[test]
    fn ages_and_bytes() {
        assert_eq!(age(5_000), "5s");
        assert_eq!(age(180_000), "3m");
        assert_eq!(age(7_200_000), "2h");
        assert_eq!(age(172_800_000), "2d");
        assert_eq!(bytes_str(512), "512B");
        assert_eq!(bytes_str(1536), "1.5K");
        assert_eq!(bytes_str(12 * 1024 * 1024), "12.0M");
        assert_eq!(hms(3_661_007), "01:01:01.007");
    }

    fn git_info() -> GitInfo {
        GitInfo {
            root: "/w/menel".into(),
            branch: Some("develop".into()),
            head: "abc1234".into(),
            upstream: Some("origin/develop".into()),
            ahead: 2,
            behind: 0,
            changed: 5,
            linked: false,
        }
    }

    #[test]
    fn git_text_lines() {
        let t = git_text(&git_info());
        assert!(t.starts_with("branch    develop\n"), "{t}");
        assert!(t.contains("upstream  origin/develop\n"));
        assert!(t.contains("worktree  main\n"));
        let g = GitInfo {
            branch: None,
            upstream: None,
            linked: true,
            ..git_info()
        };
        let t = git_text(&g);
        assert!(t.starts_with("branch    detached at abc1234\n"), "{t}");
        assert!(t.contains("upstream  -\n"));
        assert!(t.contains("worktree  linked\n"));
    }

    #[test]
    fn git_json_shape() {
        assert_eq!(git_json(None), "null\n");
        let v: Value = serde_json::from_str(&git_json(Some(&git_info()))).unwrap();
        assert_eq!(v["branch"], "develop");
        assert_eq!(v["ahead"], 2);
        assert_eq!(v["linked"], false);
    }
}
