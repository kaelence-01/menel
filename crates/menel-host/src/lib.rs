//! MENEL session host library.
//!
//! The host is a background process separate from the UI. It owns every session (Continuity):
//! closing or restarting a client never kills a session. Clients talk to it through
//! `menel-ipc`.
//!
//! Layout: [`backend`] is the contract for running a session's process tree ([`local`] for the
//! host's own OS, [`guest`] for WSL); `registry` is the single-threaded core (sessions, output
//! rings, terminal engines, client routing); `server` accepts IPC connections; [`state`] persists
//! ids and session metadata; [`agents`] runs the agent detector and keeps the attention queue.
//!
//! OS-specific code: NOT allowed here (ADR-0006). Platform differences live in `menel-pty`,
//! `menel-proc` and `menel-ipc`.
#![forbid(unsafe_code)]

/// Writes a line to the host event log ([`hostlog`]); `format!` syntax.
macro_rules! hlog {
    ($($arg:tt)*) => {
        $crate::hostlog::write(format_args!($($arg)*))
    };
}

pub mod agents;
pub mod backend;
mod git;
pub mod guest;
pub mod hostlog;
pub mod local;
mod registry;
mod server;
pub mod state;
mod trace;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use menel_agent::AgentTemplate;
use menel_ipc::transport::{Connection, Listener};

use crate::backend::Backend;
use crate::local::LocalBackend;
use crate::registry::{Core, CoreParts};

/// Resource limits of the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Output ring size per session, in bytes (oldest chunks are dropped; the engine keeps the
    /// screen).
    pub ring_bytes: usize,
    /// Maximum messages queued for one client before it is disconnected.
    pub queue_msgs: usize,
    /// Maximum payload bytes queued for one client before it is disconnected.
    pub queue_bytes: usize,
    /// How long a finished session keeps its terminal engine and output ring (so late clients
    /// can still attach and see the final screen) when no client is attached. Afterwards only
    /// its metadata stays, until `ClientMsg::Forget` removes it.
    pub finished_retain: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            ring_bytes: 4 * 1024 * 1024,
            queue_msgs: 4096,
            queue_bytes: 64 * 1024 * 1024,
            finished_retain: Duration::from_secs(60),
        }
    }
}

/// Configuration of a host instance.
pub struct HostConfig {
    /// Transport name clients connect to (see `menel_ipc::transport`).
    pub name: String,
    /// Directory holding `state.json`; created when missing.
    pub state_dir: PathBuf,
    /// Backend for `SessionKind::Wsl` sessions (for example `GuestBackend`); `None` makes WSL
    /// spawns fail with `SpawnFailed`.
    pub guest: Option<Box<dyn Backend>>,
    /// Resource limits.
    pub limits: Limits,
    /// Extra agent templates merged with the built-in ones (see
    /// [`menel_agent::merge_templates`]); the `menel-host` binary fills it from the
    /// `MENEL_AGENT_TEMPLATES` environment variable.
    pub agent_templates: Vec<AgentTemplate>,
    /// Agent trace recording for detector calibration; `None` (the default) records nothing.
    /// The `menel-host` binary fills it from `MENEL_AGENT_TRACE` (see
    /// [`agent_trace_from_env`]).
    pub agent_trace: Option<TraceConfig>,
}

/// Where and what the host records for agent detection traces (see [`menel_agent::trace`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceConfig {
    /// Directory the per-session trace files are written into; created when missing.
    pub dir: PathBuf,
    /// Also record the visible-text tail of each session. Off by default: the tail is what the
    /// agent shows on screen.
    pub text: bool,
}

impl HostConfig {
    /// Config with default limits and no WSL backend.
    pub fn new(name: impl Into<String>, state_dir: impl Into<PathBuf>) -> Self {
        Self {
            name: name.into(),
            state_dir: state_dir.into(),
            guest: None,
            limits: Limits::default(),
            agent_templates: Vec::new(),
            agent_trace: None,
        }
    }
}

/// Reads the trace settings from the environment: `MENEL_AGENT_TRACE` names the directory
/// (unset or blank disables tracing) and `MENEL_AGENT_TRACE_TEXT` set to `1` or `true`
/// (case-insensitive) also records text tails.
pub fn agent_trace_from_env() -> Option<TraceConfig> {
    let dir = std::env::var_os(menel_agent::trace::TRACE_ENV)
        .filter(|v| !v.to_string_lossy().trim().is_empty())?;
    let text = std::env::var(menel_agent::trace::TRACE_TEXT_ENV).is_ok_and(|v| {
        let v = v.trim();
        v == "1" || v.eq_ignore_ascii_case("true")
    });
    Some(TraceConfig {
        dir: PathBuf::from(dir),
        text,
    })
}

/// Reads extra agent templates from the `MENEL_AGENT_TEMPLATES` environment variable: a JSON array
/// such as `[{"kind":"aider","match_any":[{"name":"aider"}]}]` (matchers `name`, `argv0`,
/// `argv_contains`; optional `prompt_hints`). Unset or blank gives no extras.
pub fn agent_templates_from_env() -> Result<Vec<AgentTemplate>, String> {
    match std::env::var(menel_agent::TEMPLATES_ENV) {
        Ok(json) if !json.trim().is_empty() => menel_agent::parse_templates(&json)
            .map_err(|e| format!("{}: {e}", menel_agent::TEMPLATES_ENV)),
        _ => Ok(Vec::new()),
    }
}

/// Default state directory: `%LOCALAPPDATA%\menel` when `LOCALAPPDATA` is set, otherwise
/// `$XDG_STATE_HOME/menel` or `~/.local/state/menel`.
pub fn default_state_dir() -> Option<PathBuf> {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(d) = var("LOCALAPPDATA") {
        return Some(d.join("menel"));
    }
    if let Some(d) = var("XDG_STATE_HOME") {
        return Some(d.join("menel"));
    }
    var("HOME").map(|h| h.join(".local").join("state").join("menel"))
}

/// Runs a host until a client sends `Shutdown`.
///
/// Fails with `ErrorKind::AddrInUse` when another host already serves `config.name`.
pub fn run(config: HostConfig) -> io::Result<()> {
    std::fs::create_dir_all(&config.state_dir)?;
    // Bind first: a second host must fail before touching the shared state.
    let listener = match Listener::bind(&config.name) {
        Ok(l) => l,
        // Some transports (named pipes) report an existing endpoint as "access denied";
        // a successful connect proves another host owns the name.
        Err(e)
            if e.kind() == io::ErrorKind::PermissionDenied
                && Connection::connect(&config.name).is_ok() =>
        {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("`{}` is already served: {e}", config.name),
            ));
        }
        Err(e) => return Err(e),
    };
    let mut st = state::load(&config.state_dir)?;
    let lost = st.recover();
    state::save(&config.state_dir, &st)?;
    hlog!(
        "host `{}` started: version {}, pid {}, protocol {}",
        config.name,
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        menel_ipc::PROTOCOL_VERSION
    );
    if lost > 0 {
        hlog!("{lost} session(s) were still running when the previous host ended; marked lost");
    }

    let (cmd_tx, rx) = channel();
    let core = Core::new(CoreParts {
        rx,
        cmd_tx: cmd_tx.clone(),
        native: Arc::new(LocalBackend::new()),
        guest: config.guest.map(Arc::from),
        limits: config.limits,
        state_dir: config.state_dir,
        state: st,
        agent_templates: config.agent_templates,
        agent_trace: config.agent_trace,
    })?;

    let stop = Arc::new(AtomicBool::new(false));
    let acceptor = {
        let stop = stop.clone();
        let limits = config.limits;
        thread::Builder::new()
            .name("menel-accept".into())
            .spawn(move || server::accept_loop(listener, cmd_tx, limits, stop))?
    };

    core.run();

    // Wake the blocked `accept` so the listener is dropped (and its endpoint released).
    stop.store(true, Ordering::Release);
    let _ = Connection::connect(&config.name);
    let _ = acceptor.join();
    hlog!("host `{}` stopped", config.name);
    Ok(())
}
