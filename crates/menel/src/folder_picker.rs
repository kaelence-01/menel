//! State and key handling of the folder picker (ADR-0025), a mode of the palette. Pure: the app
//! reads the folders on worker threads (`folder_io`), feeds the answers back and runs the
//! [`Action`]s; `view::folder` draws [`FolderPicker::view`].

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::folder_io::Listing;
use crate::folders::{self, Place, System};
use crate::input::{Key, Mods};
use crate::palette::{Action, Outcome};
use crate::shells;
use crate::view::vm::{FolderHit, FolderNote, FolderRow, FolderRowKind, FolderView};

const MAX_PLACES: usize = 6;
/// First characters of the names shown only when the filter starts with one of them.
const HIDDEN: [char; 2] = ['.', '$'];

/// What the chosen folder is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickFor {
    /// A new session; `shell` is the one the palette would have used without a folder.
    Session {
        shell: String,
    },
    Workspace,
    Root,
    SessionFolder,
}

/// What the app tells the picker when it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seed {
    pub purpose: PickFor,
    /// The systems to switch between; one or none means no switch.
    pub systems: Vec<System>,
    pub system: System,
    /// `None` starts in the home of `system`.
    pub dir: Option<String>,
    /// The system cannot change.
    pub fixed: bool,
    /// The `shell` of a session started in [`System::Native`].
    pub native_shell: String,
    /// Folders worth offering, of any system.
    pub places: Vec<Place>,
    pub os: String,
}

/// A folder the app must list on a worker thread; the answer goes to
/// [`FolderPicker::set_listing`] with the same `ticket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRequest {
    pub ticket: u64,
    pub system: System,
    /// `None` is the home of `system`.
    pub dir: Option<String>,
}

/// Tickets are global so that the answer of a picker that was closed never matches a new one.
fn next_ticket() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Systems compare as the user sees them: the distro ignoring case, `Wsl("")` apart.
type SysKey = (bool, String);

fn sys_key(system: &System) -> SysKey {
    match system {
        System::Native => (false, String::new()),
        System::Wsl(d) => (true, d.to_lowercase()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Moves the picker to the folder when it arrives.
    Nav,
    /// Only fills the cache: the folder a typed path points into.
    Typed,
}

#[derive(Debug, Clone)]
struct Pending {
    ticket: u64,
    kind: Kind,
    system: System,
    dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Dest {
    Dir(String),
    Switch(System, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    label: String,
    detail: String,
    kind: FolderRowKind,
    dest: Dest,
    /// For `Up`: the name of the folder being left, so it is selected afterwards.
    came: Option<String>,
}

/// What the query means right now.
struct Resolved {
    filter: String,
    typed: bool,
    /// The typed path came from another system and was converted.
    moved: bool,
    /// The typed path is in another system that this one cannot reach.
    refused: Option<Place>,
    /// The folder a typed path points into, and the typed folder itself, in this system.
    base: Option<String>,
    full: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FolderPicker {
    purpose: PickFor,
    systems: Vec<System>,
    fixed: bool,
    native_shell: String,
    known: Vec<Place>,
    os: String,
    system: System,
    /// The folder shown, always a listed one; `None` until the first listing of this system.
    at: Option<String>,
    query: String,
    selected: Option<usize>,
    came_from: Option<String>,
    cache: HashMap<(SysKey, String), Result<Listing, String>>,
    homes: HashMap<SysKey, String>,
    /// Systems that answered a listing, to tell a distro that is starting from a slow folder.
    started: HashSet<SysKey>,
    pending: Option<Pending>,
    /// Why the last navigation failed.
    error: Option<String>,
    fell_back: bool,
}

fn out(request: Option<ListRequest>) -> Outcome {
    request.map_or(Outcome::Stay, |r| Outcome::Request(Action::ListFolder(r)))
}

fn wsl_shell(distro: &str) -> String {
    if distro.is_empty() {
        "wsl".to_owned()
    } else {
        format!("wsl:{distro}")
    }
}

impl FolderPicker {
    pub fn new(seed: Seed) -> (Self, ListRequest) {
        let mut picker = Self {
            purpose: seed.purpose,
            systems: seed.systems,
            fixed: seed.fixed,
            native_shell: seed.native_shell,
            known: seed.places,
            os: seed.os,
            system: seed.system,
            at: None,
            query: String::new(),
            selected: None,
            came_from: None,
            cache: HashMap::new(),
            homes: HashMap::new(),
            started: HashSet::new(),
            pending: None,
            error: None,
            fell_back: false,
        };
        let request = picker.ask(Kind::Nav, seed.dir);
        (picker, request)
    }

    // ----- requests --------------------------------------------------------------------------

    fn ask(&mut self, kind: Kind, dir: Option<String>) -> ListRequest {
        let ticket = next_ticket();
        self.pending = Some(Pending {
            ticket,
            kind,
            system: self.system.clone(),
            dir: dir.clone(),
        });
        ListRequest {
            ticket,
            system: self.system.clone(),
            dir,
        }
    }

    fn cached(&self, dir: &str) -> Option<&Result<Listing, String>> {
        self.cache.get(&(sys_key(&self.system), dir.to_owned()))
    }

    fn listed(&self, dir: &str) -> Option<&Listing> {
        self.cached(dir).and_then(|r| r.as_ref().ok())
    }

    /// A named distro for the default one, as the switch lists them.
    fn canonical(&self, system: System) -> System {
        match system {
            System::Wsl(d) if d.is_empty() => self
                .systems
                .iter()
                .find(|s| matches!(s, System::Wsl(_)))
                .cloned()
                .unwrap_or(System::Wsl(d)),
            s => s,
        }
    }

    /// Goes to `dir` of `system` (the home when `None`), clearing the query. Answers from the
    /// cache when it can.
    fn go_to(
        &mut self,
        system: System,
        dir: Option<String>,
        came_from: Option<String>,
    ) -> Option<ListRequest> {
        let system = self.canonical(system);
        if !system.same(&self.system) {
            self.system = system;
            self.at = None;
        }
        self.query.clear();
        self.selected = None;
        self.came_from = came_from;
        self.error = None;
        let dir = dir
            .or_else(|| self.homes.get(&sys_key(&self.system)).cloned())
            .map(|d| folders::normalize(&self.system, &d, &self.os));
        if let Some(d) = &dir {
            match self.cached(d) {
                Some(Ok(_)) => {
                    self.at = dir;
                    self.pending = None;
                    return None;
                }
                Some(Err(_)) => {
                    self.cache.remove(&(sys_key(&self.system), d.clone()));
                }
                None => {}
            }
        }
        Some(self.ask(Kind::Nav, dir))
    }

    /// Asks for the folder a typed path points into when it is not known yet, and forgets a typed
    /// request the query no longer needs.
    fn sync(&mut self) -> Option<ListRequest> {
        let wanted = self.resolve().base;
        let Some(base) = wanted else {
            if self.pending.as_ref().is_some_and(|p| p.kind == Kind::Typed) {
                self.pending = None;
            }
            // The typed request may have replaced the first listing: ask for it again.
            if self.at.is_none() && self.pending.is_none() && self.error.is_none() {
                return Some(self.ask(Kind::Nav, None));
            }
            return None;
        };
        if self.cached(&base).is_some() {
            if self.pending.as_ref().is_some_and(|p| p.kind == Kind::Typed) {
                self.pending = None;
            }
            return None;
        }
        let asked = self
            .pending
            .as_ref()
            .is_some_and(|p| p.kind == Kind::Typed && p.dir.as_deref() == Some(base.as_str()));
        (!asked).then(|| self.ask(Kind::Typed, Some(base)))
    }

    /// The worker's answer to a [`ListRequest`]. One with a ticket other than the last request's
    /// is dropped.
    pub fn set_listing(&mut self, ticket: u64, result: Result<Listing, String>) -> Outcome {
        let Some(pending) = self.pending.take_if(|p| p.ticket == ticket) else {
            return Outcome::Stay;
        };
        match result {
            Ok(listing) => {
                let key = sys_key(&listing.place.system);
                if let Some(home) = &listing.home {
                    self.homes.insert(key.clone(), home.clone());
                }
                self.started.insert(key.clone());
                if pending.system == System::Wsl(String::new())
                    && self.system == System::Wsl(String::new())
                {
                    self.system = listing.place.system.clone();
                }
                let dir = listing.place.dir.clone();
                self.cache.insert((key, dir.clone()), Ok(listing));
                if pending.kind == Kind::Nav {
                    self.at = Some(dir);
                    self.selected = None;
                }
            }
            Err(e) if pending.kind == Kind::Nav => {
                if self.at.is_none() && pending.dir.is_some() && !self.fell_back {
                    self.fell_back = true;
                    self.error = Some(e);
                    return out(Some(self.ask(Kind::Nav, None)));
                }
                self.error = Some(e);
            }
            Err(e) => {
                if let Some(dir) = pending.dir {
                    self.cache.insert((sys_key(&pending.system), dir), Err(e));
                }
            }
        }
        out(self.sync())
    }

    // ----- the query -------------------------------------------------------------------------

    fn resolve(&self) -> Resolved {
        let query = self.query.trim();
        let plain = || Resolved {
            filter: query.to_owned(),
            typed: false,
            moved: false,
            refused: None,
            base: None,
            full: None,
        };
        let home = self.homes.get(&sys_key(&self.system)).map(String::as_str);
        let Some(place) = folders::parse(query, &self.system, home, &self.os) else {
            return plain();
        };
        let Some(seen) = folders::seen_from(&place, &self.system, &self.os) else {
            return Resolved {
                filter: String::new(),
                typed: true,
                moved: false,
                refused: Some(place),
                base: None,
                full: None,
            };
        };
        let rest = folders::split_typed(query).1;
        let whole = matches!(rest, "" | "." | "..");
        let parent = folders::parent(&self.system, &seen, &self.os);
        let (base, filter) = match (whole, parent) {
            (false, Some(parent)) => (parent, folders::last(&seen).to_owned()),
            _ => (seen.clone(), String::new()),
        };
        Resolved {
            filter,
            typed: true,
            moved: !place.system.same(&self.system),
            refused: None,
            base: Some(base),
            full: Some(seen),
        }
    }

    /// The listing whose folders are shown: the typed folder's, else the one navigated to.
    fn view_listing(&self, r: &Resolved) -> Option<&Listing> {
        if r.typed {
            return r.base.as_deref().and_then(|b| self.listed(b));
        }
        self.at.as_deref().and_then(|a| self.listed(a))
    }

    /// The folder the crumbs and `Up` start from.
    fn view_dir(&self, r: &Resolved) -> Option<String> {
        self.view_listing(r)
            .map(|l| l.place.dir.clone())
            .or_else(|| self.at.clone())
    }

    fn windows_native(&self) -> bool {
        self.system == System::Native && self.os == "windows"
    }

    fn same_name(&self, a: &str, b: &str) -> bool {
        if self.windows_native() {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    }

    fn can_switch(&self) -> bool {
        !self.fixed && self.systems.len() > 1
    }

    fn label(&self, system: &System) -> String {
        let session = matches!(self.purpose, PickFor::Session { .. });
        if session
            && *system == System::Native
            && self.os == "windows"
            && matches!(self.native_shell.as_str(), "powershell" | "pwsh" | "cmd")
        {
            return shells::label(&self.native_shell);
        }
        system.label(&self.os)
    }

    // ----- rows ------------------------------------------------------------------------------

    fn rows(&self, r: &Resolved) -> Vec<Row> {
        if let Some(other) = &r.refused {
            if self.fixed {
                return Vec::new();
            }
            let system = self.canonical(other.system.clone());
            return vec![Row {
                label: format!("Switch to {}", self.label(&system)),
                detail: String::new(),
                kind: FolderRowKind::Switch,
                dest: Dest::Switch(system, other.dir.clone()),
                came: None,
            }];
        }
        let Some(listing) = self.view_listing(r) else {
            return Vec::new();
        };
        let dir = &listing.place.dir;
        let filter = r.filter.to_lowercase();
        let mut rows = Vec::new();
        if filter.is_empty()
            && let Some(up) = folders::parent(&self.system, dir, &self.os)
        {
            rows.push(Row {
                label: "..".to_owned(),
                detail: String::new(),
                kind: FolderRowKind::Up,
                dest: Dest::Dir(up),
                came: Some(folders::last(dir).to_owned()),
            });
        }
        // `$` too: `$Recycle.Bin` and the like would be the first rows of a Windows drive.
        let hidden = filter.starts_with(HIDDEN);
        let mut shown: Vec<_> = listing
            .folders
            .iter()
            .filter(|f| {
                (hidden || !f.name.starts_with(HIDDEN)) && f.name.to_lowercase().contains(&filter)
            })
            .collect();
        if r.typed && !filter.is_empty() {
            shown.sort_by_key(|f| !f.name.to_lowercase().starts_with(&filter));
        }
        let mut dirs = Vec::new();
        for f in shown {
            let path = folders::join(&self.system, dir, &f.name, &self.os);
            rows.push(Row {
                label: f.name.clone(),
                detail: if f.workspace { "menel.toml" } else { "" }.to_owned(),
                kind: FolderRowKind::Folder,
                dest: Dest::Dir(path.clone()),
                came: None,
            });
            dirs.push(path);
        }
        if !r.typed && !filter.is_empty() {
            for place in self.known.iter().filter(|p| p.system.same(&self.system)) {
                let name = folders::last(&place.dir);
                if !name.to_lowercase().contains(&filter)
                    || dirs.iter().any(|d| self.same_name(d, &place.dir))
                {
                    continue;
                }
                dirs.push(place.dir.clone());
                rows.push(Row {
                    label: name.to_owned(),
                    detail: place.dir.clone(),
                    kind: FolderRowKind::Folder,
                    dest: Dest::Dir(place.dir.clone()),
                    came: None,
                });
            }
        }
        rows
    }

    fn selection(&self, rows: &[Row]) -> Option<usize> {
        if let Some(i) = self.selected.filter(|&i| i < rows.len()) {
            return Some(i);
        }
        let came = self.came_from.as_deref().and_then(|name| {
            rows.iter()
                .position(|r| r.kind == FolderRowKind::Folder && r.label == name)
        });
        came.or_else(|| rows.iter().position(|r| r.kind != FolderRowKind::Up))
    }

    /// The folder `Ctrl+Enter` would choose.
    fn target(&self, r: &Resolved) -> Option<String> {
        if self.pending.is_some() || r.refused.is_some() {
            return None;
        }
        let dir = if r.typed {
            let base = r.base.as_deref()?;
            match self.cached(base)? {
                Ok(l) if r.filter.is_empty() => Some(l.place.dir.clone()),
                Ok(l) => l
                    .folders
                    .iter()
                    .find(|f| self.same_name(&f.name, &r.filter))
                    .map(|f| folders::join(&self.system, &l.place.dir, &f.name, &self.os)),
                // The folder could not be listed: the typed path is still what the user asked for.
                Err(_) => r.full.clone(),
            }
        } else {
            self.at.clone()
        };
        dir.filter(|d| !(self.windows_native() && d.is_empty()))
    }

    // ----- places ----------------------------------------------------------------------------

    /// The shortcuts under the filter: label and folder (`None` is the home).
    fn place_buttons(&self) -> Vec<(String, Option<String>)> {
        let home = self.homes.get(&sys_key(&self.system)).cloned();
        let mut out = vec![("Home".to_owned(), home.clone())];
        let mut seen_dirs: Vec<&str> = Vec::new();
        let mut seen_labels: Vec<&str> = vec!["Home"];
        for place in self.known.iter().filter(|p| p.system.same(&self.system)) {
            let label = folders::last(&place.dir);
            let is_home = home.as_deref() == Some(place.dir.as_str());
            if out.len() > MAX_PLACES
                || label.is_empty()
                || is_home
                || seen_dirs.contains(&place.dir.as_str())
                || seen_labels.contains(&label)
            {
                continue;
            }
            seen_dirs.push(&place.dir);
            seen_labels.push(label);
            out.push((label.to_owned(), Some(place.dir.clone())));
        }
        match &self.system {
            System::Native if self.os == "windows" => {
                let drives = self.cache.get(&(sys_key(&System::Native), String::new()));
                match drives {
                    Some(Ok(l)) => out.extend(l.folders.iter().map(|f| {
                        let dir = format!("{}\\", f.name);
                        (dir.clone(), Some(dir))
                    })),
                    _ => out.push(("This PC".to_owned(), Some(String::new()))),
                }
            }
            System::Native => out.push(("/".to_owned(), Some("/".to_owned()))),
            System::Wsl(_) => {
                out.push(("/".to_owned(), Some("/".to_owned())));
                out.push(("C: from WSL".to_owned(), Some("/mnt/c".to_owned())));
            }
        }
        out
    }

    pub fn add_places(&mut self, places: Vec<Place>) {
        for place in places {
            if !self.known.contains(&place) {
                self.known.push(place);
            }
        }
    }

    /// Distros can arrive after the picker opened.
    pub fn set_systems(&mut self, systems: Vec<System>) {
        if !self.fixed {
            self.systems = systems;
        }
    }

    // ----- input -----------------------------------------------------------------------------

    pub fn key(&mut self, key: &Key, mods: Mods) -> Outcome {
        match key {
            Key::Enter if mods.ctrl => self.choose(),
            Key::Enter => self.enter(),
            Key::Up => self.step(false),
            Key::Down => self.step(true),
            Key::Tab => self.cycle(!mods.shift),
            Key::Backspace => self.backspace(),
            Key::Char(s) if !mods.ctrl && !mods.alt => self.insert_text(s),
            _ => Outcome::Stay,
        }
    }

    /// Appends committed text (IME, paste) to the query.
    pub fn insert_text(&mut self, text: &str) -> Outcome {
        self.query.extend(text.chars().filter(|c| !c.is_control()));
        self.edited()
    }

    fn edited(&mut self) -> Outcome {
        self.selected = None;
        self.came_from = None;
        self.error = None;
        out(self.sync())
    }

    fn backspace(&mut self) -> Outcome {
        if self.query.pop().is_some() {
            return self.edited();
        }
        let r = self.resolve();
        let Some(dir) = self.view_dir(&r) else {
            return Outcome::Stay;
        };
        match folders::parent(&self.system, &dir, &self.os) {
            Some(up) => {
                let came = folders::last(&dir).to_owned();
                out(self.go_to(self.system.clone(), Some(up), Some(came)))
            }
            None => Outcome::Stay,
        }
    }

    fn step(&mut self, down: bool) -> Outcome {
        let r = self.resolve();
        let rows = self.rows(&r);
        let n = rows.len();
        if n == 0 {
            return Outcome::Stay;
        }
        self.selected = Some(match (self.selection(&rows), down) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, true) => 0,
            (None, false) => n - 1,
        });
        Outcome::Stay
    }

    fn enter(&mut self) -> Outcome {
        let r = self.resolve();
        if self.pending.is_some() && r.refused.is_none() {
            return Outcome::Stay;
        }
        let rows = self.rows(&r);
        if let Some(i) = self.selection(&rows) {
            return self.open(&rows[i]);
        }
        if r.filter.is_empty() || r.typed {
            self.choose()
        } else {
            Outcome::Stay
        }
    }

    fn open(&mut self, row: &Row) -> Outcome {
        match &row.dest {
            Dest::Dir(dir) => {
                out(self.go_to(self.system.clone(), Some(dir.clone()), row.came.clone()))
            }
            Dest::Switch(system, dir) => out(self.go_to(system.clone(), Some(dir.clone()), None)),
        }
    }

    /// `Tab` and `Shift+Tab`: the next or previous system, in the same folder when it can reach it.
    fn cycle(&mut self, forward: bool) -> Outcome {
        if !self.can_switch() {
            return Outcome::Stay;
        }
        let n = self.systems.len();
        let at = self.system_index();
        let next = if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        };
        self.switch_to(self.systems[next].clone())
    }

    fn system_index(&self) -> usize {
        let wanted = self.canonical(self.system.clone());
        self.systems
            .iter()
            .position(|s| s.same(&wanted))
            .unwrap_or(0)
    }

    fn switch_to(&mut self, system: System) -> Outcome {
        if system.same(&self.system) {
            return Outcome::Stay;
        }
        let dir = self.at.as_ref().and_then(|at| {
            let place = Place {
                system: self.system.clone(),
                dir: at.clone(),
            };
            folders::seen_from(&place, &system, &self.os)
        });
        out(self.go_to(system, dir, None))
    }

    /// A click on row `index` of the last [`FolderPicker::view`].
    pub fn click(&mut self, index: usize) -> Outcome {
        let r = self.resolve();
        if self.pending.is_some() && r.refused.is_none() {
            return Outcome::Stay;
        }
        let rows = self.rows(&r);
        match rows.get(index) {
            Some(row) => {
                self.selected = Some(index);
                self.open(row)
            }
            None => Outcome::Stay,
        }
    }

    pub fn hit(&mut self, hit: &FolderHit) -> Outcome {
        match *hit {
            FolderHit::System(i) => match self.systems.get(i).cloned() {
                Some(system) if !self.fixed => self.switch_to(system),
                _ => Outcome::Stay,
            },
            FolderHit::Crumb(i) => {
                let r = self.resolve();
                let Some(dir) = self.view_dir(&r) else {
                    return Outcome::Stay;
                };
                match folders::crumbs(&self.system, &dir, &self.os)
                    .into_iter()
                    .nth(i)
                {
                    Some((_, dir)) => out(self.go_to(self.system.clone(), Some(dir), None)),
                    None => Outcome::Stay,
                }
            }
            FolderHit::Place(i) => match self.place_buttons().into_iter().nth(i) {
                Some((_, dir)) => out(self.go_to(self.system.clone(), dir, None)),
                None => Outcome::Stay,
            },
            FolderHit::Use => self.choose(),
        }
    }

    /// `Ctrl+Enter` and the button: chooses the target folder, if there is one.
    fn choose(&mut self) -> Outcome {
        let r = self.resolve();
        let Some(dir) = self.target(&r) else {
            return Outcome::Stay;
        };
        let place = Place {
            system: self.system.clone(),
            dir,
        };
        let shell = match &place.system {
            System::Native => self.native_shell.clone(),
            System::Wsl(d) => wsl_shell(d),
        };
        Outcome::Run(match &self.purpose {
            PickFor::Session { .. } => Action::NewSession {
                shell,
                cwd: Some(place.dir),
                name: None,
                group: None,
            },
            PickFor::Workspace => Action::OpenWorkspaceDir {
                shell: matches!(place.system, System::Wsl(_)).then_some(shell),
                dir: folders::reachable(&place, &self.os),
            },
            PickFor::Root => Action::SetWorkspaceRoot(place),
            PickFor::SessionFolder => Action::SetSessionFolder(place),
        })
    }

    // ----- view ------------------------------------------------------------------------------

    pub fn view(&self) -> FolderView {
        let r = self.resolve();
        let rows = self.rows(&r);
        let selected = self.selection(&rows);
        let target = self.target(&r);
        let switch = self.can_switch();
        let crumbs = self
            .view_dir(&r)
            .map(|d| {
                folders::crumbs(&self.system, &d, &self.os)
                    .into_iter()
                    .map(|(label, _)| label)
                    .collect()
            })
            .unwrap_or_default();
        let hint = if r.moved {
            format!("Converted to the path {} sees", self.label(&self.system))
        } else {
            "Enter opens · Ctrl+Enter chooses · Esc goes back".to_owned()
        };
        FolderView {
            query: self.query.clone(),
            systems: if switch {
                self.systems.iter().map(|s| self.label(s)).collect()
            } else {
                Vec::new()
            },
            system: if switch { self.system_index() } else { 0 },
            fixed: self.fixed.then(|| self.label(&self.system)),
            crumbs,
            places: self.place_buttons().into_iter().map(|(l, _)| l).collect(),
            selected,
            note: self.note(&r, &rows),
            can_use: target.is_some(),
            target: target.unwrap_or_default(),
            hint,
            action: match self.purpose {
                PickFor::Session { .. } => "Open session here",
                PickFor::Workspace => "Open workspace here",
                PickFor::Root => "Use as root",
                PickFor::SessionFolder => "Use this folder",
            }
            .to_owned(),
            rows: rows
                .into_iter()
                .map(|r| FolderRow {
                    label: r.label,
                    detail: r.detail,
                    kind: r.kind,
                })
                .collect(),
        }
    }

    fn note(&self, r: &Resolved, rows: &[Row]) -> Option<FolderNote> {
        let error = |text: String| Some(FolderNote { text, error: true });
        let plain = |text: String| Some(FolderNote { text, error: false });
        if let Some(other) = &r.refused {
            return error(format!(
                "{} cannot open this folder: it is in {}.",
                self.label(&self.system),
                self.label(&self.canonical(other.system.clone()))
            ));
        }
        if let Some(Err(e)) = r
            .base
            .as_deref()
            .and_then(|b| self.cached(b))
            .filter(|_| r.typed)
        {
            return error(e.clone());
        }
        if let Some(e) = &self.error {
            return error(e.clone());
        }
        if self.view_listing(r).is_none() {
            return if self.pending.is_some() {
                let first = !self.started.contains(&sys_key(&self.system));
                plain(match &self.system {
                    System::Wsl(_) if first => format!("Starting {}…", self.label(&self.system)),
                    _ => "Loading…".to_owned(),
                })
            } else {
                None
            };
        }
        if rows.iter().all(|r| r.kind == FolderRowKind::Up) {
            return plain(if r.filter.is_empty() {
                "No folders inside. Enter uses this one.".to_owned()
            } else {
                format!("No folder matches “{}”.", r.filter)
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_io::Folder;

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

    fn wsl(d: &str) -> System {
        System::Wsl(d.to_owned())
    }

    fn place(system: System, dir: &str) -> Place {
        Place {
            system,
            dir: dir.to_owned(),
        }
    }

    fn seed(os: &str, system: System, systems: Vec<System>) -> Seed {
        Seed {
            purpose: PickFor::Session {
                shell: "powershell".into(),
            },
            systems,
            system,
            dir: None,
            fixed: false,
            native_shell: "powershell".into(),
            places: Vec::new(),
            os: os.to_owned(),
        }
    }

    fn listing(system: &System, dir: &str, home: &str, names: &[&str]) -> Listing {
        Listing {
            place: place(system.clone(), dir),
            home: Some(home.to_owned()),
            folders: names
                .iter()
                .map(|n| Folder {
                    name: (*n).to_owned(),
                    workspace: *n == "menel",
                })
                .collect(),
        }
    }

    /// The request an outcome asks for.
    fn asked(o: Outcome) -> ListRequest {
        match o {
            Outcome::Request(Action::ListFolder(r)) => r,
            other => panic!("expected a request, got {other:?}"),
        }
    }

    fn open(seed: Seed) -> (FolderPicker, ListRequest) {
        FolderPicker::new(seed)
    }

    fn answer(p: &mut FolderPicker, req: &ListRequest, l: Listing) -> Outcome {
        p.set_listing(req.ticket, Ok(l))
    }

    fn type_text(p: &mut FolderPicker, text: &str) -> Outcome {
        let mut last = Outcome::Stay;
        for c in text.chars() {
            let o = p.key(&Key::Char(c.to_string()), NONE);
            if o != Outcome::Stay {
                last = o;
            }
        }
        last
    }

    fn labels(p: &FolderPicker) -> Vec<String> {
        p.view().rows.into_iter().map(|r| r.label).collect()
    }

    /// A WSL picker opened on `/home/dev` with a few folders.
    fn linux() -> FolderPicker {
        let d = wsl("Ubuntu");
        let (mut p, req) = open(seed("windows", d.clone(), vec![System::Native, d.clone()]));
        answer(
            &mut p,
            &req,
            listing(
                &d,
                "/home/dev",
                "/home/dev",
                &[".config", "kaelence", "menel", "src"],
            ),
        );
        p
    }

    #[test]
    fn the_first_listing_is_asked_for_the_home() {
        let (p, req) = open(seed("linux", System::Native, vec![]));
        assert_eq!((req.system, req.dir), (System::Native, None));
        let v = p.view();
        assert_eq!(v.note.map(|n| n.text).as_deref(), Some("Loading…"));
        assert!(!v.can_use && v.rows.is_empty() && v.crumbs.is_empty());
    }

    #[test]
    fn a_distro_that_starts_says_so_once() {
        let d = wsl("Debian");
        let (mut p, req) = open(seed("windows", d.clone(), vec![System::Native, d.clone()]));
        assert_eq!(
            p.view().note.map(|n| n.text).as_deref(),
            Some("Starting WSL Debian…")
        );
        answer(&mut p, &req, listing(&d, "/home/dev", "/home/dev", &["a"]));
        let o = p.click(1);
        let next = asked(o);
        assert_eq!(p.view().note, None, "old rows stay while loading");
        assert_eq!(next.dir.as_deref(), Some("/home/dev/a"));
        let (p2, _) = open(seed("windows", System::Native, vec![]));
        assert_eq!(p2.view().note.map(|n| n.text).as_deref(), Some("Loading…"));
    }

    #[test]
    fn filters_by_substring_ignoring_case_and_hides_dot_names() {
        let mut p = linux();
        assert_eq!(labels(&p), ["..", "kaelence", "menel", "src"]);
        assert_eq!(p.view().selected, Some(1));
        type_text(&mut p, "E");
        assert_eq!(labels(&p), ["kaelence", "menel"]);
        assert_eq!(p.view().selected, Some(0));
        type_text(&mut p, "x");
        assert_eq!(labels(&p), Vec::<String>::new());
        assert_eq!(
            p.view().note.map(|n| n.text).as_deref(),
            Some("No folder matches “Ex”.")
        );
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Stay);
        p.key(&Key::Backspace, NONE);
        p.key(&Key::Backspace, NONE);
        type_text(&mut p, ".");
        assert_eq!(labels(&p), [".config"]);
        assert_eq!(p.view().rows[0].kind, FolderRowKind::Folder);
    }

    #[test]
    fn a_workspace_folder_shows_its_menel_toml() {
        let p = linux();
        let details: Vec<_> = p.view().rows.into_iter().map(|r| r.detail).collect();
        assert_eq!(details, ["", "", "menel.toml", ""]);
    }

    #[test]
    fn enter_opens_the_selected_folder_and_the_answer_moves_the_picker() {
        let mut p = linux();
        p.key(&Key::Down, NONE);
        let req = asked(p.key(&Key::Enter, NONE));
        assert_eq!(req.dir.as_deref(), Some("/home/dev/menel"));
        let d = wsl("Ubuntu");
        assert!(!p.view().can_use, "nothing is chosen while loading");
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Stay);
        assert_eq!(p.key(&Key::Enter, CTRL), Outcome::Stay);
        answer(
            &mut p,
            &req,
            listing(&d, "/home/dev/menel", "/home/dev", &["crates", "docs"]),
        );
        let v = p.view();
        assert_eq!(v.crumbs, ["/", "home", "dev", "menel"]);
        assert_eq!(v.target, "/home/dev/menel");
        assert_eq!(v.selected, Some(1));
    }

    #[test]
    fn going_up_selects_the_folder_you_came_from() {
        let d = wsl("Ubuntu");
        let mut p = linux();
        p.key(&Key::Down, NONE);
        let req = asked(p.key(&Key::Enter, NONE));
        assert_eq!(req.dir.as_deref(), Some("/home/dev/menel"));
        answer(
            &mut p,
            &req,
            listing(&d, "/home/dev/menel", "/home/dev", &["a"]),
        );
        assert_eq!(p.key(&Key::Backspace, NONE), Outcome::Stay, "cached");
        let v = p.view();
        assert_eq!(v.rows[v.selected.unwrap()].label, "menel");
    }

    #[test]
    fn backspace_deletes_first_and_goes_up_on_an_empty_query() {
        let mut p = linux();
        type_text(&mut p, "ke");
        assert_eq!(p.key(&Key::Backspace, NONE), Outcome::Stay);
        assert_eq!(p.view().query, "k");
        p.key(&Key::Backspace, NONE);
        assert_eq!(p.view().query, "");
        let up = asked(p.key(&Key::Backspace, NONE));
        assert_eq!(up.dir.as_deref(), Some("/home"));
    }

    #[test]
    fn cached_folders_open_without_a_request() {
        let d = wsl("Ubuntu");
        let mut p = linux();
        let req = asked(p.key(&Key::Backspace, NONE));
        answer(&mut p, &req, listing(&d, "/home", "/home/dev", &["dev"]));
        assert_eq!(p.key(&Key::Enter, NONE), Outcome::Stay, "dev is cached");
        assert_eq!(p.view().crumbs, ["/", "home", "dev"]);
        assert_eq!(p.view().selected, Some(1));
    }

    #[test]
    fn selection_wraps() {
        let mut p = linux();
        assert_eq!(p.view().selected, Some(1));
        p.key(&Key::Up, NONE);
        assert_eq!(p.view().selected, Some(0));
        p.key(&Key::Up, NONE);
        assert_eq!(p.view().selected, Some(3));
        p.key(&Key::Down, NONE);
        assert_eq!(p.view().selected, Some(0));
    }

    #[test]
    fn a_stale_ticket_is_ignored() {
        let d = wsl("Ubuntu");
        let mut p = linux();
        let first = asked(p.key(&Key::Enter, NONE));
        let second = asked(p.hit(&FolderHit::Place(2)));
        assert_ne!(first.ticket, second.ticket);
        assert_eq!(
            answer(
                &mut p,
                &first,
                listing(&d, "/home/dev/kaelence", "/home/dev", &["x"])
            ),
            Outcome::Stay
        );
        assert_eq!(
            p.view().crumbs,
            ["/", "home", "dev"],
            "still loading the second"
        );
        answer(
            &mut p,
            &second,
            listing(&d, "/home/dev/src", "/home/dev", &["y"]),
        );
        assert_eq!(p.view().crumbs, ["/", "home", "dev", "src"]);
        assert_eq!(
            answer(&mut p, &second, listing(&d, "/x", "/home/dev", &[])),
            Outcome::Stay,
            "an answer counts once"
        );
    }

    #[test]
    fn a_leaf_folder_is_chosen_with_enter() {
        let d = wsl("Ubuntu");
        let (mut p, req) = open(seed("windows", d.clone(), vec![]));
        answer(&mut p, &req, listing(&d, "/home/dev", "/home/dev", &[]));
        let v = p.view();
        assert_eq!(v.rows.len(), 1);
        assert_eq!(v.selected, None);
        assert_eq!(
            v.note.map(|n| n.text).as_deref(),
            Some("No folders inside. Enter uses this one.")
        );
        assert_eq!(
            p.key(&Key::Enter, NONE),
            Outcome::Run(Action::NewSession {
                shell: "wsl:Ubuntu".into(),
                cwd: Some("/home/dev".into()),
                name: None,
                group: None
            })
        );
    }

    #[test]
    fn a_typed_path_lists_its_folder_and_filters_by_the_rest() {
        let mut p = linux();
        assert_eq!(
            p.insert_text("/home/dev/k"),
            Outcome::Stay,
            "already cached"
        );
        let v = p.view();
        assert_eq!(v.crumbs, ["/", "home", "dev"]);
        assert_eq!(labels(&p), ["kaelence"]);
        assert_eq!(v.target, "");
        assert_eq!(v.hint, "Enter opens · Ctrl+Enter chooses · Esc goes back");
    }

    #[test]
    fn a_typed_path_asks_for_the_folder_it_points_into() {
        let d = wsl("Ubuntu");
        let mut p = linux();
        let req = asked(type_text(&mut p, "/home/"));
        assert_eq!(req.dir.as_deref(), Some("/home"));
        assert!(p.view().rows.is_empty());
        assert_eq!(p.view().note.map(|n| n.text).as_deref(), Some("Loading…"));
        answer(
            &mut p,
            &req,
            listing(&d, "/home", "/home/dev", &["ana", "bob", "dev"]),
        );
        assert_eq!(p.view().target, "/home");
        assert_eq!(labels(&p), ["..", "ana", "bob", "dev"]);
        type_text(&mut p, "de");
        assert_eq!(labels(&p), ["dev"]);
        assert_eq!(p.view().target, "", "the rest is not a folder yet");
        type_text(&mut p, "v");
        assert_eq!(p.view().target, "/home/dev");
        assert!(p.view().can_use);
        p.key(&Key::Backspace, NONE);
        p.key(&Key::Backspace, NONE);
        p.key(&Key::Backspace, NONE);
        type_text(&mut p, "o");
        assert_eq!(labels(&p), ["bob"], "prefix or substring");
    }

    #[test]
    fn typed_matches_by_prefix_come_first() {
        let d = wsl("Ubuntu");
        let mut p = linux();
        let req = asked(type_text(&mut p, "/srv/"));
        answer(
            &mut p,
            &req,
            listing(&d, "/srv", "/home/dev", &["old-web", "web", "x"]),
        );
        type_text(&mut p, "web");
        assert_eq!(labels(&p), ["web", "old-web"]);
    }

    #[test]
    fn a_typed_windows_path_is_read_in_windows() {
        let (mut p, req) = open(seed(
            "windows",
            System::Native,
            vec![System::Native, wsl("D")],
        ));
        answer(
            &mut p,
            &req,
            listing(
                &System::Native,
                "C:\\Users\\dev",
                "C:\\Users\\dev",
                &["src"],
            ),
        );
        let ask = asked(type_text(&mut p, "d:\\da"));
        assert_eq!(ask.dir.as_deref(), Some("D:\\"));
        answer(
            &mut p,
            &ask,
            listing(
                &System::Native,
                "D:\\",
                "C:\\Users\\dev",
                &["data", "backups"],
            ),
        );
        assert_eq!(labels(&p), ["data"]);
        assert_eq!(
            p.view().hint,
            "Enter opens · Ctrl+Enter chooses · Esc goes back"
        );
        type_text(&mut p, "ta\\");
        let v = p.view();
        assert_eq!(v.target, "");
    }

    #[test]
    fn a_pasted_windows_path_is_converted_in_wsl() {
        let d = wsl("Ubuntu");
        let mut p = linux();
        let req = asked(p.insert_text("C:\\src\\x"));
        assert_eq!(req.dir.as_deref(), Some("/mnt/c/src"));
        assert_eq!(req.system, d);
        answer(
            &mut p,
            &req,
            listing(&d, "/mnt/c/src", "/home/dev", &["x", "y"]),
        );
        let v = p.view();
        assert_eq!(v.hint, "Converted to the path WSL Ubuntu sees");
        assert_eq!(v.target, "/mnt/c/src/x");
        assert_eq!(labels(&p), ["x"]);
        assert_eq!(
            p.key(&Key::Enter, CTRL),
            Outcome::Run(Action::NewSession {
                shell: "wsl:Ubuntu".into(),
                cwd: Some("/mnt/c/src/x".into()),
                name: None,
                group: None
            })
        );
    }

    #[test]
    fn a_pasted_wsl_path_in_windows_offers_the_switch() {
        let d = wsl("Ubuntu");
        let (mut p, req) = open(seed(
            "windows",
            System::Native,
            vec![System::Native, d.clone()],
        ));
        answer(
            &mut p,
            &req,
            listing(
                &System::Native,
                "C:\\Users\\dev",
                "C:\\Users\\dev",
                &["src"],
            ),
        );
        assert_eq!(p.insert_text("/home/x"), Outcome::Stay);
        let v = p.view();
        let note = v.note.unwrap();
        assert!(note.error);
        assert_eq!(
            note.text,
            "PowerShell cannot open this folder: it is in WSL Ubuntu."
        );
        assert_eq!(v.rows.len(), 1);
        assert_eq!(v.rows[0].label, "Switch to WSL Ubuntu");
        assert_eq!(v.rows[0].kind, FolderRowKind::Switch);
        assert!(!v.can_use);
        let go = asked(p.key(&Key::Enter, NONE));
        assert_eq!((go.system, go.dir.as_deref()), (d.clone(), Some("/home/x")));
        let v = p.view();
        assert_eq!(v.query, "");
        assert_eq!(v.systems[v.system], "WSL Ubuntu");
    }

    #[test]
    fn a_fixed_system_does_not_switch() {
        let mut s = seed("windows", System::Native, vec![System::Native, wsl("D")]);
        s.fixed = true;
        s.purpose = PickFor::SessionFolder;
        let (mut p, req) = open(s);
        answer(
            &mut p,
            &req,
            listing(&System::Native, "C:\\", "C:\\", &["src"]),
        );
        let v = p.view();
        assert_eq!(v.fixed.as_deref(), Some("Windows"));
        assert!(v.systems.is_empty());
        assert_eq!(p.key(&Key::Tab, NONE), Outcome::Stay);
        assert_eq!(p.hit(&FolderHit::System(1)), Outcome::Stay);
        p.insert_text("/home/x");
        let v = p.view();
        assert!(v.note.unwrap().error);
        assert!(v.rows.is_empty(), "no switch row");
    }

    #[test]
    fn a_failed_listing_still_lets_a_typed_path_be_chosen() {
        let d = wsl("Ubuntu");
        let mut s = seed("windows", d.clone(), vec![]);
        s.purpose = PickFor::Root;
        let (mut p, req) = open(s);
        assert_eq!(
            p.set_listing(req.ticket, Err("MENEL cannot read this folder".into())),
            Outcome::Stay
        );
        let v = p.view();
        let note = v.note.unwrap();
        assert!(note.error && note.text == "MENEL cannot read this folder");
        assert!(!v.can_use);
        let ask = asked(p.insert_text("/home/dev/api"));
        assert_eq!(ask.dir.as_deref(), Some("/home/dev"));
        p.set_listing(ask.ticket, Err("This folder does not exist".into()));
        let v = p.view();
        assert_eq!(v.note.unwrap().text, "This folder does not exist");
        assert_eq!(v.target, "/home/dev/api");
        assert_eq!(
            p.key(&Key::Enter, CTRL),
            Outcome::Run(Action::SetWorkspaceRoot(place(d, "/home/dev/api")))
        );
    }

    #[test]
    fn a_missing_start_folder_falls_back_to_the_home_once() {
        let mut s = seed("linux", System::Native, vec![]);
        s.dir = Some("/gone".into());
        let (mut p, req) = open(s);
        let again = asked(p.set_listing(req.ticket, Err("This folder does not exist".into())));
        assert_eq!(again.dir, None);
        answer(
            &mut p,
            &again,
            listing(&System::Native, "/home/dev", "/home/dev", &["a"]),
        );
        let v = p.view();
        assert_eq!(v.crumbs, ["/", "home", "dev"]);
        assert_eq!(v.note.unwrap().text, "This folder does not exist");
    }

    #[test]
    fn tab_changes_system_and_keeps_the_folder_when_it_can() {
        let d = wsl("Ubuntu");
        let (mut p, req) = open(seed(
            "windows",
            System::Native,
            vec![System::Native, d.clone()],
        ));
        answer(
            &mut p,
            &req,
            listing(&System::Native, "C:\\src", "C:\\Users\\dev", &["a"]),
        );
        let go = asked(p.key(&Key::Tab, NONE));
        assert_eq!(
            (go.system.clone(), go.dir.as_deref()),
            (d.clone(), Some("/mnt/c/src"))
        );
        assert_eq!(
            p.view().note.map(|n| n.text).as_deref(),
            Some("Starting WSL Ubuntu…")
        );
        answer(&mut p, &go, listing(&d, "/mnt/c/src", "/home/dev", &["a"]));
        let v = p.view();
        assert_eq!((v.system, v.systems.len()), (1, 2));
        assert_eq!(p.key(&Key::Tab, SHIFT), Outcome::Stay, "C:\\src is cached");
        let v = p.view();
        assert_eq!(
            (v.system, v.crumbs.last().map(String::as_str)),
            (0, Some("src"))
        );
        assert_eq!(p.key(&Key::Tab, NONE), Outcome::Stay, "so is /mnt/c/src");
        let v = p.view();
        assert_eq!(v.systems, ["PowerShell", "WSL Ubuntu"]);
        assert_eq!(v.system, 1);
    }

    #[test]
    fn shift_tab_wraps_to_the_last_system() {
        let (a, b) = (wsl("A"), wsl("B"));
        let (mut p, req) = open(seed("windows", a.clone(), vec![a.clone(), b.clone()]));
        answer(&mut p, &req, listing(&a, "/", "/home/dev", &[]));
        let go = asked(p.key(&Key::Tab, SHIFT));
        assert_eq!(go.system, b);
    }

    #[test]
    fn tab_goes_home_when_the_folder_is_not_reachable() {
        let a = wsl("A");
        let b = wsl("B");
        let (mut p, req) = open(seed("windows", a.clone(), vec![a.clone(), b.clone()]));
        answer(&mut p, &req, listing(&a, "/home/dev", "/home/dev", &[]));
        let go = asked(p.key(&Key::Tab, NONE));
        assert_eq!((go.system, go.dir), (b, None));
    }

    #[test]
    fn each_purpose_chooses_its_own_action() {
        let d = wsl("Debian");
        let run = |purpose: PickFor, system: System, dir: &str| {
            let mut s = seed("windows", system.clone(), vec![]);
            s.purpose = purpose;
            s.native_shell = "pwsh".into();
            let (mut p, req) = open(s);
            answer(&mut p, &req, listing(&system, dir, dir, &[]));
            let o = p.hit(&FolderHit::Use);
            (p.view().action, o)
        };
        let (action, o) = run(
            PickFor::Session { shell: "x".into() },
            System::Native,
            "C:\\src",
        );
        assert_eq!(action, "Open session here");
        assert_eq!(
            o,
            Outcome::Run(Action::NewSession {
                shell: "pwsh".into(),
                cwd: Some("C:\\src".into()),
                name: None,
                group: None
            })
        );
        let (action, o) = run(PickFor::Workspace, System::Native, "C:\\src");
        assert_eq!(action, "Open workspace here");
        assert_eq!(
            o,
            Outcome::Run(Action::OpenWorkspaceDir {
                dir: "C:\\src".into(),
                shell: None
            })
        );
        let (_, o) = run(PickFor::Workspace, d.clone(), "/home/dev/x");
        assert_eq!(
            o,
            Outcome::Run(Action::OpenWorkspaceDir {
                dir: "\\\\wsl.localhost\\Debian\\home\\dev\\x".into(),
                shell: Some("wsl:Debian".into())
            })
        );
        let (action, o) = run(PickFor::Root, d.clone(), "/home/dev");
        assert_eq!(action, "Use as root");
        assert_eq!(
            o,
            Outcome::Run(Action::SetWorkspaceRoot(place(d.clone(), "/home/dev")))
        );
        let (action, o) = run(PickFor::SessionFolder, System::Native, "C:\\src");
        assert_eq!(action, "Use this folder");
        assert_eq!(
            o,
            Outcome::Run(Action::SetSessionFolder(place(System::Native, "C:\\src")))
        );
    }

    #[test]
    fn the_windows_drive_list_has_no_target() {
        let (mut p, req) = open(seed("windows", System::Native, vec![]));
        answer(
            &mut p,
            &req,
            listing(&System::Native, "", "", &["C:", "D:"]),
        );
        let v = p.view();
        assert_eq!(v.crumbs, ["This PC"]);
        assert!(!v.can_use);
        assert_eq!(p.key(&Key::Enter, CTRL), Outcome::Stay);
        assert_eq!(v.places, ["Home", "C:\\", "D:\\"]);
        let go = asked(p.key(&Key::Enter, NONE));
        assert_eq!(go.dir.as_deref(), Some("C:\\"));
    }

    #[test]
    fn distros_that_arrive_late_enable_the_switch() {
        let (mut p, req) = open(seed("windows", System::Native, vec![System::Native]));
        answer(&mut p, &req, listing(&System::Native, "C:\\", "C:\\", &[]));
        assert!(p.view().systems.is_empty());
        assert_eq!(p.key(&Key::Tab, NONE), Outcome::Stay);
        p.set_systems(vec![System::Native, wsl("Debian"), wsl("Ubuntu")]);
        let v = p.view();
        assert_eq!(v.systems, ["PowerShell", "WSL Debian", "WSL Ubuntu"]);
        assert_eq!(v.system, 0);
    }

    #[test]
    fn the_session_label_follows_the_native_shell() {
        for (shell, label) in [
            ("powershell", "PowerShell"),
            ("pwsh", "PowerShell 7"),
            ("cmd", "Command Prompt"),
        ] {
            let mut s = seed("windows", System::Native, vec![System::Native, wsl("D")]);
            s.native_shell = shell.into();
            let (p, _) = open(s);
            assert_eq!(p.view().systems, [label, "WSL D"]);
        }
        let mut s = seed("windows", System::Native, vec![System::Native, wsl("D")]);
        s.purpose = PickFor::Workspace;
        let (p, _) = open(s);
        assert_eq!(p.view().systems, ["Windows", "WSL D"]);
        let (p, _) = open(seed("linux", System::Native, vec![]));
        assert_eq!(p.view().fixed, None);
    }

    #[test]
    fn places_start_with_home_and_add_the_known_ones_of_this_system() {
        let d = wsl("Ubuntu");
        let mut s = seed("windows", d.clone(), vec![System::Native, d.clone()]);
        s.places = vec![
            place(d.clone(), "/home/dev/kaelence/menel"),
            place(System::Native, "C:\\src\\web"),
            place(d.clone(), "/home/dev"),
            place(d.clone(), "/home/dev/kaelence/menel"),
            place(d.clone(), "/srv/menel"),
            place(d.clone(), "/opt/a"),
        ];
        let (mut p, req) = open(s);
        assert_eq!(p.view().places[0], "Home");
        answer(
            &mut p,
            &req,
            listing(&d, "/home/dev", "/home/dev", &["kaelence"]),
        );
        assert_eq!(
            p.view().places,
            ["Home", "menel", "a", "/", "C: from WSL"],
            "no duplicates, none of another system, not the home"
        );
        p.add_places(vec![place(d.clone(), "/w/api")]);
        assert!(p.view().places.contains(&"api".to_owned()));
        let go = asked(p.hit(&FolderHit::Place(1)));
        assert_eq!(go.dir.as_deref(), Some("/home/dev/kaelence/menel"));
        let last = p.view().places.len() - 1;
        let go = asked(p.hit(&FolderHit::Place(last)));
        assert_eq!(go.dir.as_deref(), Some("/mnt/c"));
    }

    #[test]
    fn at_most_six_known_places_after_home() {
        let mut s = seed("linux", System::Native, vec![]);
        s.places = (0..12)
            .map(|i| place(System::Native, &format!("/p/f{i}")))
            .collect();
        let (mut p, req) = open(s);
        answer(
            &mut p,
            &req,
            listing(&System::Native, "/home/dev", "/home/dev", &[]),
        );
        let places = p.view().places;
        assert_eq!(places.len(), 1 + MAX_PLACES + 1, "home, six known, /");
        assert_eq!(places.last().unwrap(), "/");
    }

    #[test]
    fn a_plain_filter_also_finds_known_places_elsewhere() {
        let mut s = seed("linux", System::Native, vec![]);
        s.places = vec![
            place(System::Native, "/work/api"),
            place(System::Native, "/home/dev/src"),
        ];
        let (mut p, req) = open(s);
        answer(
            &mut p,
            &req,
            listing(&System::Native, "/home/dev", "/home/dev", &["src", "docs"]),
        );
        type_text(&mut p, "api");
        let v = p.view();
        assert_eq!(v.rows.len(), 1);
        assert_eq!(
            (v.rows[0].label.as_str(), v.rows[0].detail.as_str()),
            ("api", "/work/api")
        );
        let go = asked(p.key(&Key::Enter, NONE));
        assert_eq!(go.dir.as_deref(), Some("/work/api"));
    }

    #[test]
    fn a_listed_place_is_not_repeated() {
        let mut s = seed("linux", System::Native, vec![]);
        s.places = vec![place(System::Native, "/home/dev/src")];
        let (mut p, req) = open(s);
        answer(
            &mut p,
            &req,
            listing(&System::Native, "/home/dev", "/home/dev", &["src"]),
        );
        type_text(&mut p, "src");
        assert_eq!(p.view().rows.len(), 1);
    }

    #[test]
    fn crumbs_go_to_their_folder() {
        let p0 = linux();
        let mut p = p0;
        let go = asked(p.hit(&FolderHit::Crumb(1)));
        assert_eq!(go.dir.as_deref(), Some("/home"));
        assert_eq!(
            p.view().crumbs,
            ["/", "home", "dev"],
            "the old folder stays until it answers"
        );
    }

    #[test]
    fn typing_and_pasting_take_the_same_path() {
        let mut p = linux();
        p.insert_text("ka\n");
        assert_eq!(p.view().query, "ka");
        assert_eq!(labels(&p), ["kaelence"]);
        assert_eq!(p.key(&Key::Char("x".into()), CTRL), Outcome::Stay);
        assert_eq!(p.view().query, "ka");
    }

    #[test]
    fn home_paths_use_the_learned_home() {
        let mut p = linux();
        assert_eq!(
            type_text(&mut p, "~/kae"),
            Outcome::Stay,
            "the home is cached"
        );
        assert_eq!(labels(&p), ["kaelence"]);
        let req = asked(type_text(&mut p, "/../.."));
        assert_eq!(req.dir.as_deref(), Some("/home"));
    }

    #[test]
    fn erasing_a_path_typed_before_the_first_listing_asks_for_it_again() {
        let ubuntu = System::Wsl("Ubuntu".into());
        let (mut p, first) = FolderPicker::new(seed("windows", ubuntu.clone(), Vec::new()));
        let typed = asked(p.insert_text("/"));
        assert_eq!(typed.dir.as_deref(), Some("/"));
        assert_eq!(
            p.set_listing(first.ticket, Err("late".into())),
            Outcome::Stay
        );
        let again = asked(p.key(&Key::Backspace, NONE));
        assert_eq!(again.dir, None);
        p.set_listing(
            again.ticket,
            Ok(listing(&ubuntu, "/home/dev", "/home/dev", &["src"])),
        );
        assert_eq!(p.view().target, "/home/dev");
    }

    #[test]
    fn the_switch_row_works_while_a_folder_is_loading() {
        let ubuntu = System::Wsl("Ubuntu".into());
        let systems = vec![System::Native, ubuntu.clone()];
        let (mut p, _) = FolderPicker::new(seed("windows", System::Native, systems));
        p.insert_text("/home/dev");
        let r = asked(p.key(&Key::Enter, NONE));
        assert_eq!((r.system, r.dir.as_deref()), (ubuntu, Some("/home/dev")));
    }
}
