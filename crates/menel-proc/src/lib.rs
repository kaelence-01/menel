//! Process inspection and control: snapshots, per-process metrics and process-tree control.
//!
//! Responsibility: enumerate processes with a stable identity, find the descendants of a session
//! root, sample CPU/memory/I-O per process and kill a tree together. [`snapshot`] and [`sample`]
//! read the operating system (Linux `/proc`, Windows Toolhelp/psapi; macOS returns
//! [`std::io::ErrorKind::Unsupported`] for now); [`descendants`] and [`tree_metrics`] work on
//! the data they return.
//!
//! OS-specific code: ALLOWED here (ADR-006), confined to the [`platform`] module.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;

pub mod exec;
pub mod platform;
mod trash;
pub mod wsl_guest;

pub use self::trash::move_to_trash;
pub use exec::{ExecOutput, git_command, run_limited};
pub use platform::{
    attach_parent_console, detach_background, hide_console_window, on_path, open_url,
    wsl_default_distro, wsl_distros, wsl_home,
};

/// Operating-system process identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessId(pub u32);

/// One process in a [`snapshot`].
///
/// A process is identified by `(pid, start_time)`: pids are recycled by the OS, so a pid alone
/// can name a different process later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcEntry {
    /// Process id.
    pub pid: u32,
    /// Parent process id (it may name a process that has exited or whose pid was reused).
    pub ppid: u32,
    /// Executable name: `comm` on Linux (at most 15 bytes), the image file name on Windows.
    pub name: String,
    /// Full argument vector when readable: `/proc/<pid>/cmdline` on Linux, the process command
    /// line split with the `CommandLineToArgvW` rules on Windows. `None` for kernel threads,
    /// zombies and processes the caller may not inspect.
    pub argv: Option<Vec<String>>,
    /// Opaque start time, monotonic per boot, meaningful only together with `pid` as identity
    /// (Linux: clock ticks since boot; Windows: creation FILETIME, `0` when not accessible).
    pub start_time: u64,
}

/// A point-in-time resource sample of one process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcSample {
    /// Total CPU time (user + kernel) consumed so far, in milliseconds.
    pub cpu_ms: u64,
    /// Resident bytes (Linux RSS, Windows Working Set); includes pages shared with other
    /// processes.
    pub rss_bytes: u64,
    /// Private memory where the platform reports it: Windows Private Bytes (committed private
    /// memory); Linux `RssAnon` (resident anonymous memory), an approximation. Not comparable
    /// across platforms and must NOT be summed with `rss_bytes`.
    pub private_bytes: Option<u64>,
    /// Bytes read from storage; `None` when the counter is not readable (Linux: other users'
    /// processes).
    pub io_read_bytes: Option<u64>,
    /// Bytes written to storage; `None` when the counter is not readable.
    pub io_write_bytes: Option<u64>,
}

/// Aggregated usage of a process tree, see [`tree_metrics`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeMetrics {
    /// Summed CPU time of the sampled processes in milliseconds (processes that already exited
    /// are not included).
    pub cpu_ms: u64,
    /// Summed resident bytes. Pages shared between processes (libraries, copy-on-write) are
    /// counted once per process, so this over-estimates the real footprint.
    pub rss_bytes: u64,
    /// Number of processes of the tree that could be sampled.
    pub procs: u32,
}

/// Takes a snapshot of all visible processes.
///
/// Processes that exit while the snapshot is built are skipped. Fails with
/// [`io::ErrorKind::Unsupported`] on platforms without an implementation (macOS for now).
pub fn snapshot() -> io::Result<Vec<ProcEntry>> {
    platform::snapshot()
}

/// Samples CPU, memory and I/O counters of `pid`.
///
/// Fails with the OS error (typically `NotFound` or `PermissionDenied`) if the process is gone
/// or cannot be inspected, and with [`io::ErrorKind::Unsupported`] on macOS for now.
pub fn sample(pid: u32) -> io::Result<ProcSample> {
    platform::sample(pid)
}

/// Descendants of `root` in `snap` (children, grandchildren, ...), breadth first; `root`
/// itself is not included.
///
/// Pure and cycle-safe. A candidate child whose `start_time` is earlier than its parent's (both
/// non-zero) is ignored: it cannot be that parent's child, so its `ppid` points at a recycled
/// pid. Processes re-parented to init after their parent exited are not found by this walk.
pub fn descendants(root: u32, snap: &[ProcEntry]) -> Vec<&ProcEntry> {
    let mut children: HashMap<u32, Vec<&ProcEntry>> = HashMap::new();
    for e in snap {
        if e.pid != e.ppid {
            children.entry(e.ppid).or_default().push(e);
        }
    }
    let mut start: HashMap<u32, u64> = HashMap::new();
    for e in snap {
        start.insert(e.pid, e.start_time);
    }
    let mut seen: HashSet<u32> = HashSet::from([root]);
    let mut queue = VecDeque::from([root]);
    let mut out = Vec::new();
    while let Some(p) = queue.pop_front() {
        let parent_start = start.get(&p).copied().unwrap_or(0);
        for c in children.get(&p).into_iter().flatten() {
            if parent_start != 0 && c.start_time != 0 && c.start_time < parent_start {
                continue;
            }
            if seen.insert(c.pid) {
                out.push(*c);
                queue.push_back(c.pid);
            }
        }
    }
    out
}

/// Sums CPU and resident memory over `root` and its [`descendants`].
///
/// Each process is sampled with [`sample`]; those that cannot be sampled (exited meanwhile,
/// access denied) are skipped and not counted in `procs`. The result is all zeros when `root`
/// is not in `snap`. `rss_bytes` double-counts shared pages (see [`TreeMetrics::rss_bytes`]).
pub fn tree_metrics(root: u32, snap: &[ProcEntry]) -> TreeMetrics {
    let mut m = TreeMetrics::default();
    if !snap.iter().any(|e| e.pid == root) {
        return m;
    }
    let pids = std::iter::once(root).chain(descendants(root, snap).into_iter().map(|e| e.pid));
    for pid in pids {
        if let Ok(s) = sample(pid) {
            m.cpu_ms = m.cpu_ms.saturating_add(s.cpu_ms);
            m.rss_bytes = m.rss_bytes.saturating_add(s.rss_bytes);
            m.procs += 1;
        }
    }
    m
}

/// Who a process is charged to when attributing resource usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AttributionCategory {
    /// MENEL itself: UI plus host.
    Menel,
    /// The PTY layer: conhost / OpenConsole.
    PtyLayer,
    /// The execution environment: wsl.exe, wslhost, vmmemWSL.
    Environment,
    /// The interactive shell.
    Shell,
    /// An agent and all of its descendants.
    Agent,
}

impl AttributionCategory {
    /// All categories, in display order.
    pub const ALL: [Self; 5] = [
        Self::Menel,
        Self::PtyLayer,
        Self::Environment,
        Self::Shell,
        Self::Agent,
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(pid: u32, ppid: u32, start_time: u64) -> ProcEntry {
        ProcEntry {
            pid,
            ppid,
            name: format!("p{pid}"),
            argv: None,
            start_time,
        }
    }

    fn pids(v: &[&ProcEntry]) -> Vec<u32> {
        v.iter().map(|e| e.pid).collect()
    }

    #[test]
    fn categories_are_exhaustive_and_unique() {
        let mut v = AttributionCategory::ALL.to_vec();
        v.dedup();
        assert_eq!(v.len(), 5);
    }

    #[test]
    fn descendants_walks_the_tree_breadth_first() {
        let snap = [
            e(1, 0, 1),
            e(100, 1, 10),
            e(101, 100, 11),
            e(102, 101, 12),
            e(103, 100, 13),
            e(200, 1, 20),
            e(201, 200, 21),
        ];
        assert_eq!(pids(&descendants(100, &snap)), vec![101, 103, 102]);
        assert_eq!(pids(&descendants(200, &snap)), vec![201]);
        assert!(descendants(999, &snap).is_empty());
        assert!(descendants(102, &snap).is_empty());
    }

    #[test]
    fn descendants_survives_cycles_and_self_parents() {
        // 10 <-> 11 form a cycle; 12 is its own parent; root 10 must not appear in the output.
        let snap = [e(10, 11, 0), e(11, 10, 0), e(12, 12, 0), e(13, 11, 0)];
        assert_eq!(pids(&descendants(10, &snap)), vec![11, 13]);
        assert!(descendants(12, &snap).is_empty());
    }

    #[test]
    fn descendants_ignores_children_older_than_parent() {
        // 101 claims parent 100 but started before it: recycled ppid.
        let snap = [
            e(100, 1, 50),
            e(101, 100, 40),
            e(102, 100, 60),
            e(103, 100, 0),
        ];
        assert_eq!(pids(&descendants(100, &snap)), vec![102, 103]);
    }

    #[test]
    fn tree_metrics_of_unknown_root_is_zero() {
        assert_eq!(tree_metrics(999, &[e(1, 0, 0)]), TreeMetrics::default());
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn tree_metrics_counts_this_process() {
        let me = std::process::id();
        let snap = snapshot().unwrap();
        let m = tree_metrics(me, &snap);
        assert!(m.procs >= 1);
        assert!(m.rss_bytes > 0);
    }

    #[test]
    fn hide_console_window_keeps_the_command_working() {
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd.exe");
            c.args(["/c", "echo", "hi"]);
            c
        } else {
            let mut c = std::process::Command::new("echo");
            c.arg("hi");
            c
        };
        hide_console_window(&mut cmd);
        let out = cmd.output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("hi"));
    }
}
