//! Following a file on disk while the Settings tab is open (ADR-0017 §3): a cheap probe of the
//! file and the decision of what the form does when it changed. The probe reads no content unless
//! the modification time or size moved, so a poll every second costs one `stat`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::SystemTime;

/// What was seen of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    hash: u64,
}

/// The answer of [`probe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Probe {
    /// What the file looks like now; `None` when it is missing or unreadable.
    pub now: Option<Stamp>,
    /// Its content differs from `seen`. Never true for the first observation.
    pub changed: bool,
}

fn full_stamp(path: &Path) -> Option<Stamp> {
    let bytes = std::fs::read(path).ok()?;
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    Some(Stamp {
        modified,
        len: bytes.len() as u64,
        hash: h.finish(),
    })
}

/// Compares `path` with `seen`. The first observation (`seen` is `None`) only records the file. A
/// newer time or another size triggers a read, and only a different hash counts as a change, so
/// `touch` does not.
pub fn probe(path: &Path, seen: Option<&Stamp>) -> Probe {
    let Some(seen) = seen else {
        return Probe {
            now: full_stamp(path),
            changed: false,
        };
    };
    let Ok(meta) = std::fs::metadata(path) else {
        return Probe {
            now: None,
            changed: true,
        };
    };
    if meta.modified().ok() == seen.modified && meta.len() == seen.len {
        return Probe {
            now: Some(*seen),
            changed: false,
        };
    }
    let now = full_stamp(path);
    Probe {
        changed: now.is_none_or(|n| n.hash != seen.hash),
        now,
    }
}

/// What a form does about a file that changed under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    Nothing,
    /// No unsaved edits: read the file again silently.
    Reload,
    /// Unsaved edits: say so and let the user choose Reload or Overwrite.
    Conflict,
}

/// `busy`: a load or save is under way and the file is looked at again afterwards.
pub fn decide(changed: bool, dirty: bool, busy: bool) -> Follow {
    match (changed && !busy, dirty) {
        (false, _) => Follow::Nothing,
        (true, false) => Follow::Reload,
        (true, true) => Follow::Conflict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("menel-follow-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("f.toml")
    }

    #[test]
    fn a_clean_changed_file_reloads_and_a_dirty_one_conflicts() {
        assert_eq!(decide(true, false, false), Follow::Reload);
        assert_eq!(decide(true, true, false), Follow::Conflict);
        assert_eq!(decide(false, true, false), Follow::Nothing);
        assert_eq!(decide(false, false, false), Follow::Nothing);
    }

    #[test]
    fn nothing_happens_while_a_load_or_save_is_under_way() {
        assert_eq!(decide(true, false, true), Follow::Nothing);
        assert_eq!(decide(true, true, true), Follow::Nothing);
    }

    #[test]
    fn the_first_look_records_and_later_looks_see_content_changes_only() {
        let path = temp("probe");
        std::fs::write(&path, "a = 1\n").unwrap();
        let first = probe(&path, None);
        assert!(!first.changed && first.now.is_some());
        let again = probe(&path, first.now.as_ref());
        assert!(!again.changed);

        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(&path, "a = 1\n").unwrap();
        assert!(!probe(&path, first.now.as_ref()).changed, "same content");

        std::fs::write(&path, "a = 22\n").unwrap();
        let moved = probe(&path, first.now.as_ref());
        assert!(moved.changed);
        std::fs::remove_file(&path).unwrap();
        let gone = probe(&path, moved.now.as_ref());
        assert!(gone.changed && gone.now.is_none());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
