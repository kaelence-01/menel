//! The host core: session registry, output ring buffers, terminal engines and client routing.
//!
//! One *core thread* owns all of this state and consumes a single [`Cmd`] channel fed by
//! backends (through a small bridge thread), client connections and spawn workers. Nothing in
//! the core blocks on I/O:
//!
//! - writes to a session (input, resize, query replies) go through a per-session I/O thread;
//! - `kill` and `Backend::spawn` run on short-lived worker threads;
//! - messages to clients go to a bounded per-client queue ([`Sink`]) drained by that client's
//!   writer thread. **A client whose queue overflows (message count or queued bytes) is
//!   disconnected** from the host's side: it is removed from every session and its queue is
//!   closed, so a slow or stuck client can never stall the host or other clients. It can
//!   reconnect and `Attach` with `from_seq` to resume without loss while the ring still has the
//!   chunks, or get a fresh `Snapshot` otherwise.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, channel, sync_channel,
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use menel_core::{AlacrittyEngine, EngineEvent, TerminalEngine};
use menel_ipc::msg::git::{GitError, GitErrorKind};
use menel_ipc::msg::{
    BELL_MIN_INTERVAL_MS, ClientMsg, ErrorCode, FEATURE_ADOPT, FEATURE_GIT, FEATURE_RESTART,
    FEATURE_SCREEN, FEATURE_WORKTREE_ADD, HostMsg, MAX_SCREEN_LINES, MetricsScope,
    PROTOCOL_VERSION, ProjectColor, SessionId, SessionInfo, SessionKind, SessionSpec, SessionState,
    Size, WSL_LOGIN_SHELL, check_group_name, check_session_name,
};
use menel_ipc::transport::Connection;

use crate::Limits;
use crate::agents::Agents;
use crate::backend::{Backend, BackendEvent, SessionHandle};
use crate::git::jobs::{self, Job, Outcome, Queue};
use crate::hostlog;
use crate::state::{self, Launch, StateFile};
use menel_agent::{AgentTemplate, SESSION_ENV};

/// Identifier of a connected client (host-local).
pub(crate) type ClientId = u64;

/// Granularity of the core loop's housekeeping (debounced persistence, expiry of finished
/// sessions).
const TICK: Duration = Duration::from_millis(250);
/// Period of the agent detector's timer (the ticker thread sends `Cmd::Tick`).
const AGENT_TICK: Duration = Duration::from_millis(500);
/// Minimum time between two debounced writes of `state.json`.
const SAVE_DEBOUNCE: Duration = Duration::from_secs(1);
/// Largest output chunk the core builds by merging queued backend chunks.
const COALESCE_MAX: usize = 64 * 1024;
/// How long `Shutdown` waits for killed sessions to report their exit.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Everything the core thread reacts to.
pub(crate) enum Cmd {
    /// An event from a backend.
    Backend(BackendEvent),
    /// A client finished the `Hello` handshake.
    Connect {
        id: ClientId,
        name: String,
        sink: Sink,
    },
    /// A request from a connected client.
    Client(ClientId, ClientMsg),
    /// A client sent a frame this host cannot decode (a request from a newer client).
    UnknownRequest(ClientId),
    /// A connection ended.
    Disconnect(ClientId),
    /// Agent detector timer (quiet and idle windows).
    Tick,
    /// A spawn worker finished.
    SpawnDone {
        session: SessionId,
        result: io::Result<Box<dyn SessionHandle>>,
    },
    /// A git worker finished `job` for `session`; `request` is what it ran.
    GitDone {
        session: SessionId,
        job: u64,
        request: Job,
        outcome: Outcome,
    },
}

// ---------------------------------------------------------------------------------------------
// Bounded per-client outgoing queue
// ---------------------------------------------------------------------------------------------

fn cost(msg: &HostMsg) -> usize {
    match msg {
        HostMsg::Output { bytes, .. } => bytes.len() + 32,
        HostMsg::Snapshot { vt, .. } => vt.len() + 64,
        _ => 128,
    }
}

/// Core-side end of a client's outgoing queue.
pub(crate) struct Sink {
    tx: SyncSender<HostMsg>,
    queued: Arc<AtomicUsize>,
    max_bytes: usize,
    /// Cleared by the core when it drops the client; the connection's reader thread watches it.
    pub(crate) alive: Arc<AtomicBool>,
    /// A clone of the client's connection, used to cut it when the core drops the client so the
    /// client's reader and writer threads (possibly blocked in I/O) end promptly.
    closer: Option<Connection>,
}

/// Writer-thread end of a client's outgoing queue.
pub(crate) struct Outbox {
    rx: Receiver<HostMsg>,
    queued: Arc<AtomicUsize>,
}

impl Outbox {
    /// Blocks for the next message; `None` once the core closed the queue and it is drained.
    pub(crate) fn next(&self) -> Option<HostMsg> {
        let msg = self.rx.recv().ok()?;
        self.queued.fetch_sub(cost(&msg), Ordering::AcqRel);
        Some(msg)
    }
}

impl Sink {
    /// Creates a queue holding at most `limits.queue_msgs` messages / `limits.queue_bytes` bytes.
    pub(crate) fn channel(limits: &Limits) -> (Sink, Outbox) {
        let (tx, rx) = sync_channel(limits.queue_msgs);
        let queued = Arc::new(AtomicUsize::new(0));
        (
            Sink {
                tx,
                queued: queued.clone(),
                max_bytes: limits.queue_bytes,
                alive: Arc::new(AtomicBool::new(true)),
                closer: None,
            },
            Outbox { rx, queued },
        )
    }

    /// Registers the connection to shut down when the client is dropped.
    pub(crate) fn set_closer(&mut self, conn: Connection) {
        self.closer = Some(conn);
    }

    /// Cuts the connection (idempotent), unblocking its threads.
    fn close(&self) {
        if let Some(c) = &self.closer {
            let _ = c.shutdown();
        }
    }

    /// Queues `msg` without blocking; `false` means the client is too slow (or gone).
    fn send(&self, msg: HostMsg) -> bool {
        let c = cost(&msg);
        if self.queued.fetch_add(c, Ordering::AcqRel) + c > self.max_bytes {
            self.queued.fetch_sub(c, Ordering::AcqRel);
            return false;
        }
        match self.tx.try_send(msg) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.queued.fetch_sub(c, Ordering::AcqRel);
                false
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Output ring
// ---------------------------------------------------------------------------------------------

/// Bounded history of output chunks, oldest dropped first.
struct Ring {
    chunks: VecDeque<(u64, Arc<Vec<u8>>)>,
    bytes: usize,
    cap: usize,
}

impl Ring {
    fn new(cap: usize) -> Self {
        Self {
            chunks: VecDeque::new(),
            bytes: 0,
            cap,
        }
    }

    fn push(&mut self, seq: u64, bytes: Arc<Vec<u8>>) {
        self.bytes += bytes.len();
        self.chunks.push_back((seq, bytes));
        while self.bytes > self.cap {
            match self.chunks.pop_front() {
                Some((_, b)) => self.bytes -= b.len(),
                None => break,
            }
        }
    }

    /// Sequence number of the oldest chunk still held (`last_seq + 1` when empty).
    fn oldest(&self, last_seq: u64) -> u64 {
        self.chunks.front().map_or(last_seq + 1, |(s, _)| *s)
    }
}

// ---------------------------------------------------------------------------------------------
// Sessions and clients
// ---------------------------------------------------------------------------------------------

enum IoCmd {
    Write(Vec<u8>),
    Resize(Size),
}

/// Handle and I/O thread of a live session.
struct Io {
    tx: Sender<IoCmd>,
    handle: Arc<dyn SessionHandle>,
}

/// Spawn in progress.
struct Boot {
    requester: ClientId,
    /// The session ended before the spawn worker reported back; applied at `SpawnDone`.
    early_end: Option<End>,
    /// The finished session this one restarts; it is replaced once the spawn succeeds.
    replaces: Option<SessionId>,
}

/// How a session's process tree ended, as reported by its backend.
enum End {
    Exited(Option<i32>),
    /// The backend lost it; the reason is logged.
    Lost(String),
}

struct Session {
    info: SessionInfo,
    /// `None` for sessions loaded as `Lost` from a previous host run.
    engine: Option<AlacrittyEngine>,
    ring: Ring,
    io: Option<Io>,
    attached: BTreeSet<ClientId>,
    kill_requested: bool,
    boot: Option<Boot>,
    /// When the session ended; after `Limits::finished_retain` without an attached client its
    /// engine and ring are dropped (the metadata stays until `Forget`).
    finished_at: Option<Instant>,
    /// Wall-clock time (ms) of the last `Bell` broadcast; see [`bell_due`].
    last_bell_ms: Option<u64>,
    git: Queue,
    /// How it was started, for `Restart`; `None` for a session loaded from a `state.json` written
    /// before launches were kept.
    launch: Option<Launch>,
    /// The spawn's extra environment, without `SESSION_ENV`. Kept in memory only (ADR-0018 §1):
    /// empty for a session loaded from `state.json`.
    env: Vec<(String, String)>,
}

/// Whether a bell at `now_ms` may be broadcast, given the time of the last one sent.
/// Due when there was none, or `BELL_MIN_INTERVAL_MS` or more has passed. A clock that went
/// backwards (`now_ms < last_ms`) counts as due, so a wall-clock jump cannot mute a session.
fn bell_due(last_ms: Option<u64>, now_ms: u64) -> bool {
    match last_ms {
        None => true,
        Some(last) => now_ms < last || now_ms - last >= BELL_MIN_INTERVAL_MS,
    }
}

impl Session {
    fn is_active(&self) -> bool {
        matches!(
            self.info.state,
            SessionState::Booting | SessionState::Running
        )
    }
}

struct Client {
    sink: Sink,
    /// The client is a real terminal (`Hello.client` starts with `tty:`).
    tty: bool,
    /// `Hello.client`, for log lines about requests that end sessions.
    name: String,
}

/// The folder to show before the shell reports one: the spawn's `cwd` if it is absolute. A
/// relative or `~` path is left out, since only the session's side knows what it resolves to.
fn launch_cwd(kind: &SessionKind, cwd: Option<&str>) -> Option<String> {
    let cwd = cwd?;
    let absolute = match kind {
        SessionKind::Wsl { .. } => cwd.starts_with('/'),
        // Drive and UNC forms are accepted on any host: `Path` only knows them on Windows.
        SessionKind::Native => Path::new(cwd).is_absolute() || is_windows_absolute(cwd),
    };
    absolute.then(|| cwd.to_owned())
}

fn is_windows_absolute(path: &str) -> bool {
    let drive = matches!(path.as_bytes(), [d, b':', b'\\' | b'/', ..] if d.is_ascii_alphabetic());
    let unc = path
        .strip_prefix(r"\\")
        .and_then(|rest| rest.split_once('\\'))
        .is_some_and(|(server, _)| !server.is_empty());
    drive || unc
}

/// `session 12 "api"`, for log lines.
fn session_label(info: &SessionInfo) -> String {
    format!("session {} {:?}", info.id.0, info.name)
}

fn kind_label(kind: &SessionKind) -> String {
    match kind {
        SessionKind::Native => "native".into(),
        SessionKind::Wsl { distro } if distro.is_empty() => "WSL (default distro)".into(),
        SessionKind::Wsl { distro } => format!("WSL `{distro}`"),
    }
}

/// The pieces the core needs from the outside world.
pub(crate) struct CoreParts {
    pub rx: Receiver<Cmd>,
    pub cmd_tx: Sender<Cmd>,
    pub native: Arc<dyn Backend>,
    pub guest: Option<Arc<dyn Backend>>,
    pub limits: Limits,
    pub state_dir: PathBuf,
    pub state: StateFile,
    pub agent_templates: Vec<AgentTemplate>,
    pub agent_trace: Option<crate::TraceConfig>,
}

/// The core thread's state.
pub(crate) struct Core {
    rx: Receiver<Cmd>,
    cmd_tx: Sender<Cmd>,
    events_tx: Sender<BackendEvent>,
    native: Arc<dyn Backend>,
    guest: Option<Arc<dyn Backend>>,
    limits: Limits,
    state_dir: PathBuf,
    next_session: u64,
    next_git_job: u64,
    sessions: BTreeMap<SessionId, Session>,
    clients: HashMap<ClientId, Client>,
    agents: Agents,
    dirty: bool,
    last_save: Instant,
    last_tick: Instant,
    shutdown_deadline: Option<Instant>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn err(code: ErrorCode, message: impl Into<String>) -> HostMsg {
    HostMsg::Error {
        code,
        message: message.into(),
    }
}

impl Core {
    /// Builds the core and starts the backend-event bridge thread.
    pub(crate) fn new(parts: CoreParts) -> io::Result<Core> {
        let (events_tx, events_rx) = channel::<BackendEvent>();
        let bridge_tx = parts.cmd_tx.clone();
        thread::Builder::new()
            .name("menel-bridge".into())
            .spawn(move || {
                for ev in events_rx {
                    if bridge_tx.send(Cmd::Backend(ev)).is_err() {
                        break;
                    }
                }
            })?;
        let tick_tx = parts.cmd_tx.clone();
        thread::Builder::new()
            .name("menel-ticker".into())
            .spawn(move || {
                // Ends when the core is gone (its receiver dropped).
                loop {
                    thread::sleep(AGENT_TICK);
                    if tick_tx.send(Cmd::Tick).is_err() {
                        break;
                    }
                }
            })?;
        let mut sessions = BTreeMap::new();
        let mut launches = parts.state.launches;
        for info in parts.state.sessions {
            let launch = launches.remove(&info.id.0);
            sessions.insert(
                info.id,
                Session {
                    info,
                    engine: None,
                    ring: Ring::new(0),
                    io: None,
                    attached: BTreeSet::new(),
                    kill_requested: false,
                    boot: None,
                    finished_at: Some(Instant::now()),
                    last_bell_ms: None,
                    git: Queue::default(),
                    launch,
                    env: Vec::new(),
                },
            );
        }
        Ok(Core {
            rx: parts.rx,
            cmd_tx: parts.cmd_tx,
            events_tx,
            native: parts.native,
            guest: parts.guest,
            limits: parts.limits,
            state_dir: parts.state_dir,
            next_session: parts.state.next_session_id,
            next_git_job: 0,
            sessions,
            clients: HashMap::new(),
            agents: Agents::with_templates(
                parts.agent_templates,
                parts.state.next_agent_id,
                parts.state.next_attention_id,
            )
            .with_trace(parts.agent_trace),
            dirty: false,
            last_save: Instant::now(),
            last_tick: Instant::now(),
            shutdown_deadline: None,
        })
    }

    /// Runs until a `Shutdown` request has been carried out.
    pub(crate) fn run(mut self) {
        let mut carry: Option<Cmd> = None;
        loop {
            let cmd = match carry.take() {
                Some(c) => Some(c),
                None => match self.rx.recv_timeout(TICK) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
            };
            match cmd {
                Some(Cmd::Backend(BackendEvent::Output { session, mut bytes })) => {
                    // Under a flood merge queued chunks of the same session into one (fewer
                    // messages and sequence numbers; the byte stream is unchanged).
                    while bytes.len() < COALESCE_MAX {
                        match self.rx.try_recv() {
                            Ok(Cmd::Backend(BackendEvent::Output {
                                session: s,
                                bytes: more,
                            })) if s == session => {
                                bytes.extend_from_slice(&more);
                            }
                            Ok(other) => {
                                carry = Some(other);
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    self.on_output(session, bytes);
                }
                Some(other) => self.handle(other),
                None => {}
            }
            self.housekeeping();
            if let Some(deadline) = self.shutdown_deadline
                && (!self.sessions.values().any(Session::is_active) || Instant::now() >= deadline)
            {
                break;
            }
        }
        self.persist();
    }

    fn housekeeping(&mut self) {
        if self.last_tick.elapsed() >= TICK {
            self.last_tick = Instant::now();
            self.expire_finished();
        }
        if self.dirty && self.last_save.elapsed() >= SAVE_DEBOUNCE {
            self.persist();
        }
    }

    /// Drops the engine and ring of sessions that ended long enough ago with no client attached
    /// (their metadata stays; `Forget` removes it).
    fn expire_finished(&mut self) {
        let retain = self.limits.finished_retain;
        for s in self.sessions.values_mut() {
            if s.engine.is_some()
                && s.attached.is_empty()
                && s.finished_at.is_some_and(|t| t.elapsed() >= retain)
            {
                s.engine = None;
                s.ring = Ring::new(0);
            }
        }
    }

    fn persist(&mut self) {
        let (next_agent_id, next_attention_id) = self.agents.next_ids();
        let file = StateFile {
            version: 1,
            next_session_id: self.next_session,
            next_agent_id,
            next_attention_id,
            sessions: self.sessions.values().map(|s| s.info.clone()).collect(),
            launches: self
                .sessions
                .values()
                .filter_map(|s| Some((s.info.id.0, s.launch.clone()?)))
                .collect(),
        };
        if let Err(e) = state::save(&self.state_dir, &file) {
            hlog!("cannot write state: {e}");
        }
        self.dirty = false;
        self.last_save = Instant::now();
    }

    // ----- delivery ---------------------------------------------------------------------

    fn deliver(&mut self, id: ClientId, msg: HostMsg) {
        let ok = match self.clients.get(&id) {
            Some(c) => c.sink.send(msg),
            None => return,
        };
        if !ok {
            hlog!("client {id} is too slow; disconnected");
            self.remove_client(id);
        }
    }

    fn broadcast(&mut self, msg: HostMsg) {
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        for id in ids {
            self.deliver(id, msg.clone());
        }
    }

    /// Broadcasts agent and attention messages; new ids make the state worth persisting.
    fn broadcast_agent_msgs(&mut self, msgs: Vec<HostMsg>) {
        if !msgs.is_empty() {
            self.dirty = true;
        }
        for m in msgs {
            self.broadcast(m);
        }
    }

    fn client_name(&self, id: ClientId) -> &str {
        self.clients.get(&id).map_or("?", |c| c.name.as_str())
    }

    fn remove_client(&mut self, id: ClientId) {
        if let Some(c) = self.clients.remove(&id) {
            c.sink.alive.store(false, Ordering::Release);
            c.sink.close();
        }
        for s in self.sessions.values_mut() {
            s.attached.remove(&id);
            s.git.drop_client(id);
        }
    }

    // ----- dispatch ---------------------------------------------------------------------

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Backend(ev) => self.on_backend(ev),
            Cmd::Connect { id, name, sink } => {
                let tty = name.starts_with("tty:");
                self.clients.insert(id, Client { sink, tty, name });
                self.deliver(
                    id,
                    HostMsg::Hello {
                        version: PROTOCOL_VERSION,
                        host_pid: std::process::id(),
                        features: vec![
                            FEATURE_GIT.into(),
                            FEATURE_ADOPT.into(),
                            FEATURE_RESTART.into(),
                            FEATURE_SCREEN.into(),
                            FEATURE_WORKTREE_ADD.into(),
                        ],
                    },
                );
                self.send_state(id);
            }
            Cmd::Tick => {
                let out = self.agents.tick(now_ms());
                self.broadcast_agent_msgs(out);
            }
            Cmd::UnknownRequest(id) => {
                self.deliver(id, err(ErrorCode::BadRequest, "unknown request"))
            }
            Cmd::Disconnect(id) => self.remove_client(id),
            Cmd::Client(id, msg) => self.on_client(id, msg),
            Cmd::SpawnDone { session, result } => self.on_spawn_done(session, result),
            Cmd::GitDone {
                session,
                job,
                request,
                outcome,
            } => self.on_git_done(session, job, request, outcome),
        }
    }

    fn on_client(&mut self, id: ClientId, msg: ClientMsg) {
        if !self.clients.contains_key(&id) {
            return;
        }
        match msg {
            ClientMsg::Hello { .. } => {
                self.deliver(id, err(ErrorCode::BadRequest, "unexpected Hello"))
            }
            ClientMsg::List => self.send_state(id),
            ClientMsg::Spawn(spec) => self.spawn(id, spec),
            ClientMsg::Input { session, bytes } => self.input(id, session, bytes),
            ClientMsg::Resize { session, size } => self.resize(id, session, size),
            ClientMsg::Kill { session } => self.kill(id, session),
            ClientMsg::Attach { session, from_seq } => self.attach(id, session, from_seq),
            ClientMsg::Detach { session } => {
                if let Some(s) = self.sessions.get_mut(&session) {
                    s.attached.remove(&id);
                }
            }
            ClientMsg::AckAttention { id: item } => {
                let out = self.agents.on_ack(item);
                self.broadcast_agent_msgs(out);
            }
            ClientMsg::Notify { session, text } => {
                let out = self.agents.on_notify(session, &text, now_ms());
                self.broadcast_agent_msgs(out);
            }
            ClientMsg::Shutdown => {
                let running = self.sessions.values().filter(|s| s.is_active()).count();
                hlog!(
                    "shutdown requested by client {id} ({}); {running} running session(s) will be killed",
                    self.client_name(id)
                );
                self.begin_shutdown();
            }
            ClientMsg::Forget { session } => self.forget(id, session),
            ClientMsg::Rename { session, name } => self.rename(id, session, name),
            ClientMsg::Adopt {
                session,
                group,
                name,
                parent,
                color,
            } => self.adopt(id, session, group, name, parent, color),
            ClientMsg::GitStatus { session } => self.git_status(id, session),
            ClientMsg::GitBranches { session } => self.git_branches(id, session),
            ClientMsg::GitSwitch { session, branch } => {
                self.git_change(id, session, |client| Job::Switch { client, branch })
            }
            ClientMsg::GitWorktree { session, branch } => {
                self.git_change(id, session, |client| Job::Worktree { client, branch })
            }
            ClientMsg::Restart { session } => self.restart(id, session),
            ClientMsg::ScreenText { session, lines } => self.screen_text(id, session, lines),
            ClientMsg::GitWorktreeAdd {
                session,
                branch,
                base,
                reuse,
            } => self.git_change(id, session, |client| Job::WorktreeAdd {
                client,
                branch,
                base,
                reuse,
            }),
        }
    }

    /// Brings one client up to date: the session list, the agents currently detected and one
    /// `Attention` per open item (sent on `Hello` and on `List`).
    fn send_state(&mut self, id: ClientId) {
        let infos = self.sessions.values().map(|s| s.info.clone()).collect();
        self.deliver(id, HostMsg::Sessions(infos));
        self.deliver(id, HostMsg::Agents(self.agents.agents()));
        for item in self.agents.attention() {
            self.deliver(id, HostMsg::Attention(item));
        }
    }

    /// `new` restarted `old`: clients put it in `old`'s place, `old`'s children move under it,
    /// and `old` is removed as `Forget` removes it. Nothing happens when `old` is gone or running
    /// again (forgotten or restarted by another client meanwhile).
    fn replace(&mut self, old: SessionId, new: SessionId) {
        let Some(s) = self.sessions.get(&old).filter(|s| !s.is_active()) else {
            return;
        };
        hlog!("{} restarted as session {}", session_label(&s.info), new.0);
        self.broadcast(HostMsg::SessionReplaced { old, new });
        let children: Vec<SessionId> = self
            .sessions
            .values()
            .filter(|c| c.info.parent == Some(old))
            .map(|c| c.info.id)
            .collect();
        for c in children {
            if let Some(child) = self.sessions.get_mut(&c) {
                child.info.parent = Some(new);
                let info = child.info.clone();
                self.broadcast(HostMsg::SessionUpdated(info));
            }
        }
        self.remove(old);
    }

    /// Removes a finished session entirely: metadata, ring, engine and its attention items.
    fn forget(&mut self, client: ClientId, id: SessionId) {
        match self.sessions.get(&id) {
            None => {
                return self.deliver(
                    client,
                    err(ErrorCode::UnknownSession, format!("no session {}", id.0)),
                );
            }
            Some(s) if s.is_active() => {
                return self.deliver(
                    client,
                    err(
                        ErrorCode::BadRequest,
                        "session is still running; kill it before forgetting it",
                    ),
                );
            }
            Some(s) => hlog!(
                "{} forgotten by client {client} ({})",
                session_label(&s.info),
                self.client_name(client)
            ),
        }
        self.remove(id);
    }

    fn remove(&mut self, id: SessionId) {
        self.sessions.remove(&id);
        for s in self.sessions.values_mut() {
            if s.info.parent == Some(id) {
                s.info.parent = None;
            }
        }
        self.dirty = true;
        self.broadcast(HostMsg::SessionRemoved { session: id });
        let out = self.agents.forget_session(id);
        self.broadcast_agent_msgs(out);
    }

    /// Renames a session and broadcasts `SessionRenamed`; see `ClientMsg::Rename`.
    fn rename(&mut self, client: ClientId, id: SessionId, name: String) {
        let Some((current, group, declared)) = self
            .sessions
            .get(&id)
            .map(|s| (s.info.name.clone(), s.info.group.clone(), s.info.declared))
        else {
            return self.deliver(
                client,
                err(ErrorCode::UnknownSession, format!("no session {}", id.0)),
            );
        };
        if declared {
            return self.deliver(
                client,
                err(
                    ErrorCode::BadRequest,
                    "sessions from menel.toml keep their name",
                ),
            );
        }
        let name = match check_session_name(&name) {
            Ok(n) => n,
            Err(e) => return self.deliver(client, err(ErrorCode::BadRequest, e)),
        };
        if name == current {
            return;
        }
        if self
            .sessions
            .values()
            .any(|s| s.info.group == group && s.info.name == name)
        {
            return self.deliver(client, err(ErrorCode::BadRequest, "name already in use"));
        }
        if let Some(s) = self.sessions.get_mut(&id) {
            s.info.name = name.clone();
        }
        self.dirty = true;
        self.broadcast(HostMsg::SessionRenamed { session: id, name });
    }

    /// Declares a running session in a project without restarting it; see `ClientMsg::Adopt`.
    fn adopt(
        &mut self,
        client: ClientId,
        id: SessionId,
        group: String,
        name: String,
        parent: Option<SessionId>,
        color: Option<ProjectColor>,
    ) {
        match self.sessions.get(&id) {
            None => {
                return self.deliver(
                    client,
                    err(ErrorCode::UnknownSession, format!("no session {}", id.0)),
                );
            }
            Some(s) if !s.is_active() => {
                return self.deliver(
                    client,
                    err(
                        ErrorCode::BadRequest,
                        "only a running session can be adopted",
                    ),
                );
            }
            Some(_) => {}
        }
        let group = match check_group_name(&group) {
            Ok(g) => g,
            Err(e) => return self.deliver(client, err(ErrorCode::BadRequest, e)),
        };
        let name = match check_session_name(&name) {
            Ok(n) => n,
            Err(e) => return self.deliver(client, err(ErrorCode::BadRequest, e)),
        };
        if self.sessions.values().any(|s| {
            s.info.id != id
                && s.is_active()
                && s.info.group.as_ref() == Some(&group)
                && s.info.name == name
        }) {
            return self.deliver(client, err(ErrorCode::BadRequest, "name already in use"));
        }
        if let Some(p) = parent {
            let Some(parent_session) = self.sessions.get(&p) else {
                return self.deliver(
                    client,
                    err(ErrorCode::UnknownSession, format!("no session {}", p.0)),
                );
            };
            if p == id {
                return self.deliver(
                    client,
                    err(ErrorCode::BadRequest, "a session cannot be its own parent"),
                );
            }
            if parent_session.info.group.as_ref() != Some(&group) {
                return self.deliver(
                    client,
                    err(
                        ErrorCode::BadRequest,
                        "a child session belongs to its parent's project",
                    ),
                );
            }
            let mut up = Some(p);
            while let Some(cur) = up {
                if cur == id {
                    return self.deliver(
                        client,
                        err(ErrorCode::BadRequest, "parent would form a cycle"),
                    );
                }
                up = self.sessions.get(&cur).and_then(|s| s.info.parent);
            }
        }
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        s.info.group = Some(group);
        s.info.name = name;
        s.info.parent = parent;
        s.info.declared = true;
        s.info.color = color;
        let info = s.info.clone();
        self.dirty = true;
        self.broadcast(HostMsg::SessionUpdated(info));
    }

    // ----- requests ---------------------------------------------------------------------

    fn spawn(&mut self, client: ClientId, spec: SessionSpec) {
        self.spawn_session(client, spec, None);
    }

    /// Starts finished session `old` again as a new session; see `ClientMsg::Restart`.
    fn restart(&mut self, client: ClientId, old: SessionId) {
        let Some(s) = self.sessions.get(&old) else {
            return self.deliver(
                client,
                err(ErrorCode::UnknownSession, format!("no session {}", old.0)),
            );
        };
        if s.is_active() {
            return self.deliver(
                client,
                err(ErrorCode::BadRequest, "session is still running"),
            );
        }
        let restarting = self
            .sessions
            .values()
            .any(|o| o.boot.as_ref().is_some_and(|b| b.replaces == Some(old)));
        if restarting {
            return self.deliver(
                client,
                err(ErrorCode::BadRequest, "session is already restarting"),
            );
        }
        let launch = match (&s.launch, &s.info.kind) {
            (Some(l), _) => l.clone(),
            // Started before launches were kept: a WSL session can only have been a shell.
            (None, SessionKind::Wsl { .. }) => Launch {
                program: WSL_LOGIN_SHELL.0.to_owned(),
                args: WSL_LOGIN_SHELL.1.map(str::to_owned).to_vec(),
                cwd: None,
            },
            (None, SessionKind::Native) => {
                return self.deliver(
                    client,
                    err(
                        ErrorCode::BadRequest,
                        "this session was started by an older MENEL; its program is unknown",
                    ),
                );
            }
        };
        let parent = s.info.parent.filter(|p| self.sessions.contains_key(p));
        let spec = SessionSpec {
            name: s.info.name.clone(),
            kind: s.info.kind.clone(),
            program: launch.program,
            args: launch.args,
            cwd: s.info.cwd.clone().or(launch.cwd),
            env: s.env.clone(),
            size: s.info.size,
            group: s.info.group.clone(),
            parent,
            declared: s.info.declared,
            color: s.info.color,
        };
        hlog!(
            "{} restart requested by client {client} ({})",
            session_label(&s.info),
            self.client_name(client)
        );
        self.spawn_session(client, spec, Some(old));
    }

    fn spawn_session(
        &mut self,
        client: ClientId,
        mut spec: SessionSpec,
        replaces: Option<SessionId>,
    ) {
        if self.shutdown_deadline.is_some() {
            return self.deliver(client, err(ErrorCode::Internal, "host is shutting down"));
        }
        if spec.size.cols == 0 || spec.size.rows == 0 {
            return self.deliver(
                client,
                err(ErrorCode::BadRequest, "terminal size must be non-zero"),
            );
        }
        let backend = match &spec.kind {
            SessionKind::Native => self.native.clone(),
            SessionKind::Wsl { .. } => match &self.guest {
                Some(g) => g.clone(),
                None => {
                    return self.deliver(
                        client,
                        err(
                            ErrorCode::SpawnFailed,
                            "no WSL backend is configured on this host",
                        ),
                    );
                }
            },
        };
        if let Some(g) = &spec.group {
            match check_group_name(g) {
                Ok(g) => spec.group = Some(g),
                Err(e) => return self.deliver(client, err(ErrorCode::BadRequest, e)),
            }
        }
        if let Some(p) = spec.parent {
            let Some(parent) = self.sessions.get(&p) else {
                return self.deliver(
                    client,
                    err(ErrorCode::UnknownSession, format!("no session {}", p.0)),
                );
            };
            match &spec.group {
                None => spec.group = parent.info.group.clone(),
                Some(g) if parent.info.group.as_ref() != Some(g) => {
                    return self.deliver(
                        client,
                        err(
                            ErrorCode::BadRequest,
                            "a child session belongs to its parent's project",
                        ),
                    );
                }
                Some(_) => {}
            }
        }
        let id = SessionId(self.next_session);
        self.next_session += 1;
        let launch = Launch {
            program: spec.program.clone(),
            args: spec.args.clone(),
            cwd: spec.cwd.clone(),
        };
        let env: Vec<(String, String)> = spec
            .env
            .iter()
            .filter(|(k, _)| k != SESSION_ENV)
            .cloned()
            .collect();
        // Lets agent hooks run `menel-cli notify` without `--session`.
        if !spec.env.iter().any(|(k, _)| k == SESSION_ENV) {
            spec.env.push((SESSION_ENV.to_owned(), id.0.to_string()));
        }
        let info = SessionInfo {
            id,
            name: spec.name.clone(),
            kind: spec.kind.clone(),
            state: SessionState::Booting,
            size: spec.size,
            created_ms: now_ms(),
            pid: None,
            last_seq: 0,
            cwd: launch_cwd(&spec.kind, spec.cwd.as_deref()),
            group: spec.group.clone(),
            parent: spec.parent,
            declared: spec.declared,
            color: spec.color,
        };
        self.sessions.insert(
            id,
            Session {
                info,
                engine: Some(AlacrittyEngine::new(spec.size.cols, spec.size.rows)),
                ring: Ring::new(self.limits.ring_bytes),
                io: None,
                attached: BTreeSet::new(),
                kill_requested: false,
                boot: Some(Boot {
                    requester: client,
                    early_end: None,
                    replaces,
                }),
                finished_at: None,
                last_bell_ms: None,
                git: Queue::new(spec.cwd.clone()),
                launch: Some(launch),
                env,
            },
        );
        hlog!(
            "session {} {:?} starting: {} `{}`",
            id.0,
            spec.name,
            kind_label(&spec.kind),
            spec.program
        );
        let (events, cmd_tx) = (self.events_tx.clone(), self.cmd_tx.clone());
        let worker = thread::Builder::new()
            .name(format!("menel-spawn-{}", id.0))
            .spawn(move || {
                let result = backend.spawn(id, &spec, events);
                let _ = cmd_tx.send(Cmd::SpawnDone {
                    session: id,
                    result,
                });
            });
        if let Err(e) = worker {
            self.sessions.remove(&id);
            self.deliver(
                client,
                err(
                    ErrorCode::SpawnFailed,
                    format!("cannot start spawn worker: {e}"),
                ),
            );
        }
    }

    fn on_spawn_done(&mut self, id: SessionId, result: io::Result<Box<dyn SessionHandle>>) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(boot) = s.boot.take() else {
            return;
        };
        match result {
            Err(e) => {
                hlog!("{} failed to start: {e}", session_label(&s.info));
                self.sessions.remove(&id);
                self.dirty = true;
                self.deliver(boot.requester, err(ErrorCode::SpawnFailed, e.to_string()));
            }
            Ok(handle) => {
                let handle: Arc<dyn SessionHandle> = Arc::from(handle);
                let (tx, rx) = channel::<IoCmd>();
                let worker_handle = handle.clone();
                let spawned = thread::Builder::new()
                    .name(format!("menel-io-{}", id.0))
                    .spawn(move || {
                        for cmd in rx {
                            let _ = match cmd {
                                IoCmd::Write(b) => worker_handle.write(&b),
                                IoCmd::Resize(sz) => worker_handle.resize(sz),
                            };
                        }
                    });
                if let Err(e) = spawned {
                    kill_in_background(handle);
                    self.sessions.remove(&id);
                    return self
                        .deliver(boot.requester, err(ErrorCode::SpawnFailed, e.to_string()));
                }
                s.info.pid = handle.pid();
                s.info.state = SessionState::Running;
                match s.info.pid {
                    Some(pid) => hlog!("{} running (pid {pid})", session_label(&s.info)),
                    None => hlog!("{} running", session_label(&s.info)),
                }
                let kill_now = s.kill_requested;
                if kill_now {
                    kill_in_background(handle.clone());
                }
                s.io = Some(Io { tx, handle });
                let info = s.info.clone();
                self.broadcast(HostMsg::SessionCreated(info));
                if let Some(old) = boot.replaces {
                    self.replace(old, id);
                }
                self.persist();
                if let Some(end) = boot.early_end {
                    self.finish(id, end);
                }
            }
        }
    }

    fn input(&mut self, client: ClientId, id: SessionId, bytes: Vec<u8>) {
        let Some(s) = self.sessions.get(&id) else {
            return self.deliver(
                client,
                err(ErrorCode::UnknownSession, format!("no session {}", id.0)),
            );
        };
        let Some(io) = &s.io else {
            return self.deliver(client, err(ErrorCode::BadRequest, "session is not running"));
        };
        let _ = io.tx.send(IoCmd::Write(bytes));
        let out = self.agents.on_input(id, now_ms());
        self.broadcast_agent_msgs(out);
    }

    fn resize(&mut self, client: ClientId, id: SessionId, size: Size) {
        if size.cols == 0 || size.rows == 0 {
            return self.deliver(
                client,
                err(ErrorCode::BadRequest, "terminal size must be non-zero"),
            );
        }
        let Some(s) = self.sessions.get_mut(&id) else {
            return self.deliver(
                client,
                err(ErrorCode::UnknownSession, format!("no session {}", id.0)),
            );
        };
        if let Some(e) = &mut s.engine {
            e.resize(size.cols, size.rows);
        }
        s.info.size = size;
        if let Some(io) = &s.io {
            let _ = io.tx.send(IoCmd::Resize(size));
        }
        self.dirty = true;
    }

    fn kill(&mut self, client: ClientId, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return self.deliver(
                client,
                err(ErrorCode::UnknownSession, format!("no session {}", id.0)),
            );
        };
        if !s.is_active() {
            return;
        }
        s.kill_requested = true;
        if let Some(io) = &s.io {
            kill_in_background(io.handle.clone());
        }
        let label = session_label(&s.info);
        hlog!(
            "{label}: kill requested by client {client} ({})",
            self.client_name(client)
        );
    }

    fn screen_text(&mut self, client: ClientId, id: SessionId, lines: u32) {
        let Some(s) = self.sessions.get(&id) else {
            return self.deliver(
                client,
                err(ErrorCode::UnknownSession, format!("no session {}", id.0)),
            );
        };
        let Some(engine) = &s.engine else {
            return self.deliver(
                client,
                err(
                    ErrorCode::BadRequest,
                    "the session's screen is no longer retained (lost, or finished long ago)",
                ),
            );
        };
        let (cols, rows) = engine.size();
        let max = match lines {
            0 => usize::from(rows),
            n => n.min(MAX_SCREEN_LINES) as usize,
        };
        let msg = HostMsg::ScreenText {
            session: id,
            seq: s.info.last_seq,
            cols,
            rows,
            lines: engine.tail_text(max),
        };
        self.deliver(client, msg);
    }

    fn attach(&mut self, client: ClientId, id: SessionId, from_seq: Option<u64>) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return self.deliver(
                client,
                err(ErrorCode::UnknownSession, format!("no session {}", id.0)),
            );
        };
        let Some(engine) = &s.engine else {
            return self.deliver(
                client,
                err(
                    ErrorCode::BadRequest,
                    "the session's screen is no longer retained (lost, or finished long ago); \
                     nothing to attach to",
                ),
            );
        };
        s.attached.insert(client);
        let last = s.info.last_seq;
        // Replay only when the ring has every chunk after `n` and the replay fits comfortably
        // in the client's queue; otherwise a snapshot is cheaper and cannot overflow it.
        let replay_from = from_seq.filter(|&n| {
            n <= last
                && n + 1 >= s.ring.oldest(last)
                && (last - n) as usize <= self.limits.queue_msgs / 2
        });
        let msgs: Vec<HostMsg> = match replay_from {
            Some(n) => s
                .ring
                .chunks
                .iter()
                .filter(|(seq, _)| *seq > n)
                .map(|(seq, b)| HostMsg::Output {
                    session: id,
                    seq: *seq,
                    bytes: b.as_ref().clone(),
                })
                .collect(),
            None => vec![HostMsg::Snapshot {
                session: id,
                seq: last,
                size: s.info.size,
                vt: engine.snapshot_vt(),
            }],
        };
        for m in msgs {
            self.deliver(client, m);
        }
    }

    fn begin_shutdown(&mut self) {
        if self.shutdown_deadline.is_some() {
            return;
        }
        self.shutdown_deadline = Some(Instant::now() + SHUTDOWN_GRACE);
        for s in self.sessions.values_mut().filter(|s| s.is_active()) {
            s.kill_requested = true;
            if let Some(io) = &s.io {
                kill_in_background(io.handle.clone());
            }
        }
    }

    // ----- backend events ---------------------------------------------------------------

    fn on_backend(&mut self, ev: BackendEvent) {
        match ev {
            BackendEvent::Output { session, bytes } => self.on_output(session, bytes),
            BackendEvent::Exited { session, code } => self.on_end(session, End::Exited(code)),
            BackendEvent::Lost { session, reason } => self.on_end(session, End::Lost(reason)),
            BackendEvent::Metrics { session, metrics } => {
                if self.sessions.get(&session).is_some_and(Session::is_active) {
                    if let MetricsScope::Session(s) = metrics.scope {
                        self.agents.on_metrics(s, &metrics, now_ms());
                    }
                    self.broadcast(HostMsg::Metrics(metrics));
                }
            }
            BackendEvent::ProcTree { session, procs } => {
                // A late sample of a session that already ended must not resurrect agents.
                if self.sessions.get(&session).is_some_and(Session::is_active) {
                    let out = self.agents.on_proc_tree(session, &procs, now_ms());
                    self.broadcast_agent_msgs(out);
                }
            }
            BackendEvent::BackendError { session, message } => match session {
                Some(s) => hlog!("backend error (session {}): {message}", s.0),
                None => hlog!("backend error: {message}"),
            },
        }
    }

    fn on_end(&mut self, id: SessionId, end: End) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if let Some(boot) = &mut s.boot {
            boot.early_end = Some(end);
        } else {
            self.finish(id, end);
        }
    }

    fn on_output(&mut self, id: SessionId, bytes: Vec<u8>) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(engine) = &mut s.engine else {
            return;
        };
        s.info.last_seq += 1;
        let seq = s.info.last_seq;
        engine.feed(&bytes);
        let events = engine.drain_events();
        let bytes = Arc::new(bytes);
        s.ring.push(seq, bytes.clone());
        let attached: Vec<ClientId> = s.attached.iter().copied().collect();
        let has_tty = attached
            .iter()
            .any(|c| self.clients.get(c).is_some_and(|c| c.tty));
        let io_tx = s.io.as_ref().map(|io| io.tx.clone());
        let last_bell = s.last_bell_ms;
        for c in attached {
            self.deliver(
                c,
                HostMsg::Output {
                    session: id,
                    seq,
                    bytes: bytes.as_ref().clone(),
                },
            );
        }
        let now = now_ms();
        let mut out = self.agents.on_output(id, &bytes, now);
        let mut ring_bell = false;
        let mut cwd_reports = Vec::new();
        for ev in events {
            match ev {
                EngineEvent::Bell => {
                    ring_bell |= bell_due(last_bell, now);
                    out.extend(self.agents.on_engine_event(id, &EngineEvent::Bell, now));
                }
                // The UI's own engine handles OSC 52 copies; the host has nothing to do.
                EngineEvent::ClipboardStore(_) => {}
                EngineEvent::Reply(reply) => {
                    // Host policy (see `TerminalEngine`): answer queries only when no real
                    // terminal is attached to answer them itself.
                    if !has_tty && let Some(tx) = &io_tx {
                        let _ = tx.send(IoCmd::Write(reply));
                    }
                }
                EngineEvent::WorkingDir(path) => cwd_reports.push(path),
                other => out.extend(self.agents.on_engine_event(id, &other, now)),
            }
        }
        self.broadcast_agent_msgs(out);
        for path in cwd_reports {
            let Some(s) = self.sessions.get_mut(&id) else {
                break;
            };
            if s.info.cwd.as_ref() == Some(&path) {
                continue;
            }
            s.info.cwd = Some(path.clone());
            s.git.invalidate();
            self.dirty = true;
            self.broadcast(HostMsg::SessionCwd {
                session: id,
                cwd: path,
            });
        }
        if ring_bell {
            if let Some(s) = self.sessions.get_mut(&id) {
                s.last_bell_ms = Some(now);
            }
            self.broadcast(HostMsg::Bell { session: id });
        }
    }

    /// The leader of `id` is gone: record the final state and tell everyone.
    fn finish(&mut self, id: SessionId, end: End) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if !s.is_active() {
            return;
        }
        let killed = s.kill_requested;
        let lived = hostlog::duration_text(now_ms().saturating_sub(s.info.created_ms));
        let label = session_label(&s.info);
        let code = match &end {
            End::Exited(code) => *code,
            End::Lost(_) => None,
        };
        s.info.state = match end {
            _ if killed => {
                hlog!("{label} killed on request after {lived}");
                SessionState::Killed
            }
            End::Exited(Some(c)) => {
                hlog!("{label} exited with code {c} after {lived}");
                SessionState::Exited(Some(c))
            }
            End::Exited(None) => {
                hlog!("{label} exited (no exit code reported) after {lived}");
                SessionState::Exited(None)
            }
            End::Lost(reason) => {
                hlog!("{label} lost after {lived}: {reason}");
                SessionState::Lost
            }
        };
        let state = s.info.state;
        s.io = None;
        s.finished_at = Some(Instant::now());
        self.dirty = true;
        self.broadcast(HostMsg::SessionState { session: id, state });
        let out = self.agents.on_exit(id, code, killed, now_ms());
        self.broadcast_agent_msgs(out);
        // Requests still queued cannot run any more: answer them.
        self.git_pump(id);
    }

    // ----- git (ADR-0014) ---------------------------------------------------------------

    /// Where git runs for `id`: the folder the session reported, else the one it was spawned in.
    /// `None` for an ended session or one with no known folder.
    fn git_folder(&self, id: SessionId) -> Option<String> {
        let s = self.sessions.get(&id)?;
        s.io.as_ref()?;
        s.info.cwd.clone().or_else(|| s.git.spawn_cwd.clone())
    }

    fn unknown_session(&mut self, client: ClientId, id: SessionId) {
        self.deliver(
            client,
            err(ErrorCode::UnknownSession, format!("no session {}", id.0)),
        );
    }

    fn git_status(&mut self, client: ClientId, id: SessionId) {
        if !self.sessions.contains_key(&id) {
            return self.unknown_session(client, id);
        }
        if self.git_folder(id).is_none() {
            return self.deliver(
                client,
                HostMsg::GitStatus {
                    session: id,
                    info: None,
                },
            );
        }
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if let Some(info) = s.git.fresh_status(Instant::now()) {
            return self.deliver(client, HostMsg::GitStatus { session: id, info });
        }
        s.git.push_status();
        self.git_pump(id);
    }

    fn git_branches(&mut self, client: ClientId, id: SessionId) {
        if !self.sessions.contains_key(&id) {
            return self.unknown_session(client, id);
        }
        if self.git_folder(id).is_none() {
            return self.deliver(client, no_branches(id));
        }
        if let Some(s) = self.sessions.get_mut(&id) {
            s.git.push_branches(client);
        }
        self.git_pump(id);
    }

    fn git_change(&mut self, client: ClientId, id: SessionId, job: impl FnOnce(ClientId) -> Job) {
        if !self.sessions.contains_key(&id) {
            return self.unknown_session(client, id);
        }
        if self.git_folder(id).is_none() {
            return self.deliver(client, no_folder(id));
        }
        if let Some(s) = self.sessions.get_mut(&id) {
            s.git.push_change(job(client));
        }
        self.git_pump(id);
    }

    /// Starts the next queued job of `id` on a worker thread when none is running. Jobs that
    /// need no git (a fresh cached status, a session without a folder) are answered on the spot.
    fn git_pump(&mut self, id: SessionId) {
        loop {
            let folder = self.git_folder(id);
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            let Some(job) = s.git.pop() else {
                return;
            };
            if job == Job::Status
                && let Some(info) = s.git.fresh_status(Instant::now())
            {
                self.broadcast(HostMsg::GitStatus { session: id, info });
                continue;
            }
            let handle = s.io.as_ref().map(|io| io.handle.clone());
            let (Some(handle), Some(cwd)) = (handle, folder) else {
                self.git_unanswerable(id, job, no_folder_error());
                continue;
            };
            self.next_git_job += 1;
            let job_id = self.next_git_job;
            let (cmd_tx, request) = (self.cmd_tx.clone(), job.clone());
            let spawned = thread::Builder::new()
                .name(format!("menel-git-{}", id.0))
                .spawn(move || {
                    let outcome = jobs::execute(&*handle, &cwd, &request);
                    let _ = cmd_tx.send(Cmd::GitDone {
                        session: id,
                        job: job_id,
                        request,
                        outcome,
                    });
                });
            match spawned {
                Ok(_) => {
                    if let Some(s) = self.sessions.get_mut(&id) {
                        s.git.start(job_id);
                    }
                    return;
                }
                Err(e) => {
                    let e = GitError {
                        kind: GitErrorKind::Failed,
                        message: format!("cannot start a git worker: {e}"),
                    };
                    self.git_unanswerable(id, job, e);
                }
            }
        }
    }

    /// Answers a job that could not run.
    fn git_unanswerable(&mut self, id: SessionId, job: Job, error: GitError) {
        match job {
            Job::Status => self.broadcast(HostMsg::GitStatus {
                session: id,
                info: None,
            }),
            Job::Branches { clients } => {
                for c in clients {
                    self.deliver(c, no_branches(id));
                }
            }
            Job::Switch { client, .. }
            | Job::Worktree { client, .. }
            | Job::WorktreeAdd { client, .. } => self.deliver(
                client,
                HostMsg::GitDone {
                    session: id,
                    result: Err(error),
                },
            ),
        }
    }

    fn on_git_done(&mut self, id: SessionId, job: u64, request: Job, outcome: Outcome) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if !s.git.finish(job) {
            return;
        }
        match (request, outcome) {
            (Job::Status, Outcome::Status(result)) => {
                let info = match result {
                    Ok(info) => {
                        s.git.store_status(Instant::now(), info.clone());
                        info
                    }
                    // A slow or failing repository keeps showing what it showed last.
                    Err(_) => s.git.last_known().unwrap_or(None),
                };
                self.broadcast(HostMsg::GitStatus { session: id, info });
            }
            (
                Job::Branches { clients },
                Outcome::Branches {
                    local,
                    remote,
                    worktrees,
                },
            ) => {
                for c in clients {
                    self.deliver(
                        c,
                        HostMsg::GitBranches {
                            session: id,
                            local: local.clone(),
                            remote: remote.clone(),
                            worktrees: worktrees.clone(),
                        },
                    );
                }
            }
            (
                Job::Switch { client, .. }
                | Job::Worktree { client, .. }
                | Job::WorktreeAdd { client, .. },
                Outcome::Done(result),
            ) => {
                s.git.invalidate();
                s.git.push_status_first();
                self.deliver(
                    client,
                    HostMsg::GitDone {
                        session: id,
                        result,
                    },
                );
            }
            _ => {}
        }
        self.git_pump(id);
    }
}

fn no_folder_error() -> GitError {
    GitError {
        kind: GitErrorKind::Failed,
        message: "this session has not reported its folder".into(),
    }
}

fn no_folder(session: SessionId) -> HostMsg {
    HostMsg::GitDone {
        session,
        result: Err(no_folder_error()),
    }
}

fn no_branches(session: SessionId) -> HostMsg {
    HostMsg::GitBranches {
        session,
        local: Vec::new(),
        remote: Vec::new(),
        worktrees: Vec::new(),
    }
}

fn kill_in_background(handle: Arc<dyn SessionHandle>) {
    let _ = thread::Builder::new()
        .name("menel-kill".into())
        .spawn(move || {
            let _ = handle.kill();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_cwd_keeps_only_absolute_folders() {
        let wsl = SessionKind::Wsl {
            distro: "Debian".into(),
        };
        let native = SessionKind::Native;
        let cases = [
            (&wsl, "/", true),
            (&wsl, "/home/u/a b", true),
            (&wsl, "~", false),
            (&wsl, "~/x", false),
            (&wsl, "web", false),
            (&wsl, r"C:\proj", false),
            (&wsl, "", false),
            (&native, r"C:\", true),
            (&native, "C:/src", true),
            (&native, r"d:\a b", true),
            (&native, r"\\server\share", true),
            (&native, r"\\server\", true),
            (&native, r"\\", false),
            (&native, "C:", false),
            (&native, "C:src", false),
            (&native, "1:/x", false),
            (&native, "~/x", false),
            (&native, "./x", false),
            (&native, "web", false),
            (&native, "", false),
        ];
        for (kind, cwd, kept) in cases {
            assert_eq!(
                launch_cwd(kind, Some(cwd)),
                kept.then(|| cwd.to_owned()),
                "{kind:?} {cwd:?}"
            );
        }
        // `/x` is absolute for a Unix host only.
        assert_eq!(
            launch_cwd(&native, Some("/x")).is_some(),
            Path::new("/x").is_absolute()
        );
        assert_eq!(launch_cwd(&native, None), None);
    }

    #[test]
    fn bell_due_follows_the_interval() {
        assert!(bell_due(None, 0));
        assert!(!bell_due(Some(5_000), 5_000));
        assert!(!bell_due(Some(5_000), 5_000 + BELL_MIN_INTERVAL_MS - 1));
        assert!(bell_due(Some(5_000), 5_000 + BELL_MIN_INTERVAL_MS));
        assert!(bell_due(Some(5_000), 60_000));
    }

    #[test]
    fn bell_due_survives_a_clock_going_backwards() {
        assert!(bell_due(Some(10_000), 3_000));
    }
}
