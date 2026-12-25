use std::sync::atomic::{AtomicUsize, Ordering};

use menel_ipc::msg::{SessionId, SessionInfo, SessionKind, SessionState, Size};

use super::*;
use crate::editor_io::{run_reload, run_save};
use crate::workspace::launch_of;

const NONE: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
};
const CTRL: Mods = Mods {
    ctrl: true,
    alt: false,
    shift: false,
};
const SHIFT: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: true,
};

const FILE: &str = r#"# Shop API workspace
[workspace]
name = "shop-api"   # sessions appear as shop-api/<name>
color = "lilac"

[defaults]
shell = "wsl"

# The agent
[[session]]
name  = "agent"
agent = "claude"

[[session]]
name    = "tests"
cwd     = "services/api"
command = ["cargo", "watch", "-x", "test"]
env     = { RUST_LOG = "info", A = "1" }

[[session]]
name  = "pwsh"
shell = "pwsh"
"#;

const WITH_M5: &str = r#"[workspace]
name = "m5"

[defaults]
shell = "wsl"
worktree = "auto"

[[session]]
name = "a"
budget = 5

[attention]
notify = true
"#;

struct Tmp(PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp() -> Tmp {
    static N: AtomicUsize = AtomicUsize::new(0);
    let p = std::env::temp_dir().join(format!(
        "menel-editor-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&p).unwrap();
    Tmp(p)
}

fn editor_for(text: &str) -> (Tmp, Editor) {
    let dir = tmp();
    let path = dir.0.join("menel.toml");
    std::fs::write(&path, text).unwrap();
    let (doc, draft, _) = Document::open(&path).unwrap();
    let mut e = Editor::loading(path);
    e.opened(doc, draft, true);
    (dir, e)
}

fn editor() -> (Tmp, Editor) {
    editor_for(FILE)
}

fn press(e: &mut Editor, key: Key) {
    e.key(&key, NONE);
}

fn typed(e: &mut Editor, text: &str) {
    for c in text.chars() {
        press(e, Key::Char(c.to_string()));
    }
}

/// Tabs to `field`. A session field needs a session row: the one last selected is selected
/// again when the workspace row is.
fn focus(e: &mut Editor, field: EditorField) {
    if e.header && !e.order().contains(&field) {
        e.click(&EditorHit::Session(e.selected));
    }
    for _ in 0..80 {
        if e.focus == field {
            return;
        }
        press(e, Key::Tab);
    }
    panic!("cannot reach {field:?}");
}

fn names(e: &Editor) -> Vec<String> {
    e.draft.sessions.iter().map(|s| s.name.clone()).collect()
}

fn select_session(e: &mut Editor, i: usize) {
    e.click(&EditorHit::Session(i));
}

fn save_now(e: &mut Editor) -> SaveOutcome {
    let effect = e.key(&Key::Char("s".into()), CTRL);
    let Effect::Save(job) = effect else {
        panic!("expected a save, got {effect:?}");
    };
    let start = job.start;
    let done = run_save(&|_| {}, job);
    e.finish_save(done.doc, done.result, start)
}

fn info(id: u64, group: &str, name: &str, state: SessionState) -> SessionInfo {
    SessionInfo {
        id: SessionId(id),
        name: name.into(),
        kind: SessionKind::Native,
        state,
        size: Size { cols: 80, rows: 24 },
        created_ms: id,
        pid: None,
        last_seq: 0,
        cwd: None,
        group: Some(group.into()),
        parent: None,
        declared: true,
        color: None,
    }
}

fn running(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

// ----- focus --------------------------------------------------------------------------------

#[test]
fn the_focus_order_is_the_reading_order_of_what_is_visible() {
    use EditorField::*;
    let (_d, mut e) = editor();
    assert!(e.view(&[]).header, "a workspace opens on its own row");
    assert_eq!(
        e.order(),
        [Name, Colour, Root, DefaultShell, SessionList, AddSession]
    );
    select_session(&mut e, 0);
    assert_eq!(
        e.order(),
        [
            Name,
            Colour,
            Root,
            DefaultShell,
            SessionList,
            SessionShell,
            SessionFolder,
            SessionName,
            SessionParent,
            SessionRuns,
            SessionAgent,
            AddVariable,
            RemoveSession,
            MoveUp,
            MoveDown,
            AddSession
        ]
    );
    select_session(&mut e, 1);
    let order = e.order();
    assert_eq!(
        order[order.len() - 12..],
        [
            SessionCommand,
            EnvKey(0),
            EnvValue(0),
            EnvRemove(0),
            EnvKey(1),
            EnvValue(1),
            EnvRemove(1),
            AddVariable,
            RemoveSession,
            MoveUp,
            MoveDown,
            AddSession
        ]
    );
    e.click(&EditorHit::Header);
    assert_eq!(e.order().len(), 6, "no card is expanded");
}

#[test]
fn tab_cycles_only_the_visible_fields_and_wraps() {
    use EditorField::*;
    let (_d, mut e) = editor();
    let mut seen = vec![e.focus];
    for _ in 0..5 {
        press(&mut e, Key::Tab);
        seen.push(e.focus);
    }
    assert_eq!(
        seen,
        [Name, Colour, Root, DefaultShell, SessionList, AddSession]
    );
    press(&mut e, Key::Tab);
    assert_eq!(e.focus, Name, "wraps past the last visible field");
    e.key(&Key::Tab, SHIFT);
    assert_eq!(e.focus, AddSession);
}

#[test]
fn the_tree_keys_walk_the_workspace_row_then_its_sessions() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::SessionList);
    assert!(e.view(&[]).header);
    press(&mut e, Key::Down);
    let v = e.view(&[]);
    assert!(!v.header && v.selected == Some(0));
    press(&mut e, Key::End);
    assert_eq!(e.view(&[]).selected, Some(2));
    press(&mut e, Key::Up);
    press(&mut e, Key::Up);
    press(&mut e, Key::Up);
    let v = e.view(&[]);
    assert!(v.header && v.selected.is_none() && v.detail.is_none());
}

#[test]
fn the_form_shows_the_project_for_the_header_and_the_session_otherwise() {
    let (_d, mut e) = editor();
    assert!(e.view(&[]).detail.is_none());
    assert_eq!(e.selected_session(), None);
    select_session(&mut e, 1);
    assert!(e.view(&[]).detail.is_some());
    assert_eq!(e.selected_session(), Some("tests"));
}

#[test]
fn the_toml_follows_the_draft_and_keeps_the_last_good_text() {
    let (_d, mut e) = editor();
    let (text, line) = e.toml();
    assert!(text.contains("name = \"shop-api\""));
    assert_eq!(line, None);
    focus(&mut e, EditorField::Name);
    typed(&mut e, "x");
    assert!(e.toml().0.contains("name = \"shop-apix\""));
    for _ in 0..9 {
        press(&mut e, Key::Backspace);
    }
    assert_eq!(e.draft.name, "");
    assert!(
        matches!(e.check, Check::Failed(_)),
        "an empty name is refused"
    );
    assert!(
        e.toml().0.contains("name = \"s\""),
        "the last text that rendered stays: {}",
        e.toml().0
    );
}

#[test]
fn an_error_names_its_line_only_when_the_message_does() {
    assert_eq!(error_line("TOML parse error at line 3, column 5"), Some(2));
    assert_eq!(error_line("line 1"), Some(0));
    assert_eq!(error_line("duplicate session name `a`"), None);
    assert_eq!(error_line("line x"), None);
    assert_eq!(error_line("line 0"), None);
}

#[test]
fn tab_and_shift_tab_walk_the_fields_and_wrap() {
    use EditorField::*;
    let (_d, mut e) = editor();
    assert_eq!(e.focus, Name);
    press(&mut e, Key::Tab);
    assert_eq!(e.focus, Colour);
    e.key(&Key::Tab, SHIFT);
    assert_eq!(e.focus, Name);
    e.key(&Key::Tab, SHIFT);
    assert_eq!(
        e.focus, AddSession,
        "backwards from the first wraps to the last visible"
    );
    e.key(&Key::Tab, SHIFT);
    assert_eq!(e.focus, SessionList);
    e.key(&Key::Tab, SHIFT);
    assert_eq!(e.focus, DefaultShell);
}

#[test]
fn the_other_text_field_joins_the_order_only_for_a_value_outside_the_list() {
    let (_d, e) = editor_for(&FILE.replace("\"wsl\"", "\"bash\""));
    assert!(e.order().contains(&EditorField::DefaultShellOther));
    let (_d, e) = editor();
    assert!(!e.order().contains(&EditorField::DefaultShellOther));
}

// ----- text fields --------------------------------------------------------------------------

#[test]
fn text_operations_move_the_caret_in_characters() {
    let mut t = String::from("añb");
    let mut caret = 3;
    apply_text(TextOp::Left, &mut t, &mut caret);
    apply_text(TextOp::Backspace, &mut t, &mut caret);
    assert_eq!((t.as_str(), caret), ("ab", 1));
    apply_text(TextOp::Insert("é"), &mut t, &mut caret);
    assert_eq!((t.as_str(), caret), ("aéb", 2));
    apply_text(TextOp::Home, &mut t, &mut caret);
    apply_text(TextOp::Delete, &mut t, &mut caret);
    assert_eq!((t.as_str(), caret), ("éb", 0));
    apply_text(TextOp::Backspace, &mut t, &mut caret);
    apply_text(TextOp::Left, &mut t, &mut caret);
    assert_eq!((t.as_str(), caret), ("éb", 0), "nothing before the start");
    apply_text(TextOp::End, &mut t, &mut caret);
    apply_text(TextOp::Delete, &mut t, &mut caret);
    apply_text(TextOp::Right, &mut t, &mut caret);
    assert_eq!((t.as_str(), caret), ("éb", 2), "nothing after the end");
}

#[test]
fn typing_edits_the_focused_field_of_the_draft() {
    let (_d, mut e) = editor();
    typed(&mut e, "-x");
    assert_eq!(e.draft.name, "shop-api-x");
    press(&mut e, Key::Home);
    press(&mut e, Key::Delete);
    assert_eq!(e.draft.name, "hop-api-x");
    press(&mut e, Key::End);
    press(&mut e, Key::Left);
    press(&mut e, Key::Backspace);
    assert_eq!(e.draft.name, "hop-apix");
    assert!(e.is_dirty());

    focus(&mut e, EditorField::Root);
    assert_eq!(e.draft.root, None);
    typed(&mut e, "sub");
    assert_eq!(e.draft.root.as_deref(), Some("sub"));
    for _ in 0..3 {
        press(&mut e, Key::Backspace);
    }
    assert_eq!(e.draft.root, None, "an empty root is no root");

    focus(&mut e, EditorField::SessionFolder);
    e.key(&Key::Char("v".into()), CTRL);
    assert_eq!(e.draft.sessions[0].cwd, None, "Ctrl chords are not text");
    typed(&mut e, "web");
    assert_eq!(e.draft.sessions[0].cwd.as_deref(), Some("web"));
}

#[test]
fn pasted_text_keeps_its_first_line_and_only_goes_to_text_fields() {
    let (_d, mut e) = editor();
    e.insert_text("-copy\r\nsecond line");
    assert_eq!(e.draft.name, "shop-api-copy");
    focus(&mut e, EditorField::Colour);
    e.insert_text("ignored");
    assert_eq!(e.draft.name, "shop-api-copy");
}

// ----- selects ------------------------------------------------------------------------------

fn default_shell(e: &Editor) -> Option<&str> {
    e.draft.default_shell.as_deref()
}

#[test]
fn the_default_shell_select_cycles_through_the_choices_and_other() {
    let (_d, mut e) = editor();
    e.set_distros(Distros::new(vec!["Ubuntu".into(), "Debian".into()], None));
    focus(&mut e, EditorField::DefaultShell);
    let mut seen = vec![default_shell(&e).map(str::to_owned)];
    for _ in 0..8 {
        press(&mut e, Key::Right);
        seen.push(default_shell(&e).map(str::to_owned));
    }
    let s = |v: &str| Some(v.to_owned());
    assert_eq!(
        seen,
        [
            s("wsl"),
            s("wsl:Ubuntu"),
            s("wsl:Debian"),
            s("pwsh"),
            s("powershell"),
            s("cmd"),
            s(""),
            None,
            s("wsl")
        ]
    );
    press(&mut e, Key::Left);
    assert_eq!(default_shell(&e), None, "Left goes back to Default");
    press(&mut e, Key::Left);
    assert_eq!(default_shell(&e), Some(""), "and before Default is Other");
}

#[test]
fn a_shell_outside_the_list_shows_as_other_and_comes_back() {
    let (_d, mut e) = editor_for(&FILE.replace("\"wsl\"", "\"nu\""));
    let v = e.view(&[]);
    assert_eq!(v.project.shell.label, "Other…");
    assert_eq!(v.project.shell.other.as_deref(), Some("nu"));
    focus(&mut e, EditorField::DefaultShell);
    press(&mut e, Key::Right);
    assert_eq!(default_shell(&e), None);
    press(&mut e, Key::Left);
    assert_eq!(
        default_shell(&e),
        Some("nu"),
        "the text of Other is remembered"
    );
}

#[test]
fn an_empty_other_shell_is_an_error_on_the_field_and_blocks_saving() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::DefaultShell);
    // From `wsl`: Default, then Other… (the select wraps).
    press(&mut e, Key::Left);
    press(&mut e, Key::Left);
    assert_eq!(default_shell(&e), Some(""));
    let v = e.view(&[]);
    assert!(v.project.shell.error);
    assert_eq!(v.status.kind, StatusKind::Error);
    assert_eq!(v.status.text, "Fix the field in red to save.");
    let problem = v.problem.expect("the message goes under the field");
    assert_eq!(problem.field, EditorField::DefaultShellOther);
    assert_eq!(problem.text, "Pick a shell or type a program.");
    assert!(matches!(e.key(&Key::Char("s".into()), CTRL), Effect::None));
    assert!(e.doc.is_some(), "a refused save keeps the document");
}

#[test]
fn typing_the_name_of_a_listed_shell_in_other_turns_it_into_that_choice() {
    let (_d, mut e) = editor_for(&FILE.replace("\"wsl\"", "\"nu\""));
    focus(&mut e, EditorField::DefaultShellOther);
    for _ in 0..2 {
        press(&mut e, Key::Backspace);
    }
    typed(&mut e, "cmd");
    assert_eq!(default_shell(&e), Some("cmd"));
    assert_eq!(e.focus, EditorField::DefaultShell, "the text field is gone");
}

#[test]
fn a_session_shell_select_starts_at_default() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::SessionShell);
    press(&mut e, Key::Right);
    assert_eq!(e.draft.sessions[0].shell.as_deref(), Some("wsl"));
    press(&mut e, Key::Left);
    assert_eq!(e.draft.sessions[0].shell, None);
    assert_eq!(e.view(&[]).detail.unwrap().shell.label, "Default");
}

#[test]
fn colour_cycles_through_auto_and_the_five_colours_and_a_click_sets_it() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::Colour);
    assert_eq!(e.draft.color, Some(ProjectColor::Lilac));
    press(&mut e, Key::Right);
    assert_eq!(e.draft.color, Some(ProjectColor::Violet));
    press(&mut e, Key::Left);
    press(&mut e, Key::Left);
    press(&mut e, Key::Left);
    assert_eq!(e.draft.color, None);
    press(&mut e, Key::Left);
    assert_eq!(e.draft.color, Some(ProjectColor::Lime));
    e.click(&EditorHit::Colour(None));
    assert_eq!(e.draft.color, None);
    assert_eq!(e.focus, EditorField::Colour);
}

#[test]
fn runs_switches_between_shell_agent_and_command() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::SessionRuns);
    assert_eq!(e.draft.sessions[0].run, Run::Agent("claude".into()));
    press(&mut e, Key::Right);
    assert_eq!(e.draft.sessions[0].run, Run::Command(Vec::new()));
    let v = e.view(&[]);
    assert!(
        v.detail.as_ref().unwrap().command_error,
        "an empty command is flagged"
    );
    assert!(v.sessions[0].error);
    focus(&mut e, EditorField::SessionCommand);
    typed(&mut e, "cargo run \"two words\"");
    assert_eq!(
        e.draft.sessions[0].run,
        Run::Command(vec!["cargo".into(), "run".into(), "two words".into()])
    );
    assert_eq!(e.status().kind, StatusKind::Unsaved);
    focus(&mut e, EditorField::SessionRuns);
    press(&mut e, Key::Right);
    assert_eq!(e.draft.sessions[0].run, Run::Shell);
    press(&mut e, Key::Right);
    assert_eq!(e.draft.sessions[0].run, Run::Agent("claude".into()));
}

#[test]
fn the_agent_select_offers_claude_codex_and_other() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::SessionAgent);
    press(&mut e, Key::Right);
    assert_eq!(e.draft.sessions[0].run, Run::Agent("codex".into()));
    press(&mut e, Key::Right);
    assert_eq!(e.draft.sessions[0].run, Run::Agent(String::new()));
    assert!(e.order().contains(&EditorField::SessionAgentOther));
    assert!(e.view(&[]).sessions[0].error, "an empty agent is an error");
    focus(&mut e, EditorField::SessionAgentOther);
    typed(&mut e, "aider");
    assert_eq!(e.draft.sessions[0].run, Run::Agent("aider".into()));
    let v = e.view(&[]).detail.unwrap().agent.unwrap();
    assert_eq!(
        (v.label.as_str(), v.other.as_deref()),
        ("Other…", Some("aider"))
    );
    focus(&mut e, EditorField::SessionAgent);
    press(&mut e, Key::Right);
    assert_eq!(e.draft.sessions[0].run, Run::Agent("claude".into()));
    press(&mut e, Key::Left);
    assert_eq!(e.draft.sessions[0].run, Run::Agent("aider".into()));
}

#[test]
fn a_click_on_a_select_opens_its_list_on_the_value_and_an_option_sets_it() {
    let (_d, mut e) = editor();
    e.set_distros(Distros::new(vec!["Ubuntu-24.04".into()], None));
    e.click(&EditorHit::Header);
    e.click(&EditorHit::Field(EditorField::DefaultShell));
    assert_eq!(default_shell(&e), Some("wsl"), "opening changes nothing");
    let d = e.view(&[]).dropdown.unwrap();
    assert_eq!(
        d.options,
        [
            "Default",
            "WSL (default: Ubuntu-24.04)",
            "wsl:Ubuntu-24.04",
            "PowerShell 7 (pwsh)",
            "PowerShell",
            "Command Prompt",
            "Other…"
        ]
    );
    assert_eq!((d.current, d.highlighted), (1, 1));
    e.click(&EditorHit::Option(2));
    assert_eq!(default_shell(&e), Some("wsl:Ubuntu-24.04"));
    assert!(e.view(&[]).dropdown.is_none(), "choosing closes the list");
    assert_eq!(e.focus, EditorField::DefaultShell);
}

#[test]
fn a_second_click_on_the_select_closes_its_list() {
    let (_d, mut e) = editor();
    e.click(&EditorHit::Header);
    e.click(&EditorHit::Field(EditorField::DefaultShell));
    assert!(e.dropdown_open());
    e.click(&EditorHit::Field(EditorField::DefaultShell));
    assert!(!e.dropdown_open());
    assert_eq!(default_shell(&e), Some("wsl"));
}

#[test]
fn the_keyboard_opens_walks_and_chooses_in_the_list() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::DefaultShell);
    press(&mut e, Key::Enter);
    assert!(e.dropdown_open());
    press(&mut e, Key::Down);
    press(&mut e, Key::Down);
    assert_eq!(default_shell(&e), Some("wsl"), "moving does not choose");
    press(&mut e, Key::Enter);
    assert_eq!(default_shell(&e), Some("powershell"));
    press(&mut e, Key::Char(" ".into()));
    press(&mut e, Key::Up);
    press(&mut e, Key::Escape);
    assert!(!e.dropdown_open());
    assert_eq!(default_shell(&e), Some("powershell"), "Esc keeps the value");
    press(&mut e, Key::Down);
    press(&mut e, Key::Tab);
    assert!(!e.dropdown_open(), "Tab closes the list");
    assert_eq!(
        e.focus,
        EditorField::DefaultShell,
        "and stays on the select"
    );
}

#[test]
fn an_open_list_takes_the_keys_the_form_would_use() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::DefaultShell);
    press(&mut e, Key::Enter);
    press(&mut e, Key::Right);
    assert_eq!(
        default_shell(&e),
        Some("wsl"),
        "Right does not cycle under the list"
    );
    assert!(matches!(e.key(&Key::Char("s".into()), CTRL), Effect::None));
    assert!(e.dropdown_open());
}

#[test]
fn choosing_other_in_the_list_brings_back_its_text() {
    let (_d, mut e) = editor_for(&FILE.replace("\"wsl\"", "\"nu\""));
    focus(&mut e, EditorField::DefaultShell);
    press(&mut e, Key::Enter);
    press(&mut e, Key::Home);
    press(&mut e, Key::Enter);
    assert_eq!(default_shell(&e), None);
    press(&mut e, Key::Enter);
    press(&mut e, Key::End);
    press(&mut e, Key::Enter);
    assert_eq!(default_shell(&e), Some("nu"));
}

#[test]
fn the_session_lists_offer_parent_shell_runs_and_agent() {
    let (_d, mut e) = editor();
    select_session(&mut e, 1);
    e.click(&EditorHit::Field(EditorField::SessionParent));
    let d = e.view(&[]).dropdown.unwrap();
    assert_eq!(d.options, ["— (root)", "agent", "pwsh"]);
    e.click(&EditorHit::Option(1));
    assert_eq!(e.draft.sessions[1].parent.as_deref(), Some("agent"));

    e.click(&EditorHit::Field(EditorField::SessionShell));
    let d = e.view(&[]).dropdown.unwrap();
    assert_eq!(d.options[0], "Inherit from agent");
    assert_eq!(d.current, 0);

    e.click(&EditorHit::Field(EditorField::SessionRuns));
    let d = e.view(&[]).dropdown.unwrap();
    assert_eq!(d.options, ["Shell", "Agent", "Command"]);
    assert_eq!(d.current, 2);
    e.click(&EditorHit::Option(2));
    assert!(
        matches!(&e.draft.sessions[1].run, Run::Command(c) if c.len() == 4),
        "choosing the current option keeps the command"
    );
    e.click(&EditorHit::Field(EditorField::SessionRuns));
    e.click(&EditorHit::Option(1));
    assert_eq!(e.draft.sessions[1].run, Run::Agent("claude".into()));

    e.click(&EditorHit::Field(EditorField::SessionAgent));
    let d = e.view(&[]).dropdown.unwrap();
    assert_eq!(d.options, ["claude", "codex", "Other…"]);
    e.click(&EditorHit::Option(1));
    assert_eq!(e.draft.sessions[1].run, Run::Agent("codex".into()));
}

#[test]
fn the_list_closes_when_the_form_changes_under_it() {
    let (_d, mut e) = editor();
    e.click(&EditorHit::Header);
    e.click(&EditorHit::Field(EditorField::DefaultShell));
    e.set_distros(Distros::new(vec!["Debian".into()], None));
    assert!(!e.dropdown_open(), "new distros make its options stale");
    e.click(&EditorHit::Field(EditorField::DefaultShell));
    e.click(&EditorHit::Session(0));
    assert!(!e.dropdown_open());
    e.click(&EditorHit::Option(0));
    assert_eq!(
        default_shell(&e),
        Some("wsl"),
        "an option of a closed list does nothing"
    );
}

#[test]
fn the_colour_still_steps_on_click_without_a_list() {
    let (_d, mut e) = editor();
    e.click(&EditorHit::Header);
    e.click(&EditorHit::Field(EditorField::Colour));
    assert!(!e.dropdown_open());
    assert_eq!(e.draft.color, Some(ProjectColor::Violet));
}

// ----- sessions -----------------------------------------------------------------------------

fn origins(e: &Editor) -> Vec<Option<usize>> {
    e.draft.sessions.iter().map(|s| s.origin).collect()
}

#[test]
fn adding_moving_and_removing_sessions_keeps_the_origin_of_the_others() {
    let (_d, mut e) = editor();
    e.click(&EditorHit::Field(EditorField::AddSession));
    assert_eq!(names(&e), ["agent", "tests", "pwsh", "session"]);
    assert_eq!(e.selected, 3);
    assert_eq!(
        e.focus,
        EditorField::SessionName,
        "the new name is ready to type"
    );
    e.click(&EditorHit::Field(EditorField::AddSession));
    assert_eq!(e.draft.sessions[4].name, "session-2");

    e.click(&EditorHit::Field(EditorField::RemoveSession));
    assert_eq!(e.selected, 3, "the selection stays at the same place");
    e.click(&EditorHit::Field(EditorField::MoveUp));
    assert_eq!(names(&e), ["agent", "tests", "session", "pwsh"]);
    assert_eq!(origins(&e), [Some(0), Some(1), None, Some(2)]);
    assert_eq!(e.selected, 2);

    select_session(&mut e, 0);
    e.click(&EditorHit::Field(EditorField::MoveUp));
    assert_eq!(names(&e)[0], "agent", "the first cannot go up");
    e.click(&EditorHit::Field(EditorField::MoveDown));
    assert_eq!(names(&e), ["tests", "agent", "session", "pwsh"]);
    assert_eq!(e.selected, 1);

    select_session(&mut e, 2);
    e.click(&EditorHit::Field(EditorField::RemoveSession));
    assert_eq!(names(&e), ["tests", "agent", "pwsh"]);
    assert_eq!(origins(&e), [Some(1), Some(0), Some(2)]);
}

#[test]
fn the_list_chooses_with_the_arrows_and_the_mouse() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::SessionList);
    press(&mut e, Key::Down);
    assert_eq!(e.selected, 0, "the first Down leaves the workspace row");
    press(&mut e, Key::Down);
    assert_eq!(e.selected, 1);
    press(&mut e, Key::End);
    assert_eq!(e.selected, 2);
    press(&mut e, Key::Down);
    assert_eq!(e.selected, 2, "no wrap");
    press(&mut e, Key::Home);
    assert!(e.view(&[]).header, "Home goes to the workspace row");
    e.click(&EditorHit::Session(1));
    assert_eq!((e.selected, e.focus), (1, EditorField::SessionList));
    assert_eq!(e.view(&[]).detail.unwrap().name, "tests");
}

#[test]
fn removing_the_last_session_leaves_an_empty_list_that_still_checks() {
    let (_d, mut e) = editor_for("[workspace]\nname = \"w\"\n\n[[session]]\nname = \"a\"\n");
    e.click(&EditorHit::Field(EditorField::RemoveSession));
    let v = e.view(&[]);
    assert!(v.sessions.is_empty() && v.detail.is_none() && v.selected.is_none());
    assert_eq!(v.status.kind, StatusKind::Unsaved);
    assert!(!e.order().contains(&EditorField::SessionName));
}

// ----- command lines ------------------------------------------------------------------------

#[test]
fn command_lines_split_on_spaces_and_honour_double_quotes() {
    let s = |l: &str| split_command(l);
    assert_eq!(s("cargo watch -x test"), ["cargo", "watch", "-x", "test"]);
    assert_eq!(s("  a   b "), ["a", "b"]);
    assert_eq!(s(r#"echo "two words" x"#), ["echo", "two words", "x"]);
    assert_eq!(s(r#"say "" end"#), ["say", "", "end"]);
    assert_eq!(s(r#"a"b c"d"#), ["ab cd"]);
    assert_eq!(s(r#"x "unclosed arg"#), ["x", "unclosed arg"]);
    assert_eq!(s(r"C:\tools\run.exe /f"), [r"C:\tools\run.exe", "/f"]);
    assert!(s("   ").is_empty());
}

#[test]
fn command_lines_round_trip_through_quoting() {
    let args: Vec<String> = [
        "cargo",
        "two words",
        "",
        "say \"hi\"",
        r"C:\Program Files\x\",
        r"back\slash",
        "tab\there",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let line = join_command(&args);
    assert_eq!(split_command(&line), args, "{line}");
    assert_eq!(join_command(&["a".into(), "b c".into()]), "a \"b c\"");
}

#[test]
fn the_command_text_is_kept_as_typed_while_the_draft_follows() {
    let (_d, mut e) = editor();
    select_session(&mut e, 1);
    focus(&mut e, EditorField::SessionCommand);
    assert_eq!(
        e.view(&[]).detail.unwrap().command.unwrap(),
        "cargo watch -x test"
    );
    typed(&mut e, " \"a b");
    assert_eq!(
        e.view(&[]).detail.unwrap().command.unwrap(),
        "cargo watch -x test \"a b"
    );
    assert_eq!(
        e.draft.sessions[1].run,
        Run::Command(
            ["cargo", "watch", "-x", "test", "a b"]
                .map(str::to_owned)
                .to_vec()
        )
    );
}

// ----- environment --------------------------------------------------------------------------

#[test]
fn environment_rows_are_added_edited_and_removed() {
    let (_d, mut e) = editor();
    select_session(&mut e, 1);
    assert_eq!(e.draft.sessions[1].env.len(), 2);
    e.click(&EditorHit::Field(EditorField::AddVariable));
    assert_eq!(e.focus, EditorField::EnvKey(2));
    let problem = e
        .view(&[])
        .problem
        .expect("an unnamed variable is a problem");
    assert_eq!(problem.field, EditorField::EnvKey(2));
    assert_eq!(problem.text, "A variable has no name.");
    typed(&mut e, "B");
    press(&mut e, Key::Tab);
    assert_eq!(e.focus, EditorField::EnvValue(2));
    typed(&mut e, "two");
    assert_eq!(e.draft.sessions[1].env[2], ("B".into(), "two".into()));
    assert_eq!(e.status().kind, StatusKind::Unsaved);

    e.click(&EditorHit::Field(EditorField::EnvRemove(0)));
    assert_eq!(
        e.draft.sessions[1].env,
        [("A".into(), "1".into()), ("B".into(), "two".into())]
    );
    assert_eq!(e.focus, EditorField::AddVariable);
}

#[test]
fn a_variable_set_twice_is_an_error() {
    let (_d, mut e) = editor();
    select_session(&mut e, 1);
    e.click(&EditorHit::Field(EditorField::AddVariable));
    typed(&mut e, "A");
    let status = e.status();
    assert_eq!(status.kind, StatusKind::Error);
    let v = e.view(&[]);
    let problem = v.problem.expect("a repeated variable is a problem");
    assert_eq!(problem.field, EditorField::EnvKey(2));
    assert_eq!(problem.text, "\"A\" is set twice.");
    assert!(v.sessions[1].error);
}

// ----- dirty check --------------------------------------------------------------------------

#[test]
fn a_form_is_clean_until_something_changes() {
    let (_d, mut e) = editor();
    assert!(!e.is_dirty());
    typed(&mut e, "x");
    assert!(e.is_dirty());
}

#[test]
fn escape_does_nothing_in_the_form() {
    let (_d, mut e) = editor();
    typed(&mut e, "x");
    assert!(matches!(e.key(&Key::Escape, NONE), Effect::None));
    assert_eq!(e.draft.name, "shop-apix");
}

#[test]
fn undoing_every_change_makes_the_sheet_clean_again() {
    let (_d, mut e) = editor();
    typed(&mut e, "x");
    press(&mut e, Key::Backspace);
    assert!(!e.is_dirty());
}

// ----- checking -----------------------------------------------------------------------------

#[test]
fn an_invalid_project_name_marks_the_name_field() {
    let (_d, mut e) = editor();
    typed(&mut e, " Bad");
    let v = e.view(&[]);
    assert!(v.project.name_error);
    assert_eq!(v.status.kind, StatusKind::Error);
    assert_eq!(v.status.text, "Fix the field in red to save.");
    let problem = v.problem.expect("the message goes under the name");
    assert_eq!(problem.field, EditorField::Name);
    assert_eq!(
        problem.text,
        "Lowercase letters, digits and . _ - only. Try \"shop-api-bad\"."
    );
    assert!(v.sessions.iter().all(|s| !s.error));
}

#[test]
fn a_name_help_says_what_is_wrong_and_offers_a_valid_name() {
    assert_eq!(name_help(""), "Type a name.");
    assert_eq!(
        name_help("Menel"),
        "Lowercase letters, digits and . _ - only. Try \"menel\"."
    );
    assert_eq!(
        name_help("-api"),
        "Start with a letter or a digit. Try \"api\"."
    );
    let long = "a".repeat(33);
    assert_eq!(
        name_help(&long),
        format!("Use 32 characters at most. Try \"{}\".", "a".repeat(32))
    );
    assert_eq!(name_help("¿?"), "Lowercase letters, digits and . _ - only.");
}

#[test]
fn an_error_on_another_form_names_where_it_is() {
    let (_d, mut e) = editor();
    select_session(&mut e, 1);
    focus(&mut e, EditorField::SessionName);
    for _ in 0..5 {
        press(&mut e, Key::Backspace);
    }
    typed(&mut e, "agent");
    e.click(&EditorHit::Header);
    let v = e.view(&[]);
    assert_eq!(v.problem, None, "the field is not on the workspace form");
    assert_eq!(v.status.kind, StatusKind::Error);
    assert_eq!(
        v.status.text,
        "Session \"agent\" needs a fix before saving."
    );
}

#[test]
fn the_toml_is_stale_while_the_draft_does_not_render() {
    let (_d, mut e) = editor();
    assert!(!e.view(&[]).toml_stale);
    typed(&mut e, " Bad");
    let v = e.view(&[]);
    assert!(v.toml_stale);
    assert!(
        v.toml.contains("name = \"shop-api\""),
        "the last valid text stays"
    );
    press(&mut e, Key::Backspace);
    press(&mut e, Key::Backspace);
    press(&mut e, Key::Backspace);
    press(&mut e, Key::Backspace);
    assert!(!e.view(&[]).toml_stale);
}

#[test]
fn a_duplicate_session_name_marks_every_session_that_has_it() {
    let (_d, mut e) = editor();
    select_session(&mut e, 1);
    focus(&mut e, EditorField::SessionName);
    for _ in 0..5 {
        press(&mut e, Key::Backspace);
    }
    typed(&mut e, "agent");
    let v = e.view(&[]);
    assert_eq!(
        v.sessions.iter().map(|s| s.error).collect::<Vec<_>>(),
        [true, true, false]
    );
    assert!(v.detail.unwrap().name_error);
    let problem = v.problem.expect("shown under the selected session's name");
    assert_eq!(problem.field, EditorField::SessionName);
    assert_eq!(problem.text, "Another session already has this name.");
    assert!(!v.project.name_error);
}

#[test]
fn an_invalid_session_name_marks_that_session() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::SessionName);
    typed(&mut e, " X");
    let v = e.view(&[]);
    assert!(v.sessions[0].error && !v.sessions[1].error);
    assert!(v.detail.unwrap().name_error);
}

#[test]
fn m5_keys_are_warnings_and_kept_keys_are_listed() {
    let (_d, e) = editor_for(WITH_M5);
    let v = e.view(&[]);
    assert_eq!(v.status.kind, StatusKind::Warning);
    assert!(
        v.status.text.contains("not supported until M5"),
        "{}",
        v.status.text
    );
    assert_eq!(
        v.kept,
        "Kept, not editable here: attention, worktree, budget"
    );
    let (_d, e) = editor();
    assert_eq!(e.view(&[]).kept, "");
    assert_eq!(e.view(&[]).status.text, "Saved");
}

// ----- saving -------------------------------------------------------------------------------

#[test]
fn saving_writes_the_file_keeping_comments_and_makes_the_draft_the_saved_one() {
    let (d, mut e) = editor();
    typed(&mut e, "-v2");
    assert_eq!(e.status().text, "Not saved");
    let outcome = save_now(&mut e);
    let SaveOutcome::Written { path, start, adopt } = outcome else {
        panic!("expected a write, got {outcome:?}");
    };
    assert_eq!((path, start), (d.0.join("menel.toml"), false));
    assert!(adopt.items.is_empty(), "nothing came from open sessions");
    let text = std::fs::read_to_string(d.0.join("menel.toml")).unwrap();
    assert!(text.contains("name = \"shop-api-v2\"   # sessions appear as shop-api/<name>"));
    assert!(text.contains("# The agent"));
    assert!(!e.is_dirty());
    assert_eq!(e.status().text, "Saved");
    assert_eq!(origins(&e), [Some(0), Some(1), Some(2)]);
}

#[test]
fn the_origins_follow_the_file_after_a_reorder_is_saved() {
    let (d, mut e) = editor();
    select_session(&mut e, 2);
    e.click(&EditorHit::Field(EditorField::MoveUp));
    assert_eq!(origins(&e), [Some(0), Some(2), Some(1)]);
    save_now(&mut e);
    assert_eq!(origins(&e), [Some(0), Some(1), Some(2)]);
    let text = std::fs::read_to_string(d.0.join("menel.toml")).unwrap();
    assert!(text.find("name  = \"pwsh\"").unwrap() < text.find("name    = \"tests\"").unwrap());
    focus(&mut e, EditorField::SessionName);
    typed(&mut e, "2");
    let again = save_now(&mut e);
    assert!(
        matches!(again, SaveOutcome::Written { .. }),
        "a second save does not conflict"
    );
}

#[test]
fn a_sheet_that_is_saving_takes_no_input_and_ignores_a_second_save() {
    let (_d, mut e) = editor();
    typed(&mut e, "x");
    let first = e.key(&Key::Char("s".into()), CTRL);
    assert!(matches!(first, Effect::Save(_)));
    let v = e.view(&[]);
    assert!(v.saving);
    assert_eq!(v.status.text, "Saving…");
    assert!(matches!(e.key(&Key::Char("s".into()), CTRL), Effect::None));
    assert!(matches!(e.click(&EditorHit::Save), Effect::None));
    typed(&mut e, "y");
    press(&mut e, Key::Escape);
    assert_eq!(e.draft.name, "shop-apix");
}

#[test]
fn a_changed_file_is_a_conflict_that_reload_or_overwrite_resolves() {
    let (d, mut e) = editor();
    typed(&mut e, "-mine");
    let path = d.0.join("menel.toml");
    std::fs::write(&path, FILE.replace("lilac", "lime")).unwrap();

    let outcome = save_now(&mut e);
    assert_eq!(outcome, SaveOutcome::Conflict);
    let v = e.view(&[]);
    assert!(v.conflict);
    assert_eq!(v.status.text, "menel.toml changed on disk.");
    assert_eq!(
        e.focus,
        EditorField::Reload,
        "the keyboard lands on the choice"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        FILE.replace("lilac", "lime"),
        "nothing was written"
    );

    let Effect::Reload(job) = e.click(&EditorHit::Field(EditorField::Reload)) else {
        panic!("expected a reload");
    };
    let done = run_reload(job);
    e.finish_reload(done.doc, done.result);
    assert_eq!(e.draft.name, "shop-api", "the draft is the file's");
    assert_eq!(e.draft.color, Some(ProjectColor::Lime));
    assert!(!e.view(&[]).conflict && !e.is_dirty());

    typed(&mut e, "-mine");
    std::fs::write(&path, FILE.replace("lilac", "orchid")).unwrap();
    assert_eq!(save_now(&mut e), SaveOutcome::Conflict);
    let Effect::Save(job) = e.click(&EditorHit::Field(EditorField::Overwrite)) else {
        panic!("expected a save");
    };
    assert!(job.overwrite && !job.start);
    let done = run_save(&|_| {}, job);
    let outcome = e.finish_save(done.doc, done.result, done.start);
    assert!(matches!(outcome, SaveOutcome::Written { .. }));
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("shop-api-mine")
    );
    assert!(!e.view(&[]).conflict);
}

#[test]
fn overwrite_after_save_and_start_starts_too() {
    let (d, mut e) = editor();
    typed(&mut e, "x");
    std::fs::write(d.0.join("menel.toml"), FILE.replace("lilac", "lime")).unwrap();
    let Effect::Save(job) = e.key(&Key::Enter, CTRL) else {
        panic!("expected a save");
    };
    assert!(job.start);
    let done = run_save(&|_| {}, job);
    assert_eq!(
        e.finish_save(done.doc, done.result, done.start),
        SaveOutcome::Conflict
    );
    let Effect::Save(job) = e.click(&EditorHit::Field(EditorField::Overwrite)) else {
        panic!("expected a save");
    };
    assert!(job.overwrite && job.start);
}

#[test]
fn a_save_that_fails_shows_the_error_and_keeps_the_draft() {
    let (d, mut e) = editor();
    typed(&mut e, "x");
    let Effect::Save(mut job) = e.key(&Key::Char("s".into()), CTRL) else {
        panic!("expected a save");
    };
    // A file where the folder was: saving cannot recreate the folder.
    std::fs::remove_dir_all(&d.0).unwrap();
    std::fs::write(&d.0, "").unwrap();
    job.overwrite = true;
    let done = run_save(&|_| {}, job);
    let _ = std::fs::remove_file(&d.0);
    assert!(done.result.is_err());
    assert_eq!(
        e.finish_save(done.doc, done.result, false),
        SaveOutcome::Failed
    );
    let v = e.view(&[]);
    assert_eq!(v.status.kind, StatusKind::Error);
    assert!(e.is_dirty() && e.doc.is_some());
    typed(&mut e, "y");
    assert_ne!(
        e.status().kind,
        StatusKind::Error,
        "editing clears the old error"
    );
}

#[test]
fn save_and_start_reads_the_file_back_and_spawns_only_the_missing_sessions() {
    let (_d, mut e) = editor();
    typed(&mut e, "x");
    let Effect::Save(job) = e.key(&Key::Enter, CTRL) else {
        panic!("expected a save");
    };
    assert!(job.start);
    let done = run_save(&|_| {}, job);
    let (ws, warnings) = done.launch.expect("the workspace is read back").unwrap();
    let outcome = e.finish_save(done.doc, done.result, done.start);
    assert!(matches!(outcome, SaveOutcome::Written { start: true, .. }));

    let existing = [
        info(1, "shop-apix", "agent", SessionState::Running),
        info(2, "shop-apix", "tests", SessionState::Exited(Some(0))),
        info(3, "other", "pwsh", SessionState::Running),
    ];
    let launch = launch_of(&ws, warnings, &existing, "linux", Some("sh"));
    let spawned: Vec<&str> = launch.specs.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        spawned,
        ["tests", "pwsh"],
        "a running session is never spawned again"
    );
    assert!(
        launch
            .specs
            .iter()
            .all(|s| s.group.as_deref() == Some("shop-apix"))
    );

    let all_running = [
        info(1, "shop-apix", "agent", SessionState::Running),
        info(2, "shop-apix", "tests", SessionState::Booting),
        info(3, "shop-apix", "pwsh", SessionState::Running),
    ];
    assert!(
        launch_of(&ws, Vec::new(), &all_running, "linux", None)
            .specs
            .is_empty()
    );
}

#[test]
fn a_new_workspace_is_not_saved_until_it_is_and_closes_without_asking() {
    let dir = tmp();
    let (doc, draft) = Document::create(&dir.0, "", Some("pwsh"));
    let mut e = Editor::loading(dir.0.clone());
    e.opened(doc, draft, false);
    let v = e.view(&[]);
    assert_eq!(v.status.text, "Not saved");
    assert!(v.path.ends_with("menel.toml"));
    assert_eq!(v.project.shell.label, "PowerShell 7 (pwsh)");
    assert_eq!(v.sessions[0].name, "main");
    assert!(!dir.0.join("menel.toml").exists());
    assert!(matches!(save_now(&mut e), SaveOutcome::Written { .. }));
    assert!(dir.0.join("menel.toml").is_file());
    assert_eq!(e.status().text, "Saved");

    let other = tmp();
    let (doc, draft) = Document::create(&other.0, "", None);
    let mut e = Editor::loading(other.0.clone());
    e.opened(doc, draft, false);
}

#[test]
fn a_form_that_is_loading_takes_no_input() {
    let mut e = Editor::loading(PathBuf::from("/w/menel.toml"));
    assert_eq!(e.view(&[]).loading.as_deref(), Some("Loading…"));
    assert!(matches!(e.key(&Key::Char("a".into()), NONE), Effect::None));
    assert!(matches!(e.key(&Key::Char("s".into()), CTRL), Effect::None));
    assert!(matches!(e.click(&EditorHit::Save), Effect::None));
    e.insert_text("x");
    assert_eq!(e.draft.name, "");
    assert!(matches!(e.key(&Key::Escape, NONE), Effect::None));
}

// ----- running sessions ---------------------------------------------------------------------

fn note(e: &Editor, names: &[&str]) -> String {
    e.view(&running(names)).note
}

#[test]
fn running_sessions_are_marked_in_the_list() {
    let (_d, e) = editor();
    let v = e.view(&running(&["agent", "pwsh"]));
    assert_eq!(
        v.sessions.iter().map(|s| s.running).collect::<Vec<_>>(),
        [true, false, true]
    );
    assert_eq!(e.opened_name(), "shop-api");
}

#[test]
fn the_note_counts_the_running_sessions_whose_saved_declaration_changed() {
    let (_d, mut e) = editor();
    assert_eq!(note(&e, &["agent", "tests"]), "");

    select_session(&mut e, 1);
    focus(&mut e, EditorField::SessionFolder);
    typed(&mut e, "x");
    assert_eq!(
        note(&e, &["agent", "tests"]),
        "",
        "an unsaved edit has not reached the file yet"
    );
    save_now(&mut e);
    assert_eq!(
        note(&e, &["agent", "tests"]),
        "1 running session keeps its old settings until restarted."
    );
    assert_eq!(
        note(&e, &["agent"]),
        "",
        "a stopped session has nothing to restart"
    );

    focus(&mut e, EditorField::SessionName);
    typed(&mut e, "2");
    save_now(&mut e);
    assert_eq!(
        note(&e, &["agent", "tests"]),
        "1 running session keeps its old settings until restarted.",
        "a renamed session keeps running under its old name"
    );
}

#[test]
fn project_changes_reach_every_running_session_and_a_default_shell_only_those_that_inherit_it() {
    let (_d, mut e) = editor();
    focus(&mut e, EditorField::DefaultShell);
    press(&mut e, Key::Right);
    save_now(&mut e);
    assert_eq!(
        note(&e, &["agent", "tests", "pwsh"]),
        "2 running sessions keep their old settings until restarted.",
        "pwsh has a shell of its own"
    );
    press(&mut e, Key::Left);
    save_now(&mut e);
    assert_eq!(note(&e, &["agent"]), "");
    e.click(&EditorHit::Colour(Some(ProjectColor::Orchid)));
    save_now(&mut e);
    assert_eq!(
        note(&e, &["agent", "pwsh"]),
        "2 running sessions keep their old settings until restarted."
    );
}

#[test]
fn the_restart_buttons_follow_the_selected_and_the_changed_sessions() {
    let (_d, mut e) = editor();
    select_session(&mut e, 1);
    focus(&mut e, EditorField::SessionFolder);
    typed(&mut e, "x");
    save_now(&mut e);
    let v = e.view(&running(&["agent", "tests"]));
    assert!(
        v.restart_selected,
        "the selected session is running and stale"
    );
    assert_eq!(v.restart_changed, 1);
    let v = e.view(&running(&["agent"]));
    assert!(!v.restart_selected && v.restart_changed == 0);
    select_session(&mut e, 0);
    assert!(!e.view(&running(&["agent", "tests"])).restart_selected);
    assert_eq!(
        e.stale_names(&running(&["agent", "tests"])),
        ["tests".to_owned()]
    );
    assert!(matches!(
        e.click(&EditorHit::RestartSelected),
        Effect::Restart(RestartScope::Selected)
    ));
    assert!(matches!(
        e.click(&EditorHit::RestartChanged),
        Effect::Restart(RestartScope::Changed)
    ));
}

#[test]
fn a_restarted_session_runs_the_saved_declaration_until_it_changes_again() {
    let (_d, mut e) = editor();
    select_session(&mut e, 1);
    focus(&mut e, EditorField::SessionFolder);
    typed(&mut e, "x");
    save_now(&mut e);
    assert_eq!(e.stale_running(&running(&["tests"])), 1);
    e.mark_started(&["tests".to_owned()]);
    assert_eq!(e.stale_running(&running(&["tests"])), 0);
    typed(&mut e, "y");
    save_now(&mut e);
    assert_eq!(e.stale_running(&running(&["tests"])), 1, "changed again");
}

#[test]
fn saving_does_not_clear_the_note_because_running_sessions_still_have_the_old_settings() {
    let (_d, mut e) = editor();
    select_session(&mut e, 1);
    focus(&mut e, EditorField::SessionFolder);
    typed(&mut e, "x");
    save_now(&mut e);
    assert!(!e.is_dirty());
    assert_eq!(
        note(&e, &["tests"]),
        "1 running session keeps its old settings until restarted."
    );
}

// ----- trees --------------------------------------------------------------------------------

const TREE: &str = r#"[workspace]
name = "tree"

[[session]]
name = "root"

[[session]]
name = "kid"
parent = "root"

[[session]]
name = "grandkid"
parent = "kid"

[[session]]
name = "other"
"#;

fn parent_of(e: &Editor, i: usize) -> Option<&str> {
    e.draft.sessions[i].parent.as_deref()
}

#[test]
fn the_parent_choices_leave_out_the_session_and_its_descendants() {
    let (_d, mut e) = editor_for(TREE);
    assert_eq!(
        e.parent_choices(),
        ["other"],
        "root: kid and grandkid are below it"
    );
    select_session(&mut e, 1);
    assert_eq!(e.parent_choices(), ["root", "other"]);
    select_session(&mut e, 3);
    assert_eq!(e.parent_choices(), ["root", "kid", "grandkid"]);
}

#[test]
fn the_parent_select_cycles_through_root_and_the_choices() {
    let (_d, mut e) = editor_for(TREE);
    select_session(&mut e, 3);
    focus(&mut e, EditorField::SessionParent);
    assert_eq!(e.view(&[]).detail.unwrap().parent.label, "— (root)");
    press(&mut e, Key::Right);
    assert_eq!(parent_of(&e, 3), Some("root"));
    press(&mut e, Key::Right);
    press(&mut e, Key::Right);
    press(&mut e, Key::Right);
    assert_eq!(parent_of(&e, 3), None, "wraps back to the root slot");
    press(&mut e, Key::Left);
    assert_eq!(parent_of(&e, 3), Some("grandkid"));
    assert_eq!(e.view(&[]).detail.unwrap().parent.label, "grandkid");
    e.click(&EditorHit::Field(EditorField::SessionParent));
    assert_eq!(
        parent_of(&e, 3),
        Some("grandkid"),
        "a click opens the list and changes nothing"
    );
    let d = e.view(&[]).dropdown.unwrap();
    assert_eq!(d.options, ["— (root)", "root", "kid", "grandkid"]);
    assert_eq!(d.current, 3);
    e.click(&EditorHit::Option(0));
    assert_eq!(parent_of(&e, 3), None);
}

#[test]
fn tab_walks_the_card_from_its_shell_and_folder_to_its_fields() {
    use EditorField::*;
    let (_d, mut e) = editor();
    focus(&mut e, SessionShell);
    for next in [SessionFolder, SessionName, SessionParent, SessionRuns] {
        press(&mut e, Key::Tab);
        assert_eq!(e.focus, next);
    }
}

#[test]
fn a_child_shows_inherit_placeholders_until_it_sets_its_own() {
    let (_d, mut e) = editor_for(TREE);
    select_session(&mut e, 1);
    let d = e.view(&[]).detail.unwrap();
    assert_eq!(d.shell.label, "Inherit from root");
    assert_eq!(d.folder_hint, "Inherit from root");
    focus(&mut e, EditorField::SessionShell);
    press(&mut e, Key::Right);
    let d = e.view(&[]).detail.unwrap();
    assert_eq!(d.shell.label, "WSL (default distro)");
    assert_eq!(d.folder_hint, "Inherit from root");
    select_session(&mut e, 0);
    let d = e.view(&[]).detail.unwrap();
    assert_eq!(
        (d.shell.label.as_str(), d.folder_hint.as_str()),
        ("Default", "root")
    );
}

#[test]
fn the_tree_gives_children_their_depth() {
    let (_d, e) = editor_for(TREE);
    let depths: Vec<u8> = e.view(&[]).sessions.into_iter().map(|s| s.depth).collect();
    assert_eq!(depths, [0, 1, 2, 0]);
    assert_eq!(
        names(&e),
        ["root", "kid", "grandkid", "other"],
        "file order"
    );
}

#[test]
fn renaming_a_session_moves_its_children_with_it() {
    let (_d, mut e) = editor_for(TREE);
    focus(&mut e, EditorField::SessionName);
    typed(&mut e, "x");
    assert_eq!(names(&e)[0], "rootx");
    assert_eq!(parent_of(&e, 1), Some("rootx"));
    assert_eq!(parent_of(&e, 2), Some("kid"));
    assert!(matches!(e.check, Check::Ok(_)), "{:?}", e.check);
}

#[test]
fn removing_a_session_moves_its_children_up() {
    let (_d, mut e) = editor_for(TREE);
    select_session(&mut e, 1);
    focus(&mut e, EditorField::RemoveSession);
    press(&mut e, Key::Enter);
    assert_eq!(names(&e), ["root", "grandkid", "other"]);
    assert_eq!(parent_of(&e, 1), Some("root"));
    select_session(&mut e, 0);
    focus(&mut e, EditorField::RemoveSession);
    press(&mut e, Key::Enter);
    assert_eq!(parent_of(&e, 0), None, "the grandchild became a root");
}

#[test]
fn a_parent_error_marks_the_parent_field() {
    let (_d, mut e) = editor_for(TREE);
    e.draft.sessions[1].parent = Some("ghost".into());
    e.recheck();
    assert!(matches!(e.check, Check::Failed(_)));
    let v = e.view(&[]);
    assert!(v.sessions[1].error);
    select_session(&mut e, 1);
    let d = e.view(&[]).detail.unwrap();
    assert!(d.parent.error && !d.name_error);
    assert_eq!(d.parent.label, "ghost");

    let (_d, mut e) = editor_for(TREE);
    e.draft.sessions[0].parent = Some("grandkid".into());
    e.recheck();
    let Check::Failed(text) = &e.check else {
        panic!("a cycle is an error");
    };
    assert!(text.contains("cycle"), "{text}");
    assert_eq!(
        e.marks
            .sessions
            .iter()
            .map(|m| m.parent)
            .collect::<Vec<_>>(),
        [true, true, true, false]
    );
}

// ----- open sessions ------------------------------------------------------------------------

fn from_open() -> (Tmp, Editor) {
    let dir = tmp();
    let path = dir.0.join("echo.toml");
    let (doc, mut draft) = Document::create_at(&path, "echo", None);
    draft.sessions = vec![
        DraftSession::new("tyt"),
        DraftSession::new("api"),
        DraftSession::new("worker"),
    ];
    draft.sessions[1].parent = Some("tyt".into());
    draft.sessions[2].parent = Some("tyt".into());
    let mut e = Editor::loading(path);
    e.opened(doc, draft, false);
    e.set_sources(vec![
        Some(SessionId(10)),
        Some(SessionId(11)),
        Some(SessionId(12)),
    ]);
    (dir, e)
}

fn sources(e: &Editor) -> Vec<Option<u64>> {
    e.sources.iter().map(|s| s.map(|s| s.0)).collect()
}

#[test]
fn a_draft_from_open_sessions_says_what_is_not_known() {
    let (_d, e) = from_open();
    let s = e.view(&[]).status;
    assert_eq!(
        s.text,
        "Environment variables and agents of open sessions are not known: check them."
    );
    let (_d, e) = editor();
    assert_eq!(e.view(&[]).status.text, "Saved");
}

#[test]
fn the_source_of_a_session_follows_renames_moves_and_removals() {
    let (_d, mut e) = from_open();
    select_session(&mut e, 1);
    focus(&mut e, EditorField::SessionName);
    typed(&mut e, "2");
    assert_eq!(sources(&e), [Some(10), Some(11), Some(12)]);
    focus(&mut e, EditorField::MoveUp);
    press(&mut e, Key::Enter);
    assert_eq!(names(&e), ["api2", "tyt", "worker"]);
    assert_eq!(sources(&e), [Some(11), Some(10), Some(12)]);
    focus(&mut e, EditorField::AddSession);
    press(&mut e, Key::Enter);
    assert_eq!(sources(&e), [Some(11), Some(10), Some(12), None]);
    select_session(&mut e, 1);
    focus(&mut e, EditorField::RemoveSession);
    press(&mut e, Key::Enter);
    assert_eq!(names(&e), ["api2", "worker", "session"]);
    assert_eq!(sources(&e), [Some(11), Some(12), None]);
}

#[test]
fn an_open_session_is_appended_with_a_unique_name_and_selected() {
    let (_d, mut e) = editor();
    let mut s = DraftSession::new("tests");
    s.cwd = Some("/work/api".into());
    e.add_open_session(s, SessionId(7));
    assert_eq!(names(&e), ["agent", "tests", "pwsh", "tests-2"]);
    assert_eq!(e.selected, 3);
    assert_eq!(sources(&e), [None, None, None, Some(7)]);
    assert_eq!(e.draft.sessions[3].cwd.as_deref(), Some("/work/api"));
    assert!(e.is_dirty());
    assert!(e.view(&[]).status.text.starts_with("Environment variables"));
}

#[test]
fn the_adoption_lists_parents_before_children_with_the_draft_names() {
    let (_d, mut e) = from_open();
    // Children first in the file: the batch still starts with their parent.
    e.draft.sessions.reverse();
    e.sources.reverse();
    let a = adoption_of(&e.draft, &e.sources);
    assert_eq!(a.group, "echo");
    let order: Vec<(&str, u64, Option<u64>)> = a
        .items
        .iter()
        .map(|i| (i.name.as_str(), i.session.0, i.parent.map(|p| p.0)))
        .collect();
    assert_eq!(
        order,
        [
            ("tyt", 10, None),
            ("worker", 12, Some(10)),
            ("api", 11, Some(10))
        ]
    );
}

#[test]
fn only_sessions_with_a_source_are_adopted_and_a_new_parent_is_not_one() {
    let (_d, mut e) = from_open();
    e.draft.sessions.push(DraftSession::new("fresh"));
    e.sources.push(None);
    e.draft.sessions[1].parent = Some("fresh".into());
    let a = adoption_of(&e.draft, &e.sources);
    let names: Vec<&str> = a.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["tyt", "api", "worker"]);
    assert_eq!(a.items[1].parent, None, "`fresh` is not an open session");
}

#[test]
fn saving_reports_the_adoption_once_and_forgets_the_sources() {
    let (d, mut e) = from_open();
    let outcome = save_now(&mut e);
    let SaveOutcome::Written { adopt, .. } = outcome else {
        panic!("expected a write, got {outcome:?}");
    };
    assert_eq!(adopt.items.len(), 3);
    assert!(d.0.join("echo.toml").is_file());
    assert_eq!(sources(&e), [None, None, None]);
    assert_eq!(e.view(&[]).status.text, "Saved");
    let SaveOutcome::Written { adopt, .. } = save_now(&mut e) else {
        panic!("expected a write");
    };
    assert!(adopt.items.is_empty(), "the second save adopts nothing");
}

// ----- editing the tree ---------------------------------------------------------------------

const ALT: Mods = Mods {
    ctrl: false,
    alt: true,
    shift: false,
};

fn shape(e: &Editor) -> Vec<(String, Option<String>)> {
    e.draft
        .sessions
        .iter()
        .map(|s| (s.name.clone(), s.parent.clone()))
        .collect()
}

fn row(name: &str, parent: Option<&str>) -> (String, Option<String>) {
    (name.to_owned(), parent.map(str::to_owned))
}

#[test]
fn a_drop_into_a_session_makes_it_the_parent_and_goes_after_its_subtree() {
    let (_d, mut e) = editor_for(TREE);
    assert!(e.move_to(3, 0, Place::Into));
    assert_eq!(
        shape(&e),
        [
            row("root", None),
            row("kid", Some("root")),
            row("grandkid", Some("kid")),
            row("other", Some("root")),
        ]
    );
    assert_eq!(
        e.selected_session(),
        Some("other"),
        "the moved row is selected"
    );

    let (_d, mut e) = editor_for(TREE);
    assert!(e.move_to(3, 1, Place::Into));
    assert_eq!(parent_of(&e, 3), Some("kid"));
    assert_eq!(e.depth(3), 2);
}

#[test]
fn a_drop_before_or_after_goes_next_to_the_row_at_its_level() {
    let (_d, mut e) = editor_for(TREE);
    assert!(e.move_to(3, 1, Place::Before));
    assert_eq!(
        shape(&e),
        [
            row("root", None),
            row("other", Some("root")),
            row("kid", Some("root")),
            row("grandkid", Some("kid")),
        ]
    );

    let (_d, mut e) = editor_for(TREE);
    assert!(e.move_to(1, 3, Place::After));
    assert_eq!(
        shape(&e),
        [
            row("root", None),
            row("other", None),
            row("kid", None),
            row("grandkid", Some("kid")),
        ],
        "the subtree travels with the session"
    );
    assert!(
        e.view(&[])
            .sessions
            .iter()
            .map(|s| s.depth)
            .eq([0, 0, 0, 1])
    );
}

#[test]
fn a_drop_that_would_make_a_cycle_is_refused() {
    let (_d, mut e) = editor_for(TREE);
    let before = shape(&e);
    for (from, onto) in [(0, 0), (0, 1), (0, 2), (1, 2), (1, 1)] {
        assert!(!e.can_drop(from, onto), "{from} on {onto}");
        for place in [Place::Into, Place::Before, Place::After] {
            assert!(!e.move_to(from, onto, place));
        }
    }
    assert!(!e.can_drop(0, 9) && !e.can_drop(9, 0));
    assert_eq!(shape(&e), before);
    assert!(e.can_drop(2, 0), "a descendant may go up to an ancestor");
}

#[test]
fn moving_keeps_the_sources_the_toml_and_the_parent_select_in_step() {
    let (_d, mut e) = from_open();
    assert!(e.move_to(2, 0, Place::Before));
    assert_eq!(names(&e), ["worker", "tyt", "api"]);
    assert_eq!(parent_of(&e, 0), None, "worker takes the level of tyt");
    assert_eq!(sources(&e), [Some(12), Some(10), Some(11)]);
    assert!(
        e.toml().0.find("name = \"worker\"") < e.toml().0.find("name = \"tyt\""),
        "the file follows the new order"
    );
    select_session(&mut e, 2);
    assert_eq!(e.view(&[]).detail.unwrap().parent.label, "tyt");
    assert_eq!(e.parent_choices(), ["worker", "tyt"]);
    assert!(e.is_dirty());
    assert!(e.toml().0.contains("parent = \"tyt\""));
}

#[test]
fn nesting_puts_the_session_under_its_previous_sibling() {
    let (_d, mut e) = editor_for(TREE);
    select_session(&mut e, 3);
    assert!(e.nest_selected());
    assert_eq!(parent_of(&e, 3), Some("root"));
    assert_eq!(e.selected_session(), Some("other"));
    assert!(e.nest_selected(), "again: under the sibling above, kid");
    assert_eq!(parent_of(&e, 3), Some("kid"));
    assert_eq!(e.depth(3), 2);

    select_session(&mut e, 0);
    assert!(!e.nest_selected(), "a first root has no previous sibling");
    e.select_header();
    assert!(!e.nest_selected(), "the workspace row cannot be nested");
}

#[test]
fn outdenting_moves_the_session_up_one_level_below_its_old_parent() {
    let (_d, mut e) = editor_for(TREE);
    select_session(&mut e, 2);
    assert!(e.outdent_selected());
    assert_eq!(parent_of(&e, 2), Some("root"));
    assert!(e.outdent_selected());
    assert_eq!(parent_of(&e, 2), None);
    assert_eq!(
        names(&e),
        ["root", "kid", "grandkid", "other"],
        "after the subtree of the former parent"
    );
    assert!(!e.outdent_selected(), "a root has nowhere to go");
}

#[test]
fn alt_arrows_nest_and_outdent_only_while_the_tree_has_the_focus() {
    let (_d, mut e) = editor_for(TREE);
    select_session(&mut e, 3);
    e.set_focus(EditorField::SessionList);
    assert!(e.tree_focused());
    e.key(&Key::Right, ALT);
    assert_eq!(parent_of(&e, 3), Some("root"));
    e.key(&Key::Left, ALT);
    assert_eq!(parent_of(&e, 3), None);
    e.key(&Key::Right, NONE);
    assert_eq!(parent_of(&e, 3), None, "a plain arrow only walks the rows");

    focus(&mut e, EditorField::SessionName);
    assert!(!e.tree_focused());
    e.key(&Key::Right, ALT);
    assert_eq!(parent_of(&e, 3), None, "a text field keeps its own arrows");
}

// ----- folders (ADR-0025) -------------------------------------------------------------------

/// `a` and its child `b` run in `wsl:Debian`; `c` runs in PowerShell.
const FOLDERS: &str = r#"[workspace]
name = "m"

[defaults]
shell = "wsl:Debian"

[[session]]
name = "a"

[[session]]
name = "b"
parent = "a"

[[session]]
name = "c"
shell = "pwsh"
"#;

const UNC_DEBIAN: &str = "\\\\wsl.localhost\\Debian\\home\\dev";

/// A form that runs the Windows rules whatever the host is, for a file in `C:\proj`.
fn windows(text: &str) -> (Tmp, Editor) {
    let (d, mut e) = editor_for(text);
    e.os = "windows".to_owned();
    e.path = PathBuf::from("C:\\proj\\menel.toml");
    e.set_distros(Distros::new(vec!["Debian".into()], None));
    (d, e)
}

fn place(system: System, dir: &str) -> folders::Place {
    folders::Place {
        system,
        dir: dir.to_owned(),
    }
}

fn debian(dir: &str) -> folders::Place {
    place(System::Wsl("Debian".to_owned()), dir)
}

fn drive(dir: &str) -> folders::Place {
    place(System::Native, dir)
}

fn set_shell(e: &mut Editor, session: usize, shell: Option<&str>) {
    e.draft.sessions[session].shell = shell.map(str::to_owned);
    e.changed();
}

fn set_root(e: &mut Editor, root: &str) {
    e.draft.root = Some(root.to_owned());
    e.changed();
}

fn set_cwd(e: &mut Editor, session: usize, cwd: Option<&str>) {
    e.draft.sessions[session].cwd = cwd.map(str::to_owned);
    e.changed();
}

fn opens(e: &Editor, session: usize) -> (String, bool) {
    let o = e.view(&[]).sessions[session].opens.clone();
    (o.text, o.bad)
}

fn browse(effect: Effect) -> Browse {
    match effect {
        Effect::Browse(b) => b,
        other => panic!("expected Browse, got {other:?}"),
    }
}

fn root(e: &Editor) -> Option<&str> {
    e.draft.root.as_deref()
}

fn cwd(e: &Editor, session: usize) -> Option<&str> {
    e.draft.sessions[session].cwd.as_deref()
}

#[test]
fn browse_for_the_root_starts_in_the_system_and_folder_of_the_root() {
    let (_d, mut e) = windows(FOLDERS);
    let b = browse(e.click(&EditorHit::Browse(EditorField::Root)));
    assert_eq!(b.purpose, BrowseFor::Root);
    assert_eq!(b.system, System::Native);
    assert_eq!(
        b.dir.as_deref(),
        Some("C:\\proj"),
        "no root is the file's folder"
    );
    assert_eq!(
        e.focus,
        EditorField::Root,
        "the click also focuses the field"
    );

    set_root(&mut e, "/home/dev");
    let b = browse(e.click(&EditorHit::Browse(EditorField::Root)));
    assert_eq!(b.system, System::Wsl(String::new()));
    assert_eq!(b.dir.as_deref(), Some("/home/dev"));

    set_root(&mut e, UNC_DEBIAN);
    let b = browse(e.click(&EditorHit::Browse(EditorField::Root)));
    assert_eq!(b.system, System::Wsl("Debian".into()));
    assert_eq!(b.dir.as_deref(), Some("/home/dev"));

    set_root(&mut e, "api");
    let b = browse(e.click(&EditorHit::Browse(EditorField::Root)));
    assert_eq!(
        b.dir.as_deref(),
        Some("C:\\proj\\api"),
        "relative to the file"
    );
}

#[test]
fn browse_for_the_root_falls_back_to_the_system_of_the_default_shell() {
    let (_d, mut e) = windows(FOLDERS);
    set_root(&mut e, "~/work");
    let b = browse(e.click(&EditorHit::Browse(EditorField::Root)));
    assert_eq!(b.system, System::Wsl("Debian".into()));
    assert_eq!(b.dir, None, "a home folder is not known here");

    e.draft.default_shell = Some("pwsh".into());
    e.changed();
    let b = browse(e.click(&EditorHit::Browse(EditorField::Root)));
    assert_eq!(b.system, System::Native);
}

#[test]
fn browse_for_a_session_folder_uses_its_effective_shell() {
    let (_d, mut e) = windows(FOLDERS);
    let b = browse(e.click(&EditorHit::SessionBrowse(1)));
    assert_eq!(e.selected_index(), Some(1), "it selects the session first");
    assert_eq!(e.focus, EditorField::SessionFolder);
    assert_eq!(b.purpose, BrowseFor::SessionFolder);
    assert_eq!(b.system, System::Wsl("Debian".into()), "b inherits from a");
    assert_eq!(b.dir.as_deref(), Some("/mnt/c/proj"));

    let b = browse(e.click(&EditorHit::SessionBrowse(2)));
    assert_eq!(b.system, System::Native);
    assert_eq!(b.dir.as_deref(), Some("C:\\proj"));

    set_root(&mut e, "/home/dev");
    let b = browse(e.click(&EditorHit::SessionBrowse(2)));
    assert_eq!(b.dir, None, "PowerShell cannot reach a Linux folder");
}

#[test]
fn browse_with_the_workspace_row_selected_has_no_session_folder() {
    let (_d, mut e) = windows(FOLDERS);
    assert!(e.header);
    assert!(matches!(
        e.click(&EditorHit::Browse(EditorField::SessionFolder)),
        Effect::None
    ));
    assert!(matches!(
        e.click(&EditorHit::Browse(EditorField::Name)),
        Effect::None
    ));
    assert!(matches!(
        e.click(&EditorHit::SessionBrowse(9)),
        Effect::None
    ));
}

#[test]
fn down_in_the_root_and_folder_fields_browses_and_elsewhere_does_nothing() {
    let (_d, mut e) = windows(FOLDERS);
    focus(&mut e, EditorField::Root);
    let b = browse(e.key(&Key::Down, NONE));
    assert_eq!(b.purpose, BrowseFor::Root);

    focus(&mut e, EditorField::SessionFolder);
    let b = browse(e.key(&Key::Down, NONE));
    assert_eq!(b.purpose, BrowseFor::SessionFolder);

    focus(&mut e, EditorField::SessionName);
    assert!(matches!(e.key(&Key::Down, NONE), Effect::None));
    assert!(!e.is_dirty());
}

#[test]
fn a_session_field_hit_selects_the_session_and_then_acts_as_the_field() {
    let (_d, mut e) = windows(FOLDERS);
    assert!(e.header);
    e.click(&EditorHit::SessionField(2, EditorField::SessionShell));
    assert_eq!(e.selected_index(), Some(2));
    assert_eq!(e.focus, EditorField::SessionShell);
    assert!(e.dropdown_open(), "a select opens as with Field");

    e.click(&EditorHit::SessionField(0, EditorField::SessionFolder));
    assert_eq!(e.selected_index(), Some(0));
    assert_eq!(e.focus, EditorField::SessionFolder);
    assert!(!e.dropdown_open());

    let before = e.selected;
    e.click(&EditorHit::SessionField(9, EditorField::SessionFolder));
    assert_eq!(e.selected, before, "a missing session changes nothing");
}

#[test]
fn a_root_in_or_below_the_file_folder_is_written_relative() {
    let (_d, mut e) = windows(FOLDERS);
    e.set_root_folder(drive("C:\\proj\\services\\api"));
    assert_eq!(root(&e), Some("services/api"));
    e.set_root_folder(drive("c:\\PROJ"));
    assert_eq!(
        root(&e),
        None,
        "the file's own folder is the absence of a root"
    );
    e.set_root_folder(drive("C:\\projects"));
    assert_eq!(root(&e), Some("C:\\projects"), "whole components only");
    e.set_root_folder(drive("D:\\"));
    assert_eq!(root(&e), Some("D:\\"));
    assert!(e.is_dirty());
}

#[test]
fn a_native_root_on_linux_is_absolute_or_relative_with_slashes() {
    let (_d, mut e) = editor_for(FOLDERS);
    let dir = e.file_place().unwrap().dir;
    e.set_root_folder(place(System::Native, &format!("{dir}/api")));
    assert_eq!(root(&e), Some("api"));
    e.set_root_folder(place(System::Native, "/srv/code"));
    assert_eq!(root(&e), Some("/srv/code"));
}

#[test]
fn a_wsl_root_is_plain_while_every_shell_is_that_distro_and_unc_otherwise() {
    let (_d, mut e) = windows(FOLDERS);
    e.set_root_folder(debian("/home/dev"));
    assert_eq!(root(&e), Some(UNC_DEBIAN), "c runs in PowerShell");

    set_shell(&mut e, 2, None);
    assert_eq!(root(&e), Some("/home/dev"), "now every shell is Debian");

    set_shell(&mut e, 2, Some("pwsh"));
    assert_eq!(root(&e), Some(UNC_DEBIAN), "and back");

    set_shell(&mut e, 2, Some("wsl"));
    assert_eq!(
        root(&e),
        Some("/home/dev"),
        "wsl is the default distro, Debian"
    );

    set_shell(&mut e, 2, Some("cmd"));
    assert_eq!(root(&e), Some(UNC_DEBIAN));
}

#[test]
fn the_default_shell_counts_as_a_shell_of_the_workspace() {
    let (_d, mut e) = windows(FOLDERS);
    set_shell(&mut e, 2, None);
    e.set_root_folder(debian("/home/dev"));
    assert_eq!(root(&e), Some("/home/dev"));
    e.draft.default_shell = Some("pwsh".into());
    e.draft.sessions[0].shell = Some("wsl:Debian".into());
    e.changed();
    assert_eq!(
        root(&e),
        Some(UNC_DEBIAN),
        "b inherits from a, c from the default"
    );
}

#[test]
fn a_root_the_user_edited_is_not_rewritten() {
    let (_d, mut e) = windows(FOLDERS);
    e.set_root_folder(debian("/home/dev"));
    focus(&mut e, EditorField::Root);
    typed(&mut e, "x");
    let typed_root = format!("{UNC_DEBIAN}x");
    assert_eq!(root(&e), Some(typed_root.as_str()));
    set_shell(&mut e, 2, None);
    assert_eq!(root(&e), Some(typed_root.as_str()));

    e.set_root_folder(debian("/home/dev"));
    assert_eq!(root(&e), Some("/home/dev"), "a new pick is followed again");
    set_shell(&mut e, 2, Some("pwsh"));
    assert_eq!(root(&e), Some(UNC_DEBIAN));
}

#[test]
fn a_wsl_root_on_a_windows_drive_is_written_as_the_drive_when_shells_are_mixed() {
    let (_d, mut e) = windows(FOLDERS);
    e.set_root_folder(debian("/mnt/c/work"));
    assert_eq!(
        root(&e),
        Some("C:\\work"),
        "access to /mnt through UNC is refused"
    );
    set_shell(&mut e, 2, None);
    assert_eq!(root(&e), Some("/mnt/c/work"));
}

#[test]
fn a_root_in_the_default_distro_is_known_by_its_name() {
    let (_d, mut e) = windows(FOLDERS);
    e.set_root_folder(place(System::Wsl(String::new()), "/home/dev"));
    assert_eq!(root(&e), Some(UNC_DEBIAN));
    e.set_distros(Distros::default());
    e.set_root_folder(place(System::Wsl(String::new()), "/home/dev"));
    assert_eq!(
        root(&e),
        Some("/home/dev"),
        "an unnamed distro cannot be written as UNC"
    );
}

#[test]
fn a_file_inside_a_wsl_share_takes_relative_roots_in_that_distro() {
    let (_d, mut e) = windows(FOLDERS);
    e.path = PathBuf::from("\\\\wsl.localhost\\Debian\\home\\dev\\proj\\menel.toml");
    e.set_root_folder(debian("/home/dev/proj/api"));
    assert_eq!(root(&e), Some("api"));
    e.set_root_folder(debian("/home/dev/proj"));
    assert_eq!(root(&e), None);
    e.set_root_folder(debian("/home/dev/other"));
    assert_eq!(
        root(&e),
        Some(UNC_DEBIAN.replace("dev", "dev\\other").as_str())
    );
    e.set_root_folder(drive("C:\\proj"));
    assert_eq!(root(&e), Some("C:\\proj"));

    e.set_root_folder(debian("/home/dev/proj"));
    assert_eq!(
        opens(&e, 2),
        (
            "Opens in \\\\wsl.localhost\\Debian\\home\\dev\\proj".into(),
            false
        )
    );
    assert_eq!(opens(&e, 0), ("Opens in /home/dev/proj".into(), false));
}

#[test]
fn a_session_folder_below_the_root_is_relative_and_the_root_itself_is_empty() {
    let (_d, mut e) = windows(FOLDERS);
    e.click(&EditorHit::Session(0));
    e.set_session_folder(debian("/mnt/c/proj/api/src"));
    assert_eq!(cwd(&e, 0), Some("api/src"));
    e.set_session_folder(debian("/mnt/c/proj"));
    assert_eq!(cwd(&e, 0), None);

    e.click(&EditorHit::Session(2));
    e.set_session_folder(drive("C:\\proj\\web"));
    assert_eq!(cwd(&e, 2), Some("web"));
    e.set_session_folder(drive("C:\\proj"));
    assert_eq!(cwd(&e, 2), None);
    assert!(e.view(&[]).detail.is_some());
}

#[test]
fn a_session_folder_outside_the_root_is_absolute_in_its_own_system() {
    let (_d, mut e) = windows(FOLDERS);
    e.click(&EditorHit::Session(0));
    e.set_session_folder(debian("/home/dev"));
    assert_eq!(cwd(&e, 0), Some("/home/dev"));
    e.set_session_folder(drive("D:\\data"));
    assert_eq!(cwd(&e, 0), Some("/mnt/d/data"), "as WSL sees it");

    e.click(&EditorHit::Session(2));
    e.set_session_folder(drive("D:\\data"));
    assert_eq!(cwd(&e, 2), Some("D:\\data"));
    e.set_session_folder(debian("/home/dev"));
    assert_eq!(
        cwd(&e, 2),
        Some(UNC_DEBIAN),
        "PowerShell enters WSL through UNC"
    );
}

#[test]
fn a_session_folder_is_relative_to_a_unc_root_for_powershell() {
    let (_d, mut e) = windows(FOLDERS);
    e.set_root_folder(debian("/home/dev"));
    e.click(&EditorHit::Session(2));
    e.set_session_folder(debian("/home/dev/api"));
    assert_eq!(cwd(&e, 2), Some("api"));
    assert_eq!(
        opens(&e, 2).0,
        "Opens in \\\\wsl.localhost\\Debian\\home\\dev\\api"
    );
}

#[test]
fn a_child_session_at_the_root_writes_a_dot_when_its_parent_is_elsewhere() {
    let (_d, mut e) = windows(FOLDERS);
    e.click(&EditorHit::Session(1));
    e.set_session_folder(debian("/mnt/c/proj"));
    assert_eq!(cwd(&e, 1), None, "the parent is at the root too");

    set_cwd(&mut e, 0, Some("api"));
    e.set_session_folder(debian("/mnt/c/proj"));
    assert_eq!(cwd(&e, 1), Some("."), "None would inherit api");
    assert_eq!(opens(&e, 1).0, "Opens in /mnt/c/proj");

    e.set_session_folder(debian("/mnt/c/proj/api/x"));
    assert_eq!(cwd(&e, 1), Some("api/x"));
}

#[test]
fn the_setters_go_through_the_checks_and_ignore_a_form_that_is_not_ready() {
    let (_d, mut e) = windows(FOLDERS);
    e.set_root_folder(drive("C:\\proj\\a"));
    assert!(e.toml().0.contains("root = \"a\""));
    e.set_session_folder(drive("C:\\proj\\a"));
    assert_eq!(root(&e), Some("a"));
    assert!(e.draft.sessions.iter().all(|s| s.cwd.is_none()));
    e.phase = Phase::Saving;
    e.set_root_folder(drive("C:\\elsewhere"));
    assert_eq!(root(&e), Some("a"));
}

#[test]
fn a_native_shell_cannot_open_a_linux_folder() {
    let (_d, mut e) = windows(FOLDERS);
    set_root(&mut e, "/home/dev");
    assert_eq!(opens(&e, 0), ("Opens in /home/dev".into(), false));
    assert_eq!(
        opens(&e, 2),
        (
            "This folder is in WSL, not in Windows. Browse for one in Windows.".into(),
            true
        )
    );
    set_shell(&mut e, 2, Some("cmd"));
    assert!(opens(&e, 2).1);
    assert!(
        !matches!(e.check, Check::Failed(_)),
        "it is a note, saving stays possible"
    );
}

#[test]
fn opens_in_follows_the_root_the_session_folder_and_the_shell() {
    let (_d, mut e) = windows(FOLDERS);
    assert_eq!(opens(&e, 0), ("Opens in /mnt/c/proj".into(), false));
    assert_eq!(opens(&e, 2), ("Opens in C:\\proj".into(), false));
    set_cwd(&mut e, 2, Some("api/web"));
    assert_eq!(opens(&e, 2).0, "Opens in C:\\proj\\api\\web");
    set_cwd(&mut e, 2, Some("D:\\x"));
    assert_eq!(opens(&e, 2).0, "Opens in D:\\x");
    set_cwd(&mut e, 0, Some("D:\\x"));
    assert_eq!(opens(&e, 0).0, "Opens in /mnt/d/x");
    set_cwd(&mut e, 0, Some("./src"));
    assert_eq!(opens(&e, 0).0, "Opens in /mnt/c/proj/src");
    set_cwd(&mut e, 0, Some("."));
    assert_eq!(opens(&e, 0).0, "Opens in /mnt/c/proj");
}

#[test]
fn a_child_opens_where_the_nearest_ancestor_with_a_folder_says() {
    let (_d, mut e) = windows(FOLDERS);
    set_cwd(&mut e, 0, Some("api"));
    assert_eq!(opens(&e, 1), ("Opens in /mnt/c/proj/api".into(), false));
    set_cwd(&mut e, 1, Some("web"));
    assert_eq!(opens(&e, 1).0, "Opens in /mnt/c/proj/web");
    set_shell(&mut e, 0, Some("pwsh"));
    assert_eq!(
        opens(&e, 1).0,
        "Opens in C:\\proj\\web",
        "b inherits the shell too"
    );
}

#[test]
fn command_prompt_cannot_start_in_a_wsl_or_a_network_folder() {
    let (_d, mut e) = windows(FOLDERS);
    set_shell(&mut e, 2, Some("cmd"));
    assert_eq!(opens(&e, 2), ("Opens in C:\\proj".into(), false));

    set_root(&mut e, UNC_DEBIAN);
    assert_eq!(
        opens(&e, 2),
        (
            "Command Prompt cannot start in a WSL folder. Use PowerShell or a Windows folder."
                .into(),
            true
        )
    );
    set_shell(&mut e, 2, Some("pwsh"));
    assert_eq!(opens(&e, 2), (format!("Opens in {UNC_DEBIAN}"), false));

    set_shell(&mut e, 2, Some("cmd"));
    set_root(&mut e, "\\\\srv\\share\\code");
    assert_eq!(
        opens(&e, 2),
        (
            "Command Prompt cannot start in a network folder.".into(),
            true
        )
    );
    set_shell(&mut e, 2, Some("pwsh"));
    assert_eq!(opens(&e, 2).0, "Opens in \\\\srv\\share\\code");

    set_shell(&mut e, 2, Some("cmd"));
    set_root(&mut e, "C:\\proj");
    set_cwd(&mut e, 2, Some("/mnt/c/proj/x"));
    assert_eq!(
        opens(&e, 2),
        ("Opens in C:\\proj\\x".into(), false),
        "/mnt is a drive"
    );
    set_cwd(&mut e, 2, Some("/home/x"));
    assert!(opens(&e, 2).1, "a bare Linux path is not Windows");
}

#[test]
fn a_wsl_shell_of_another_distro_cannot_open_a_folder_of_this_one() {
    let (_d, mut e) = windows(FOLDERS);
    e.set_distros(Distros::new(
        vec!["Debian".into(), "Ubuntu".into()],
        Some("Debian".into()),
    ));
    set_root(&mut e, UNC_DEBIAN);
    set_shell(&mut e, 0, Some("wsl:Ubuntu"));
    let wrong = "This folder is in WSL Debian, not in WSL Ubuntu. Browse for one in WSL Ubuntu.";
    assert_eq!(opens(&e, 0), (wrong.into(), true));
    assert_eq!(opens(&e, 1), (wrong.into(), true), "b inherits the shell");

    set_shell(&mut e, 0, Some("wsl"));
    assert_eq!(
        opens(&e, 0),
        ("Opens in /home/dev".into(), false),
        "wsl is Debian"
    );
    set_shell(&mut e, 0, Some("wsl:debian"));
    assert!(!opens(&e, 0).1, "names compare ignoring case");

    set_root(&mut e, "/home/dev");
    set_shell(&mut e, 0, Some("wsl:Ubuntu"));
    assert_eq!(
        opens(&e, 0),
        (wrong.into(), true),
        "a bare path is in the default distro"
    );

    set_root(&mut e, "\\\\wsl.localhost\\Debian\\mnt\\c\\work");
    assert!(!opens(&e, 0).1, "/mnt is the same in every distro");
}

#[test]
fn a_folder_that_is_not_on_disk_is_said_until_it_is_there() {
    let (_d, mut e) = windows(FOLDERS);
    set_root(&mut e, "\\\\wsl.localhost\\Debian\\home\\dev");
    set_shell(&mut e, 0, Some("wsl:Debian"));
    set_shell(&mut e, 2, Some("pwsh"));
    set_cwd(&mut e, 0, Some("api"));
    set_cwd(&mut e, 2, Some("C:\\web"));
    let api = "\\\\wsl.localhost\\Debian\\home\\dev\\api".to_owned();
    let asked = e.folders_to_check();
    assert!(asked.contains(&(Some("Debian".into()), api.clone())));
    assert!(asked.contains(&(None, "C:\\web".into())));
    e.set_missing_folders(vec![api]);
    assert_eq!(
        opens(&e, 0),
        ("/home/dev/api does not exist yet.".into(), true)
    );
    assert_eq!(opens(&e, 2), ("Opens in C:\\web".into(), false));
    e.set_missing_folders(Vec::new());
    assert_eq!(opens(&e, 0), ("Opens in /home/dev/api".into(), false));
}

#[test]
fn a_folder_the_shell_cannot_start_in_is_not_looked_for() {
    let (_d, mut e) = windows("[workspace]\nname = \"m\"\n\n[[session]]\nname = \"a\"\n");
    set_root(&mut e, "\\\\wsl.localhost\\Debian\\home\\dev");
    set_shell(&mut e, 0, Some("cmd"));
    assert!(e.folders_to_check().is_empty());
}

#[test]
fn an_unknown_default_distro_never_complains() {
    let (_d, mut e) = windows(FOLDERS);
    e.set_distros(Distros::new(vec!["Debian".into(), "Ubuntu".into()], None));
    set_root(&mut e, "/home/dev");
    set_shell(&mut e, 0, Some("wsl:Ubuntu"));
    assert_eq!(opens(&e, 0), ("Opens in /home/dev".into(), false));
    set_shell(&mut e, 0, Some("wsl"));
    assert!(!opens(&e, 0).1);
}

#[test]
fn a_session_without_a_declared_shell_uses_the_app_default() {
    let (_d, mut e) = windows(FOLDERS);
    e.draft.default_shell = None;
    set_shell(&mut e, 0, None);
    assert_eq!(opens(&e, 0).0, "Opens in C:\\proj", "powershell on Windows");
    let b = browse(e.click(&EditorHit::SessionBrowse(0)));
    assert_eq!(b.system, System::Native);

    let (_d, mut e) = editor_for("[workspace]\nname = \"m\"\n\n[[session]]\nname = \"a\"\n");
    e.os = "windows".into();
    e.path = PathBuf::from("C:\\proj\\menel.toml");
    assert_eq!(opens(&e, 0).0, "Opens in C:\\proj");
}

#[test]
fn the_view_gives_every_session_its_shell_folder_and_where_it_opens() {
    let (_d, mut e) = windows(FOLDERS);
    set_cwd(&mut e, 2, Some("web"));
    let v = e.view(&[]);
    assert_eq!(v.sessions[0].shell.label, "Default");
    assert_eq!(v.sessions[0].folder_hint, "root");
    assert_eq!(v.sessions[1].shell.label, "Inherit from a");
    assert_eq!(v.sessions[1].folder_hint, "Inherit from a");
    assert_eq!(v.sessions[2].shell.label, "PowerShell 7 (pwsh)");
    assert_eq!(v.sessions[2].folder, "web");
    assert_eq!(v.sessions[2].opens.text, "Opens in C:\\proj\\web");
    assert!(!v.sessions[2].opens.bad);
}

#[test]
fn a_workspace_that_mixes_systems_says_how_a_root_reaches_both() {
    let (_d, mut e) = windows(FOLDERS);
    let mixed = |e: &Editor| e.view(&[]).project.mixed;
    assert_eq!(
        mixed(&e).as_deref(),
        Some(
            "This workspace mixes systems. A Windows root works for both: WSL sees it under /mnt."
        )
    );
    e.set_root_folder(debian("/home/dev"));
    assert_eq!(
        mixed(&e).as_deref(),
        Some(
            "This workspace mixes systems. The root is in WSL Debian, so it is saved as \
             \\\\wsl.localhost for the other shells to reach it."
        )
    );
    set_shell(&mut e, 2, None);
    assert_eq!(mixed(&e), None, "every session is in Debian");
    set_shell(&mut e, 2, Some("wsl:debian"));
    assert_eq!(mixed(&e), None);
    set_shell(&mut e, 0, Some("pwsh"));
    set_shell(&mut e, 2, Some("cmd"));
    assert_eq!(mixed(&e), None, "PowerShell and cmd are both Windows");
}

#[test]
fn the_default_shell_alone_does_not_make_a_workspace_mixed() {
    let (_d, mut e) = windows(FOLDERS);
    set_shell(&mut e, 2, None);
    e.draft.default_shell = Some("pwsh".into());
    e.draft.sessions[0].shell = Some("wsl".into());
    e.changed();
    assert!(
        e.view(&[]).project.mixed.is_some(),
        "a is WSL, c is PowerShell"
    );
    let (_d, mut e) = editor_for("[workspace]\nname = \"m\"\n");
    e.os = "windows".into();
    assert_eq!(e.view(&[]).project.mixed, None, "no sessions");
}

#[test]
fn outside_windows_there_is_one_system_and_nothing_to_complain_about() {
    let (_d, mut e) = editor_for(FOLDERS);
    e.os = "linux".into();
    e.path = PathBuf::from("/proj/menel.toml");
    assert_eq!(e.view(&[]).project.mixed, None);
    let dir = e.file_place().unwrap().dir;
    assert_eq!(opens(&e, 0), (format!("Opens in {dir}"), false));
    assert_eq!(opens(&e, 2), (format!("Opens in {dir}"), false));
    let b = browse(e.click(&EditorHit::SessionBrowse(0)));
    assert_eq!(b.system, System::Native);
    assert_eq!(b.dir.as_deref(), Some(dir.as_str()));
    e.click(&EditorHit::Session(0));
    e.set_session_folder(place(System::Native, &format!("{dir}/api")));
    assert_eq!(cwd(&e, 0), Some("api"));
}
