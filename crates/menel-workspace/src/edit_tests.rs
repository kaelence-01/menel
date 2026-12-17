use super::*;

const FILE: &str = r#"# Shop API workspace
[workspace]
name = "shop-api"   # sessions appear as shop-api/<name>
root = "."
color = "lilac"

# Shared settings
[defaults]
shell  = "wsl"      # default shell
worktree = "auto"

# The agent
[[session]]
name  = "agent"
agent = "claude"    # runs claude

[[session]]
name    = "tests"
cwd     =   "services/api"
command = ["cargo", "watch", "-x", "test"]
env     = { RUST_LOG = "info", A = "1" }
budget  = 5

# Plain shell
[[session]]
name  = "pwsh"
shell = "pwsh"

[attention]
notify = true
"#;

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("menel-ws-edit-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }

    fn file(&self, text: &str) -> PathBuf {
        let p = self.0.join(FILE_NAME);
        std::fs::write(&p, text).unwrap();
        p
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(text: &str) -> (Tmp, Document, Draft) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let tmp = Tmp::new(&format!(
        "open{}",
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let p = tmp.file(text);
    let (doc, draft, _) = Document::open(&p).unwrap();
    (tmp, doc, draft)
}

/// Lines of `after` that differ from `before`, as `(removed, added)`.
fn diff(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let b: Vec<&str> = before.lines().collect();
    let a: Vec<&str> = after.lines().collect();
    let removed = b
        .iter()
        .filter(|l| !a.contains(l))
        .map(|l| l.to_string())
        .collect();
    let added = a
        .iter()
        .filter(|l| !b.contains(l))
        .map(|l| l.to_string())
        .collect();
    (removed, added)
}

#[test]
fn identical_draft_is_byte_identical() {
    let (_t, doc, draft) = open(FILE);
    assert_eq!(doc.render(&draft).unwrap(), FILE);
    assert_eq!(draft.name, "shop-api");
    assert_eq!(draft.color, Some(ProjectColor::from_name("lilac").unwrap()));
    assert_eq!(draft.default_shell.as_deref(), Some("wsl"));
    assert_eq!(draft.sessions.len(), 3);
    assert_eq!(
        draft.sessions[1].run,
        Run::Command(vec![
            "cargo".into(),
            "watch".into(),
            "-x".into(),
            "test".into()
        ])
    );
    assert_eq!(
        draft.sessions[1].env,
        [("RUST_LOG".into(), "info".into()), ("A".into(), "1".into())]
    );
    assert_eq!(
        doc.kept_keys(),
        ["attention", "defaults.worktree", "session.tests.budget"]
    );
}

#[test]
fn identical_draft_keeps_odd_files() {
    for text in [
        "[workspace]\nname=\"a\"\n",
        "[workspace]\nname = \"a\"\n\n[defaults]\n\n[[session]]\nname = \"x\"\n",
        "[workspace]\nname = \"a\"\n[session.env]\n",
    ] {
        if let Ok((doc, draft)) = {
            let tmp = Tmp::new("odd");
            let p = tmp.file(text);
            Document::open(&p).map(|(d, dr, _)| (d, dr))
        } {
            assert_eq!(doc.render(&draft).unwrap(), text);
        }
    }
}

#[test]
fn changes_only_the_edited_values() {
    let (_t, doc, base) = open(FILE);

    let mut d = base.clone();
    d.name = "shop".into();
    let (r, a) = diff(FILE, &doc.render(&d).unwrap());
    assert_eq!(
        r,
        ["name = \"shop-api\"   # sessions appear as shop-api/<name>"]
    );
    assert_eq!(
        a,
        ["name = \"shop\"   # sessions appear as shop-api/<name>"]
    );

    let mut d = base.clone();
    d.color = Some(ProjectColor::Lime);
    let (r, a) = diff(FILE, &doc.render(&d).unwrap());
    assert_eq!(
        (r, a),
        (
            vec!["color = \"lilac\"".into()],
            vec!["color = \"lime\"".into()]
        )
    );

    let mut d = base.clone();
    d.root = Some("code".into());
    let (r, a) = diff(FILE, &doc.render(&d).unwrap());
    assert_eq!(
        (r, a),
        (vec!["root = \".\"".into()], vec!["root = \"code\"".into()])
    );

    let mut d = base.clone();
    d.default_shell = Some("pwsh".into());
    let (r, a) = diff(FILE, &doc.render(&d).unwrap());
    assert_eq!(r, ["shell  = \"wsl\"      # default shell"]);
    assert_eq!(a, ["shell  = \"pwsh\"      # default shell"]);

    let mut d = base.clone();
    d.sessions[2].shell = Some("cmd".into());
    let (r, a) = diff(FILE, &doc.render(&d).unwrap());
    assert_eq!(
        (r, a),
        (
            vec!["shell = \"pwsh\"".into()],
            vec!["shell = \"cmd\"".into()]
        )
    );
}

#[test]
fn run_kind_and_env_changes() {
    let (_t, doc, base) = open(FILE);

    let mut d = base.clone();
    d.sessions[0].run = Run::Command(vec!["claude".into(), "--x".into()]);
    let out = doc.render(&d).unwrap();
    let (r, a) = diff(FILE, &out);
    assert_eq!(r, ["agent = \"claude\"    # runs claude"]);
    assert_eq!(a, ["command = [\"claude\", \"--x\"]"]);

    let mut d = base.clone();
    d.sessions[1].run = Run::Agent("codex".into());
    let out = doc.render(&d).unwrap();
    let (r, a) = diff(FILE, &out);
    assert_eq!(r, ["command = [\"cargo\", \"watch\", \"-x\", \"test\"]"]);
    assert_eq!(a, ["agent = \"codex\""]);

    let mut d = base.clone();
    d.sessions[1].run = Run::Shell;
    let (r, a) = diff(FILE, &doc.render(&d).unwrap());
    assert_eq!(r.len(), 1);
    assert!(a.is_empty());

    let mut d = base.clone();
    d.sessions[1].env = vec![
        ("RUST_LOG".into(), "debug".into()),
        ("B".into(), "2".into()),
    ];
    let out = doc.render(&d).unwrap();
    assert!(out.contains("RUST_LOG = \"debug\""), "{out}");
    assert!(out.contains("B = \"2\""), "{out}");
    assert!(!out.contains("A = \"1\""), "{out}");
    assert!(out.contains("budget  = 5"));

    let mut d = base.clone();
    d.sessions[1].env.clear();
    let (r, a) = diff(FILE, &doc.render(&d).unwrap());
    assert_eq!(r.len(), 1);
    assert!(a.is_empty());

    let mut d = base;
    d.sessions[2].env = vec![("K".into(), "v".into())];
    let out = doc.render(&d).unwrap();
    assert!(out.contains("env = { K = \"v\" }"), "{out}");
}

#[test]
fn env_table_keeps_its_form() {
    let text = "[workspace]\nname = \"a\"\n\n[[session]]\nname = \"x\"\n\n[session.env]\nA = \"1\" # one\nB = \"2\"\n";
    let (_t, doc, base) = open(text);
    assert_eq!(doc.render(&base).unwrap(), text);
    let mut d = base;
    d.sessions[0].env[0].1 = "9".into();
    assert_eq!(
        doc.render(&d).unwrap(),
        text.replace("\"1\" # one", "\"9\" # one")
    );
}

#[test]
fn add_remove_reorder_rename_sessions() {
    let (_t, doc, base) = open(FILE);

    let mut d = base.clone();
    d.sessions.swap(0, 2);
    let out = doc.render(&d).unwrap();
    let pw = out.find("name  = \"pwsh\"").unwrap();
    let ag = out.find("name  = \"agent\"").unwrap();
    assert!(pw < ag, "{out}");
    assert!(out.find("# The agent").unwrap() > pw);
    assert!(out.contains("budget  = 5"));
    assert!(out.find("[attention]").unwrap() > ag);
    Workspace::parse(&out, Path::new("/p/menel.toml"), Path::new("/p")).unwrap();

    let mut d = base.clone();
    d.sessions[0].name = "claude".into();
    let out = doc.render(&d).unwrap();
    assert!(out.contains(
        "# The agent\n[[session]]\nname  = \"claude\"\nagent = \"claude\"    # runs claude"
    ));

    let mut d = base.clone();
    d.sessions.remove(1);
    let out = doc.render(&d).unwrap();
    assert!(!out.contains("tests") && !out.contains("budget"));
    assert!(out.contains("# Plain shell"));
    assert!(out.contains("[attention]"));

    let mut d = base.clone();
    let mut n = DraftSession::new("build");
    n.shell = Some("cmd".into());
    n.cwd = Some("web".into());
    n.run = Run::Command(vec!["npm".into(), "run".into(), "dev".into()]);
    n.env = vec![("PORT".into(), "3000".into())];
    d.sessions.push(n);
    let out = doc.render(&d).unwrap();
    assert!(
        out.contains(
            "\n[[session]]\nname = \"build\"\nshell = \"cmd\"\ncwd = \"web\"\ncommand = [\"npm\", \"run\", \"dev\"]\nenv = { PORT = \"3000\" }\n"
        ),
        "{out}"
    );
    let a = out.find("name = \"build\"").unwrap();
    assert!(out.find("[attention]").unwrap() > a, "{out}");
    Workspace::parse(&out, Path::new("/p/menel.toml"), Path::new("/p")).unwrap();
}

#[test]
fn defaults_table_is_created_and_removed() {
    let text = "[workspace]\nname = \"a\"\n\n[[session]]\nname = \"x\"\n";
    let (_t, doc, base) = open(text);
    let mut d = base;
    d.default_shell = Some("wsl".into());
    let out = doc.render(&d).unwrap();
    assert_eq!(
        out,
        "[workspace]\nname = \"a\"\n\n[defaults]\nshell = \"wsl\"\n\n[[session]]\nname = \"x\"\n"
    );

    let text =
        "[workspace]\nname = \"a\"\n\n[defaults]\nshell = \"wsl\"\n\n[[session]]\nname = \"x\"\n";
    let (_t, doc, base) = open(text);
    let mut d = base;
    d.default_shell = None;
    assert_eq!(
        doc.render(&d).unwrap(),
        "[workspace]\nname = \"a\"\n\n[[session]]\nname = \"x\"\n"
    );

    let text = "[workspace]\nname = \"a\"\n\n# keep me\n[defaults]\nshell = \"wsl\"\n";
    let (_t, doc, base) = open(text);
    let mut d = base;
    d.default_shell = None;
    let out = doc.render(&d).unwrap();
    assert!(out.contains("# keep me\n[defaults]"), "{out}");

    let (_t, doc, base) = open(FILE);
    let mut d = base;
    d.default_shell = None;
    let out = doc.render(&d).unwrap();
    assert!(out.contains("[defaults]") && out.contains("worktree"));
}

#[test]
fn optional_keys_are_removed_and_added() {
    let (_t, doc, base) = open(FILE);
    let mut d = base;
    d.root = None;
    d.color = None;
    d.sessions[2].shell = None;
    d.sessions[2].cwd = Some("x".into());
    let out = doc.render(&d).unwrap();
    assert!(!out.contains("root"));
    assert!(!out.contains("color"));
    assert!(out.contains("name  = \"pwsh\"\ncwd = \"x\"\n"), "{out}");
}

#[test]
fn invalid_drafts_get_loads_messages() {
    let (_t, doc, base) = open(FILE);
    let msg = |f: &dyn Fn(&mut Draft)| {
        let mut d = base.clone();
        f(&mut d);
        doc.render(&d).unwrap_err().to_string()
    };
    assert!(msg(&|d| d.name = "Bad Name".into()).contains("workspace.name `Bad Name` must match"));
    assert!(
        msg(&|d| d.sessions[1].name = "agent".into()).contains("duplicate session name `agent`")
    );
    assert!(msg(&|d| d.sessions[1].name = "".into()).contains("session name ``"));
    assert!(
        msg(&|d| d.sessions[1].run = Run::Command(vec![]))
            .contains("session `tests`: `command` is empty")
    );
    assert!(
        msg(&|d| d.sessions[0].run = Run::Agent(String::new()))
            .contains("session `agent`: `agent` is empty")
    );
    // command + agent cannot be expressed by a draft; the same file is rejected by `load`.
    let both =
        "[workspace]\nname = \"a\"\n[[session]]\nname = \"x\"\nagent = \"a\"\ncommand = [\"b\"]\n";
    let tmp = Tmp::new("both");
    let p = tmp.file(both);
    assert!(
        Document::open(&p)
            .unwrap_err()
            .to_string()
            .contains("mutually exclusive")
    );
    assert!(
        doc.check(&base)
            .unwrap()
            .iter()
            .all(|w| w.contains("not supported"))
    );
}

#[test]
fn check_reports_warnings() {
    let (_t, doc, base) = open(FILE);
    let w = doc.check(&base).unwrap();
    assert!(
        w.contains(&"attention: not supported until M5; ignored".to_string()),
        "{w:?}"
    );
    assert!(w.contains(&"defaults.worktree: not supported until M5; ignored".to_string()));
}

#[test]
fn save_is_atomic_and_detects_conflicts() {
    let (t, mut doc, base) = open(FILE);
    let p = t.0.join(FILE_NAME);
    let mut d = base.clone();
    d.name = "one".into();
    assert_eq!(doc.save(&d, false).unwrap(), Saved::Written);
    let saved = std::fs::read_to_string(&p).unwrap();
    assert!(saved.contains("name = \"one\""));
    let leftovers: Vec<_> = std::fs::read_dir(&t.0)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "{leftovers:?}");

    // A second save right after works: the stamp was refreshed.
    d.name = "two".into();
    assert_eq!(doc.save(&d, false).unwrap(), Saved::Written);

    // Another program edits the file.
    std::fs::write(&p, saved.replace("one", "theirs")).unwrap();
    d.name = "three".into();
    assert_eq!(doc.save(&d, false).unwrap(), Saved::Conflict);
    assert!(std::fs::read_to_string(&p).unwrap().contains("theirs"));

    assert_eq!(doc.save(&d, true).unwrap(), Saved::Written);
    assert!(
        std::fs::read_to_string(&p)
            .unwrap()
            .contains("name = \"three\"")
    );

    std::fs::write(&p, FILE).unwrap();
    assert_eq!(doc.save(&d, false).unwrap(), Saved::Conflict);
    let (draft, warnings) = doc.reload().unwrap();
    assert_eq!(draft, base);
    assert!(!warnings.is_empty());
    assert_eq!(doc.save(&draft, false).unwrap(), Saved::Written);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), FILE);
}

#[test]
fn invalid_draft_is_not_saved() {
    let (t, mut doc, mut d) = open(FILE);
    d.name = "NO".into();
    assert!(doc.save(&d, true).is_err());
    assert_eq!(std::fs::read_to_string(t.0.join(FILE_NAME)).unwrap(), FILE);
}

#[test]
fn create_then_save_loads() {
    let tmp = Tmp::new("create");
    let dir = tmp.0.join("My Project");
    std::fs::create_dir_all(&dir).unwrap();
    let (mut doc, draft) = Document::create(&dir, "", Some("pwsh"));
    assert_eq!(draft.name, "my-project");
    assert_eq!(draft.sessions.len(), 1);
    assert_eq!(draft.sessions[0].name, "main");
    assert!(!doc.path().exists());
    assert_eq!(doc.save(&draft, false).unwrap(), Saved::Written);
    let (w, warn) = Workspace::load(doc.path()).unwrap();
    assert!(warn.is_empty());
    assert_eq!(w.name, "my-project");
    assert_eq!(w.default_shell.as_deref(), Some("pwsh"));
    assert_eq!(w.sessions("linux", "sh").len(), 1);
    let text = std::fs::read_to_string(doc.path()).unwrap();
    assert_eq!(
        text,
        "[workspace]\nname = \"my-project\"\n\n[defaults]\nshell = \"pwsh\"\n\n[[session]]\nname = \"main\"\n"
    );

    // Created while the user wrote the same file elsewhere: conflict.
    let (mut doc2, d2) = Document::create(&dir, "x", None);
    assert_eq!(doc2.save(&d2, false).unwrap(), Saved::Conflict);
}

#[test]
fn a_slug_is_a_valid_name_or_none() {
    assert_eq!(slug("Menel").as_deref(), Some("menel"));
    assert_eq!(slug("API Financiero").as_deref(), Some("api-financiero"));
    assert_eq!(slug("-x").as_deref(), Some("x"));
    assert_eq!(slug("¿?"), None);
    assert_eq!(slug(""), None);
}

#[test]
fn suggested_names() {
    let n = |p: &str| suggest_name(Path::new(p));
    assert_eq!(n("/x/My Project"), "my-project");
    assert_eq!(n("/x/shop_api.v2"), "shop_api.v2");
    assert_eq!(n("/x/__.hidden"), "hidden");
    assert_eq!(n("/x/  A  B  "), "a-b");
    assert_eq!(n("/x/Ñandú Web"), "and-web");
    let long = n("/x/a-very-long-project-name-that-keeps-going-on");
    assert_eq!(long, "a-very-long-project-name-that-ke");
    assert_eq!(long.len(), 32);
    assert_eq!(
        n("/x/a-very-long-project-name-that-k-eeps"),
        "a-very-long-project-name-that-k"
    );
    assert_eq!(n("/x/---"), "workspace");
    assert_eq!(n("/"), "workspace");
    assert_eq!(n(""), "workspace");
    for p in ["/x/My Project", "/x/__.hidden", "/x/Ñandú Web"] {
        assert!(valid_name(&n(p)));
    }
}

// ----- parent (ADR-0016) ---------------------------------------------------------------------

const TREE: &str = r#"[workspace]
name = "tree"

[[session]]
name = "top"   # the parent

[[session]]
name   = "kid"
parent = "top" # child
"#;

#[test]
fn parent_round_trips_with_comments() {
    let (_t, doc, draft) = open(TREE);
    assert_eq!(draft.sessions[0].parent, None);
    assert_eq!(draft.sessions[1].parent.as_deref(), Some("top"));
    assert_eq!(doc.render(&draft).unwrap(), TREE);
}

#[test]
fn parent_can_be_set_and_cleared() {
    let (_t, doc, base) = open(TREE);
    let mut d = base.clone();
    d.sessions[1].parent = None;
    let out = doc.render(&d).unwrap();
    assert!(!out.contains("parent ="), "{out}");
    assert!(out.contains("# the parent"));

    let mut d = base.clone();
    d.sessions[1].parent = Some("top".into());
    d.sessions.push(DraftSession::new("third"));
    d.sessions[0].parent = None;
    d.sessions[2].parent = Some("kid".into());
    let out = doc.render(&d).unwrap();
    assert!(
        out.contains("[[session]]\nname = \"third\"\nparent = \"kid\"\n"),
        "{out}"
    );
}

#[test]
fn new_session_gets_parent_right_after_name() {
    let (_t, doc, base) = open(TREE);
    let mut d = base.clone();
    let mut n = DraftSession::new("extra");
    n.shell = Some("cmd".into());
    n.parent = Some("top".into());
    d.sessions.push(n);
    let out = doc.render(&d).unwrap();
    assert!(
        out.contains("name = \"extra\"\nparent = \"top\"\nshell = \"cmd\"\n"),
        "{out}"
    );
}

#[test]
fn draft_with_a_cycle_or_unknown_parent_is_refused() {
    let (_t, mut doc, base) = open(TREE);
    let mut d = base.clone();
    d.sessions[0].parent = Some("kid".into());
    let e = doc.save(&d, true).unwrap_err().to_string();
    assert!(e.ends_with("sessions form a cycle: top → kid → top"), "{e}");
    let mut d = base.clone();
    d.sessions[1].parent = Some("ghost".into());
    let e = doc.render(&d).unwrap_err().to_string();
    assert!(
        e.ends_with("session `kid`: parent `ghost` is not a session of this file"),
        "{e}"
    );
}
