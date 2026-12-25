//! `wsl.exe` arguments and output for putting `menel-guest` into a distro (ADR-0008).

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

/// An empty `distro` probes the default one.
pub fn guest_probe_args(distro: &str) -> Vec<String> {
    let mut args = Vec::new();
    if !distro.is_empty() {
        args.extend(["-d".to_string(), distro.to_string()]);
    }
    args.extend(
        [
            "-e",
            "sh",
            "-c",
            "test -x \"$HOME/.local/share/menel/bin/menel-guest\"",
        ]
        .map(str::to_string),
    );
    args
}

/// Arguments for `wsl.exe` that print `$HOME` of a distro. An empty `distro` is the default one.
pub fn home_args(distro: &str) -> Vec<String> {
    let mut args = Vec::new();
    if !distro.is_empty() {
        args.extend(["-d".to_string(), distro.to_string()]);
    }
    args.extend(["-e", "sh", "-c", "printf %s \"$HOME\""].map(str::to_string));
    args
}

/// The distros the guest belongs in: all but Docker Desktop's own, which run no user sessions.
pub fn guest_targets(list: &[String]) -> Vec<String> {
    list.iter()
        .filter(|d| !d.starts_with("docker-desktop"))
        .cloned()
        .collect()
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

    #[test]
    fn probe_args_for_the_default_distro() {
        assert_eq!(guest_probe_args("")[..3], ["-e", "sh", "-c"]);
    }

    #[test]
    fn home_args_name_the_distro_only_when_given() {
        assert_eq!(
            home_args("Debian"),
            ["-d", "Debian", "-e", "sh", "-c", "printf %s \"$HOME\""]
        );
        assert_eq!(home_args("")[..3], ["-e", "sh", "-c"]);
    }

    #[test]
    fn targets_skip_docker_desktop() {
        let list =
            ["Ubuntu", "docker-desktop", "docker-desktop-data", "Debian"].map(str::to_string);
        assert_eq!(guest_targets(&list), ["Ubuntu", "Debian"]);
        assert!(guest_targets(&[]).is_empty());
    }
}
