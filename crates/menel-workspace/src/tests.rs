use super::*;

fn parse(text: &str) -> Result<(Workspace, Vec<String>), WorkspaceError> {
    Workspace::parse(text, Path::new("/p/menel.toml"), Path::new("/p"))
}

fn err(text: &str) -> String {
    parse(text).unwrap_err().to_string()
}

#[test]
fn minimal_file() {
    let (w, warn) = parse("[workspace]\nname = \"shop-api\"\n").unwrap();
    assert_eq!(w.name, "shop-api");
    assert_eq!(w.root, Path::new("/p"));
    assert!(warn.is_empty());
    assert!(w.sessions("linux", "sh").is_empty());
}

#[test]
fn full_file() {
    let (w, warn) = parse(
        r#"
[workspace]
name = "shop-api"
root = "code"

[defaults]
shell = "wsl"

[[session]]
name = "api"
shell = "wsl:Debian"
cwd = "services/api"
env = { RUST_LOG = "debug" }
command = ["cargo", "watch"]

[[session]]
name = "ai"
agent = "claude"
"#,
    )
    .unwrap();
    assert!(warn.is_empty());
    assert_eq!(w.root, Path::new("/p/code"));
    let s = w.sessions("linux", "sh");
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].name, "api");
    assert_eq!(s[0].spec.name, "api");
    assert_eq!(s[0].spec.group.as_deref(), Some("shop-api"));
    assert_eq!(
        s[0].spec.kind,
        SessionKind::Wsl {
            distro: "Debian".into()
        }
    );
    assert_eq!(s[0].spec.program, "cargo");
    assert_eq!(s[0].spec.args, ["watch"]);
    assert_eq!(s[0].spec.cwd.as_deref(), Some("/p/code/services/api"));
    assert_eq!(s[0].spec.env, [("RUST_LOG".into(), "debug".into())]);
    assert_eq!(
        s[0].spec.size,
        Size {
            cols: 120,
            rows: 32
        }
    );
    assert_eq!(s[1].name, "ai");
    assert_eq!(s[1].spec.program, "claude");
    assert!(s[1].spec.args.is_empty());
    // defaults.shell = wsl applies to the agent session too.
    assert_eq!(s[1].spec.kind, SessionKind::Wsl { distro: "".into() });
}

#[test]
fn session_without_shell_uses_fallback() {
    let (w, _) = parse("[workspace]\nname = \"a\"\n[[session]]\nname = \"s\"\n").unwrap();
    let s = w.sessions("linux", "/bin/zsh");
    assert_eq!(s[0].spec.program, "/bin/zsh");
    assert_eq!(default_shell_for("windows", Some("/bin/zsh")), "powershell");
    assert_eq!(default_shell_for("linux", Some("/bin/zsh")), "/bin/zsh");
    assert_eq!(default_shell_for("linux", None), "sh");
    assert_eq!(default_shell_for("linux", Some("")), "sh");
}

#[test]
fn unknown_keys_are_errors() {
    let e = err("[workspace]\nname = \"a\"\nbogus = 1\n");
    assert!(e.contains("/p/menel.toml") && e.contains("bogus"), "{e}");
    assert!(e.contains("line 3"), "{e}");
    let e = err("[workspace]\nname = \"a\"\n[[session]]\nname = \"s\"\nwat = 1\n");
    assert!(e.contains("wat"), "{e}");
    assert!(err("[nope]\n").contains("nope") || err("[nope]\n").contains("workspace"));
    assert!(matches!(
        parse("[workspace\n"),
        Err(WorkspaceError::Parse { .. })
    ));
}

#[test]
fn m5_keys_warn() {
    let (_, warn) = parse(
        r#"
[workspace]
name = "a"
[defaults]
budget = { cpu = 50 }
[[session]]
name = "s"
worktree = true
budget = { rss = "2G" }
[[service]]
name = "db"
[attention]
x = 1
[agent_template.claude]
y = 2
"#,
    )
    .unwrap();
    for k in [
        "service",
        "attention",
        "agent_template",
        "defaults.budget",
        "session.s.worktree",
        "session.s.budget",
    ] {
        assert!(
            warn.contains(&format!("{k}: not supported until M5; ignored")),
            "{k} in {warn:?}"
        );
    }
    assert_eq!(warn.len(), 6);
}

#[test]
fn rule_violations() {
    let h = "[workspace]\nname = \"a\"\n";
    assert!(err("[workspace]\nname = \"Bad Name\"\n").contains("workspace.name"));
    assert!(err("[workspace]\nname = \"\"\n").contains("workspace.name"));
    assert!(err(&format!("{h}[[session]]\nname = \"-x\"\n")).contains("session name"));
    assert!(
        err(&format!(
            "{h}[[session]]\nname = \"s\"\n[[session]]\nname = \"s\"\n"
        ))
        .contains("duplicate session name `s`")
    );
    assert!(
        err(&format!(
            "{h}[[session]]\nname = \"s\"\ncommand = [\"x\"]\nagent = \"y\"\n"
        ))
        .contains("mutually exclusive")
    );
    assert!(err(&format!("{h}[[session]]\nname = \"s\"\ncommand = []\n")).contains("empty"));
    assert!(valid_name("a") && valid_name("a.b_c-9") && !valid_name(&"a".repeat(33)));
    assert!(valid_name(&"a".repeat(32)));
}

#[test]
fn load_and_find() {
    let dir = std::env::temp_dir().join(format!("menel-ws-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(matches!(
        Workspace::find(&dir),
        Err(WorkspaceError::NotFound(_))
    ));
    let f = dir.join(FILE_NAME);
    std::fs::write(&f, "[workspace]\nname = \"t\"\nroot = \"sub\"\n").unwrap();
    assert_eq!(Workspace::find(&dir).unwrap(), f);
    assert_eq!(Workspace::find(&f).unwrap(), f);
    let (w, _) = Workspace::load(&f).unwrap();
    assert_eq!(w.root, dir.join("sub"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shells() {
    let login = vec![
        "-c".to_string(),
        "exec \"$(getent passwd \"$(id -un)\" | cut -d: -f7)\" -l".to_string(),
    ];
    for os in ["windows", "linux"] {
        assert_eq!(
            resolve_shell("wsl", os),
            (
                SessionKind::Wsl { distro: "".into() },
                "sh".into(),
                login.clone()
            )
        );
        assert_eq!(
            resolve_shell("wsl:Debian", os),
            (
                SessionKind::Wsl {
                    distro: "Debian".into()
                },
                "sh".into(),
                login.clone()
            )
        );
        assert_eq!(
            resolve_shell("powershell", os),
            (SessionKind::Native, "powershell.exe".into(), vec![])
        );
        assert_eq!(
            resolve_shell("cmd", os),
            (SessionKind::Native, "cmd.exe".into(), vec![])
        );
        assert_eq!(
            resolve_shell("/bin/zsh", os),
            (SessionKind::Native, "/bin/zsh".into(), vec![])
        );
    }
    assert_eq!(resolve_shell("pwsh", "windows").1, "pwsh.exe");
    assert_eq!(resolve_shell("pwsh", "linux").1, "pwsh");
}

#[test]
fn cwd_resolution() {
    let native = SessionKind::Native;
    let wsl = SessionKind::Wsl { distro: "D".into() };
    let root = Path::new("/p/ws");
    assert_eq!(resolve_cwd(root, None, &native).as_deref(), Some("/p/ws"));
    assert_eq!(
        resolve_cwd(root, Some("."), &native).as_deref(),
        Some("/p/ws")
    );
    // Native paths use the host OS's separator (`\` on Windows).
    assert_eq!(
        resolve_cwd(root, Some("a/b"), &native),
        Some(root.join("a/b").to_string_lossy().into_owned())
    );
    assert_eq!(
        resolve_cwd(root, Some("/abs"), &native).as_deref(),
        Some("/abs")
    );
    assert_eq!(resolve_cwd(root, Some("~/x"), &wsl).as_deref(), Some("~/x"));
    assert_eq!(
        resolve_cwd(root, Some("D:\\code"), &native).as_deref(),
        Some("D:\\code")
    );
    // WSL conversions.
    assert_eq!(
        resolve_cwd(root, Some("C:\\a\\b"), &wsl).as_deref(),
        Some("/mnt/c/a/b")
    );
    assert_eq!(
        resolve_cwd(root, Some("C:/a/b"), &wsl).as_deref(),
        Some("/mnt/c/a/b")
    );
    assert_eq!(
        resolve_cwd(root, Some("\\\\wsl$\\Debian\\home\\x"), &wsl).as_deref(),
        Some("/home/x")
    );
    assert_eq!(
        resolve_cwd(root, Some("\\\\wsl.localhost\\Debian\\home\\x"), &wsl).as_deref(),
        Some("/home/x")
    );
    assert_eq!(
        resolve_cwd(root, Some("/home/x"), &wsl).as_deref(),
        Some("/home/x")
    );
    // A Windows root with a relative cwd in a WSL session.
    let wroot = Path::new("C:\\proj");
    assert_eq!(
        resolve_cwd(wroot, Some("svc/api"), &wsl).as_deref(),
        Some("/mnt/c/proj/svc/api")
    );
    assert_eq!(
        resolve_cwd(wroot, None, &wsl).as_deref(),
        Some("/mnt/c/proj")
    );
}

fn info(id: u64, name: &str, state: SessionState) -> SessionInfo {
    SessionInfo {
        id: SessionId(id),
        name: name.into(),
        kind: SessionKind::Native,
        state,
        size: SIZE,
        created_ms: 0,
        pid: None,
        last_seq: 0,
        cwd: None,
        group: None,
        parent: None,
        declared: false,
        color: None,
    }
}

/// A declared session of `group`, as `menel-cli up` spawns it.
fn declared(id: u64, group: &str, name: &str, state: SessionState) -> SessionInfo {
    SessionInfo {
        group: Some(group.into()),
        declared: true,
        ..info(id, name, state)
    }
}

#[test]
fn color_parses_case_insensitively() {
    let (w, _) = parse("[workspace]\nname = \"w\"\ncolor = \"Lime\"\n").unwrap();
    assert_eq!(w.color, Some(ProjectColor::Lime));
    let (w, _) = parse("[workspace]\nname = \"w\"\n").unwrap();
    assert_eq!(w.color, None);
}

#[test]
fn unknown_color_is_invalid() {
    assert_eq!(
        err("[workspace]\nname = \"w\"\ncolor = \"red\"\n"),
        "/p/menel.toml: workspace.color `red` must be one of periwinkle, lilac, violet, orchid, lime"
    );
}

#[test]
fn declared_spec_carries_group_flag_and_color() {
    let (w, _) =
        parse("[workspace]\nname = \"w\"\ncolor = \"violet\"\n[[session]]\nname = \"a\"\n")
            .unwrap();
    let d = &w.sessions("linux", "sh")[0];
    assert_eq!(d.spec.name, "a");
    assert_eq!(d.spec.group.as_deref(), Some("w"));
    assert!(d.spec.declared);
    assert_eq!(d.spec.color, Some(ProjectColor::Violet));
    assert_eq!(d.spec.parent, None);
}

#[test]
fn plan_spawn_running_finished() {
    let (w, _) = parse(
        "[workspace]\nname = \"w\"\n[[session]]\nname = \"a\"\n[[session]]\nname = \"b\"\n[[session]]\nname = \"c\"\n",
    )
    .unwrap();
    let decl = w.sessions("linux", "sh");
    let existing = [
        declared(7, "w", "a", SessionState::Running),
        declared(8, "w", "b", SessionState::Exited(Some(0))),
        declared(9, "other", "c", SessionState::Running),
        declared(10, "w", "a", SessionState::Booting),
    ];
    let p = plan(&decl, &existing);
    assert_eq!(p[0].action, Action::Running(SessionId(7)));
    assert!(matches!(p[1].action, Action::Spawn(_)));
    assert_eq!(p[1].name, "b");
    assert!(matches!(p[2].action, Action::Spawn(_)));
    let booting = [declared(3, "w", "c", SessionState::Booting)];
    assert_eq!(
        plan(&decl, &booting)[2].action,
        Action::Running(SessionId(3))
    );
}

#[test]
fn plan_ignores_undeclared_sessions() {
    let (w, _) = parse("[workspace]\nname = \"w\"\n[[session]]\nname = \"a\"\n").unwrap();
    let decl = w.sessions("linux", "sh");
    let mut manual = info(4, "a", SessionState::Running);
    manual.group = Some("w".into());
    assert!(matches!(plan(&decl, &[manual])[0].action, Action::Spawn(_)));
    let other = [declared(5, "x", "a", SessionState::Running)];
    assert!(matches!(plan(&decl, &other)[0].action, Action::Spawn(_)));
}

#[test]
fn of_workspace_filters_by_group_and_sorts() {
    let all = [
        declared(9, "w", "b", SessionState::Running),
        info(2, "loose", SessionState::Running),
        declared(5, "other", "a", SessionState::Running),
        declared(3, "w", "a", SessionState::Exited(None)),
    ];
    let ids: Vec<u64> = of_workspace("w", &all).iter().map(|s| s.id.0).collect();
    assert_eq!(ids, [3, 9]);
}
