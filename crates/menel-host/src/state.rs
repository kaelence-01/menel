//! Persistent host state: `state.json` in the state directory.
//!
//! Holds the id allocator and the metadata of known sessions so ids are never reused and a
//! restarted host can still list sessions it lost. Writes are atomic (temp file + rename).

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
        }
    }
}

impl StateFile {
    /// Marks sessions that were `Booting` or `Running` as `Lost` (their process is not attached
    /// to this host instance) and makes sure the allocator stays ahead of every known id.
    pub fn recover(&mut self) {
        for s in &mut self.sessions {
            if matches!(s.state, SessionState::Booting | SessionState::Running) {
                s.state = SessionState::Lost;
                s.pid = None;
            }
            self.next_session_id = self.next_session_id.max(s.id.0 + 1);
        }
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
        Ok(s) if s.version == STATE_VERSION => Ok(s),
        _ => {
            eprintln!(
                "menel-host: unreadable {}; moved to {}.corrupt",
                p.display(),
                STATE_FILE
            );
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
