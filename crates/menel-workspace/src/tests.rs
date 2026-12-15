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
fn a_linux_root_is_kept_for_a_file_on_a_windows_drive() {
    let ws = |root: &str| {
        let text =
            format!("[workspace]\nname = \"t\"\nroot = \"{root}\"\n[[session]]\nname = \"main\"\n");
        Workspace::parse(&text, Path::new(r"C:\ws\menel.toml"), Path::new(r"C:\ws"))
            .unwrap()
            .0
    };
    let cwd = |w: &Workspace| w.sessions("windows", "wsl")[0].spec.cwd.clone();
    let w = ws("/home/x/code");
    assert_eq!(w.root, Path::new("/home/x/code"));
    assert_eq!(cwd(&w).as_deref(), Some("/home/x/code"));
    let w = ws("~/code");
    assert_eq!(w.root, Path::new("~/code"));
    assert_eq!(cwd(&w).as_deref(), Some("~/code"));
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

// ----- parent, inheritance, home (ADR-0016) --------------------------------------------------

const HEAD: &str = "[workspace]\nname = \"w\"\nroot = \"code\"\n";

fn names(w: &Workspace) -> Vec<String> {
    w.sessions("linux", "sh")
        .into_iter()
        .map(|s| s.name)
        .collect()
}

#[test]
fn child_before_parent_loads_and_parents_come_first() {
    let (w, _) = parse(&format!(
        "{HEAD}[[session]]\nname = \"c\"\nparent = \"b\"\n[[session]]\nname = \"a\"\n[[session]]\nname = \"b\"\nparent = \"a\"\n[[session]]\nname = \"d\"\n"
    ))
    .unwrap();
    assert_eq!(names(&w), ["a", "b", "d", "c"]);
    let s = w.sessions("linux", "sh");
    assert_eq!(s[1].parent.as_deref(), Some("a"));
    assert_eq!(s[0].parent, None);
    assert!(s.iter().all(|d| d.spec.parent.is_none()));
}

#[test]
fn parent_errors() {
    let two = |a: &str, b: &str| {
        err(&format!(
            "{HEAD}[[session]]\nname = \"a\"\n{a}[[session]]\nname = \"b\"\n{b}"
        ))
    };
    assert!(
        two("parent = \"a\"\n", "").ends_with("session `a`: cannot be its own parent"),
        "{}",
        two("parent = \"a\"\n", "")
    );
    assert!(
        two("parent = \"zz\"\n", "")
            .ends_with("session `a`: parent `zz` is not a session of this file")
    );
    assert!(
        two("parent = \"b\"\n", "parent = \"a\"\n").ends_with("sessions form a cycle: a → b → a")
    );
    let three = err(&format!(
        "{HEAD}[[session]]\nname = \"x\"\n[[session]]\nname = \"a\"\nparent = \"c\"\n[[session]]\nname = \"b\"\nparent = \"a\"\n[[session]]\nname = \"c\"\nparent = \"b\"\n[[session]]\nname = \"y\"\nparent = \"a\"\n"
    ));
    assert!(
        three.ends_with("sessions form a cycle: a → c → b → a"),
        "{three}"
    );
}

#[test]
fn children_inherit_shell_and_cwd_but_not_env_or_agent() {
    let (w, _) = parse(&format!(
        "{HEAD}[defaults]\nshell = \"cmd\"\n\
[[session]]\nname = \"top\"\nshell = \"wsl:Debian\"\ncwd = \"repo\"\nenv = {{ A = \"1\" }}\nagent = \"claude\"\n\
[[session]]\nname = \"mid\"\nparent = \"top\"\n\
[[session]]\nname = \"leaf\"\nparent = \"mid\"\n\
[[session]]\nname = \"own\"\nparent = \"top\"\nshell = \"pwsh\"\ncwd = \"other\"\n"
    ))
    .unwrap();
    let s = w.sessions("linux", "sh");
    let by = |n: &str| s.iter().find(|d| d.name == n).unwrap();
    let wsl = SessionKind::Wsl {
        distro: "Debian".into(),
    };
    for n in ["mid", "leaf"] {
        assert_eq!(by(n).spec.kind, wsl, "{n}");
        assert_eq!(by(n).spec.cwd.as_deref(), Some("/p/code/repo"), "{n}");
        assert!(by(n).spec.env.is_empty());
        assert_ne!(by(n).spec.program, "claude");
    }
    assert_eq!(by("top").spec.env.len(), 1);
    assert_eq!(by("own").spec.program, "pwsh");
    // A native session joins with the platform separator.
    let other = w.root.join("other").to_string_lossy().into_owned();
    assert_eq!(by("own").spec.cwd.as_deref(), Some(other.as_str()));
}

#[test]
fn child_cwd_is_resolved_with_its_own_kind() {
    let (w, _) = parse(&format!(
        "{HEAD}[[session]]\nname = \"top\"\ncwd = \"C:\\\\proj\"\n[[session]]\nname = \"kid\"\nparent = \"top\"\nshell = \"wsl\"\n"
    ))
    .unwrap();
    let s = w.sessions("windows", "powershell");
    assert_eq!(s[0].spec.cwd.as_deref(), Some("C:\\proj"));
    assert_eq!(s[1].spec.cwd.as_deref(), Some("/mnt/c/proj"));
}

#[test]
fn plan_copies_parent_and_keeps_order() {
    let (w, _) = parse(&format!(
        "{HEAD}[[session]]\nname = \"kid\"\nparent = \"top\"\n[[session]]\nname = \"top\"\n"
    ))
    .unwrap();
    let p = plan(&w.sessions("linux", "sh"), &[]);
    assert_eq!(p[0].name, "top");
    assert_eq!(p[0].parent, None);
    assert_eq!(p[1].name, "kid");
    assert_eq!(p[1].parent.as_deref(), Some("top"));
}

fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |k| {
        pairs
            .iter()
            .find(|(n, _)| *n == k)
            .map(|(_, v)| v.to_string())
    }
}

#[test]
fn home_follows_config_rules() {
    let cfg = env_of(&[("MENEL_CONFIG", "/x/c.toml"), ("APPDATA", "/a")]);
    assert_eq!(
        home("windows", &cfg),
        Some(PathBuf::from("/x").join("workspaces"))
    );
    let win = env_of(&[("APPDATA", "/a"), ("HOME", "/h")]);
    assert_eq!(
        home("windows", &win),
        Some(PathBuf::from("/a").join("menel").join("workspaces"))
    );
    assert_eq!(home("windows", &env_of(&[("HOME", "/h")])), None);
    let xdg = env_of(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/h")]);
    assert_eq!(
        home("linux", &xdg),
        Some(PathBuf::from("/xdg").join("menel").join("workspaces"))
    );
    let h = env_of(&[("HOME", "/h")]);
    assert_eq!(
        home("linux", &h),
        Some(
            PathBuf::from("/h")
                .join(".config")
                .join("menel")
                .join("workspaces")
        )
    );
    let empty = env_of(&[
        ("MENEL_CONFIG", ""),
        ("XDG_CONFIG_HOME", ""),
        ("HOME", "/h"),
    ]);
    assert_eq!(home("linux", &empty), home("linux", &h));
    assert_eq!(home("linux", &env_of(&[("HOME", "")])), None);
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("menel-ws-home-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn locate_path_first_then_name_in_home() {
    let d = Dir::new("locate");
    let home_dir = d.0.join("workspaces");
    std::fs::create_dir_all(&home_dir).unwrap();
    std::fs::write(home_dir.join("echo.toml"), "").unwrap();
    let local = d.0.join("echo");
    std::fs::create_dir_all(&local).unwrap();
    std::fs::write(local.join(FILE_NAME), "").unwrap();

    // A path that exists wins over the name; a directory resolves to its menel.toml.
    let arg = local.to_string_lossy().into_owned();
    assert_eq!(
        Workspace::locate(&arg, Some(&home_dir)).unwrap(),
        local.join(FILE_NAME)
    );
    // A name that is not a path goes to the home folder.
    assert_eq!(
        Workspace::locate("echo", Some(&home_dir)).unwrap(),
        home_dir.join("echo.toml")
    );
    // Missing file in home names the tried path.
    assert_eq!(
        Workspace::locate("nope", Some(&home_dir)),
        Err(WorkspaceError::NotFound(home_dir.join("nope.toml")))
    );
    // Not a valid name: the argument itself is reported.
    assert_eq!(
        Workspace::locate("Bad Name", Some(&home_dir)),
        Err(WorkspaceError::NotFound(PathBuf::from("Bad Name")))
    );
    // No home known.
    assert_eq!(
        Workspace::locate("echo", None),
        Err(WorkspaceError::NotFound(PathBuf::from("echo")))
    );
}

#[test]
fn list_home_is_sorted_and_only_toml() {
    let d = Dir::new("list");
    for f in ["b.toml", "a.toml", "c.txt", "d.toml.bak"] {
        std::fs::write(d.0.join(f), "").unwrap();
    }
    std::fs::create_dir_all(d.0.join("sub.toml")).unwrap();
    let got: Vec<String> = list_home(&d.0)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(got, ["a.toml", "b.toml"]);
    assert!(list_home(&d.0.join("missing")).is_empty());
}
