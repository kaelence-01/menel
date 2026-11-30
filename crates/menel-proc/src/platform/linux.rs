//! Linux: process groups + `/proc` for snapshots and sampling.
//!
//! The parsers are pure functions over the text of `/proc` files and are unit-tested with
//! fixtures; the I/O layer around them is thin.

use std::fs;
use std::io;

use crate::{ProcEntry, ProcSample};

pub(super) const MECHANISM: &str = "process-groups+cgroups-v2";

/// Fields of `/proc/<pid>/stat` MENEL needs.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stat {
    comm: String,
    ppid: u32,
    /// `utime + stime` in clock ticks.
    cpu_ticks: u64,
    /// `starttime`: ticks since boot.
    start_ticks: u64,
}

/// Parses `/proc/<pid>/stat`. `comm` may contain spaces and parentheses, so it is delimited by
/// the first `(` and the LAST `)`; the remaining fields are counted from there.
fn parse_stat(s: &str) -> Option<Stat> {
    let open = s.find('(')?;
    let close = s.rfind(')')?;
    if close < open {
        return None;
    }
    // After comm: state[0] ppid[1] ... utime[11] stime[12] ... starttime[19].
    let f: Vec<&str> = s[close + 1..].split_whitespace().collect();
    Some(Stat {
        comm: s[open + 1..close].to_string(),
        ppid: f.get(1)?.parse().ok()?,
        cpu_ticks: f
            .get(11)?
            .parse::<u64>()
            .ok()?
            .saturating_add(f.get(12)?.parse().ok()?),
        start_ticks: f.get(19)?.parse().ok()?,
    })
}

/// Splits `/proc/<pid>/cmdline` (NUL-separated) into arguments. `None` when empty (kernel
/// threads and zombies).
fn parse_cmdline(raw: &[u8]) -> Option<Vec<String>> {
    if raw.is_empty() {
        return None;
    }
    let raw = raw.strip_suffix(&[0]).unwrap_or(raw);
    Some(
        raw.split(|&b| b == 0)
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect(),
    )
}

/// Parses `/proc/<pid>/statm` and returns the resident set size in pages (second field).
fn parse_statm_rss_pages(s: &str) -> Option<u64> {
    s.split_whitespace().nth(1)?.parse().ok()
}

/// Finds `key:` in a `/proc` key-value text and returns the leading number.
fn field_num(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
}

fn ticks_to_ms(ticks: u64, hz: u64) -> u64 {
    ticks.saturating_mul(1000) / hz.max(1)
}

pub(super) fn snapshot() -> io::Result<Vec<ProcEntry>> {
    let mut out = Vec::new();
    for e in fs::read_dir("/proc")?.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        // Processes may exit between readdir and read; skip those.
        let Some(stat) = fs::read_to_string(e.path().join("stat"))
            .ok()
            .and_then(|t| parse_stat(&t))
        else {
            continue;
        };
        let argv = fs::read(e.path().join("cmdline"))
            .ok()
            .and_then(|r| parse_cmdline(&r));
        out.push(ProcEntry {
            pid,
            ppid: stat.ppid,
            name: stat.comm,
            argv,
            start_time: stat.start_ticks,
        });
    }
    Ok(out)
}

pub(super) fn sample(pid: u32) -> io::Result<ProcSample> {
    let base = format!("/proc/{pid}");
    let invalid = |what: &str| io::Error::new(io::ErrorKind::InvalidData, format!("bad {what}"));
    let stat = parse_stat(&fs::read_to_string(format!("{base}/stat"))?)
        .ok_or_else(|| invalid("/proc stat"))?;
    let hz = rustix::param::clock_ticks_per_second();
    let page = rustix::param::page_size() as u64;

    let rss_bytes = fs::read_to_string(format!("{base}/statm"))
        .ok()
        .and_then(|t| parse_statm_rss_pages(&t))
        .map_or(0, |p| p.saturating_mul(page));
    let status = fs::read_to_string(format!("{base}/status")).ok();
    let private_bytes = status
        .as_deref()
        .and_then(|s| field_num(s, "RssAnon"))
        .map(|kb| kb * 1024);
    let io = fs::read_to_string(format!("{base}/io")).ok();
    Ok(ProcSample {
        cpu_ms: ticks_to_ms(stat.cpu_ticks, hz),
        rss_bytes,
        private_bytes,
        io_read_bytes: io.as_deref().and_then(|s| field_num(s, "read_bytes")),
        io_write_bytes: io.as_deref().and_then(|s| field_num(s, "write_bytes")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT: &str = "4242 (bash) S 4000 4242 4242 34816 4242 4194304 1500 0 0 0 150 50 0 0 20 0 1 0 987654 12345678 800 18446744073709551615 1 1 0 0 0 0 65536 4 65538 0 0 0 17 3 0 0 0 0 0";

    #[test]
    fn stat_basic() {
        assert_eq!(
            parse_stat(STAT).unwrap(),
            Stat {
                comm: "bash".into(),
                ppid: 4000,
                cpu_ticks: 200,
                start_ticks: 987654
            }
        );
    }

    #[test]
    fn stat_comm_with_spaces_and_parens() {
        let s = parse_stat(&STAT.replace("(bash)", "(my (odd) prog)")).unwrap();
        assert_eq!(
            (s.comm.as_str(), s.ppid, s.cpu_ticks),
            ("my (odd) prog", 4000, 200)
        );
    }

    #[test]
    fn stat_rejects_garbage() {
        assert!(parse_stat("").is_none());
        assert!(parse_stat("12 (x) S 1").is_none());
        assert!(
            parse_stat("x (y) S a 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21").is_none()
        );
    }

    #[test]
    fn cmdline_splitting() {
        assert_eq!(
            parse_cmdline(b"node\0cli.js\0--flag\0"),
            Some(vec!["node".into(), "cli.js".into(), "--flag".into()])
        );
        assert_eq!(
            parse_cmdline(b"a\0\0b\0"),
            Some(vec!["a".into(), "".into(), "b".into()])
        );
        assert_eq!(parse_cmdline(b""), None);
        assert_eq!(parse_cmdline(b"\xff\0").unwrap()[0], "\u{fffd}");
    }

    #[test]
    fn statm_and_fields() {
        assert_eq!(parse_statm_rss_pages("5000 800 200 10 0 400 0"), Some(800));
        assert_eq!(parse_statm_rss_pages("5000"), None);
        assert_eq!(
            field_num("VmRSS:\t  1234 kB\nRssAnon:\t 10 kB\n", "RssAnon"),
            Some(10)
        );
        assert_eq!(field_num("read_bytes: 99\n", "read_bytes"), Some(99));
        assert_eq!(field_num("x: 1\n", "VmRSS"), None);
    }

    #[test]
    fn ticks() {
        assert_eq!(ticks_to_ms(200, 100), 2000);
        assert_eq!(ticks_to_ms(1, 0), 1000);
    }

    #[test]
    fn live_snapshot_contains_self_and_sample_works() {
        let me = std::process::id();
        let snap = snapshot().unwrap();
        let e = snap.iter().find(|e| e.pid == me).expect("self in snapshot");
        assert!(e.argv.as_ref().is_some_and(|a| !a.is_empty()));
        assert!(e.start_time > 0);
        let s = sample(me).unwrap();
        assert!(s.rss_bytes > 0);
        assert!(s.io_read_bytes.is_some());
        assert!(sample(u32::MAX).is_err());
    }
}
