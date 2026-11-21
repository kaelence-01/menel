//! Process-tree control and per-session resource metrics.
//!
//! Responsibility: group a session's processes so they can be killed together and sampled for
//! CPU/memory attribution. Real implementations land in M2/M4.
//!
//! OS-specific code: ALLOWED here (ADR-006), confined to the [`platform`] module.

use std::time::Duration;

pub mod platform;

/// Operating-system process identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcessId(pub u32);

/// A point-in-time resource sample of one process.
///
/// `working_set_bytes` (resident memory, includes shared pages) and `private_bytes`
/// (committed private memory) are different metrics and must NOT be summed.
// DRAFT(M4): fields may change once the metrics spikes settle which counters are reliable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSample {
    /// Process the sample belongs to.
    pub pid: ProcessId,
    /// Total CPU time (user + kernel) consumed so far.
    pub cpu_time: Duration,
    /// Working Set: resident bytes, including pages shared with other processes.
    pub working_set_bytes: u64,
    /// Private Bytes, where the platform reports it.
    pub private_bytes: Option<u64>,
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

    #[test]
    fn categories_are_exhaustive_and_unique() {
        let mut v = AttributionCategory::ALL.to_vec();
        v.dedup();
        assert_eq!(v.len(), 5);
    }

    #[test]
    fn sample_private_bytes_is_optional() {
        let s = ProcessSample {
            pid: ProcessId(1),
            cpu_time: Duration::from_millis(5),
            working_set_bytes: 10,
            private_bytes: None,
        };
        assert!(s.private_bytes.is_none());
    }
}
