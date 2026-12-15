//! Persistent host state: `state.json` in the state directory.
//!
//! Holds the id allocator and the metadata of known sessions so ids are never reused and a
//! restarted host can still list sessions it lost. Writes are atomic (temp file + rename).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use menel_ipc::msg::{SessionInfo, SessionState};
use serde::{Deserialize, Serialize};

/// File name inside the state directory.
pub const STATE_FILE: &str = "state.json";
const STATE_VERSION: u32 = 1;
/// Finished sessions kept in the file (the oldest are dropped first).
const MAX_FINISHED: usize = 256;

/// Contents of `state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateFile {
    /// Format version.
    pub version: u32,
    /// Next `SessionId` to allocate.
    pub next_session_id: u64,
    /// Next `AgentId` to allocate (absent in files written before agent detection).
    #[serde(default = "first_id")]
    pub next_agent_id: u64,
    /// Next `AttentionId` to allocate (absent in files written before agent detection).
    #[serde(default = "first_id")]
    pub next_attention_id: u64,
    /// Known sessions, oldest first.
    pub sessions: Vec<SessionInfo>,
    /// How each session was started, by session id, for `Restart` (ADR-0018). Absent in files
    /// written before it; a session may have none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub launches: BTreeMap<u64, Launch>,
}

/// What a session ran, without its environment: `state.json` never holds the environment, which
/// may carry secrets from `menel.toml` (ADR-0018 §1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    /// The spawn's working directory, as the client asked for it.
    #[serde(default)]
    pub cwd: Option<String>,
}

impl StateFile {
    /// Protocol v2 named workspace sessions `<workspace>/<session>`; v3 keeps the group apart.
    fn migrate_names(&mut self) {
        for s in &mut self.sessions {
            if s.group.is_none()
                && let Some((group, name)) = s.name.split_once('/')
            {
                s.group = Some(group.to_owned());
                s.name = name.to_owned();
                s.declared = true;
            }
        }
    }
}

fn first_id() -> u64 {
    1
}

impl Default for StateFile {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            next_session_id: 1,
            next_agent_id: 1,
            next_attention_id: 1,
            sessions: Vec::new(),
            launches: BTreeMap::new(),
        }
    }
}

impl StateFile {
    /// Marks sessions that were `Booting` or `Running` as `Lost` (their process is not attached
    /// to this host instance) and makes sure the allocator stays ahead of every known id.
    /// Returns how many sessions were marked.
    pub fn recover(&mut self) -> usize {
        let mut lost = 0;
        for s in &mut self.sessions {
            if matches!(s.state, SessionState::Booting | SessionState::Running) {
                s.state = SessionState::Lost;
                s.pid = None;
                lost += 1;
            }
            self.next_session_id = self.next_session_id.max(s.id.0 + 1);
        }
        lost
    }

    /// Drops the oldest finished sessions beyond the retention limit.
    fn trim(&mut self) {
        let finished =
            |s: &SessionInfo| !matches!(s.state, SessionState::Booting | SessionState::Running);
        let mut excess = self
            .sessions
            .iter()
            .filter(|s| finished(s))
            .count()
            .saturating_sub(MAX_FINISHED);
        self.sessions.retain(|s| {
            if excess > 0 && finished(s) {
                excess -= 1;
                false
            } else {
                true
            }
        });
        let kept: Vec<u64> = self.sessions.iter().map(|s| s.id.0).collect();
        self.launches.retain(|id, _| kept.contains(id));
    }
}

fn path(dir: &Path) -> PathBuf {
    dir.join(STATE_FILE)
}

/// Loads the state from `dir`. A missing file gives the default state; a corrupt one is moved
/// aside to `state.json.corrupt` and the default state is returned.
pub fn load(dir: &Path) -> io::Result<StateFile> {
    let p = path(dir);
    let text = match fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(StateFile::default()),
        Err(e) => return Err(e),
    };
    match serde_json::from_str::<StateFile>(&text) {
        Ok(mut s) if s.version == STATE_VERSION => {
            s.migrate_names();
            Ok(s)
        }
        _ => {
            hlog!("unreadable {}; moved to {STATE_FILE}.corrupt", p.display());
            let _ = fs::rename(&p, dir.join(format!("{STATE_FILE}.corrupt")));
            Ok(StateFile::default())
        }
    }
}

/// Writes `state` atomically into `dir`.
pub fn save(dir: &Path, state: &StateFile) -> io::Result<()> {
    let mut state = state.clone();
    state.trim();
    let json = serde_json::to_vec_pretty(&state).map_err(io::Error::other)?;
    let tmp = dir.join(format!("{STATE_FILE}.tmp"));
    fs::write(&tmp, json)?;
    fs::rename(&tmp, path(dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_ipc::msg::{SessionId, SessionKind, Size};

    fn info(cwd: Option<&str>) -> SessionInfo {
        SessionInfo {
            id: SessionId(1),
            name: "s".into(),
            kind: SessionKind::Native,
            state: SessionState::Exited(Some(0)),
            size: Size { cols: 80, rows: 24 },
            created_ms: 0,
            pid: None,
            last_seq: 0,
            cwd: cwd.map(Into::into),
            group: None,
            parent: None,
            declared: false,
            color: None,
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mh-state-{tag}-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn state_without_cwd_still_loads() {
        let dir = temp_dir("old");
        let mut value = serde_json::to_value(StateFile {
            sessions: vec![info(Some("/x"))],
            ..StateFile::default()
        })
        .unwrap();
        value["sessions"][0].as_object_mut().unwrap().remove("cwd");
        fs::write(path(&dir), value.to_string()).unwrap();
        let loaded = load(&dir).unwrap();
        assert_eq!(loaded.sessions.len(), 1);
        assert_eq!(loaded.sessions[0].cwd, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v2_workspace_names_migrate_to_groups() {
        let dir = temp_dir("v2");
        let mut web = info(None);
        web.name = "web/api".into();
        let mut scratch = info(None);
        scratch.id = SessionId(2);
        scratch.name = "scratch".into();
        let mut value = serde_json::to_value(StateFile {
            sessions: vec![web, scratch],
            ..StateFile::default()
        })
        .unwrap();
        for s in value["sessions"].as_array_mut().unwrap() {
            let o = s.as_object_mut().unwrap();
            for k in ["group", "parent", "declared", "color"] {
                o.remove(k);
            }
        }
        fs::write(path(&dir), value.to_string()).unwrap();
        let loaded = load(&dir).unwrap();
        let (a, b) = (&loaded.sessions[0], &loaded.sessions[1]);
        assert_eq!(a.group.as_deref(), Some("web"));
        assert_eq!(a.name, "api");
        assert!(a.declared);
        assert_eq!(b.group, None);
        assert_eq!(b.name, "scratch");
        assert!(!b.declared);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn group_fields_round_trip() {
        let dir = temp_dir("grp");
        let mut s = info(None);
        s.group = Some("web".into());
        s.parent = Some(SessionId(9));
        s.declared = true;
        s.color = Some(menel_ipc::msg::ProjectColor::Orchid);
        let state = StateFile {
            sessions: vec![s],
            ..StateFile::default()
        };
        save(&dir, &state).unwrap();
        assert_eq!(load(&dir).unwrap(), state);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn launches_round_trip_and_older_files_have_none() {
        let dir = temp_dir("launch");
        let mut state = StateFile {
            sessions: vec![info(None)],
            ..StateFile::default()
        };
        let launch = Launch {
            program: "pwsh.exe".into(),
            args: vec!["-NoLogo".into()],
            cwd: Some("C:\\work".into()),
        };
        state.launches.insert(1, launch.clone());
        state.launches.insert(42, launch);
        save(&dir, &state).unwrap();
        let loaded = load(&dir).unwrap();
        assert_eq!(
            loaded.launches.len(),
            1,
            "the launch of a gone session is trimmed"
        );
        assert_eq!(loaded.launches[&1].program, "pwsh.exe");
        let mut value = serde_json::to_value(&loaded).unwrap();
        value.as_object_mut().unwrap().remove("launches");
        fs::write(path(&dir), value.to_string()).unwrap();
        assert!(load(&dir).unwrap().launches.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cwd_round_trips() {
        let dir = temp_dir("rt");
        let state = StateFile {
            sessions: vec![info(Some("/tmp/a b"))],
            ..StateFile::default()
        };
        save(&dir, &state).unwrap();
        assert_eq!(load(&dir).unwrap(), state);
        let _ = fs::remove_dir_all(&dir);
    }
}
