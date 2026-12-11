//! `layouts.json`: the per-project layouts that survive a restart (ADR-0013 §6). The file is a
//! convenience, so every failure here is reported to the caller as "nothing saved", never fatal.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use menel_ipc::msg::SessionId;
use serde::{Deserialize, Serialize};

use crate::layout::{self, Axis, Layout, Node, Preset};

const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedFile {
    pub version: u32,
    /// Keyed by project name; `""` is the ungrouped sessions.
    #[serde(default)]
    pub projects: BTreeMap<String, SavedLayout>,
}

impl Default for SavedFile {
    fn default() -> Self {
        SavedFile {
            version: VERSION,
            projects: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedLayout {
    pub preset: Preset,
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub root: Option<SavedNode>,
    /// The project's top-level tabs in their explicit order; empty means by id.
    #[serde(default)]
    pub order: Vec<SavedTab>,
}

/// A tab of the saved order: id and name, matched like a leaf.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub id: u64,
    pub name: String,
}

/// A leaf keeps the session's name as well as its id: ids change when the host restarts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SavedNode {
    Leaf {
        id: u64,
        name: String,
    },
    Split {
        axis: Axis,
        weights: Vec<f32>,
        children: Vec<SavedNode>,
    },
}

/// Non-custom layouts store only their preset: the tree is rebuilt from the tabs. A project with
/// a tab order but no layout is saved with the default preset.
pub fn to_saved(
    layouts: &BTreeMap<String, Layout>,
    orders: &BTreeMap<String, Vec<SessionId>>,
    names: impl Fn(SessionId) -> Option<String>,
) -> SavedFile {
    let default = Layout::default();
    let keys: BTreeSet<&String> = layouts.keys().chain(orders.keys()).collect();
    let projects = keys
        .into_iter()
        .map(|project| {
            let l = layouts.get(project).unwrap_or(&default);
            let root = l
                .custom
                .then(|| l.root.as_ref().and_then(|r| save_node(r, &names)))
                .flatten();
            let order = orders
                .get(project)
                .into_iter()
                .flatten()
                .filter_map(|id| names(*id).map(|name| SavedTab { id: id.0, name }))
                .collect();
            let saved = SavedLayout {
                preset: l.preset,
                custom: root.is_some(),
                root,
                order,
            };
            (project.clone(), saved)
        })
        .collect();
    SavedFile {
        version: VERSION,
        projects,
    }
}

/// A leaf whose session has no name any more is dropped.
fn save_node(node: &Node, names: &impl Fn(SessionId) -> Option<String>) -> Option<SavedNode> {
    match node {
        Node::Leaf(id) => names(*id).map(|name| SavedNode::Leaf { id: id.0, name }),
        Node::Split {
            axis,
            children,
            weights,
        } => {
            let mut kept = Vec::new();
            let mut kept_weights = Vec::new();
            for (i, child) in children.iter().enumerate() {
                if let Some(c) = save_node(child, names) {
                    kept.push(c);
                    kept_weights.push(weights.get(i).copied().unwrap_or(1.0));
                }
            }
            match kept.len() {
                0 => None,
                1 => kept.pop(),
                _ => Some(SavedNode::Split {
                    axis: *axis,
                    weights: kept_weights,
                    children: kept,
                }),
            }
        }
    }
}

/// Rebuilds a layout for `project` from the sessions the host reported, as `(id, group, name)`.
/// A leaf takes the session with its id and name; failing that, the session of the project with
/// its name and the lowest id not taken yet (the host restarted); failing that, it is dropped.
pub fn restore(
    saved: &SavedLayout,
    project: &str,
    sessions: &[(SessionId, Option<String>, String)],
) -> Layout {
    let candidates = project_sessions(project, sessions);
    let mut used: Vec<SessionId> = Vec::new();
    let root = if saved.custom {
        saved
            .root
            .as_ref()
            .and_then(|r| restore_node(r, &candidates, &mut used))
            .and_then(layout::normalize)
    } else {
        None
    };
    Layout {
        preset: saved.preset,
        custom: root.is_some(),
        root,
    }
}

/// The saved tab order of `project`, each entry matched like a leaf of the tree; entries with no
/// session are dropped.
pub fn restore_order(
    saved: &SavedLayout,
    project: &str,
    sessions: &[(SessionId, Option<String>, String)],
) -> Vec<SessionId> {
    let candidates = project_sessions(project, sessions);
    let mut used = Vec::new();
    saved
        .order
        .iter()
        .filter_map(|t| take_session(t.id, &t.name, &candidates, &mut used))
        .collect()
}

fn project_sessions<'a>(
    project: &str,
    sessions: &'a [(SessionId, Option<String>, String)],
) -> Vec<(SessionId, &'a str)> {
    sessions
        .iter()
        .filter(|(_, g, _)| g.as_deref().unwrap_or("") == project)
        .map(|(id, _, name)| (*id, name.as_str()))
        .collect()
}

/// The session with this id and name, else the lowest unused id with this name.
fn take_session(
    id: u64,
    name: &str,
    candidates: &[(SessionId, &str)],
    used: &mut Vec<SessionId>,
) -> Option<SessionId> {
    let free = |c: &&(SessionId, &str)| !used.contains(&c.0) && c.1 == name;
    let exact = candidates.iter().find(|c| c.0.0 == id && free(c));
    let found = exact.or_else(|| candidates.iter().filter(free).min_by_key(|c| c.0))?;
    used.push(found.0);
    Some(found.0)
}

fn restore_node(
    node: &SavedNode,
    candidates: &[(SessionId, &str)],
    used: &mut Vec<SessionId>,
) -> Option<Node> {
    match node {
        SavedNode::Leaf { id, name } => take_session(*id, name, candidates, used).map(Node::Leaf),
        SavedNode::Split {
            axis,
            weights,
            children,
        } => {
            let mut kept = Vec::new();
            let mut kept_weights = Vec::new();
            for (i, child) in children.iter().enumerate() {
                if let Some(n) = restore_node(child, candidates, used) {
                    kept.push(n);
                    kept_weights.push(weights.get(i).copied().unwrap_or(1.0));
                }
            }
            (!kept.is_empty()).then_some(Node::Split {
                axis: *axis,
                children: kept,
                weights: kept_weights,
            })
        }
    }
}

/// Missing file: empty, silently. Unreadable, invalid or another version: empty, with one line
/// on stderr.
pub fn load(path: &Path) -> SavedFile {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return SavedFile::default(),
        Err(e) => return ignored(path, &e.to_string()),
    };
    match serde_json::from_str::<SavedFile>(&text) {
        Ok(f) if f.version == VERSION => f,
        Ok(f) => ignored(path, &format!("unsupported version {}", f.version)),
        Err(e) => ignored(path, &e.to_string()),
    }
}

fn ignored(path: &Path, reason: &str) -> SavedFile {
    eprintln!("menel: ignoring {}: {reason}", path.display());
    SavedFile::default()
}

/// Writes through a temp file and a rename, so a crash never leaves a half-written file.
pub fn save(path: &Path, file: &SavedFile) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(file).map_err(io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(id: u64) -> Node {
        Node::Leaf(SessionId(id))
    }

    fn row(children: Vec<Node>) -> Node {
        let n = children.len() as f32;
        Node::Split {
            axis: Axis::Row,
            weights: vec![1.0 / n; children.len()],
            children,
        }
    }

    fn sleaf(id: u64, name: &str) -> SavedNode {
        SavedNode::Leaf {
            id,
            name: name.into(),
        }
    }

    fn saved_row(children: Vec<SavedNode>) -> SavedLayout {
        let n = children.len() as f32;
        SavedLayout {
            preset: Preset::Grid,
            custom: true,
            root: Some(SavedNode::Split {
                axis: Axis::Row,
                weights: vec![1.0 / n; children.len()],
                children,
            }),
            order: Vec::new(),
        }
    }

    fn sess(id: u64, group: Option<&str>, name: &str) -> (SessionId, Option<String>, String) {
        (SessionId(id), group.map(str::to_owned), name.to_owned())
    }

    fn name_of(id: SessionId) -> Option<String> {
        Some(format!("s{}", id.0))
    }

    #[test]
    fn round_trip_through_a_file() {
        let mut layouts = BTreeMap::new();
        layouts.insert(
            "p".to_owned(),
            Layout {
                preset: Preset::Grid,
                custom: true,
                root: Some(row(vec![leaf(1), leaf(2)])),
            },
        );
        layouts.insert(
            String::new(),
            Layout {
                preset: Preset::Columns,
                custom: false,
                root: None,
            },
        );
        let file = to_saved(&layouts, &BTreeMap::new(), name_of);
        assert!(file.projects[""].root.is_none());

        let dir = std::env::temp_dir().join(format!("menel-layouts-test-{}", std::process::id()));
        let path = dir.join("layouts.json");
        assert_eq!(load(&path), SavedFile::default());
        save(&path, &file).unwrap();
        assert_eq!(load(&path), file);
        assert!(!dir.join("layouts.json.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn stab(id: u64, name: &str) -> SavedTab {
        SavedTab {
            id,
            name: name.into(),
        }
    }

    #[test]
    fn the_tab_order_round_trips_through_a_file() {
        let mut layouts = BTreeMap::new();
        layouts.insert("p".to_owned(), Layout::default());
        let mut orders = BTreeMap::new();
        orders.insert(
            "p".to_owned(),
            vec![SessionId(3), SessionId(1), SessionId(9)],
        );
        // A project with an order and no layout is still written.
        orders.insert("q".to_owned(), vec![SessionId(2)]);
        let names = |id: SessionId| (id.0 != 9).then(|| format!("s{}", id.0));
        let file = to_saved(&layouts, &orders, names);
        assert_eq!(file.projects["p"].order, vec![stab(3, "s3"), stab(1, "s1")]);
        assert_eq!(file.projects["q"].order, vec![stab(2, "s2")]);

        let dir = std::env::temp_dir().join(format!("menel-layouts-order-{}", std::process::id()));
        let path = dir.join("layouts.json");
        save(&path, &file).unwrap();
        assert_eq!(load(&path), file);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_without_an_order_still_loads() {
        let text = r#"{"version":1,"projects":{"p":{"preset":"Grid","custom":false}}}"#;
        let file: SavedFile = serde_json::from_str(text).unwrap();
        assert!(file.projects["p"].order.is_empty());
        let l = &file.projects["p"];
        assert!(restore_order(l, "p", &[sess(1, Some("p"), "a")]).is_empty());
    }

    #[test]
    fn the_order_is_restored_by_id_then_by_name_and_drops_the_rest() {
        let mut saved = saved_row(vec![sleaf(1, "a")]);
        saved.order = vec![stab(3, "c"), stab(1, "a"), stab(7, "gone"), stab(2, "b")];
        let same = [
            sess(1, Some("p"), "a"),
            sess(2, Some("p"), "b"),
            sess(3, Some("p"), "c"),
        ];
        assert_eq!(
            restore_order(&saved, "p", &same),
            vec![SessionId(3), SessionId(1), SessionId(2)]
        );
        // The host restarted: ids changed, names did not; another project's session is ignored.
        let renumbered = [
            sess(10, Some("p"), "b"),
            sess(11, Some("p"), "a"),
            sess(12, Some("p"), "c"),
            sess(13, Some("q"), "gone"),
        ];
        assert_eq!(
            restore_order(&saved, "p", &renumbered),
            vec![SessionId(12), SessionId(11), SessionId(10)]
        );
    }

    #[test]
    fn restores_by_id_and_name() {
        let saved = saved_row(vec![sleaf(1, "a"), sleaf(2, "b")]);
        let sessions = [sess(1, Some("p"), "a"), sess(2, Some("p"), "b")];
        let l = restore(&saved, "p", &sessions);
        assert!(l.custom);
        assert_eq!(l.root, Some(row(vec![leaf(1), leaf(2)])));
    }

    #[test]
    fn restores_by_name_when_the_ids_changed() {
        let saved = saved_row(vec![sleaf(12, "main"), sleaf(14, "sub")]);
        let sessions = [sess(3, Some("p"), "sub"), sess(1, Some("p"), "main")];
        let l = restore(&saved, "p", &sessions);
        assert_eq!(l.root, Some(row(vec![leaf(1), leaf(3)])));
    }

    #[test]
    fn two_leaves_with_one_name_take_different_sessions() {
        let saved = saved_row(vec![sleaf(5, "x"), sleaf(6, "x")]);
        let sessions = [sess(9, None, "x"), sess(8, None, "x")];
        let l = restore(&saved, "", &sessions);
        assert_eq!(l.root, Some(row(vec![leaf(8), leaf(9)])));
    }

    #[test]
    fn a_leaf_without_a_session_is_dropped() {
        let saved = saved_row(vec![sleaf(1, "a"), sleaf(2, "gone")]);
        let sessions = [sess(1, Some("p"), "a"), sess(2, Some("p"), "other")];
        let l = restore(&saved, "p", &sessions);
        assert!(l.custom);
        assert_eq!(l.root, Some(leaf(1)));
    }

    #[test]
    fn an_emptied_custom_layout_falls_back_to_its_preset() {
        let saved = saved_row(vec![sleaf(1, "a"), sleaf(2, "b")]);
        let l = restore(&saved, "p", &[sess(7, Some("p"), "z")]);
        assert!(!l.custom);
        assert_eq!(l.root, None);
        assert_eq!(l.preset, Preset::Grid);
    }

    #[test]
    fn a_session_of_another_project_is_not_taken() {
        let saved = saved_row(vec![sleaf(1, "a")]);
        let l = restore(&saved, "p", &[sess(1, Some("q"), "a")]);
        assert!(!l.custom);
    }

    #[test]
    fn other_versions_and_garbage_load_as_empty() {
        let dir = std::env::temp_dir().join(format!("menel-layouts-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("layouts.json");
        std::fs::write(&path, r#"{"version":2,"projects":{"p":{"preset":"Grid"}}}"#).unwrap();
        assert_eq!(load(&path), SavedFile::default());
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(load(&path), SavedFile::default());
        std::fs::write(
            &path,
            r#"{"version":1,"extra":1,"projects":{"p":{"preset":"Focus","more":2}}}"#,
        )
        .unwrap();
        assert_eq!(load(&path).projects["p"].preset, Preset::Focus);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
