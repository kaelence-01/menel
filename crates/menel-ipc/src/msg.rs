//! Protocol messages between the session host and its clients, plus sequence helpers.
//!
//! All types are serialised with postcard inside the frames of [`crate::codec`]. Enum variant
//! order is part of the wire format: append new variants at the end and bump
//! [`PROTOCOL_VERSION`] on any incompatible change.

use serde::{Deserialize, Serialize};

pub mod git;
pub mod guest;

pub use git::{GitBranch, GitError, GitErrorKind, GitInfo, GitWorktree};

/// Version of the client/host protocol announced in the `Hello` messages.
/// Version 2 added `SessionInfo::cwd`, which changes the wire encoding of `SessionInfo`.
/// Version 3 added `group`, `parent`, `declared` and `color` to `SessionSpec` and `SessionInfo`
/// (ADR-0012).
/// Version 4 made decoding tolerant and added `HostMsg::Hello::features` (ADR-0014). Later
/// additions are gated by a feature instead of a new version: [`FEATURE_GIT`],
/// [`FEATURE_ADOPT`] (ADR-0016), [`FEATURE_RESTART`] (ADR-0018) and [`FEATURE_SCREEN`]
/// (ADR-0023).
pub const PROTOCOL_VERSION: u16 = 4;

/// Host feature: it answers the Git requests of ADR-0014 (`GitStatus`, `GitBranches`,
/// `GitSwitch`, `GitWorktree`). A client sends them only when `Hello::features` lists it.
pub const FEATURE_GIT: &str = "git";

/// Host feature: it answers `ClientMsg::Adopt` and announces changes with
/// `HostMsg::SessionUpdated` (ADR-0016).
pub const FEATURE_ADOPT: &str = "adopt";

/// Host feature: it answers `ClientMsg::Restart` and announces the new session with
/// `HostMsg::SessionReplaced` (ADR-0018).
pub const FEATURE_RESTART: &str = "restart";

/// Host feature: it answers `ClientMsg::ScreenText` with `HostMsg::ScreenText` (ADR-0023).
pub const FEATURE_SCREEN: &str = "screen";

/// Most lines a `ClientMsg::ScreenText` gets back; the host clamps larger requests.
pub const MAX_SCREEN_LINES: u32 = 2_000;

/// Identifier of a terminal session, unique within a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SessionId(pub u64);

/// Identifier of a detected agent, unique within a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AgentId(pub u64);

/// Identifier of an item in the attention queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AttentionId(pub u64);

/// Terminal size in character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
}

/// Where a session's process runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionKind {
    /// A process of the host's own operating system.
    Native,
    /// A process inside a WSL distribution, reached through `menel-guest`.
    Wsl {
        /// Name of the WSL distribution.
        distro: String,
    },
}

/// Program and arguments that start the user's login shell in a WSL session: `sh` looks the
/// shell up in the guest's passwd database, so it works whatever the user's shell is.
pub const WSL_LOGIN_SHELL: (&str, [&str; 2]) = (
    "sh",
    [
        "-c",
        "exec \"$(getent passwd \"$(id -un)\" | cut -d: -f7)\" -l",
    ],
);

/// Entry of the project palette (ADR-0012). The UI maps each one to a colour token.
/// Variant order is part of the wire format: append only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectColor {
    Periwinkle,
    Lilac,
    Violet,
    Orchid,
    Lime,
}

impl ProjectColor {
    pub const ALL: [ProjectColor; 5] = [
        ProjectColor::Periwinkle,
        ProjectColor::Lilac,
        ProjectColor::Violet,
        ProjectColor::Orchid,
        ProjectColor::Lime,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ProjectColor::Periwinkle => "periwinkle",
            ProjectColor::Lilac => "lilac",
            ProjectColor::Violet => "violet",
            ProjectColor::Orchid => "orchid",
            ProjectColor::Lime => "lime",
        }
    }

    /// Case-insensitive; surrounding spaces are ignored.
    pub fn from_name(s: &str) -> Option<ProjectColor> {
        let s = s.trim();
        Self::ALL
            .into_iter()
            .find(|c| c.name().eq_ignore_ascii_case(s))
    }

    /// Colour for a group when no session of it carries one. FNV-1a over the UTF-8 bytes, so it
    /// is stable across runs and machines.
    pub fn for_group(group: &str) -> ProjectColor {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in group.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Self::ALL[(hash % Self::ALL.len() as u64) as usize]
    }
}

/// Everything needed to start a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSpec {
    /// Display name.
    pub name: String,
    /// Where to run it.
    pub kind: SessionKind,
    /// Program to execute.
    pub program: String,
    /// Arguments after the program.
    pub args: Vec<String>,
    /// Working directory; `None` means the host's default.
    pub cwd: Option<String>,
    /// Extra environment variables.
    pub env: Vec<(String, String)>,
    /// Initial terminal size.
    pub size: Size,
    /// Project the session belongs to; `None` is ungrouped.
    #[serde(default)]
    pub group: Option<String>,
    /// Session that started this one (an orchestrator); `None` for a top-level tab.
    #[serde(default)]
    pub parent: Option<SessionId>,
    /// Started by `menel-cli up` from a `menel.toml`.
    #[serde(default)]
    pub declared: bool,
    /// Project colour override; `None` lets the UI pick one.
    #[serde(default)]
    pub color: Option<ProjectColor>,
}

/// Lifecycle state of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionState {
    /// Being started.
    Booting,
    /// Running.
    Running,
    /// The process exited with this code, if the platform reported one.
    Exited(Option<i32>),
    /// Killed on request.
    Killed,
    /// The host lost track of the process (for example the WSL guest vanished).
    Lost,
}

/// Snapshot of a session's identity and state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    /// Session id.
    pub id: SessionId,
    /// Display name.
    pub name: String,
    /// Where it runs.
    pub kind: SessionKind,
    /// Current state.
    pub state: SessionState,
    /// Current terminal size.
    pub size: Size,
    /// Creation time, milliseconds since the Unix epoch.
    pub created_ms: u64,
    /// Process id of the session's root process, if known.
    pub pid: Option<u32>,
    /// Sequence number of the last output chunk produced.
    pub last_seq: u64,
    /// Working directory as last reported by the shell (OSC 7 / OSC 9;9), as a path in the
    /// session's own system. `None` until the first report: the spawn's `cwd` is not used, since
    /// it goes stale after the first `cd` in a shell that never reports. Defaults to `None` in
    /// `state.json` files written before it existed.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Project the session belongs to; `None` is ungrouped.
    #[serde(default)]
    pub group: Option<String>,
    /// Session that started this one (an orchestrator); `None` for a top-level tab.
    #[serde(default)]
    pub parent: Option<SessionId>,
    /// Started by `menel-cli up` from a `menel.toml`.
    #[serde(default)]
    pub declared: bool,
    /// Project colour override; `None` lets the UI pick one.
    #[serde(default)]
    pub color: Option<ProjectColor>,
}

/// Kind of agent, named after its detection template (for example `"claude"`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgentKind(pub String);

/// State of an agent as inferred by the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentState {
    /// Process detected, not yet doing work.
    Starting,
    /// Actively working.
    Working,
    /// Blocked until the user answers.
    WaitingForInput,
    /// Alive but idle.
    Idle,
    /// Finished successfully.
    Done,
    /// Finished with an error.
    Failed,
}

/// How sure the host is about an inferred agent state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Confidence {
    /// Strong signal.
    High,
    /// Plausible signal.
    Medium,
    /// Heuristic guess.
    Low,
}

/// Identity and state of a detected agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    /// Agent id.
    pub id: AgentId,
    /// Session the agent runs in.
    pub session: SessionId,
    /// Agent kind.
    pub kind: AgentKind,
    /// Process id of the agent.
    pub pid: u32,
    /// Parent agent for sub-agents.
    pub parent: Option<AgentId>,
    /// Current state.
    pub state: AgentState,
    /// Confidence in `state`.
    pub confidence: Confidence,
}

/// What a [`Metrics`] sample covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetricsScope {
    /// All processes of a session.
    Session(SessionId),
    /// The process subtree of an agent.
    Agent(AgentId),
    /// The host process itself.
    Host,
}

/// Resource usage sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metrics {
    /// What was measured.
    pub scope: MetricsScope,
    /// Accumulated CPU time in milliseconds.
    pub cpu_ms: u64,
    /// Resident memory in bytes.
    pub rss_bytes: u64,
    /// Bytes read, if the platform exposes it.
    pub io_read_bytes: Option<u64>,
    /// Bytes written, if the platform exposes it.
    pub io_write_bytes: Option<u64>,
    /// Number of processes.
    pub procs: u32,
}

/// Reason an item entered the attention queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttentionKind {
    /// An agent waits for the user.
    WaitingForInput,
    /// An agent finished.
    Done,
    /// An agent failed.
    Failed,
    /// Resource budget nearly exhausted.
    BudgetNear,
    /// Resource budget exceeded.
    BudgetOver,
    /// A session's process exited.
    SessionExited,
}

/// One entry of the attention queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttentionItem {
    /// Item id.
    pub id: AttentionId,
    /// Why it was raised.
    pub kind: AttentionKind,
    /// Session concerned.
    pub session: SessionId,
    /// Agent concerned, if any.
    pub agent: Option<AgentId>,
    /// Human-readable text.
    pub text: String,
    /// Time raised, milliseconds since the Unix epoch.
    pub ts_ms: u64,
}

/// Message from a client to the host.
///
/// Wire format rule (ADR-0014): variant order is part of the format. New variants go at the end;
/// the version bumps only when an existing message changes shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMsg {
    /// First message on a connection.
    Hello {
        /// Protocol version of the client.
        version: u16,
        /// Client name, for logs.
        client: String,
    },
    /// Ask for the session list.
    List,
    /// Start a session.
    Spawn(SessionSpec),
    /// Send bytes to a session's terminal.
    Input {
        /// Target session.
        session: SessionId,
        /// Raw bytes.
        bytes: Vec<u8>,
    },
    /// Resize a session's terminal.
    Resize {
        /// Target session.
        session: SessionId,
        /// New size.
        size: Size,
    },
    /// Kill a session.
    Kill {
        /// Target session.
        session: SessionId,
    },
    /// Start receiving a session's output.
    Attach {
        /// Target session.
        session: SessionId,
        /// Resume after this sequence number; `None` asks for a fresh snapshot.
        from_seq: Option<u64>,
    },
    /// Stop receiving a session's output.
    Detach {
        /// Target session.
        session: SessionId,
    },
    /// Mark an attention item as handled.
    AckAttention {
        /// Item to resolve.
        id: AttentionId,
    },
    /// Raise a user-visible notification, optionally tied to a session.
    Notify {
        /// Related session.
        session: Option<SessionId>,
        /// Notification text.
        text: String,
    },
    /// Ask the host to exit.
    Shutdown,
    /// Remove a finished session (exited, killed or lost) from the host entirely: metadata,
    /// output ring and engine. Refused with `BadRequest` while the session is running.
    /// Appended after `Shutdown` to keep the wire encoding of the earlier variants.
    Forget {
        /// Finished session to forget.
        session: SessionId,
    },
    /// Give a session a new display name (checked with [`check_session_name`]). Refused with
    /// `BadRequest` for declared sessions and for a name another session of the same group
    /// already has. Answered by a broadcast `SessionRenamed`.
    Rename { session: SessionId, name: String },
    /// Ask for the Git state of the session's folder. Answered by `HostMsg::GitStatus`.
    /// Feature [`FEATURE_GIT`].
    GitStatus { session: SessionId },
    /// Ask for the branches and worktrees of the session's repository. Answered by
    /// `HostMsg::GitBranches`. Feature [`FEATURE_GIT`].
    GitBranches { session: SessionId },
    /// Switch the session's folder to `branch` (a local name, or `<remote>/<branch>` to track a
    /// remote one). Answered by `HostMsg::GitDone`. Feature [`FEATURE_GIT`].
    GitSwitch { session: SessionId, branch: String },
    /// Create, or find, the worktree of `branch`. Answered by `HostMsg::GitDone` with its path.
    /// Feature [`FEATURE_GIT`].
    GitWorktree { session: SessionId, branch: String },
    /// Mark a running session as declared in project `group` under `name`, with `parent` and
    /// `color`, without restarting it. Checked like `Spawn` and `Rename`. Answered by a
    /// broadcast `HostMsg::SessionUpdated`. Feature [`FEATURE_ADOPT`].
    Adopt {
        session: SessionId,
        group: String,
        name: String,
        parent: Option<SessionId>,
        color: Option<ProjectColor>,
    },
    /// Start a finished (`Exited`, `Killed`) or `Lost` session again as a new session with the
    /// program it ran. Once the new one runs, the host broadcasts `SessionReplaced` and removes
    /// the old one; a failed spawn leaves the old one and answers `SpawnFailed`. Feature
    /// [`FEATURE_RESTART`].
    Restart { session: SessionId },
    /// Ask for a session's screen as plain text. `lines = 0` means the visible screen; `lines =
    /// N` the last N rows, scrollback included, ending at the bottom row of the screen, at most
    /// [`MAX_SCREEN_LINES`]. Answered by `HostMsg::ScreenText`. Feature [`FEATURE_SCREEN`].
    ScreenText { session: SessionId, lines: u32 },
}

/// Error category in [`HostMsg::Error`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    /// Client and host protocol versions are incompatible.
    VersionMismatch,
    /// The session id does not exist.
    UnknownSession,
    /// The process could not be started.
    SpawnFailed,
    /// Malformed or unexpected request.
    BadRequest,
    /// Host-side failure.
    Internal,
}

/// Message from the host to a client.
///
/// Wire format rule (ADR-0014): variant order is part of the format. New variants go at the end;
/// the version bumps only when an existing message changes shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostMsg {
    /// Answer to the client's `Hello`.
    Hello {
        /// Protocol version of the host.
        version: u16,
        /// Process id of the host.
        host_pid: u32,
        /// Optional abilities of this host, such as [`FEATURE_GIT`].
        features: Vec<String>,
    },
    /// Answer to `List`.
    Sessions(Vec<SessionInfo>),
    /// Currently detected agents.
    Agents(Vec<AgentInfo>),
    /// A session was created.
    SessionCreated(SessionInfo),
    /// A session changed state.
    SessionState {
        /// Session concerned.
        session: SessionId,
        /// New state.
        state: SessionState,
    },
    /// Screen redraw sent on `Attach`.
    Snapshot {
        /// Session concerned.
        session: SessionId,
        /// Sequence number of the last chunk the snapshot includes.
        seq: u64,
        /// Terminal size the snapshot was rendered for.
        size: Size,
        /// VT byte stream that redraws the screen.
        vt: Vec<u8>,
    },
    /// A chunk of session output.
    Output {
        /// Session concerned.
        session: SessionId,
        /// Per-session chunk counter, strictly increasing by one.
        seq: u64,
        /// Raw bytes.
        bytes: Vec<u8>,
    },
    /// Resource usage sample.
    Metrics(Metrics),
    /// A new agent was detected.
    AgentDetected(AgentInfo),
    /// An agent changed state.
    AgentState {
        /// Agent concerned.
        agent: AgentId,
        /// New state.
        state: AgentState,
        /// Confidence in the new state.
        confidence: Confidence,
    },
    /// An agent's process is gone.
    AgentGone {
        /// Agent concerned.
        agent: AgentId,
    },
    /// A new attention item.
    Attention(AttentionItem),
    /// An attention item was resolved.
    AttentionResolved {
        /// Item resolved.
        id: AttentionId,
    },
    /// A request failed.
    Error {
        /// Error category.
        code: ErrorCode,
        /// Human-readable detail.
        message: String,
    },
    /// A session was removed from the host (`Forget`); clients drop it.
    SessionRemoved {
        /// Session removed.
        session: SessionId,
    },
    /// A session got a new name (`Rename`).
    SessionRenamed { session: SessionId, name: String },
    /// The program of a session rang the bell (BEL), whether or not the session is attached.
    /// At most one per session every [`BELL_MIN_INTERVAL_MS`]; the bells in between are dropped.
    /// Appended last to keep the wire encoding of the earlier variants.
    Bell { session: SessionId },
    /// A session's working directory changed (see [`SessionInfo::cwd`]). Sent only on a change,
    /// not on every prompt. Appended last to keep the wire encoding of the earlier variants.
    SessionCwd { session: SessionId, cwd: String },
    /// Answer to `ClientMsg::GitStatus`; `None` when the folder is not in a repository or the
    /// session has not reported its folder yet. Feature [`FEATURE_GIT`].
    GitStatus {
        session: SessionId,
        info: Option<GitInfo>,
    },
    /// Answer to `ClientMsg::GitBranches`. `remote` holds names such as `origin/main`.
    /// Feature [`FEATURE_GIT`].
    GitBranches {
        session: SessionId,
        local: Vec<GitBranch>,
        remote: Vec<String>,
        worktrees: Vec<GitWorktree>,
    },
    /// Answer to `GitSwitch` and `GitWorktree`: git's message, or for a worktree its path.
    /// Feature [`FEATURE_GIT`].
    GitDone {
        session: SessionId,
        result: Result<String, GitError>,
    },
    /// The full new metadata of a session whose group, name, parent, declared flag or colour
    /// changed. Older clients skip it as an unknown frame.
    SessionUpdated(SessionInfo),
    /// `new` was started by `Restart` of `old` and takes its place. Sent after
    /// `SessionCreated(new)` and before `SessionRemoved { old }`. Older clients skip it.
    SessionReplaced { old: SessionId, new: SessionId },
    /// Answer to `ClientMsg::ScreenText`: one string per terminal row (soft wraps not joined),
    /// no escape codes, trailing spaces trimmed. `seq` is the last output chunk the text
    /// includes. Feature [`FEATURE_SCREEN`].
    ScreenText {
        session: SessionId,
        seq: u64,
        cols: u16,
        rows: u16,
        lines: Vec<String>,
    },
}

/// Shortest time between two [`HostMsg::Bell`] of the same session, in milliseconds.
pub const BELL_MIN_INTERVAL_MS: u64 = 1_000;

/// Longest session name accepted by `Rename`, in characters.
pub const MAX_SESSION_NAME: usize = 64;

/// Checks a new name for `Rename`: 1 to [`MAX_SESSION_NAME`] characters once trimmed, no control
/// characters and no `/` (kept forbidden so names stay unambiguous in logs and CLI output).
/// Returns the trimmed name, or a one-line reason for the user.
pub fn check_session_name(name: &str) -> Result<String, String> {
    check_name(name, "name")
}

/// Checks a project name (`SessionSpec::group`) with the rules of [`check_session_name`].
pub fn check_group_name(name: &str) -> Result<String, String> {
    check_name(name, "project name")
}

fn check_name(name: &str, what: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("the {what} is empty"));
    }
    if name.chars().count() > MAX_SESSION_NAME {
        return Err(format!(
            "the {what} is longer than {MAX_SESSION_NAME} characters"
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(format!("the {what} has control characters"));
    }
    if name.contains('/') {
        return Err(format!("`/` is not allowed in a {what}"));
    }
    Ok(name.to_owned())
}

/// Returns true if `next` directly follows `prev` in the output sequence.
pub fn is_contiguous(prev: u64, next: u64) -> bool {
    prev.checked_add(1) == Some(next)
}

/// Verdict of [`SeqTracker::observe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeqCheck {
    /// First observation or exactly `prev + 1`.
    Ok,
    /// `missing` chunks were skipped; the consumer must resynchronise.
    Gap {
        /// Number of skipped chunks.
        missing: u64,
    },
    /// The chunk was already seen (same or older sequence number); ignore it.
    Duplicate,
}

/// Tracks the sequence numbers of one output stream and reports gaps and duplicates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeqTracker {
    last: Option<u64>,
}

impl SeqTracker {
    /// Creates a tracker that accepts any first sequence number.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a tracker that expects `last + 1` next (for example after a snapshot).
    pub fn starting_after(last: u64) -> Self {
        Self { last: Some(last) }
    }

    /// Last accepted sequence number, if any.
    pub fn last(&self) -> Option<u64> {
        self.last
    }

    /// Records `seq` and classifies it. A gap still advances the tracker, a duplicate does not.
    pub fn observe(&mut self, seq: u64) -> SeqCheck {
        match self.last {
            None => {
                self.last = Some(seq);
                SeqCheck::Ok
            }
            Some(prev) if is_contiguous(prev, seq) => {
                self.last = Some(seq);
                SeqCheck::Ok
            }
            Some(prev) if seq <= prev => SeqCheck::Duplicate,
            Some(prev) => {
                self.last = Some(seq);
                SeqCheck::Gap {
                    missing: seq - prev - 1,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contiguous_sequences() {
        assert!(is_contiguous(0, 1));
        assert!(is_contiguous(41, 42));
    }

    #[test]
    fn detects_gaps_duplicates_and_overflow() {
        assert!(!is_contiguous(1, 3));
        assert!(!is_contiguous(5, 5));
        assert!(!is_contiguous(5, 4));
        assert!(!is_contiguous(u64::MAX, 0));
    }

    #[test]
    fn tracker_classifies() {
        let mut t = SeqTracker::new();
        assert_eq!(t.observe(10), SeqCheck::Ok);
        assert_eq!(t.observe(11), SeqCheck::Ok);
        assert_eq!(t.observe(11), SeqCheck::Duplicate);
        assert_eq!(t.observe(9), SeqCheck::Duplicate);
        assert_eq!(t.observe(14), SeqCheck::Gap { missing: 2 });
        assert_eq!(t.last(), Some(14));
        assert_eq!(t.observe(15), SeqCheck::Ok);
        let mut t = SeqTracker::starting_after(5);
        assert_eq!(t.observe(7), SeqCheck::Gap { missing: 1 });
    }

    #[test]
    fn session_name_is_trimmed_and_checked() {
        assert_eq!(
            check_session_name("  api server ").as_deref(),
            Ok("api server")
        );
        assert!(check_session_name("   ").is_err());
        assert!(check_session_name("a/b").is_err());
        assert!(check_session_name("a\nb").is_err());
        assert!(check_session_name("a\u{7f}").is_err());
        let max = "ñ".repeat(MAX_SESSION_NAME);
        assert_eq!(check_session_name(&max), Ok(max.clone()));
        assert!(check_session_name(&format!("{max}x")).is_err());
    }

    #[test]
    fn project_color_names_round_trip() {
        for c in ProjectColor::ALL {
            assert_eq!(ProjectColor::from_name(c.name()), Some(c));
        }
        assert_eq!(
            ProjectColor::from_name("  LiLaC "),
            Some(ProjectColor::Lilac)
        );
        assert_eq!(ProjectColor::from_name("red"), None);
    }

    #[test]
    fn project_color_for_group_is_stable_and_spread() {
        let groups = ["web", "api", "menel", "acl-financiero", "shop", "docs"];
        let colors: Vec<_> = groups.iter().map(|g| ProjectColor::for_group(g)).collect();
        for (g, c) in groups.iter().zip(&colors) {
            assert_eq!(ProjectColor::for_group(g), *c);
        }
        let distinct: std::collections::HashSet<_> = colors.into_iter().collect();
        assert!(distinct.len() >= 3, "{distinct:?}");
    }

    #[test]
    fn group_names_follow_session_name_rules() {
        assert_eq!(check_group_name("  web ").as_deref(), Ok("web"));
        assert!(check_group_name("  ").is_err());
        assert!(check_group_name("a\nb").is_err());
        assert!(check_group_name(&"x".repeat(MAX_SESSION_NAME + 1)).is_err());
        let slash = check_group_name("a/b").unwrap_err();
        assert!(slash.contains("project name"), "{slash}");
    }

    #[test]
    fn messages_round_trip() {
        let spec = SessionSpec {
            name: "dev".into(),
            kind: SessionKind::Wsl {
                distro: "Debian".into(),
            },
            program: "bash".into(),
            args: vec!["-l".into()],
            cwd: Some("/home".into()),
            env: vec![("A".into(), "b".into())],
            size: Size {
                cols: 120,
                rows: 30,
            },
            group: Some("web".into()),
            parent: Some(SessionId(4)),
            declared: true,
            color: Some(ProjectColor::Lime),
        };
        let msgs = vec![
            ClientMsg::Hello {
                version: PROTOCOL_VERSION,
                client: "cli".into(),
            },
            ClientMsg::Spawn(spec),
            ClientMsg::Attach {
                session: SessionId(1),
                from_seq: Some(4),
            },
            ClientMsg::Notify {
                session: None,
                text: "hi".into(),
            },
            ClientMsg::Forget {
                session: SessionId(3),
            },
        ];
        for m in msgs {
            let bytes = postcard::to_stdvec(&m).unwrap();
            assert_eq!(postcard::from_bytes::<ClientMsg>(&bytes).unwrap(), m);
        }
        let h = HostMsg::Attention(AttentionItem {
            id: AttentionId(2),
            kind: AttentionKind::Done,
            session: SessionId(1),
            agent: Some(AgentId(9)),
            text: "done".into(),
            ts_ms: 1,
        });
        let bytes = postcard::to_stdvec(&h).unwrap();
        assert_eq!(postcard::from_bytes::<HostMsg>(&bytes).unwrap(), h);
    }

    #[test]
    fn existing_variants_keep_their_wire_index() {
        // postcard encodes the variant index first: new variants may only be appended.
        let idx = |m: &ClientMsg| postcard::to_stdvec(m).unwrap()[0];
        assert_eq!(idx(&ClientMsg::List), 1);
        assert_eq!(idx(&ClientMsg::Shutdown), 10);
        assert_eq!(
            idx(&ClientMsg::Forget {
                session: SessionId(1)
            }),
            11
        );
    }

    #[test]
    fn session_removed_is_the_last_host_variant() {
        let m = HostMsg::SessionRemoved {
            session: SessionId(3),
        };
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(
            bytes[0], 14,
            "SessionRemoved must stay appended after Error"
        );
        assert_eq!(postcard::from_bytes::<HostMsg>(&bytes).unwrap(), m);
    }

    #[test]
    fn bell_round_trips_and_is_appended_after_session_renamed() {
        let rename = HostMsg::SessionRenamed {
            session: SessionId(3),
            name: "x".into(),
        };
        let m = HostMsg::Bell {
            session: SessionId(3),
        };
        let idx = |m: &HostMsg| postcard::to_stdvec(m).unwrap()[0];
        assert_eq!(idx(&m), idx(&rename) + 1);
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<HostMsg>(&bytes).unwrap(), m);
    }

    #[test]
    fn session_cwd_round_trips_and_is_appended_after_bell() {
        let bell = HostMsg::Bell {
            session: SessionId(3),
        };
        let m = HostMsg::SessionCwd {
            session: SessionId(3),
            cwd: "/home/u/src".into(),
        };
        let idx = |m: &HostMsg| postcard::to_stdvec(m).unwrap()[0];
        assert_eq!(idx(&m), idx(&bell) + 1);
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<HostMsg>(&bytes).unwrap(), m);
    }

    #[test]
    fn git_messages_round_trip_and_are_appended() {
        let session = SessionId(2);
        let client = vec![
            ClientMsg::GitStatus { session },
            ClientMsg::GitBranches { session },
            ClientMsg::GitSwitch {
                session,
                branch: "main".into(),
            },
            ClientMsg::GitWorktree {
                session,
                branch: "feature/x".into(),
            },
        ];
        let first = postcard::to_stdvec(&ClientMsg::Rename {
            session,
            name: "x".into(),
        })
        .unwrap()[0];
        for (i, m) in client.into_iter().enumerate() {
            let bytes = postcard::to_stdvec(&m).unwrap();
            assert_eq!(bytes[0], first + 1 + i as u8);
            assert_eq!(postcard::from_bytes::<ClientMsg>(&bytes).unwrap(), m);
        }
        let info = GitInfo {
            root: "/src/menel".into(),
            branch: None,
            head: "abc1234".into(),
            upstream: Some("origin/main".into()),
            ahead: 1,
            behind: 2,
            changed: 3,
            linked: true,
        };
        let host = [
            HostMsg::GitStatus {
                session,
                info: Some(info),
            },
            HostMsg::GitStatus {
                session,
                info: None,
            },
            HostMsg::GitBranches {
                session,
                local: vec![GitBranch {
                    name: "main".into(),
                    current: true,
                    worktree: Some("/src/menel".into()),
                }],
                remote: vec!["origin/main".into()],
                worktrees: vec![GitWorktree {
                    path: "/src/menel".into(),
                    branch: Some("main".into()),
                    head: "abc1234".into(),
                    main: true,
                }],
            },
            HostMsg::GitDone {
                session,
                result: Ok("Switched".into()),
            },
            HostMsg::GitDone {
                session,
                result: Err(GitError {
                    kind: GitErrorKind::Uncommitted { changed: 4 },
                    message: "4 changes".into(),
                }),
            },
            HostMsg::GitDone {
                session,
                result: Err(GitError {
                    kind: GitErrorKind::CheckedOutElsewhere { path: "/w".into() },
                    message: "elsewhere".into(),
                }),
            },
        ];
        let cwd = postcard::to_stdvec(&HostMsg::SessionCwd {
            session,
            cwd: "/".into(),
        })
        .unwrap()[0];
        for (i, m) in host.iter().enumerate() {
            let bytes = postcard::to_stdvec(m).unwrap();
            let expected = match i {
                0 | 1 => cwd + 1,
                2 => cwd + 2,
                _ => cwd + 3,
            };
            assert_eq!(bytes[0], expected);
            assert_eq!(&postcard::from_bytes::<HostMsg>(&bytes).unwrap(), m);
        }
        for kind in [
            GitErrorKind::NotFound,
            GitErrorKind::Timeout,
            GitErrorKind::Failed,
        ] {
            let e = GitError {
                kind,
                message: String::new(),
            };
            let bytes = postcard::to_stdvec(&e).unwrap();
            assert_eq!(postcard::from_bytes::<GitError>(&bytes).unwrap(), e);
        }
    }

    #[test]
    fn hello_features_round_trip() {
        let m = HostMsg::Hello {
            version: PROTOCOL_VERSION,
            host_pid: 7,
            features: vec![FEATURE_GIT.into()],
        };
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<HostMsg>(&bytes).unwrap(), m);
    }

    #[test]
    fn adopt_messages_round_trip() {
        let m = ClientMsg::Adopt {
            session: SessionId(3),
            group: "web".into(),
            name: "api".into(),
            parent: Some(SessionId(2)),
            color: Some(ProjectColor::Lime),
        };
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<ClientMsg>(&bytes).unwrap(), m);
        let info = SessionInfo {
            id: SessionId(3),
            name: "api".into(),
            kind: SessionKind::Native,
            state: SessionState::Running,
            size: Size { cols: 80, rows: 24 },
            created_ms: 1,
            pid: Some(9),
            last_seq: 4,
            cwd: None,
            group: Some("web".into()),
            parent: Some(SessionId(2)),
            declared: true,
            color: Some(ProjectColor::Lime),
        };
        let m = HostMsg::SessionUpdated(info);
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<HostMsg>(&bytes).unwrap(), m);
    }

    #[test]
    fn host_variant_indexes_are_pinned() {
        let idx = |m: &HostMsg| postcard::to_stdvec(m).unwrap()[0];
        assert_eq!(
            idx(&HostMsg::Hello {
                version: 4,
                host_pid: 1,
                features: vec![]
            }),
            0
        );
        assert_eq!(
            idx(&HostMsg::SessionCwd {
                session: SessionId(1),
                cwd: String::new()
            }),
            17
        );
    }

    #[test]
    fn restart_messages_round_trip_and_are_appended() {
        let m = ClientMsg::Restart {
            session: SessionId(7),
        };
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<ClientMsg>(&bytes).unwrap(), m);
        assert_eq!(bytes[0], 18, "Restart stays appended after Adopt");
        let m = HostMsg::SessionReplaced {
            old: SessionId(7),
            new: SessionId(9),
        };
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<HostMsg>(&bytes).unwrap(), m);
        assert_eq!(
            bytes[0], 22,
            "SessionReplaced stays appended after SessionUpdated"
        );
    }

    #[test]
    fn screen_messages_round_trip_and_are_appended() {
        let m = ClientMsg::ScreenText {
            session: SessionId(7),
            lines: 40,
        };
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<ClientMsg>(&bytes).unwrap(), m);
        assert_eq!(bytes[0], 19, "ScreenText stays appended after Restart");
        let m = HostMsg::ScreenText {
            session: SessionId(7),
            seq: 3,
            cols: 80,
            rows: 24,
            lines: vec!["$ ls".into(), String::new()],
        };
        let bytes = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<HostMsg>(&bytes).unwrap(), m);
        assert_eq!(
            bytes[0], 23,
            "ScreenText stays appended after SessionReplaced"
        );
    }
}
