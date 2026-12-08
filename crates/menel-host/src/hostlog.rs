//! Host event log: one line per lifecycle event (host start and stop, sessions spawned and
//! ended with their cause, guests started and lost, shutdown and kill requests).
//!
//! Clients start the host windowless with stderr discarded, so without this file nothing records
//! why a session ended. Every line also goes to stderr, for hosts started by hand. Until
//! [`init`] runs (library use, tests) lines go to stderr only.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Size at which the log is rotated to `<file>.1` (the previous `.1` is replaced).
const MAX_BYTES: u64 = 1024 * 1024;

struct Sink {
    path: PathBuf,
    file: File,
    len: u64,
}

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// Log file of host `name` under `state_dir`: `logs/host-<name>.log`. Characters outside
/// `[A-Za-z0-9_-]` in the name become `_`.
pub fn path(state_dir: &Path, name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    state_dir.join("logs").join(format!("host-{safe}.log"))
}

/// Opens (appending) the log of host `name` for the rest of the process.
pub fn init(state_dir: &Path, name: &str) -> io::Result<PathBuf> {
    let path = path(state_dir, name);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let sink = open(path.clone())?;
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(sink);
    Ok(path)
}

fn open(path: PathBuf) -> io::Result<Sink> {
    let file = OpenOptions::new().create(true).append(true).open(&path)?;
    let len = file.metadata()?.len();
    let mut sink = Sink { path, file, len };
    if sink.len >= MAX_BYTES {
        rotate(&mut sink)?;
    }
    Ok(sink)
}

fn rotate(sink: &mut Sink) -> io::Result<()> {
    let mut old = sink.path.clone().into_os_string();
    old.push(".1");
    // Windows refuses to rename over an existing file.
    let _ = fs::remove_file(&old);
    fs::rename(&sink.path, &old)?;
    sink.file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&sink.path)?;
    sink.len = 0;
    Ok(())
}

/// Writes one timestamped line. Never fails: a log that cannot be written must not take the
/// host down.
pub fn write(args: fmt::Arguments<'_>) {
    let line = format!("{} {args}\n", utc_timestamp(SystemTime::now()));
    eprint!("menel-host: {line}");
    let mut guard = SINK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(sink) = guard.as_mut() else {
        return;
    };
    if sink.len >= MAX_BYTES && rotate(sink).is_err() {
        return;
    }
    if sink.file.write_all(line.as_bytes()).is_ok() {
        sink.len += line.len() as u64;
    }
}

/// `YYYY-MM-DD HH:MM:SS.mmmZ` in UTC.
fn utc_timestamp(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs();
    let (y, m, day) = civil_from_days((secs / 86_400) as i64);
    let s = secs % 86_400;
    format!(
        "{y:04}-{m:02}-{day:02} {:02}:{:02}:{:02}.{:03}Z",
        s / 3600,
        s % 3600 / 60,
        s % 60,
        d.subsec_millis()
    )
}

/// Days since 1970-01-01 to a proleptic Gregorian (year, month, day); Howard Hinnant's
/// `civil_from_days`.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `1h02m`, `3m05s`, `42s`: how long a session lived, for log lines.
pub(crate) fn duration_text(ms: u64) -> String {
    let s = ms / 1000;
    match (s / 3600, s % 3600 / 60, s % 60) {
        (0, 0, sec) => format!("{sec}s"),
        (0, min, sec) => format!("{min}m{sec:02}s"),
        (h, min, _) => format!("{h}h{min:02}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn timestamps_are_utc_calendar_dates() {
        let at = |secs: u64, ms: u64| {
            utc_timestamp(UNIX_EPOCH + Duration::from_secs(secs) + Duration::from_millis(ms))
        };
        assert_eq!(at(0, 0), "1970-01-01 00:00:00.000Z");
        // 2000-02-29 (leap day of a year divisible by 400) at 23:59:59.
        assert_eq!(at(951_868_799, 7), "2000-02-29 23:59:59.007Z");
        assert_eq!(at(1_796_743_042, 500), "2026-12-08 15:17:22.500Z");
    }

    #[test]
    fn durations_keep_the_two_largest_units() {
        assert_eq!(duration_text(999), "0s");
        assert_eq!(duration_text(42_000), "42s");
        assert_eq!(duration_text(185_000), "3m05s");
        assert_eq!(duration_text(3_725_000), "1h02m");
    }

    #[test]
    fn path_sanitises_the_host_name() {
        let p = path(Path::new("state"), "my host/1");
        assert_eq!(
            p,
            Path::new("state").join("logs").join("host-my_host_1.log")
        );
    }

    #[test]
    fn rotation_moves_the_full_log_aside() {
        let dir = std::env::temp_dir().join(format!("menel-hostlog-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("host-t.log");
        fs::write(&p, vec![b'x'; MAX_BYTES as usize]).unwrap();
        let sink = open(p.clone()).unwrap();
        assert_eq!(sink.len, 0);
        assert_eq!(fs::metadata(&p).unwrap().len(), 0);
        let rotated = dir.join("host-t.log.1");
        assert_eq!(fs::metadata(&rotated).unwrap().len(), MAX_BYTES);
        drop(sink);
        let _ = fs::remove_dir_all(&dir);
    }
}
