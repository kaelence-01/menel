//! Steps the Windows setup runs through `menel-cli setup` (ADR-0011): the user's `Path`, the
//! uninstall entry and the WSL check.

use std::path::Path;
use std::process::{Command, Stdio};

use menel_proc::platform::{
    hide_console_window, set_user_path, set_user_string_if_key_exists, user_path,
};

use crate::UpdateError;

/// Per-user uninstall key the setup creates (ADR-0011).
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MENEL";

fn is_windows() -> bool {
    std::env::consts::OS == "windows"
}

/// Entry text without surrounding spaces and quotes or a trailing separator, with `/` as `\`,
/// lowercased (ASCII).
fn normalize(entry: &str) -> String {
    let e = entry.trim();
    let e = e
        .strip_prefix('"')
        .and_then(|e| e.strip_suffix('"'))
        .unwrap_or(e);
    e.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// Replaces every `%NAME%` whose variable `lookup` knows; unknown ones stay as written.
fn expand(entry: &str, lookup: &impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = entry;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => match lookup(&after[..end]) {
                Some(v) => {
                    out.push_str(&v);
                    rest = &after[end + 1..];
                }
                None => {
                    out.push('%');
                    rest = after;
                }
            },
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn names(entry: &str, dir: &str, lookup: &impl Fn(&str) -> Option<String>) -> bool {
    let dir = normalize(dir);
    normalize(entry) == dir || (entry.contains('%') && normalize(&expand(entry, lookup)) == dir)
}

fn path_with_in(
    current: Option<&str>,
    dir: &str,
    lookup: &impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let Some(current) = current.filter(|c| !c.trim().is_empty()) else {
        return Some(dir.to_string());
    };
    if current.split(';').any(|e| names(e, dir, lookup)) {
        return None;
    }
    let sep = if current.ends_with(';') { "" } else { ";" };
    Some(format!("{current}{sep}{dir}"))
}

fn path_without_in(
    current: &str,
    dir: &str,
    lookup: &impl Fn(&str) -> Option<String>,
) -> Option<String> {
    if !current.split(';').any(|e| names(e, dir, lookup)) {
        return None;
    }
    let kept: Vec<&str> = current
        .split(';')
        .filter(|e| !e.trim().is_empty() && !names(e, dir, lookup))
        .collect();
    Some(kept.join(";"))
}

fn env_lookup(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// `current` with `dir` appended, or `None` when an entry already names `dir`.
pub fn path_with(current: Option<&str>, dir: &str) -> Option<String> {
    path_with_in(current, dir, &env_lookup)
}

/// `current` without the entries that name `dir`, or `None` when none does.
pub fn path_without(current: &str, dir: &str) -> Option<String> {
    path_without_in(current, dir, &env_lookup)
}

fn path_error(e: std::io::Error) -> UpdateError {
    UpdateError::Io(format!("user Path: {e}"))
}

fn not_windows() -> UpdateError {
    UpdateError::Io("the user Path is only edited on Windows".into())
}

/// Adds `dir` to the user's `Path`. `Ok(false)` when it was already there.
pub fn add_to_user_path(dir: &Path) -> Result<bool, UpdateError> {
    if !is_windows() {
        return Err(not_windows());
    }
    let current = user_path().map_err(path_error)?;
    match path_with(current.as_deref(), &dir.to_string_lossy()) {
        Some(new) => set_user_path(&new).map(|()| true).map_err(path_error),
        None => Ok(false),
    }
}

/// Removes `dir` from the user's `Path`. `Ok(false)` when it was not there.
pub fn remove_from_user_path(dir: &Path) -> Result<bool, UpdateError> {
    if !is_windows() {
        return Err(not_windows());
    }
    let Some(current) = user_path().map_err(path_error)? else {
        return Ok(false);
    };
    match path_without(&current, &dir.to_string_lossy()) {
        Some(new) => set_user_path(&new).map(|()| true).map_err(path_error),
        None => Ok(false),
    }
}

/// Best effort: writes `version` as `DisplayVersion` of [`UNINSTALL_KEY`] when it exists.
pub fn record_installed_version(version: &str) {
    if is_windows() {
        let _ = set_user_string_if_key_exists(UNINSTALL_KEY, "DisplayVersion", version);
    }
}

/// Runs `wsl.exe --status` with its console hidden. Only a failure to start it is an error; its
/// exit code is not interpreted.
pub fn wsl_available() -> Result<(), UpdateError> {
    if !is_windows() {
        return Err(UpdateError::Io("WSL only exists on Windows".into()));
    }
    let mut cmd = Command::new("wsl.exe");
    cmd.arg("--status")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hide_console_window(&mut cmd);
    cmd.status()
        .map(|_| ())
        .map_err(|e| UpdateError::Io(format!("WSL is not installed or not available: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = r"C:\Users\Ana\AppData\Local\menel\bin";

    fn none(_: &str) -> Option<String> {
        None
    }

    fn with(current: Option<&str>) -> Option<String> {
        path_with_in(current, DIR, &none)
    }

    #[test]
    fn adds_to_empty_or_missing() {
        assert_eq!(with(None).as_deref(), Some(DIR));
        assert_eq!(with(Some("")).as_deref(), Some(DIR));
        assert_eq!(with(Some("  ")).as_deref(), Some(DIR));
    }

    #[test]
    fn appends_without_touching_other_entries() {
        let cur = r"%USERPROFILE%\bin;C:\Tools";
        assert_eq!(with(Some(cur)), Some(format!("{cur};{DIR}")));
    }

    #[test]
    fn does_not_double_a_trailing_semicolon() {
        assert_eq!(with(Some(r"C:\Tools;")), Some(format!(r"C:\Tools;{DIR}")));
    }

    #[test]
    fn does_not_duplicate() {
        let upper = DIR.to_ascii_uppercase();
        for entry in [
            upper,
            format!(r"{DIR}\"),
            format!("\"{DIR}\""),
            format!(" \"{DIR}\\\" "),
            DIR.replace('\\', "/"),
        ] {
            let cur = format!(r"C:\Tools;{entry};D:\x");
            assert_eq!(with(Some(&cur)), None, "{entry}");
        }
    }

    #[test]
    fn removes_middle_and_last_entries() {
        let cur = format!(r"C:\A;{DIR};%USERPROFILE%\bin");
        assert_eq!(
            path_without_in(&cur, DIR, &none).as_deref(),
            Some(r"C:\A;%USERPROFILE%\bin")
        );
        let cur = format!(r"C:\A;{DIR}");
        assert_eq!(path_without_in(&cur, DIR, &none).as_deref(), Some(r"C:\A"));
        assert_eq!(path_without_in(DIR, DIR, &none).as_deref(), Some(""));
    }

    #[test]
    fn remove_reports_absence() {
        assert_eq!(path_without_in(r"C:\A;%USERPROFILE%\bin", DIR, &none), None);
        assert_eq!(path_without_in("", DIR, &none), None);
    }

    #[test]
    fn expands_variables_when_known() {
        let lookup = |n: &str| (n == "LOCALAPPDATA").then(|| r"C:\Users\Ana\AppData\Local".into());
        let cur = r"C:\A;%LOCALAPPDATA%\menel\bin";
        assert_eq!(path_with_in(Some(cur), DIR, &lookup), None);
        assert_eq!(path_without_in(cur, DIR, &lookup).as_deref(), Some(r"C:\A"));
        // An unknown variable is left as written and does not match.
        assert!(path_with_in(Some(r"%NOPE%\menel\bin"), DIR, &lookup).is_some());
        assert_eq!(expand("100%", &lookup), "100%");
        assert_eq!(
            expand("%a%%LOCALAPPDATA%", &lookup),
            r"%a%C:\Users\Ana\AppData\Local"
        );
    }

    #[test]
    fn user_path_edits_fail_outside_windows() {
        if !is_windows() {
            assert!(add_to_user_path(Path::new(DIR)).is_err());
            assert!(remove_from_user_path(Path::new(DIR)).is_err());
            assert!(wsl_available().is_err());
        }
    }
}
