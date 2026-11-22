//! Per-session resource metrics from `/proc`.
//!
//! The parsing and tree functions are pure and tested with fixture strings; [`collect`] is the
//! thin I/O layer around them.

use std::collections::HashSet;
use std::fs;

/// Fields of `/proc/<pid>/stat` MENEL needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    /// Process id.
    pub pid: i32,
    /// Parent process id.
    pub ppid: i32,
    /// Session id (the session leader's pid).
    pub session: i32,
    /// User-mode CPU time in clock ticks.
    pub utime: u64,
    /// Kernel-mode CPU time in clock ticks.
    pub stime: u64,
}

/// Storage I/O counters from `/proc/<pid>/io`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Io {
    /// Bytes fetched from storage.
    pub read_bytes: u64,
    /// Bytes sent to storage.
    pub write_bytes: u64,
}

/// Aggregated usage of one session's process tree.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Metrics {
    /// CPU time of the live processes in milliseconds.
    pub cpu_ms: u64,
    /// Resident memory in bytes.
    pub rss_bytes: u64,
    /// Number of processes.
    pub procs: u32,
    /// Storage bytes read.
    pub io_read_bytes: u64,
    /// Storage bytes written.
    pub io_write_bytes: u64,
}

/// Parses `/proc/<pid>/stat`. The `comm` field may contain spaces and parentheses, so fields
/// after it are located from the last `)`.
pub fn parse_stat(s: &str) -> Option<Stat> {
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    if close < open {
        return None;
    }
    let pid = s[..open].trim().parse().ok()?;
    // After comm: state(3) ppid(4) pgrp(5) session(6) ... utime(14) stime(15).
    let f: Vec<&str> = s[close + 1..].split_whitespace().collect();
    Some(Stat {
        pid,
        ppid: f.get(1)?.parse().ok()?,
        session: f.get(3)?.parse().ok()?,
        utime: f.get(11)?.parse().ok()?,
        stime: f.get(12)?.parse().ok()?,
    })
}

/// Parses `/proc/<pid>/statm` and returns the resident set size in pages (second field).
pub fn parse_statm_rss_pages(s: &str) -> Option<u64> {
    s.split_whitespace().nth(1)?.parse().ok()
}

/// Parses `/proc/<pid>/io`.
pub fn parse_io(s: &str) -> Option<Io> {
    let mut io = Io::default();
    let mut seen = 0;
    for line in s.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "read_bytes" => {
                io.read_bytes = value.trim().parse().ok()?;
                seen += 1;
            }
            "write_bytes" => {
                io.write_bytes = value.trim().parse().ok()?;
                seen += 1;
            }
            _ => {}
        }
    }
    (seen == 2).then_some(io)
}

/// Converts clock ticks to milliseconds.
pub fn ticks_to_ms(ticks: u64, hz: u64) -> u64 {
    ticks.saturating_mul(1000) / hz.max(1)
}

/// Pids belonging to the session rooted at `root`: the root, every descendant reachable through
/// parent links, and every process that is still in the root's session (this catches
/// grandchildren that were re-parented to init after their parent exited). Empty if `root` is
/// not in `all`.
pub fn tree_pids(root: i32, all: &[Stat]) -> Vec<i32> {
    if !all.iter().any(|s| s.pid == root) {
        return Vec::new();
    }
    let mut set: HashSet<i32> = HashSet::from([root]);
    loop {
        let before = set.len();
        for s in all {
            if s.session == root || set.contains(&s.ppid) {
                set.insert(s.pid);
            }
        }
        if set.len() == before {
            break;
        }
    }
    let mut pids: Vec<i32> = set.into_iter().collect();
    pids.sort_unstable();
    pids
}

/// Samples `/proc` and sums the usage of the process tree rooted at `root`.
///
/// Counters of processes that already exited are not included, and `/proc/<pid>/io` is skipped
/// for processes the caller cannot read.
pub fn collect(root: i32) -> Metrics {
    let hz = rustix::param::clock_ticks_per_second();
    let page = rustix::param::page_size() as u64;
    let mut all = Vec::new();
    if let Ok(dir) = fs::read_dir("/proc") {
        for entry in dir.flatten() {
            let name = entry.file_name();
            if !name.as_encoded_bytes().iter().all(u8::is_ascii_digit) {
                continue;
            }
            if let Ok(text) = fs::read_to_string(entry.path().join("stat"))
                && let Some(stat) = parse_stat(&text)
            {
                all.push(stat);
            }
        }
    }
    let pids = tree_pids(root, &all);
    let mut m = Metrics {
        procs: pids.len() as u32,
        ..Metrics::default()
    };
    for pid in pids {
        if let Some(s) = all.iter().find(|s| s.pid == pid) {
            m.cpu_ms += ticks_to_ms(s.utime + s.stime, hz);
        }
        if let Some(pages) = fs::read_to_string(format!("/proc/{pid}/statm"))
            .ok()
            .and_then(|t| parse_statm_rss_pages(&t))
        {
            m.rss_bytes += pages * page;
        }
        if let Some(io) = fs::read_to_string(format!("/proc/{pid}/io"))
            .ok()
            .and_then(|t| parse_io(&t))
        {
            m.io_read_bytes += io.read_bytes;
            m.io_write_bytes += io.write_bytes;
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "4242 (bash) S 4000 4242 4242 34816 4242 4194304 1500 0 0 0 150 50 0 0 20 0 1 0 100 12345678 800 18446744073709551615 1 1 0 0 0 0 65536 4 65538 0 0 0 17 3 0 0 0 0 0";

    #[test]
    fn stat_basic() {
        let s = parse_stat(STAT).unwrap();
        assert_eq!(
            s,
            Stat {
                pid: 4242,
                ppid: 4000,
                session: 4242,
                utime: 150,
                stime: 50
            }
        );
    }

    #[test]
    fn stat_comm_with_spaces_and_parens() {
        let line = STAT.replace("(bash)", "(my (odd) prog)");
        let s = parse_stat(&line).unwrap();
        assert_eq!((s.pid, s.ppid, s.utime, s.stime), (4242, 4000, 150, 50));
    }

    #[test]
    fn stat_rejects_garbage() {
        assert!(parse_stat("").is_none());
        assert!(parse_stat("12 (x) S 1").is_none());
        assert!(parse_stat("x (y) S 1 2 3 4 5 6 7 8 9 10 11 12 13").is_none());
    }

    #[test]
    fn statm_and_io() {
        assert_eq!(parse_statm_rss_pages("5000 800 200 10 0 400 0"), Some(800));
        assert_eq!(parse_statm_rss_pages("5000"), None);
        let io = "rchar: 10\nwchar: 20\nsyscr: 1\nsyscw: 2\nread_bytes: 4096\nwrite_bytes: 8192\ncancelled_write_bytes: 0\n";
        assert_eq!(
            parse_io(io),
            Some(Io {
                read_bytes: 4096,
                write_bytes: 8192
            })
        );
        assert_eq!(parse_io("rchar: 1\n"), None);
    }

    #[test]
    fn ticks() {
        assert_eq!(ticks_to_ms(200, 100), 2000);
        assert_eq!(ticks_to_ms(1, 0), 1000);
    }

    fn st(pid: i32, ppid: i32, session: i32) -> Stat {
        Stat {
            pid,
            ppid,
            session,
            utime: 0,
            stime: 0,
        }
    }

    #[test]
    fn tree_follows_ppid_and_session() {
        let all = [
            st(1, 0, 1),
            st(100, 1, 100),   // root (session leader)
            st(101, 100, 100), // child
            st(102, 101, 100), // grandchild
            st(103, 1, 100),   // orphan re-parented to init, same session
            st(200, 1, 200),   // unrelated
            st(201, 200, 200),
            st(300, 102, 300), // setsid'd descendant: still reachable through ppid
        ];
        assert_eq!(tree_pids(100, &all), vec![100, 101, 102, 103, 300]);
        assert_eq!(tree_pids(200, &all), vec![200, 201]);
        assert!(tree_pids(999, &all).is_empty());
    }
}
