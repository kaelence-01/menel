use menel_ipc::msg::{AgentId, AgentState, AttentionKind, Confidence, SessionId};

use crate::{
    AgentTemplate, Detector, DetectorConfig, DetectorEvent as E, Matcher, Proc, Signal,
    builtin_templates,
};

const S: SessionId = SessionId(1);

fn p(pid: u32, ppid: u32, name: &str, argv: &[&str], start: u64) -> Proc {
    Proc {
        pid,
        ppid,
        name: name.into(),
        argv: Some(argv.iter().map(|s| s.to_string()).collect()),
        start_time: start,
    }
}

fn shell() -> Proc {
    p(10, 1, "bash", &["bash"], 1)
}

fn claude_tree() -> Vec<Proc> {
    vec![
        shell(),
        p(20, 10, "claude", &["claude", "--resume", "x"], 5),
    ]
}

fn states(ev: &[E]) -> Vec<(AgentState, Confidence)> {
    ev.iter()
        .filter_map(|e| match e {
            E::AgentState {
                state, confidence, ..
            } => Some((*state, *confidence)),
            _ => None,
        })
        .collect()
}

fn attention(ev: &[E]) -> Vec<(AttentionKind, String)> {
    ev.iter()
        .filter_map(|e| match e {
            E::Attention(a) => Some((a.kind, a.text.clone())),
            _ => None,
        })
        .collect()
}

fn detected(ev: &[E]) -> Vec<(AgentId, String, Option<AgentId>)> {
    ev.iter()
        .filter_map(|e| match e {
            E::AgentDetected(i) => Some((i.id, i.kind.0.clone(), i.parent)),
            _ => None,
        })
        .collect()
}

/// Detector with claude as the session leader detected at t=0.
fn with_leader_claude() -> Detector {
    let mut d = Detector::with_builtins();
    d.on_proc_tree(S, &[p(20, 1, "claude", &["claude"], 5)], 0);
    d
}

/// Detector with claude detected at t=0.
fn with_claude() -> Detector {
    let mut d = Detector::with_builtins();
    let ev = d.on_proc_tree(S, &claude_tree(), 0);
    assert_eq!(detected(&ev), vec![(AgentId(1), "claude".into(), None)]);
    d
}

#[test]
fn detection_emits_starting() {
    let mut d = Detector::with_builtins();
    let ev = d.on_proc_tree(S, &claude_tree(), 0);
    let E::AgentDetected(info) = &ev[0] else {
        panic!()
    };
    assert_eq!(
        (info.state, info.pid, info.session),
        (AgentState::Starting, 20, S)
    );
    // A second identical tree changes nothing.
    assert!(d.on_proc_tree(S, &claude_tree(), 1000).is_empty());
}

#[test]
fn template_matching() {
    let t = builtin_templates();
    let m = |kind: &str, name: &str, argv: &[&str]| {
        let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        t.iter()
            .find(|x| x.kind == kind)
            .unwrap()
            .matches(name, Some(&argv))
    };
    // Native binary (verified shape).
    assert!(m("claude", "claude", &["claude", "--resume", "x"]));
    assert!(m(
        "opencode",
        "opencode",
        &["/home/u/.opencode/bin/opencode", "serve"]
    ));
    // Node script through ArgvContains.
    assert!(m("codex", "node", &["node", "/n/bin/codex"]));
    assert!(m("codex", "node", &["node", "/n/lib/bin/codex.js", "--x"]));
    assert!(m("qwen", "node", &["node", "/q/lib/cli-entry.js"]));
    // .exe and case-insensitivity.
    assert!(m("claude", "Claude.EXE", &["C:\\Users\\u\\claude.exe"]));
    assert!(m(
        "codex",
        "NODE.EXE",
        &["node.exe", "C:\\n\\bin\\Codex.JS"]
    ));
    assert!(m("qwen", "qwen.exe", &["x"]));
    // Argv0 alone (name unrelated, e.g. truncated or wrapped).
    assert!(m("claude", "2.1.330", &["/x/claude"]));
    // Negatives: options are ignored, other programs, no argv.
    assert!(!m("codex", "node", &["node", "--model=codex"]));
    assert!(!m("claude", "bash", &["bash", "-c", "ls"]));
    assert!(!m(
        "codex",
        "codex-code-mode-host",
        &["codex-code-mode-host"]
    ));
    assert!(!t[0].matches("node", None));
}

#[test]
fn custom_template_matches() {
    let t = AgentTemplate {
        kind: "x".into(),
        match_any: vec![Matcher::Name("x".into())],
        prompt_hints: vec![],
    };
    assert!(t.matches("X", None));
}

#[test]
fn starting_to_working_on_output() {
    let mut d = with_claude();
    let ev = d.on_output(S, 100, 500);
    assert_eq!(states(&ev), vec![(AgentState::Working, Confidence::Low)]);
    // More output: no new event.
    assert!(d.on_output(S, 100, 600).is_empty());
    // Zero bytes are ignored.
    let mut d = with_claude();
    assert!(d.on_output(S, 0, 500).is_empty());
}

#[test]
fn working_to_waiting_with_bell_high_and_attention() {
    let mut d = with_claude();
    d.on_output(S, 10, 1000);
    assert!(d.on_signal(S, Signal::Bell, 1100).is_empty());
    // Not quiet long enough yet.
    assert!(d.tick(3000).is_empty());
    let ev = d.tick(3600);
    assert_eq!(
        states(&ev),
        vec![(AgentState::WaitingForInput, Confidence::High)]
    );
    assert_eq!(
        attention(&ev),
        vec![(
            AttentionKind::WaitingForInput,
            "claude is waiting for input".into()
        )]
    );
    // Dedupe: further ticks and repeated hints add nothing.
    assert!(d.tick(4000).is_empty());
    assert!(d.on_signal(S, Signal::Bell, 4100).is_empty());
    assert!(d.tick(9000).is_empty());
}

#[test]
fn notify_is_high_title_is_medium() {
    let mut d = with_claude();
    d.on_output(S, 10, 0);
    d.on_signal(
        S,
        Signal::Notify {
            title: None,
            body: "ready".into(),
        },
        10,
    );
    assert_eq!(
        states(&d.tick(3000)),
        vec![(AgentState::WaitingForInput, Confidence::High)]
    );

    let mut d = with_claude();
    d.on_output(S, 10, 0);
    d.on_signal(S, Signal::Title("claude: done".into()), 10);
    assert_eq!(
        states(&d.tick(3000)),
        vec![(AgentState::WaitingForInput, Confidence::Medium)]
    );

    // The same title again is not a change, so no hint.
    let mut d = with_claude();
    d.on_signal(S, Signal::Title("t".into()), 0);
    d.on_output(S, 10, 700); // past the hint grace: clears the first title's hint
    d.on_signal(S, Signal::Title("t".into()), 710);
    assert_eq!(states(&d.tick(3000)), vec![]);
}

#[test]
fn prompt_hint_is_medium() {
    let mut tpl = builtin_templates();
    tpl[0].prompt_hints = vec!["(y/n)".into()];
    let mut d = Detector::new(tpl, DetectorConfig::default());
    d.on_proc_tree(S, &claude_tree(), 0);
    d.on_output(S, 10, 100);
    d.on_output_tail(S, "Proceed? (y/n)", 100);
    assert_eq!(
        states(&d.tick(3000)),
        vec![(AgentState::WaitingForInput, Confidence::Medium)]
    );
    // Without configured hints (default) text changes nothing.
    let mut d = with_claude();
    d.on_output(S, 10, 100);
    d.on_output_tail(S, "Proceed? (y/n)", 100);
    assert_eq!(states(&d.tick(3000)), vec![]);
}

#[test]
fn idle_without_hint_and_decision_vs_waiting() {
    let mut d = with_claude();
    d.on_output(S, 10, 0);
    // Quiet well past the quiet window but no hint: still working.
    assert!(d.tick(10_000).is_empty());
    let ev = d.tick(30_000);
    assert_eq!(states(&ev), vec![(AgentState::Idle, Confidence::Low)]);
    assert!(attention(&ev).is_empty());
    // A hint while idle, quiet long enough: waiting.
    d.on_signal(S, Signal::Bell, 31_000);
    let ev = d.tick(31_000);
    assert_eq!(
        states(&ev),
        vec![(AgentState::WaitingForInput, Confidence::High)]
    );
}

#[test]
fn starting_without_activity_goes_idle() {
    let mut d = with_claude();
    assert_eq!(
        states(&d.tick(30_000)),
        vec![(AgentState::Idle, Confidence::Low)]
    );
}

#[test]
fn waiting_resolves_on_output_and_reraises_later() {
    let mut d = with_claude();
    d.on_output(S, 10, 0);
    d.on_signal(S, Signal::Bell, 10);
    let ev = d.tick(3000);
    let E::Attention(item) = ev.iter().find(|e| matches!(e, E::Attention(_))).unwrap() else {
        panic!()
    };
    let first = item.id;
    let ev = d.on_output(S, 5, 4000);
    assert_eq!(states(&ev), vec![(AgentState::Working, Confidence::Low)]);
    assert!(ev.contains(&E::AttentionResolved(first)));
    // Waiting again: a new attention item with a new id.
    d.on_signal(S, Signal::Bell, 4100);
    let ev = d.tick(7000);
    let E::Attention(second) = ev.iter().find(|e| matches!(e, E::Attention(_))).unwrap() else {
        panic!()
    };
    assert_ne!(second.id, first);
}

#[test]
fn input_resumes_waiting_and_idle_but_hint_is_cleared() {
    let mut d = with_claude();
    d.on_output(S, 10, 0);
    d.on_signal(S, Signal::Bell, 10);
    d.tick(3000);
    let ev = d.on_input(S, 4000);
    assert_eq!(states(&ev), vec![(AgentState::Working, Confidence::Low)]);
    assert!(ev.iter().any(|e| matches!(e, E::AttentionResolved(_))));
    // Typing while working: no event.
    assert!(d.on_input(S, 4100).is_empty());
    // The old hint was consumed: quiet alone is not waiting.
    assert!(d.tick(8000).is_empty());
}

#[test]
fn hint_before_activity_is_discarded() {
    let mut d = with_claude();
    d.on_signal(S, Signal::Bell, 10);
    d.on_output(S, 10, 700); // activity after the grace clears the hint
    assert!(d.tick(3000).is_empty());
    assert!(d.tick(6000).is_empty());
}

#[test]
fn output_within_hint_grace_keeps_the_hint() {
    // The agent rings the bell and then redraws its prompt: still waiting once quiet.
    let mut d = with_claude();
    d.on_output(S, 10, 0);
    d.on_signal(S, Signal::Bell, 1000);
    assert!(d.on_output(S, 200, 1100).is_empty()); // redraw 100 ms later
    assert!(d.on_output(S, 200, 1400).is_empty()); // and again, still inside the grace
    // Quiet is measured from the last output (1400), not from the bell.
    assert!(d.tick(3800).is_empty());
    assert_eq!(
        states(&d.tick(3900)),
        vec![(AgentState::WaitingForInput, Confidence::High)]
    );
}

#[test]
fn output_after_hint_grace_clears_the_hint() {
    let mut d = with_claude();
    d.on_output(S, 10, 0);
    d.on_signal(S, Signal::Bell, 1000);
    d.on_output(S, 200, 1500); // exactly the grace later: no longer part of the bell
    assert!(d.tick(9000).is_empty());
}

#[test]
fn a_new_hint_extends_the_grace_and_typing_ignores_it() {
    let mut d = with_claude();
    d.on_output(S, 10, 0);
    d.on_signal(S, Signal::Bell, 1000);
    d.on_signal(S, Signal::Bell, 1400);
    d.on_output(S, 1, 1800); // 400 ms after the second bell
    assert_eq!(states(&d.tick(4400)).len(), 1);
    // Typing clears the hint regardless of the grace.
    let mut d = with_claude();
    d.on_output(S, 10, 0);
    d.on_signal(S, Signal::Bell, 1000);
    d.on_input(S, 1010);
    assert!(d.tick(9000).is_empty());
}

#[test]
fn zero_grace_restores_clear_on_any_activity() {
    let cfg = DetectorConfig {
        hint_grace_ms: 0,
        ..Default::default()
    };
    let mut d = Detector::new(builtin_templates(), cfg);
    d.on_proc_tree(S, &claude_tree(), 0);
    d.on_output(S, 10, 0);
    d.on_signal(S, Signal::Bell, 1000);
    d.on_output(S, 10, 1001);
    assert!(d.tick(9000).is_empty());
}

#[test]
fn templates_parse_merge_and_validate() {
    let json = r#"[{"kind":"aider","match_any":[{"name":"aider"},{"argv_contains":"aider"}],"prompt_hints":["(Y)es"]},
                   {"kind":"claude","match_any":[{"argv0":"myclaude"}]}]"#;
    let extra = crate::parse_templates(json).unwrap();
    assert_eq!(extra.len(), 2);
    let all = crate::merge_templates(extra);
    // Extras first; the built-in `claude` was replaced by the extra one.
    assert_eq!(all[0].kind, "aider");
    assert_eq!(all.iter().filter(|t| t.kind == "claude").count(), 1);
    assert!(all.iter().any(|t| t.kind == "codex"));
    let mut d = Detector::new(all, DetectorConfig::default());
    let ev = d.on_proc_tree(S, &[p(5, 1, "aider", &["aider"], 1)], 0);
    assert_eq!(detected(&ev)[0].1, "aider");
    let ev = d.on_proc_tree(S, &[p(6, 1, "x", &["/bin/myclaude"], 2)], 10);
    assert!(detected(&ev).iter().any(|(_, k, _)| k == "claude"));

    assert!(crate::parse_templates("[]").unwrap().is_empty());
    assert!(crate::parse_templates("not json").is_err());
    assert!(crate::parse_templates(r#"[{"kind":"","match_any":[{"name":"x"}]}]"#).is_err());
    assert!(crate::parse_templates(r#"[{"kind":"x","match_any":[]}]"#).is_err());
    assert!(crate::parse_templates(r#"[{"kind":"x","match_any":[{"bogus":"x"}]}]"#).is_err());
}

#[test]
fn tail_and_agent_queries() {
    let mut tpl = builtin_templates();
    tpl[0].prompt_hints = vec!["(y/n)".into()];
    let mut d = Detector::new(tpl, DetectorConfig::default());
    assert!(!d.has_agents(S) && !d.wants_output_tail(S));
    d.on_proc_tree(S, &claude_tree(), 0);
    assert!(d.has_agents(S) && d.wants_output_tail(S));
    assert_eq!(d.next_ids(), (2, 1));
    let mut d = with_claude();
    assert!(d.has_agents(S) && !d.wants_output_tail(S)); // built-ins have no prompt hints
    d.on_session_exit(S, Some(0), 10);
    assert!(!d.has_agents(S));
}

#[test]
fn cpu_counts_as_activity() {
    let mut d = with_claude();
    assert!(d.on_cpu(S, 20, 0, 0).is_empty()); // baseline
    // 20 ms of CPU in 1000 ms = 2 %: below 3 %.
    assert!(d.on_cpu(S, 20, 20, 1000).is_empty());
    // 100 ms in 1000 ms = 10 %.
    let ev = d.on_cpu(S, 20, 120, 2000);
    assert_eq!(states(&ev), vec![(AgentState::Working, Confidence::Low)]);
    // Unknown pid is ignored.
    assert!(d.on_cpu(S, 999, 5, 2100).is_empty());
}

#[test]
fn done_failed_and_unknown_on_session_exit() {
    let mut d = with_leader_claude();
    let ev = d.on_session_exit(S, Some(0), 100);
    assert_eq!(states(&ev), vec![(AgentState::Done, Confidence::High)]);
    assert_eq!(
        attention(&ev),
        vec![(AttentionKind::Done, "claude finished".into())]
    );
    assert!(matches!(
        ev.last(),
        Some(E::AgentGone { agent: AgentId(1) })
    ));

    let mut d = with_leader_claude();
    let ev = d.on_session_exit(S, Some(2), 100);
    assert_eq!(states(&ev), vec![(AgentState::Failed, Confidence::High)]);
    assert_eq!(
        attention(&ev),
        vec![(AttentionKind::Failed, "claude failed (exit code 2)".into())]
    );

    let mut d = with_leader_claude();
    let ev = d.on_session_exit(S, None, 100);
    assert_eq!(states(&ev), vec![(AgentState::Done, Confidence::Low)]);
    assert_eq!(attention(&ev)[0].0, AttentionKind::Done);
    assert!(attention(&ev)[0].1.contains("unknown"));
    // The session is forgotten: nothing more happens.
    assert!(d.tick(1_000_000).is_empty());
}

#[test]
fn exit_while_waiting_resolves_attention() {
    let mut d = with_leader_claude();
    d.on_output(S, 1, 0);
    d.on_signal(S, Signal::Bell, 1);
    d.tick(3000);
    let ev = d.on_session_exit(S, Some(1), 3100);
    assert!(ev.iter().any(|e| matches!(e, E::AttentionResolved(_))));
    assert_eq!(attention(&ev)[0].0, AttentionKind::Failed);
}

#[test]
fn leader_vanishing_then_exit_code_wins() {
    // The agent is the session leader (e.g. `menel` launched `claude` directly).
    let leader = vec![p(20, 1, "claude", &["claude"], 5)];
    let mut d = Detector::with_builtins();
    d.on_proc_tree(S, &leader, 0);
    // Tree empties before the exit code arrives: wait.
    assert!(d.on_proc_tree(S, &[], 1000).is_empty());
    let ev = d.on_session_exit(S, Some(3), 1200);
    assert_eq!(states(&ev), vec![(AgentState::Failed, Confidence::High)]);
}

#[test]
fn leader_vanishing_without_exit_code_times_out_low() {
    let leader = vec![p(20, 1, "claude", &["claude"], 5)];
    let mut d = Detector::with_builtins();
    d.on_proc_tree(S, &leader, 0);
    assert!(d.on_proc_tree(S, &[], 1000).is_empty());
    assert!(d.tick(2500).is_empty());
    let ev = d.tick(3000);
    assert_eq!(states(&ev), vec![(AgentState::Done, Confidence::Low)]);
    assert!(matches!(ev.last(), Some(E::AgentGone { .. })));
}

#[test]
fn non_leader_agent_on_session_exit_is_low() {
    let mut d = with_claude(); // claude runs under a shell, which is the leader
    let ev = d.on_session_exit(S, Some(1), 100);
    assert_eq!(states(&ev), vec![(AgentState::Done, Confidence::Low)]);
}

#[test]
fn agent_in_running_session_exits_done_low() {
    let mut d = with_claude();
    let ev = d.on_proc_tree(S, &[shell()], 5000);
    assert_eq!(states(&ev), vec![(AgentState::Done, Confidence::Low)]);
    assert_eq!(attention(&ev)[0].0, AttentionKind::Done);
    assert!(matches!(
        ev.last(),
        Some(E::AgentGone { agent: AgentId(1) })
    ));
    // Session exit later does not fail it retroactively.
    assert!(attention(&d.on_session_exit(S, Some(1), 6000)).is_empty());
}

#[test]
fn restart_in_same_session_gets_new_agent_id() {
    let mut d = with_claude();
    d.on_proc_tree(S, &[shell()], 1000);
    let ev = d.on_proc_tree(S, &[shell(), p(30, 10, "claude", &["claude"], 9)], 2000);
    assert_eq!(detected(&ev), vec![(AgentId(2), "claude".into(), None)]);
}

#[test]
fn pid_reuse_is_a_new_agent() {
    let mut d = with_claude();
    let reused = vec![shell(), p(20, 10, "claude", &["claude"], 77)];
    let ev = d.on_proc_tree(S, &reused, 1000);
    assert!(
        ev.iter()
            .any(|e| matches!(e, E::AgentGone { agent: AgentId(1) }))
    );
    assert_eq!(detected(&ev), vec![(AgentId(2), "claude".into(), None)]);
    // Gone first, then detected.
    let gone = ev
        .iter()
        .position(|e| matches!(e, E::AgentGone { .. }))
        .unwrap();
    let det = ev
        .iter()
        .position(|e| matches!(e, E::AgentDetected(_)))
        .unwrap();
    assert!(gone < det);
}

#[test]
fn root_subagent_and_tool_attribution() {
    let procs = vec![
        shell(),
        p(20, 10, "claude", &["claude"], 5),
        p(21, 20, "cargo", &["cargo", "test"], 6), // tool process
        p(22, 20, "bash", &["bash"], 6),
        p(23, 22, "opencode", &["opencode"], 7), // subagent through a shell
        p(24, 21, "rustc", &["rustc"], 8),
    ];
    let mut d = Detector::with_builtins();
    let ev = d.on_proc_tree(S, &procs, 0);
    assert_eq!(
        detected(&ev),
        vec![
            (AgentId(1), "claude".into(), None),
            (AgentId(2), "opencode".into(), Some(AgentId(1)))
        ]
    );
}

#[test]
fn topmost_match_is_the_root_even_if_listed_late() {
    let procs = vec![
        shell(),
        p(23, 22, "opencode", &["opencode"], 7),
        p(22, 20, "bash", &["bash"], 6),
        p(20, 10, "claude", &["claude"], 5),
    ];
    let mut d = Detector::with_builtins();
    let ev = d.on_proc_tree(S, &procs, 0);
    assert_eq!(
        detected(&ev),
        vec![
            (AgentId(1), "claude".into(), None),
            (AgentId(2), "opencode".into(), Some(AgentId(1)))
        ]
    );
}

#[test]
fn node_shim_with_native_child_is_one_agent() {
    let procs = vec![
        shell(),
        p(20, 10, "node", &["node", "/n/bin/codex", "--x"], 5),
        p(21, 20, "codex", &["/n/vendor/bin/codex", "--x"], 6),
    ];
    let mut d = Detector::with_builtins();
    let ev = d.on_proc_tree(S, &procs, 0);
    assert_eq!(detected(&ev), vec![(AgentId(1), "codex".into(), None)]);
    // The agent's pid is the shim (topmost).
    let E::AgentDetected(i) = &ev[0] else {
        panic!()
    };
    assert_eq!(i.pid, 20);
}

#[test]
fn subagent_gets_no_attention_and_ends_alone() {
    let procs = vec![
        shell(),
        p(20, 10, "claude", &["claude"], 5),
        p(23, 20, "opencode", &["opencode"], 7),
    ];
    let mut d = Detector::with_builtins();
    d.on_proc_tree(S, &procs, 0);
    let ev = d.on_proc_tree(S, &procs[..2], 1000);
    assert_eq!(states(&ev), vec![(AgentState::Done, Confidence::Low)]);
    assert!(attention(&ev).is_empty());
    assert!(matches!(
        ev.last(),
        Some(E::AgentGone { agent: AgentId(2) })
    ));
}

#[test]
fn sessions_are_independent() {
    let mut d = with_claude();
    let other = SessionId(2);
    assert!(d.on_output(other, 10, 100).is_empty());
    d.on_proc_tree(other, &claude_tree(), 0);
    d.on_output(S, 10, 100);
    d.on_signal(S, Signal::Bell, 110);
    let ev = d.tick(3000);
    assert_eq!(states(&ev).len(), 1);
}

#[test]
fn custom_windows_apply() {
    let cfg = DetectorConfig {
        quiet_window_ms: 100,
        idle_window_ms: 500,
        ..Default::default()
    };
    let mut d = Detector::new(builtin_templates(), cfg);
    d.on_proc_tree(S, &claude_tree(), 0);
    d.on_output(S, 1, 0);
    assert!(d.tick(499).is_empty());
    assert_eq!(
        states(&d.tick(500)),
        vec![(AgentState::Idle, Confidence::Low)]
    );
}

#[test]
fn ids_start_where_told() {
    let mut d = Detector::with_builtins().with_next_ids(100, 200);
    let ev = d.on_proc_tree(S, &claude_tree(), 0);
    assert_eq!(detected(&ev)[0].0, AgentId(100));
    d.on_output(S, 1, 0);
    d.on_signal(S, Signal::Bell, 1);
    let ev = d.tick(3000);
    let E::Attention(a) = ev.iter().find(|e| matches!(e, E::Attention(_))).unwrap() else {
        panic!()
    };
    assert_eq!(a.id.0, 200);
}

#[test]
fn deterministic() {
    fn run() -> Vec<E> {
        let mut d = Detector::with_builtins();
        let mut all = Vec::new();
        all.extend(d.on_proc_tree(S, &claude_tree(), 0));
        all.extend(d.on_output(S, 10, 100));
        all.extend(d.on_signal(S, Signal::Title("a".into()), 200));
        all.extend(d.tick(3000));
        all.extend(d.on_input(S, 3100));
        all.extend(d.tick(40_000));
        all.extend(d.on_session_exit(S, Some(0), 41_000));
        all
    }
    assert_eq!(run(), run());
}
