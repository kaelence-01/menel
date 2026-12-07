use std::path::Path;
use std::process::{Command, Stdio};

use menel_proc::platform::hide_console_window;

use crate::UpdateError;

const INSTALL_SCRIPT: &str = "set -e; src=$(wslpath -u \"$1\"); d=\"$HOME/.local/share/menel/bin\"; mkdir -p \"$d\"; cp \"$src\" \"$d/menel-guest.new\"; chmod 755 \"$d/menel-guest.new\"; mv -f \"$d/menel-guest.new\" \"$d/menel-guest\"";

/// Decodes `wsl.exe -l -q` output: UTF-16LE with or without BOM (what Windows prints) or UTF-8
/// (with `WSL_UTF8=1`). Lines are trimmed; empty lines and NULs are dropped.
pub fn decode_wsl_list(bytes: &[u8]) -> Vec<String> {
    let utf16 = bytes.starts_with(&[0xFF, 0xFE]) || bytes.get(1) == Some(&0);
    let text = if utf16 {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.lines()
        .map(|l| l.replace(['\0', '\u{feff}'], "").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Arguments for `wsl.exe` that copy the staged guest (a Windows path) into the distro, writing
/// next to the old file and renaming over it, which Linux allows while the guest runs.
///
/// Uses `-e`, never `--`: `--` hands the line to the user's login shell, which expands the
/// script's `$d`, `$src` and `$1` to empty strings before `sh -c` sees them.
pub fn guest_install_args(distro: Option<&str>, windows_path: &str) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(d) = distro {
        args.extend(["-d".to_string(), d.to_string()]);
    }
    args.extend(["-e", "sh", "-c", INSTALL_SCRIPT, "sh", windows_path].map(str::to_string));
    args
}

pub fn guest_probe_args(distro: &str) -> Vec<String> {
    [
        "-d",
        distro,
        "-e",
        "sh",
        "-c",
        "test -x \"$HOME/.local/share/menel/bin/menel-guest\"",
    ]
    .map(str::to_string)
    .to_vec()
}

fn wsl(args: &[String]) -> Result<std::process::Output, UpdateError> {
    let mut cmd = Command::new("wsl.exe");
    cmd.args(args)
        .env("WSL_UTF8", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console_window(&mut cmd);
    cmd.output()
        .map_err(|e| UpdateError::Io(format!("wsl.exe: {e}")))
}

/// Installs the staged guest into every WSL distro that already has one, or into the default
/// distro when none does (reported as `"(default)"`). Does nothing outside Windows. Returns the
/// distros installed into.
pub fn install_guest(guest: &Path) -> Result<Vec<String>, UpdateError> {
    if std::env::consts::OS != "windows" {
        return Ok(Vec::new());
    }
    let path = guest.to_string_lossy();
    let list = wsl(&["-l".into(), "-q".into()])?;
    let with_guest: Vec<String> = decode_wsl_list(&list.stdout)
        .into_iter()
        .filter(|d| wsl(&guest_probe_args(d)).is_ok_and(|o| o.status.success()))
        .collect();
    let targets: Vec<Option<&str>> = if with_guest.is_empty() {
        vec![None]
    } else {
        with_guest.iter().map(|d| Some(d.as_str())).collect()
    };
    let mut installed = Vec::new();
    for distro in targets {
        let out = wsl(&guest_install_args(distro, &path))?;
        let label = distro.unwrap_or("(default)");
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(UpdateError::Io(format!(
                "installing the guest into {label} failed: {}",
                err.trim()
            )));
        }
        installed.push(label.to_string());
    }
    Ok(installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = "set -e; src=$(wslpath -u \"$1\"); d=\"$HOME/.local/share/menel/bin\"; mkdir -p \"$d\"; cp \"$src\" \"$d/menel-guest.new\"; chmod 755 \"$d/menel-guest.new\"; mv -f \"$d/menel-guest.new\" \"$d/menel-guest\"";

    fn utf16(s: &str, bom: bool) -> Vec<u8> {
        let mut v = Vec::new();
        if bom {
            v.extend([0xFF, 0xFE]);
        }
        for u in s.encode_utf16() {
            v.extend(u.to_le_bytes());
        }
        v
    }

    #[test]
    fn decodes_utf16_utf8_and_empty() {
        let want = vec!["Ubuntu".to_string(), "Debian".to_string()];
        assert_eq!(decode_wsl_list(&utf16("Ubuntu\r\nDebian\r\n", true)), want);
        assert_eq!(decode_wsl_list(&utf16("Ubuntu\r\nDebian\r\n", false)), want);
        assert_eq!(decode_wsl_list(b"Ubuntu\nDebian\n\n"), want);
        assert!(decode_wsl_list(b"").is_empty());
    }

    #[test]
    fn install_args() {
        assert_eq!(
            guest_install_args(Some("Ubuntu"), "C:\\t\\menel-guest"),
            vec![
                "-d",
                "Ubuntu",
                "-e",
                "sh",
                "-c",
                SCRIPT,
                "sh",
                "C:\\t\\menel-guest"
            ]
        );
        assert_eq!(
            guest_install_args(None, "C:\\t\\menel-guest"),
            vec!["-e", "sh", "-c", SCRIPT, "sh", "C:\\t\\menel-guest"]
        );
    }

    #[test]
    fn probe_args() {
        assert_eq!(
            guest_probe_args("Ubuntu"),
            vec![
                "-d",
                "Ubuntu",
                "-e",
                "sh",
                "-c",
                "test -x \"$HOME/.local/share/menel/bin/menel-guest\""
            ]
        );
    }
}
