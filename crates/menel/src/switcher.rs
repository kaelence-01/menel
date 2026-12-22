//! State and key handling of the branch and worktree switcher (ADR-0014 §3 and §5), a mode of the
//! palette. Pure: the app sends the requests, feeds the answers back and runs the [`Action`]s;
//! `view::switcher` draws [`Switcher::view`].

use menel_ipc::msg::{GitBranch, GitError, GitErrorKind, GitWorktree, SessionId, SessionKind};

use crate::input::{Key, Mods};
use crate::palette::{Action, Outcome};
use crate::state::{BusyAgent, display_folder};
use crate::view::vm::{GitChip, PaletteItem, SwitcherBody, SwitcherRow, SwitcherView};

/// The host's answer to `GitBranches`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Branches {
    pub local: Vec<GitBranch>,
    /// `remote/name`, as git lists them.
    pub remote: Vec<String>,
    pub worktrees: Vec<GitWorktree>,
}

/// What the switcher knows about the session it was opened for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seed {
    pub session: SessionId,
    /// The session's repository folder, as `GitInfo::root`.
    pub root: String,
    pub chip: GitChip,
    /// With `home`, shortens paths the way the pane header does.
    pub kind: SessionKind,
    pub home: Option<String>,
}

/// Whether two paths name the same folder: separators and a trailing one do not matter, and
/// neither does case on a Windows drive path.
pub fn same_path(a: &str, b: &str) -> bool {
    let norm = |p: &str| p.replace('\\', "/").trim_end_matches('/').to_owned();
    let (a, b) = (norm(a), norm(b));
    if a.get(1..2) == Some(":") {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

/// The confirmation text before a switch: the first agent that works in the folder and its
/// session, `+N more` for the others.
pub fn busy_message(agents: &[BusyAgent]) -> String {
    let Some(first) = agents.first() else {
        return String::new();
    };
    let doing = if first.waiting {
        "is waiting for input"
    } else {
        "is working"
    };
    let more = match agents.len() {
        1 => String::new(),
        n => format!(" +{} more", n - 1),
    };
    format!(
        "{} {doing} in this folder ({}){more}. Switching branches changes the files under it.",
        first.kind, first.session
    )
}

/// What a row does, or a request waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Pick {
    Switch(String),
    Worktree(String),
    Tab(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// The branch the session is on: not actionable.
    Current,
    /// A local branch, with the worktree that holds it when that is not this one.
    Local {
        name: String,
        worktree: Option<String>,
    },
    Remote(String),
    Worktree(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    label: String,
    detail: String,
    marked: bool,
    target: Target,
}

impl Row {
    /// What `Enter` does.
    fn enter(&self) -> Option<Pick> {
        match &self.target {
            Target::Current => None,
            Target::Local {
                worktree: Some(path),
                ..
            }
            | Target::Worktree(path) => Some(Pick::Tab(path.clone())),
            Target::Local { name, .. } => Some(Pick::Switch(name.clone())),
            Target::Remote(name) => Some(Pick::Switch(name.clone())),
        }
    }

    /// What `Ctrl+Enter` and the "Open as tab" button do: the branch's worktree, made when it has
    /// none.
    fn tab(&self) -> Option<Pick> {
        match &self.target {
            Target::Local { name, worktree } => Some(match worktree {
                Some(path) => Pick::Tab(path.clone()),
                None => Pick::Worktree(name.clone()),
            }),
            Target::Remote(name) => Some(Pick::Worktree(name.clone())),
            Target::Worktree(path) => Some(Pick::Tab(path.clone())),
            Target::Current => None,
        }
    }

    fn is_branch(&self) -> bool {
        matches!(
            self.target,
            Target::Current | Target::Local { .. } | Target::Remote(_)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    Heading(&'static str),
    Row(Row),
}

/// The request a `Working` or `Failed` switcher is about; the branch is as the host takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Request {
    Switch(String),
    Worktree(String),
}

impl Request {
    fn branch(&self) -> &str {
        match self {
            Request::Switch(b) | Request::Worktree(b) => b,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    Browse,
    /// Agents work in the folder: waiting for "Switch anyway" or "Cancel" (`selected` 0 or 1).
    Confirm {
        branch: String,
        text: String,
        selected: usize,
    },
    Working(Request),
    Failed {
        request: Request,
        error: GitError,
        selected: usize,
    },
}

#[derive(Debug, Clone)]
pub struct Switcher {
    seed: Seed,
    /// `None` until the host answers.
    branches: Option<Branches>,
    query: String,
    /// Index into [`Switcher::items`] of the selected row.
    selected: usize,
    stage: Stage,
}

impl Switcher {
    pub fn new(seed: Seed) -> Self {
        Self {
            seed,
            branches: None,
            query: String::new(),
            selected: 0,
            stage: Stage::Browse,
        }
    }

    pub fn session(&self) -> SessionId {
        self.seed.session
    }

    /// Shows the host's answer, replacing any earlier one.
    pub fn set_branches(&mut self, branches: Branches) {
        self.branches = Some(branches);
        self.reset_selection();
    }

    /// The switch the user asked for is held back until they confirm: `text` says which agents
    /// work in the folder. Only applies right after a switch request.
    pub fn confirm(&mut self, text: String) {
        if let Stage::Working(Request::Switch(branch)) = &self.stage {
            self.stage = Stage::Confirm {
                branch: branch.clone(),
                text,
                selected: 0,
            };
        }
    }

    /// The host's answer to a `GitSwitch` or `GitWorktree` of this switcher. `None` when the
    /// switcher is not waiting for one (the app then shows the message as a banner).
    pub fn done(
        &mut self,
        session: SessionId,
        result: &Result<String, GitError>,
    ) -> Option<Outcome> {
        let (true, Stage::Working(request)) = (session == self.seed.session, &self.stage) else {
            return None;
        };
        let request = request.clone();
        Some(match (result, request) {
            (Ok(message), Request::Switch(_)) => Outcome::Run(Action::Notify(message.clone())),
            (Ok(path), Request::Worktree(_)) => Outcome::Run(Action::OpenWorktreeTab {
                session,
                path: path.clone(),
            }),
            (Err(error), request) => {
                self.stage = Stage::Failed {
                    request,
                    error: error.clone(),
                    selected: 0,
                };
                Outcome::Stay
            }
        })
    }

    pub fn key(&mut self, key: &Key, mods: Mods) -> Outcome {
        match &self.stage {
            Stage::Working(_) => match key {
                Key::Escape => Outcome::Close,
                _ => Outcome::Stay,
            },
            Stage::Confirm { .. } | Stage::Failed { .. } => self.key_notice(key),
            Stage::Browse => self.key_browse(key, mods),
        }
    }

    fn key_browse(&mut self, key: &Key, mods: Mods) -> Outcome {
        match key {
            Key::Escape => Outcome::Close,
            Key::Enter => {
                let pick = self
                    .selected_row()
                    .and_then(|r| if mods.ctrl { r.tab() } else { r.enter() });
                pick.map_or(Outcome::Stay, |p| self.act(p))
            }
            Key::Up => self.step(false),
            Key::Down => self.step(true),
            Key::Backspace => {
                self.query.pop();
                self.reset_selection();
                Outcome::Stay
            }
            Key::Char(s) if !mods.ctrl && !mods.alt => {
                self.insert_text(s);
                Outcome::Stay
            }
            _ => Outcome::Stay,
        }
    }

    fn key_notice(&mut self, key: &Key) -> Outcome {
        match key {
            Key::Escape if matches!(self.stage, Stage::Confirm { .. }) => {
                self.stage = Stage::Browse;
                Outcome::Stay
            }
            Key::Escape => Outcome::Close,
            Key::Enter => self.choose_notice(self.notice_selected()),
            Key::Up | Key::Down => {
                let len = self.notice_items().len();
                if len > 1 {
                    let selected = self.notice_selected();
                    let next = match key {
                        Key::Down => (selected + 1) % len,
                        _ => (selected + len - 1) % len,
                    };
                    match &mut self.stage {
                        Stage::Confirm { selected, .. } | Stage::Failed { selected, .. } => {
                            *selected = next;
                        }
                        _ => {}
                    }
                }
                Outcome::Stay
            }
            _ => Outcome::Stay,
        }
    }

    /// Appends typed or pasted text to the search; ignored unless the list is shown.
    pub fn insert_text(&mut self, text: &str) {
        if self.stage != Stage::Browse {
            return;
        }
        self.query.extend(text.chars().filter(|c| !c.is_control()));
        self.reset_selection();
    }

    /// A click on row `index` of the last [`Switcher::view`]: the same as `Enter` on it.
    pub fn click(&mut self, index: usize) -> Outcome {
        match &self.stage {
            Stage::Browse => {
                let pick = match self.items().get(index) {
                    Some(Item::Row(r)) => r.enter(),
                    _ => None,
                };
                self.selected = index;
                pick.map_or(Outcome::Stay, |p| self.act(p))
            }
            Stage::Confirm { .. } | Stage::Failed { .. } => self.choose_notice(index),
            Stage::Working(_) => Outcome::Stay,
        }
    }

    /// A click on the "Open as tab" button of row `index`: the same as `Ctrl+Enter` on it.
    pub fn click_tab(&mut self, index: usize) -> Outcome {
        if self.stage != Stage::Browse {
            return Outcome::Stay;
        }
        let pick = match self.items().get(index) {
            Some(Item::Row(r)) => r.tab(),
            _ => None,
        };
        self.selected = index;
        pick.map_or(Outcome::Stay, |p| self.act(p))
    }

    fn act(&mut self, pick: Pick) -> Outcome {
        let session = self.seed.session;
        match pick {
            Pick::Switch(branch) => {
                self.stage = Stage::Working(Request::Switch(branch.clone()));
                Outcome::Request(Action::GitSwitch {
                    session,
                    branch,
                    forced: false,
                })
            }
            Pick::Worktree(branch) => {
                self.stage = Stage::Working(Request::Worktree(branch.clone()));
                Outcome::Request(Action::GitWorktree { session, branch })
            }
            Pick::Tab(path) => Outcome::Run(Action::OpenWorktreeTab { session, path }),
        }
    }

    fn notice_selected(&self) -> usize {
        match &self.stage {
            Stage::Confirm { selected, .. } | Stage::Failed { selected, .. } => *selected,
            _ => 0,
        }
    }

    /// The actions under a confirmation or a refusal, with what each does.
    fn notice_items(&self) -> Vec<(PaletteItem, Outcome)> {
        let session = self.seed.session;
        let item = |label: String, hint: &str| PaletteItem {
            label,
            hint: hint.to_owned(),
        };
        match &self.stage {
            Stage::Confirm { branch, .. } => vec![
                (
                    item("Switch anyway".into(), "Enter"),
                    Outcome::Request(Action::GitSwitch {
                        session,
                        branch: branch.clone(),
                        forced: true,
                    }),
                ),
                (item("Cancel".into(), "Esc"), Outcome::Stay),
            ],
            Stage::Failed { request, error, .. } => match &error.kind {
                GitErrorKind::Uncommitted { .. } => {
                    let branch = request.branch().to_owned();
                    vec![(
                        item(format!("Open {branch} as worktree tab"), "Enter"),
                        Outcome::Request(Action::GitWorktree { session, branch }),
                    )]
                }
                GitErrorKind::CheckedOutElsewhere { path } => vec![(
                    item("Open that worktree".into(), "Enter"),
                    Outcome::Run(Action::OpenWorktreeTab {
                        session,
                        path: path.clone(),
                    }),
                )],
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    fn choose_notice(&mut self, index: usize) -> Outcome {
        let Some((_, outcome)) = self.notice_items().into_iter().nth(index) else {
            return Outcome::Stay;
        };
        match (&self.stage, &outcome) {
            (Stage::Confirm { .. }, Outcome::Stay) => self.stage = Stage::Browse,
            (_, Outcome::Request(Action::GitSwitch { branch, .. })) => {
                self.stage = Stage::Working(Request::Switch(branch.clone()));
            }
            (_, Outcome::Request(Action::GitWorktree { branch, .. })) => {
                self.stage = Stage::Working(Request::Worktree(branch.clone()));
            }
            _ => {}
        }
        outcome
    }

    fn failure_text(&self, request: &Request, error: &GitError) -> String {
        let shown = |path: &str| display_folder(path, &self.seed.kind, self.seed.home.as_deref());
        match &error.kind {
            GitErrorKind::Uncommitted { changed } => format!(
                "{changed} uncommitted {} in this folder. MENEL does not stash them.",
                if *changed == 1 { "change" } else { "changes" }
            ),
            GitErrorKind::CheckedOutElsewhere { path } => {
                format!("{} is checked out in {}.", request.branch(), shown(path))
            }
            _ if !error.message.trim().is_empty() => error.message.trim().to_owned(),
            GitErrorKind::NotFound => format!("{} was not found.", request.branch()),
            GitErrorKind::Timeout => "Git did not answer in time.".to_owned(),
            GitErrorKind::BranchExists => format!("{} already exists.", request.branch()),
            GitErrorKind::PathExists { path } => format!("{} already exists.", shown(path)),
            _ => "Git failed.".to_owned(),
        }
    }

    // ----- rows ------------------------------------------------------------------------------

    fn shown(&self, path: &str) -> String {
        display_folder(path, &self.seed.kind, self.seed.home.as_deref())
    }

    fn sections(&self, b: &Branches) -> [(&'static str, Vec<Row>); 3] {
        let local = b
            .local
            .iter()
            .map(|l| {
                let elsewhere = l
                    .worktree
                    .as_deref()
                    .filter(|p| !l.current && !same_path(p, &self.seed.root));
                Row {
                    label: l.name.clone(),
                    detail: elsewhere.map(|p| self.shown(p)).unwrap_or_default(),
                    marked: l.current,
                    target: if l.current {
                        Target::Current
                    } else {
                        Target::Local {
                            name: l.name.clone(),
                            worktree: elsewhere.map(str::to_owned),
                        }
                    },
                }
            })
            .collect();
        let has_local = |remote: &str| {
            let short = remote.split_once('/').map_or(remote, |(_, name)| name);
            b.local.iter().any(|l| l.name == short)
        };
        let remote = b
            .remote
            .iter()
            .filter(|r| !has_local(r))
            .map(|r| Row {
                label: r.clone(),
                detail: String::new(),
                marked: false,
                target: Target::Remote(r.clone()),
            })
            .collect();
        let trees = b
            .worktrees
            .iter()
            .map(|w| Row {
                label: self.shown(&w.path),
                detail: w.branch.clone().unwrap_or_else(|| w.head.clone()),
                marked: same_path(&w.path, &self.seed.root),
                target: Target::Worktree(w.path.clone()),
            })
            .collect();
        [("Local", local), ("Remote", remote), ("Worktrees", trees)]
    }

    /// The list as drawn: the sections, with the rows that match the search, and no heading over
    /// an empty section.
    fn items(&self) -> Vec<Item> {
        let Some(branches) = &self.branches else {
            return Vec::new();
        };
        let query = self.query.trim().to_lowercase();
        let matches = |r: &Row| {
            query.is_empty()
                || r.label.to_lowercase().contains(&query)
                || r.detail.to_lowercase().contains(&query)
        };
        let mut out = Vec::new();
        for (title, rows) in self.sections(branches) {
            let rows: Vec<Row> = rows.into_iter().filter(matches).collect();
            if !rows.is_empty() {
                out.push(Item::Heading(title));
                out.extend(rows.into_iter().map(Item::Row));
            }
        }
        out
    }

    fn selected_row(&self) -> Option<Row> {
        match self.items().into_iter().nth(self.selected) {
            Some(Item::Row(r)) => Some(r),
            _ => None,
        }
    }

    /// Selects the first row `Enter` can act on, else the first row.
    fn reset_selection(&mut self) {
        let items = self.items();
        let first = |actionable: bool| {
            items.iter().position(|i| match i {
                Item::Row(r) => !actionable || r.enter().is_some(),
                Item::Heading(_) => false,
            })
        };
        self.selected = first(true).or_else(|| first(false)).unwrap_or(0);
    }

    fn step(&mut self, down: bool) -> Outcome {
        let items = self.items();
        let rows: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, i)| matches!(i, Item::Row(_)))
            .map(|(i, _)| i)
            .collect();
        if rows.is_empty() {
            return Outcome::Stay;
        }
        let at = rows.iter().position(|&i| i == self.selected).unwrap_or(0);
        let next = if down {
            (at + 1) % rows.len()
        } else {
            (at + rows.len() - 1) % rows.len()
        };
        self.selected = rows[next];
        Outcome::Stay
    }

    // ----- view ------------------------------------------------------------------------------

    pub fn view(&self) -> SwitcherView {
        SwitcherView {
            repo: self
                .seed
                .root
                .trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default()
                .to_owned(),
            chip: self.seed.chip.clone(),
            query: self.query.clone(),
            body: self.body(),
        }
    }

    fn body(&self) -> SwitcherBody {
        match &self.stage {
            Stage::Browse => {
                let Some(_) = &self.branches else {
                    return SwitcherBody::Loading;
                };
                let rows: Vec<SwitcherRow> = self
                    .items()
                    .into_iter()
                    .map(|item| match item {
                        Item::Heading(t) => SwitcherRow::Heading(t.to_owned()),
                        Item::Row(r) => SwitcherRow::Branch {
                            open_tab: r.is_branch() && r.tab().is_some(),
                            label: r.label,
                            detail: r.detail,
                            marked: r.marked,
                        },
                    })
                    .collect();
                let selected = (!rows.is_empty()).then(|| self.selected.min(rows.len() - 1));
                SwitcherBody::List { rows, selected }
            }
            Stage::Working(Request::Switch(b)) => SwitcherBody::Working {
                text: format!("Switching to {b}…"),
            },
            Stage::Working(Request::Worktree(b)) => SwitcherBody::Working {
                text: format!("Opening a worktree for {b}…"),
            },
            Stage::Confirm { text, selected, .. } => SwitcherBody::Notice {
                text: text.clone(),
                error: false,
                items: self.notice_items().into_iter().map(|(i, _)| i).collect(),
                selected: *selected,
            },
            Stage::Failed {
                request,
                error,
                selected,
            } => SwitcherBody::Notice {
                text: self.failure_text(request, error),
                error: true,
                items: self.notice_items().into_iter().map(|(i, _)| i).collect(),
                selected: *selected,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn sid() -> SessionId {
        SessionId(7)
    }

    fn seed() -> Seed {
        Seed {
            session: sid(),
            root: "/src/api".into(),
            chip: GitChip {
                label: "main".into(),
                changed: 0,
                ahead: 0,
                behind: 0,
            },
            kind: SessionKind::Native,
            home: None,
        }
    }

    fn local(name: &str, current: bool, worktree: Option<&str>) -> GitBranch {
        GitBranch {
            name: name.into(),
            current,
            worktree: worktree.map(str::to_owned),
        }
    }

    fn tree(path: &str, branch: Option<&str>, main: bool) -> GitWorktree {
        GitWorktree {
            path: path.into(),
            branch: branch.map(str::to_owned),
            head: "a1b2c3d".into(),
            main,
        }
    }

    fn answer() -> Branches {
        Branches {
            local: vec![
                local("main", true, Some("/src/api")),
                local("feature/api", false, Some("/src/api.worktrees/feature-api")),
                local("fix/login", false, None),
            ],
            remote: vec![
                "origin/main".into(),
                "origin/fix/login".into(),
                "origin/release".into(),
            ],
            worktrees: vec![
                tree("/src/api", Some("main"), true),
                tree("/src/api.worktrees/feature-api", Some("feature/api"), false),
                tree("/src/api.worktrees/detached", None, false),
            ],
        }
    }

    fn open() -> Switcher {
        let mut sw = Switcher::new(seed());
        sw.set_branches(answer());
        sw
    }

    fn type_text(sw: &mut Switcher, text: &str) {
        for c in text.chars() {
            sw.key(&Key::Char(c.to_string()), NONE);
        }
    }

    fn list(sw: &Switcher) -> (Vec<SwitcherRow>, Option<usize>) {
        match sw.view().body {
            SwitcherBody::List { rows, selected } => (rows, selected),
            other => panic!("not a list: {other:?}"),
        }
    }

    fn labels(sw: &Switcher) -> Vec<String> {
        list(sw)
            .0
            .into_iter()
            .map(|r| match r {
                SwitcherRow::Heading(t) => format!("# {t}"),
                SwitcherRow::Branch { label, .. } => label,
            })
            .collect()
    }

    fn select(sw: &mut Switcher, label: &str) {
        for _ in 0..12 {
            let (rows, selected) = list(sw);
            let at = selected.unwrap();
            if matches!(&rows[at], SwitcherRow::Branch { label: l, .. } if l == label) {
                return;
            }
            sw.key(&Key::Down, NONE);
        }
        panic!("no row {label}");
    }

    fn error(kind: GitErrorKind, message: &str) -> Result<String, GitError> {
        Err(GitError {
            kind,
            message: message.into(),
        })
    }

    #[test]
    fn it_is_loading_until_the_answer_arrives() {
        let mut sw = Switcher::new(seed());
        assert_eq!(sw.view().body, SwitcherBody::Loading);
        assert_eq!(sw.key(&Key::Enter, NONE), Outcome::Stay);
        assert_eq!(sw.key(&Key::Escape, NONE), Outcome::Close);
        sw.set_branches(answer());
        assert!(matches!(sw.view().body, SwitcherBody::List { .. }));
    }

    #[test]
    fn the_title_is_the_repository_and_the_branch() {
        let v = open().view();
        assert_eq!(v.repo, "api");
        assert_eq!(v.chip.label, "main");
    }

    #[test]
    fn sections_hide_remote_duplicates_of_local_branches() {
        let sw = open();
        assert_eq!(
            labels(&sw),
            [
                "# Local",
                "main",
                "feature/api",
                "fix/login",
                "# Remote",
                "origin/release",
                "# Worktrees",
                "/src/api",
                "/src/api.worktrees/feature-api",
                "/src/api.worktrees/detached",
            ]
        );
    }

    #[test]
    fn rows_carry_their_marks_and_details() {
        let (rows, _) = list(&open());
        let branch = |i: usize| match &rows[i] {
            SwitcherRow::Branch {
                detail,
                marked,
                open_tab,
                ..
            } => (detail.clone(), *marked, *open_tab),
            other => panic!("{other:?}"),
        };
        assert_eq!(branch(1), (String::new(), true, false), "current");
        assert_eq!(
            branch(2),
            ("/src/api.worktrees/feature-api".into(), false, true)
        );
        assert_eq!(branch(3), (String::new(), false, true));
        assert_eq!(branch(5), (String::new(), false, true));
        assert_eq!(branch(7), ("main".into(), true, false), "own worktree");
        assert_eq!(branch(9), ("a1b2c3d".into(), false, false), "detached");
    }

    #[test]
    fn the_first_actionable_row_starts_selected() {
        let (rows, selected) = list(&open());
        let SwitcherRow::Branch { label, .. } = &rows[selected.unwrap()] else {
            panic!("selected a heading");
        };
        assert_eq!(label, "feature/api");
    }

    #[test]
    fn arrows_skip_headings_and_wrap() {
        let mut sw = open();
        let mut seen = Vec::new();
        for _ in 0..7 {
            let (rows, selected) = list(&sw);
            let SwitcherRow::Branch { label, .. } = &rows[selected.unwrap()] else {
                panic!("selected a heading");
            };
            seen.push(label.clone());
            sw.key(&Key::Down, NONE);
        }
        assert_eq!(
            seen[..4],
            ["feature/api", "fix/login", "origin/release", "/src/api"]
        );
        assert_eq!(seen[5], "/src/api.worktrees/detached");
        assert_eq!(seen[6], "main");
        sw.key(&Key::Up, NONE);
        let (rows, selected) = list(&sw);
        let SwitcherRow::Branch { label, .. } = &rows[selected.unwrap()] else {
            panic!();
        };
        assert_eq!(label, "main");
        sw.key(&Key::Up, NONE);
        let (rows, selected) = list(&sw);
        let SwitcherRow::Branch { label, .. } = &rows[selected.unwrap()] else {
            panic!();
        };
        assert_eq!(label, "/src/api.worktrees/detached");
    }

    #[test]
    fn the_search_filters_every_section_ignoring_case() {
        let mut sw = open();
        type_text(&mut sw, "FEAT");
        assert_eq!(
            labels(&sw),
            [
                "# Local",
                "feature/api",
                "# Worktrees",
                "/src/api.worktrees/feature-api",
            ]
        );
        type_text(&mut sw, "zzz");
        assert!(list(&sw).0.is_empty());
        assert_eq!(list(&sw).1, None);
        assert_eq!(sw.key(&Key::Enter, NONE), Outcome::Stay);
        for _ in 0..7 {
            sw.key(&Key::Backspace, NONE);
        }
        assert_eq!(labels(&sw).len(), 10);
    }

    #[test]
    fn enter_on_the_current_branch_does_nothing() {
        let mut sw = open();
        sw.key(&Key::Up, NONE);
        select(&mut sw, "main");
        assert_eq!(sw.key(&Key::Enter, NONE), Outcome::Stay);
        assert_eq!(sw.key(&Key::Enter, CTRL), Outcome::Stay);
        assert!(matches!(sw.view().body, SwitcherBody::List { .. }));
    }

    #[test]
    fn enter_on_a_local_branch_switches() {
        let mut sw = open();
        select(&mut sw, "fix/login");
        assert_eq!(
            sw.key(&Key::Enter, NONE),
            Outcome::Request(Action::GitSwitch {
                session: sid(),
                branch: "fix/login".into(),
                forced: false
            })
        );
        assert_eq!(
            sw.view().body,
            SwitcherBody::Working {
                text: "Switching to fix/login…".into()
            }
        );
    }

    #[test]
    fn enter_on_a_remote_branch_switches_with_the_remote_name() {
        let mut sw = open();
        select(&mut sw, "origin/release");
        assert_eq!(
            sw.key(&Key::Enter, NONE),
            Outcome::Request(Action::GitSwitch {
                session: sid(),
                branch: "origin/release".into(),
                forced: false
            })
        );
    }

    #[test]
    fn enter_on_a_branch_in_another_worktree_opens_a_tab_there() {
        let mut sw = open();
        select(&mut sw, "feature/api");
        let tab = Outcome::Run(Action::OpenWorktreeTab {
            session: sid(),
            path: "/src/api.worktrees/feature-api".into(),
        });
        assert_eq!(sw.key(&Key::Enter, NONE), tab);
        assert_eq!(sw.key(&Key::Enter, CTRL), tab);
        assert!(matches!(sw.view().body, SwitcherBody::List { .. }));
    }

    #[test]
    fn enter_on_a_worktree_row_opens_a_tab() {
        let mut sw = open();
        select(&mut sw, "/src/api.worktrees/detached");
        assert_eq!(
            sw.key(&Key::Enter, NONE),
            Outcome::Run(Action::OpenWorktreeTab {
                session: sid(),
                path: "/src/api.worktrees/detached".into()
            })
        );
    }

    #[test]
    fn ctrl_enter_makes_a_worktree_when_the_branch_has_none() {
        let mut sw = open();
        select(&mut sw, "fix/login");
        assert_eq!(
            sw.key(&Key::Enter, CTRL),
            Outcome::Request(Action::GitWorktree {
                session: sid(),
                branch: "fix/login".into()
            })
        );
        assert_eq!(
            sw.view().body,
            SwitcherBody::Working {
                text: "Opening a worktree for fix/login…".into()
            }
        );
        let ok = Ok("/src/api.worktrees/fix-login".to_owned());
        assert_eq!(
            sw.done(sid(), &ok),
            Some(Outcome::Run(Action::OpenWorktreeTab {
                session: sid(),
                path: "/src/api.worktrees/fix-login".into()
            }))
        );
    }

    #[test]
    fn the_open_as_tab_button_is_ctrl_enter_and_a_click_is_enter() {
        let mut sw = open();
        let index = |sw: &Switcher, label: &str| {
            list(sw)
                .0
                .iter()
                .position(|r| matches!(r, SwitcherRow::Branch { label: l, .. } if l == label))
                .unwrap()
        };
        let at = index(&sw, "origin/release");
        assert_eq!(
            sw.click_tab(at),
            Outcome::Request(Action::GitWorktree {
                session: sid(),
                branch: "origin/release".into()
            })
        );
        let mut sw = open();
        let at = index(&sw, "fix/login");
        assert!(matches!(
            sw.click(at),
            Outcome::Request(Action::GitSwitch { .. })
        ));
        let mut sw = open();
        assert_eq!(sw.click(0), Outcome::Stay, "a heading");
    }

    #[test]
    fn a_working_switcher_only_answers_to_escape() {
        let mut sw = open();
        select(&mut sw, "fix/login");
        sw.key(&Key::Enter, NONE);
        for key in [Key::Enter, Key::Down, Key::Char("x".into()), Key::Backspace] {
            assert_eq!(sw.key(&key, NONE), Outcome::Stay);
        }
        sw.insert_text("abc");
        assert_eq!(sw.view().query, "");
        assert_eq!(sw.click(0), Outcome::Stay);
        assert_eq!(sw.key(&Key::Escape, NONE), Outcome::Close);
    }

    #[test]
    fn a_successful_switch_closes_with_git_s_message() {
        let mut sw = open();
        select(&mut sw, "fix/login");
        sw.key(&Key::Enter, NONE);
        assert_eq!(
            sw.done(sid(), &Ok("Switched to branch 'fix/login'".into())),
            Some(Outcome::Run(Action::Notify(
                "Switched to branch 'fix/login'".into()
            )))
        );
    }

    #[test]
    fn an_answer_nobody_waits_for_is_not_taken() {
        let mut sw = open();
        assert_eq!(sw.done(sid(), &Ok("x".into())), None);
        select(&mut sw, "fix/login");
        sw.key(&Key::Enter, NONE);
        assert_eq!(sw.done(SessionId(9), &Ok("x".into())), None);
    }

    fn failed(kind: GitErrorKind, message: &str) -> Switcher {
        let mut sw = open();
        select(&mut sw, "fix/login");
        sw.key(&Key::Enter, NONE);
        assert_eq!(sw.done(sid(), &error(kind, message)), Some(Outcome::Stay));
        sw
    }

    fn notice(sw: &Switcher) -> (String, bool, Vec<String>) {
        match sw.view().body {
            SwitcherBody::Notice {
                text, error, items, ..
            } => (text, error, items.into_iter().map(|i| i.label).collect()),
            other => panic!("not a notice: {other:?}"),
        }
    }

    #[test]
    fn uncommitted_changes_offer_the_branch_as_a_worktree_tab() {
        let mut sw = failed(GitErrorKind::Uncommitted { changed: 3 }, "ignored");
        assert_eq!(
            notice(&sw),
            (
                "3 uncommitted changes in this folder. MENEL does not stash them.".into(),
                true,
                vec!["Open fix/login as worktree tab".into()]
            )
        );
        assert_eq!(
            sw.key(&Key::Enter, NONE),
            Outcome::Request(Action::GitWorktree {
                session: sid(),
                branch: "fix/login".into()
            })
        );
        assert!(matches!(sw.view().body, SwitcherBody::Working { .. }));
    }

    #[test]
    fn one_uncommitted_change_is_singular() {
        let sw = failed(GitErrorKind::Uncommitted { changed: 1 }, "");
        assert!(notice(&sw).0.starts_with("1 uncommitted change in"));
    }

    #[test]
    fn a_branch_checked_out_elsewhere_offers_that_worktree() {
        let mut sw = failed(
            GitErrorKind::CheckedOutElsewhere {
                path: "/src/api.worktrees/fix-login".into(),
            },
            "",
        );
        assert_eq!(
            notice(&sw),
            (
                "fix/login is checked out in /src/api.worktrees/fix-login.".into(),
                true,
                vec!["Open that worktree".into()]
            )
        );
        assert_eq!(
            sw.key(&Key::Enter, NONE),
            Outcome::Run(Action::OpenWorktreeTab {
                session: sid(),
                path: "/src/api.worktrees/fix-login".into()
            })
        );
    }

    #[test]
    fn other_errors_show_the_message_and_only_escape_closes() {
        for kind in [
            GitErrorKind::NotFound,
            GitErrorKind::Timeout,
            GitErrorKind::Failed,
        ] {
            let mut sw = failed(kind, "fatal: something");
            assert_eq!(notice(&sw), ("fatal: something".into(), true, vec![]));
            assert_eq!(sw.key(&Key::Enter, NONE), Outcome::Stay);
            assert_eq!(sw.key(&Key::Down, NONE), Outcome::Stay);
            assert_eq!(sw.key(&Key::Escape, NONE), Outcome::Close);
        }
        let sw = failed(GitErrorKind::Timeout, " ");
        assert_eq!(notice(&sw).0, "Git did not answer in time.");
    }

    #[test]
    fn the_agent_confirmation_waits_for_switch_anyway() {
        let mut sw = open();
        select(&mut sw, "fix/login");
        sw.key(&Key::Enter, NONE);
        sw.confirm("claude is working in this folder (api › main).".into());
        assert_eq!(
            sw.view().body,
            SwitcherBody::Notice {
                text: "claude is working in this folder (api › main).".into(),
                error: false,
                items: vec![
                    PaletteItem {
                        label: "Switch anyway".into(),
                        hint: "Enter".into()
                    },
                    PaletteItem {
                        label: "Cancel".into(),
                        hint: "Esc".into()
                    },
                ],
                selected: 0,
            }
        );
        assert_eq!(
            sw.key(&Key::Enter, NONE),
            Outcome::Request(Action::GitSwitch {
                session: sid(),
                branch: "fix/login".into(),
                forced: true
            })
        );
        assert!(matches!(sw.view().body, SwitcherBody::Working { .. }));
    }

    #[test]
    fn cancelling_the_confirmation_returns_to_the_list() {
        for cancel in [
            |sw: &mut Switcher| sw.key(&Key::Escape, NONE),
            |sw: &mut Switcher| {
                sw.key(&Key::Down, NONE);
                sw.key(&Key::Enter, NONE)
            },
            |sw: &mut Switcher| sw.click(1),
        ] {
            let mut sw = open();
            select(&mut sw, "fix/login");
            sw.key(&Key::Enter, NONE);
            sw.confirm("busy".into());
            assert_eq!(cancel(&mut sw), Outcome::Stay);
            assert!(matches!(sw.view().body, SwitcherBody::List { .. }));
        }
    }

    #[test]
    fn confirm_only_applies_to_a_pending_switch() {
        let mut sw = open();
        sw.confirm("busy".into());
        assert!(matches!(sw.view().body, SwitcherBody::List { .. }));
    }

    #[test]
    fn the_busy_message_names_the_first_agent_and_counts_the_rest() {
        let agent = |kind: &str, session: &str, waiting| BusyAgent {
            kind: kind.into(),
            session: session.into(),
            waiting,
        };
        assert_eq!(busy_message(&[]), "");
        assert_eq!(
            busy_message(&[agent("claude", "api › main", false)]),
            "claude is working in this folder (api › main). Switching branches changes the files under it."
        );
        let two = [agent("codex", "web", true), agent("claude", "api", false)];
        assert_eq!(
            busy_message(&two),
            "codex is waiting for input in this folder (web) +1 more. Switching branches changes the files under it."
        );
    }

    #[test]
    fn same_path_ignores_separators_trailing_slashes_and_drive_case() {
        assert!(same_path("/src/api/", "/src/api"));
        assert!(same_path("C:\\src\\api", "c:/src/api"));
        assert!(!same_path("/src/api", "/src/Api"));
        assert!(!same_path("/src/api", "/src/api2"));
    }
}
