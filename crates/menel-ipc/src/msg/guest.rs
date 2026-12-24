//! Host to `menel-guest` protocol for WSL sessions, carried by the same frame codec.

use serde::{Deserialize, Serialize};

use super::Size;

/// Request from the host to the guest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuestRequest {
    /// First message; announces the host's protocol version.
    Hello {
        /// Protocol version of the host.
        version: u16,
    },
    /// Start a process on a new PTY.
    Spawn {
        /// Host-chosen id, unique per connection.
        id: u64,
        /// Program and arguments.
        argv: Vec<String>,
        /// Working directory; the guest user's home when `None`.
        cwd: Option<String>,
        /// Extra environment variables.
        env: Vec<(String, String)>,
        /// Initial terminal size.
        size: Size,
    },
    /// Bytes for a PTY master.
    Input {
        /// Process id as chosen in `Spawn`.
        id: u64,
        /// Raw bytes.
        bytes: Vec<u8>,
    },
    /// New terminal size.
    Resize {
        /// Process id as chosen in `Spawn`.
        id: u64,
        /// New size.
        size: Size,
    },
    /// Kill a process tree.
    Kill {
        /// Process id as chosen in `Spawn`.
        id: u64,
    },
    /// Ask the guest to exit.
    Shutdown,
    /// Run `git` once, without a PTY, and answer with `ExecDone`. The guest refuses any
    /// `argv[0]` other than `git` (ADR-0014). `id` is its own namespace, not the `Spawn` ids.
    /// Appended last to keep the wire encoding of the earlier variants.
    Exec {
        id: u64,
        /// `argv[0]` must be `git`.
        argv: Vec<String>,
        cwd: Option<String>,
        /// The guest kills the process after this long.
        timeout_ms: u32,
        /// Per-stream cap in bytes; the rest of the output is dropped.
        max_output: u32,
    },
}

/// One process of a session's tree, as seen by the guest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcEntry {
    /// Process id.
    pub pid: u32,
    /// Parent process id.
    pub ppid: u32,
    /// Executable name.
    pub name: String,
    /// Full command line.
    pub argv: Vec<String>,
    /// Start time (platform ticks), to tell apart reused pids.
    pub start_time: u64,
}

/// Event from the guest to the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuestEvent {
    /// Answer to `Hello`.
    Hello {
        /// Protocol version of the guest.
        version: u16,
        /// Process id of the guest.
        guest_pid: u32,
    },
    /// A chunk of PTY output.
    Output {
        /// Process id as chosen in `Spawn`.
        id: u64,
        /// Per-process chunk counter, strictly increasing by one.
        seq: u64,
        /// Raw bytes.
        bytes: Vec<u8>,
    },
    /// The process exited.
    Exited {
        /// Process id as chosen in `Spawn`.
        id: u64,
        /// Exit code, if known.
        code: Option<i32>,
    },
    /// Resource usage of a process tree.
    Metrics {
        /// Process id as chosen in `Spawn`.
        id: u64,
        /// Accumulated CPU time in milliseconds.
        cpu_ms: u64,
        /// Resident memory in bytes.
        rss_bytes: u64,
        /// Bytes read, if available.
        io_read_bytes: Option<u64>,
        /// Bytes written, if available.
        io_write_bytes: Option<u64>,
        /// Number of processes.
        procs: u32,
    },
    /// Process tree of a session, sent about once per second so the host can detect agents.
    ProcTree {
        /// Process id as chosen in `Spawn`.
        id: u64,
        /// Processes in the tree.
        procs: Vec<ProcEntry>,
    },
    /// A request failed.
    Error {
        /// Human-readable detail.
        message: String,
    },
    /// Answer to `Exec`, with the `id` of the request. Appended last, like `Exec`.
    ExecDone {
        id: u64,
        /// Exit code; `None` when killed, refused or not started.
        code: Option<i32>,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
        timed_out: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proc_tree_round_trip() {
        let e = GuestEvent::ProcTree {
            id: 1,
            procs: vec![ProcEntry {
                pid: 10,
                ppid: 1,
                name: "claude".into(),
                argv: vec!["claude".into(), "--resume".into()],
                start_time: 123,
            }],
        };
        let b = postcard::to_stdvec(&e).unwrap();
        assert_eq!(postcard::from_bytes::<GuestEvent>(&b).unwrap(), e);
    }

    #[test]
    fn exec_round_trip() {
        let r = GuestRequest::Exec {
            id: 5,
            argv: vec!["git".into(), "status".into()],
            cwd: Some("/src".into()),
            timeout_ms: 5000,
            max_output: 1 << 20,
        };
        let b = postcard::to_stdvec(&r).unwrap();
        assert_eq!(postcard::from_bytes::<GuestRequest>(&b).unwrap(), r);
        let e = GuestEvent::ExecDone {
            id: 5,
            code: Some(0),
            stdout: b"ok".to_vec(),
            stderr: vec![],
            timed_out: false,
        };
        let b = postcard::to_stdvec(&e).unwrap();
        assert_eq!(postcard::from_bytes::<GuestEvent>(&b).unwrap(), e);
    }
}
