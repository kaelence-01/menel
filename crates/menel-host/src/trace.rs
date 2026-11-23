//! Opt-in agent trace recorder (format contract: [`menel_agent::trace`]).
//!
//! One file per session in the trace directory, written through a `BufWriter` and flushed on
//! every tick. The recorder never fails its callers: the first I/O error prints one line and
//! disables recording for the rest of the run.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;

use menel_agent::trace::{
    TAIL_MIN_INTERVAL_MS, TRACE_VERSION, TraceLine, TraceRecord, trace_file_name,
};
use menel_agent::{AgentTemplate, DetectorConfig, DetectorEvent, Proc};
use menel_ipc::msg::{AttentionId, SessionId};

use crate::TraceConfig;

/// Per-session file and the state the contract's "only when changed" rules need.
struct SessionTrace {
    out: BufWriter<File>,
    last_procs: Option<Vec<Proc>>,
    last_tail: Option<String>,
    last_tail_ms: u64,
    pending_tail: Option<String>,
}

/// Writes trace files; see the module docs.
pub(crate) struct Recorder {
    dir: PathBuf,
    text: bool,
    disabled: bool,
    files: HashMap<SessionId, SessionTrace>,
    /// Session of every attention item the detector raised and has not resolved yet.
    attention: HashMap<AttentionId, SessionId>,
}

impl Recorder {
    /// Creates the trace directory. On failure the recorder starts disabled.
    pub(crate) fn new(config: TraceConfig) -> Self {
        let mut r = Self {
            dir: config.dir,
            text: config.text,
            disabled: false,
            files: HashMap::new(),
            attention: HashMap::new(),
        };
        match fs::create_dir_all(&r.dir) {
            Ok(()) => eprintln!(
                "menel-host: writing agent traces to {} (text tails: {})",
                r.dir.display(),
                if r.text { "on" } else { "off" }
            ),
            Err(e) => r.fail(&e),
        }
        r
    }

    /// Whether tails are recorded.
    pub(crate) fn text(&self) -> bool {
        self.text
    }

    /// Whether recording stopped after an I/O error.
    #[cfg(test)]
    pub(crate) fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Whether the session has an open file.
    pub(crate) fn has_file(&self, session: SessionId) -> bool {
        self.files.contains_key(&session)
    }

    /// Sessions with an open file.
    pub(crate) fn sessions(&self) -> Vec<SessionId> {
        self.files.keys().copied().collect()
    }

    fn fail(&mut self, e: &io::Error) {
        if !self.disabled {
            eprintln!("menel-host: agent trace disabled: {e}");
        }
        self.disabled = true;
        self.files.clear();
        self.attention.clear();
    }

    /// Creates the session's file and writes its header. No-op when it already exists.
    pub(crate) fn open(
        &mut self,
        session: SessionId,
        now_ms: u64,
        config: &DetectorConfig,
        templates: &[AgentTemplate],
        next_ids: (u64, u64),
    ) {
        if self.disabled || self.files.contains_key(&session) {
            return;
        }
        let mut started = now_ms;
        let file = loop {
            let path = self.dir.join(trace_file_name(session, started));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(f) => break f,
                // A file of the same millisecond exists: never overwrite it.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => started += 1,
                Err(e) => return self.fail(&e),
            }
        };
        self.files.insert(
            session,
            SessionTrace {
                out: BufWriter::new(file),
                last_procs: None,
                last_tail: None,
                last_tail_ms: 0,
                pending_tail: None,
            },
        );
        self.record(
            session,
            now_ms,
            TraceRecord::Header {
                version: TRACE_VERSION,
                host: env!("CARGO_PKG_VERSION").to_owned(),
                os: std::env::consts::OS.to_owned(),
                text: self.text,
                config: config.clone(),
                templates: templates.to_vec(),
                next_agent: next_ids.0,
                next_attention: next_ids.1,
            },
        );
    }

    /// Appends a line to the session's file; nothing when it has none.
    pub(crate) fn record(&mut self, session: SessionId, t: u64, rec: TraceRecord) {
        let Some(f) = self.files.get_mut(&session) else {
            return;
        };
        let line = TraceLine {
            t,
            s: session.0,
            rec,
        };
        let r = writeln!(f.out, "{}", line.to_json());
        if let Err(e) = r {
            self.fail(&e);
        }
    }

    /// Writes the process tree unless it equals the last one written for the session.
    pub(crate) fn record_proc_tree(&mut self, session: SessionId, t: u64, procs: &[Proc]) {
        let Some(f) = self.files.get_mut(&session) else {
            return;
        };
        if f.last_procs.as_deref() == Some(procs) {
            return;
        }
        f.last_procs = Some(procs.to_vec());
        self.record(
            session,
            t,
            TraceRecord::ProcTree {
                procs: procs.to_vec(),
            },
        );
    }

    /// Offers the current visible tail: written when it differs from the last written one and
    /// the minimum interval passed, otherwise kept pending for the next tick.
    pub(crate) fn offer_tail(&mut self, session: SessionId, t: u64, text: &str) {
        let Some(f) = self.files.get_mut(&session) else {
            return;
        };
        if f.last_tail.as_deref() == Some(text) {
            f.pending_tail = None;
            return;
        }
        if f.last_tail.is_some() && t.saturating_sub(f.last_tail_ms) < TAIL_MIN_INTERVAL_MS {
            f.pending_tail = Some(text.to_owned());
            return;
        }
        self.write_tail(session, t, text.to_owned());
    }

    /// Writes the pending tail, if it still differs from the last written one.
    pub(crate) fn flush_pending_tail(&mut self, session: SessionId, t: u64) {
        let Some(f) = self.files.get_mut(&session) else {
            return;
        };
        if let Some(text) = f.pending_tail.take()
            && f.last_tail.as_deref() != Some(text.as_str())
        {
            self.write_tail(session, t, text);
        }
    }

    fn write_tail(&mut self, session: SessionId, t: u64, text: String) {
        if let Some(f) = self.files.get_mut(&session) {
            f.last_tail = Some(text.clone());
            f.last_tail_ms = t;
            f.pending_tail = None;
        }
        self.record(session, t, TraceRecord::Tail { text });
    }

    /// Writes a detector output. `session` is where the event belongs; attention items and
    /// their resolutions are routed by the item's session and the id-to-session map.
    pub(crate) fn record_event(
        &mut self,
        session: Option<SessionId>,
        t: u64,
        event: &DetectorEvent,
    ) {
        let session = match event {
            DetectorEvent::Attention(a) => {
                if self.files.contains_key(&a.session) {
                    self.attention.insert(a.id, a.session);
                }
                Some(a.session)
            }
            DetectorEvent::AttentionResolved(id) => self.attention.remove(id).or(session),
            _ => session,
        };
        if let Some(s) = session {
            self.record(s, t, TraceRecord::from_event(event));
        }
    }

    /// Flushes and closes the session's file.
    pub(crate) fn close(&mut self, session: SessionId) {
        if let Some(mut f) = self.files.remove(&session)
            && let Err(e) = f.out.flush()
        {
            self.fail(&e);
        }
        self.attention.retain(|_, s| *s != session);
    }

    /// Flushes every open file.
    pub(crate) fn flush_all(&mut self) {
        let mut err = None;
        for f in self.files.values_mut() {
            if let Err(e) = f.out.flush() {
                err = Some(e);
                break;
            }
        }
        if let Some(e) = err {
            self.fail(&e);
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.flush_all();
    }
}
