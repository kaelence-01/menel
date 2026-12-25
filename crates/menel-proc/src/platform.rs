//! Platform backends for process snapshots, sampling and process-tree control.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod windows;
// Pure command-line parser; compiled everywhere so it is unit-tested on Linux.
#[cfg_attr(not(windows), allow(dead_code))]
mod winargs;

#[cfg(windows)]
pub use windows::JobObject;

#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
use macos as sys;
#[cfg(windows)]
use windows as sys;

use std::io;

use crate::{ProcEntry, ProcSample};

/// Keeps a console-subsystem child (such as `wsl.exe`) from opening a console window when the
/// parent has none, by setting `CREATE_NO_WINDOW` on Windows. A no-op on other platforms.
///
/// The child's standard handles are unaffected, so piped stdio keeps working.
pub fn hide_console_window(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW` from the Win32 process-creation flags.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Names of the installed WSL distros, in the order `wsl.exe -l -q` prints them. That list does
/// not mark the default distro: see [`wsl_default_distro`]. Empty when WSL is missing,
/// the call fails or times out, and on every platform but Windows.
pub fn wsl_distros() -> Vec<String> {
    #[cfg(windows)]
    {
        use std::time::Duration;
        const TIMEOUT: Duration = Duration::from_secs(5);
        const MAX_OUTPUT: usize = 64 * 1024;
        let mut cmd = std::process::Command::new("wsl.exe");
        cmd.args(["-l", "-q"]);
        match crate::exec::run_limited(&mut cmd, TIMEOUT, MAX_OUTPUT) {
            Ok(out) if out.code == Some(0) && !out.timed_out => parse_wsl_list(&out.stdout),
            _ => Vec::new(),
        }
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Name of the distro `wsl.exe` starts when none is named, from the registry: `wsl.exe -l -v` marks
/// it too, but in a table meant for people. `None` when it is not known, and on every platform but
/// Windows.
pub fn wsl_default_distro() -> Option<String> {
    #[cfg(windows)]
    {
        const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
        let id = registry::user_string(LXSS, "DefaultDistribution").ok()??;
        registry::user_string(&format!(r"{LXSS}\{id}"), "DistributionName")
            .ok()?
            .filter(|n| !n.is_empty())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// `$HOME` of a WSL distro (the default one when `distro` is empty), read with one `wsl.exe` call.
/// A stopped distro boots first, hence the long timeout. `None` when the call fails, times out or
/// prints no absolute path, and on every platform but Windows.
pub fn wsl_home(distro: &str) -> Option<String> {
    #[cfg(windows)]
    {
        use std::time::Duration;
        const TIMEOUT: Duration = Duration::from_secs(20);
        const MAX_OUTPUT: usize = 4 * 1024;
        let mut cmd = std::process::Command::new("wsl.exe");
        cmd.args(crate::wsl_guest::home_args(distro));
        let out = crate::exec::run_limited(&mut cmd, TIMEOUT, MAX_OUTPUT).ok()?;
        if out.code != Some(0) || out.timed_out {
            return None;
        }
        let home = String::from_utf8_lossy(&out.stdout).trim().to_string();
        home.starts_with('/').then_some(home)
    }
    #[cfg(not(windows))]
    {
        let _ = distro;
        None
    }
}

/// Whether a folder of `PATH` has the file `exe` (with its extension). Links are not followed: the
/// Microsoft Store installs `pwsh.exe` as an app alias, which cannot be opened like a file.
pub fn on_path(exe: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .any(|dir| dir.join(exe).symlink_metadata().is_ok_and(|m| !m.is_dir()))
    })
}

/// The distro names in the raw output of `wsl.exe -l -q`: UTF-16LE with an optional BOM, one name
/// per line. Blank lines are dropped.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_wsl_list(raw: &[u8]) -> Vec<String> {
    decode_utf16le(raw)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Decodes UTF-16LE bytes: strips a BOM, NULs and `\r`, and ignores a
/// dangling odd byte. Invalid surrogates become U+FFFD.
fn decode_utf16le(raw: &[u8]) -> String {
    let units = raw
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]));
    char::decode_utf16(units)
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .filter(|&c| !matches!(c, '\u{feff}' | '\0' | '\r'))
        .collect()
}

/// The user's `Path` (`HKCU\Environment\Path`) as stored, without expanding `%VAR%` entries.
/// `Ok(None)` when the value does not exist. `Unsupported` outside Windows.
pub fn user_path() -> io::Result<Option<String>> {
    #[cfg(windows)]
    {
        registry::user_path()
    }
    #[cfg(not(windows))]
    {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// Writes the user's `Path` as `REG_EXPAND_SZ` and broadcasts `WM_SETTINGCHANGE("Environment")`
/// so new processes started by Explorer see it. `Unsupported` outside Windows.
pub fn set_user_path(value: &str) -> io::Result<()> {
    #[cfg(windows)]
    {
        registry::set_user_path(value)
    }
    #[cfg(not(windows))]
    {
        let _ = value;
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// Sets a `REG_SZ` value under an existing `HKCU` key. `Ok(false)`, without creating anything,
/// when the key does not exist. `Unsupported` outside Windows.
pub fn set_user_string_if_key_exists(subkey: &str, name: &str, value: &str) -> io::Result<bool> {
    #[cfg(windows)]
    {
        registry::set_user_string_if_key_exists(subkey, name, value)
    }
    #[cfg(not(windows))]
    {
        let _ = (subkey, name, value);
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

/// Makes `println!`/`eprintln!` reach the terminal that started this process, for programs
/// built as Windows GUI applications (no console of their own). Call it before printing.
///
/// Windows: when standard output is already a valid handle (redirected to a file or pipe)
/// nothing changes. Otherwise it attaches to the parent's console and points standard output
/// and error at it. Returns false when there is no parent console (started from Explorer).
/// Other platforms: does nothing and returns true.
pub fn attach_parent_console() -> bool {
    #[cfg(windows)]
    {
        sys::attach_parent_console()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Prepares `cmd` to run as a background process that outlives the caller and its terminal:
/// a new process group on Unix (`process_group(0)`, so terminal job control and hangups of the
/// caller's foreground group do not reach it); `CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW`
/// on Windows. Stdio is not touched.
pub fn detach_background(cmd: &mut std::process::Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW` from the Win32 process-creation flags.
        const FLAGS: u32 = 0x0000_0200 | 0x0800_0000;
        cmd.creation_flags(FLAGS);
        // Windows children inherit every inheritable handle of the parent, including its own
        // standard handles. A background process must not keep the caller's stdout/stderr pipes
        // open, or whoever reads the caller's output (a script, a test) waits until the
        // background process exits. Clearing the flag on our own std handles is safe: std
        // duplicates them as inheritable when a later child uses `Stdio::inherit`.
        use ::windows::Win32::Foundation::{
            HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
        };
        use std::os::windows::io::AsRawHandle;
        let handles = [
            std::io::stdin().as_raw_handle(),
            std::io::stdout().as_raw_handle(),
            std::io::stderr().as_raw_handle(),
        ];
        for h in handles {
            if !h.is_null() {
                // SAFETY: `h` is one of this process's standard handles (or an invalid value,
                // which the call rejects); only its inherit flag changes.
                let _ = unsafe {
                    SetHandleInformation(HANDLE(h), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))
                };
            }
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = cmd;
    }
}

/// Opens `url` with the user's default handler (the browser for `http`/`https`) and returns
/// without waiting for it. The caller decides which schemes are safe to open: on Windows the
/// shell would also run a `file://` program.
///
/// Windows: `ShellExecuteW` with the `open` verb. Linux: `xdg-open`, macOS: `open`, both
/// started detached with their stdio closed. `Unsupported` elsewhere.
///
/// An empty URL or one with a NUL byte is `InvalidInput`. The URL is always a single argument,
/// never passed through a shell, so `&` or `;` in it cannot run commands.
pub fn open_url(url: &str) -> io::Result<()> {
    if url.is_empty() || url.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "URL is empty or contains a NUL byte",
        ));
    }
    #[cfg(windows)]
    {
        sys::open_url(url)
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let mut cmd = std::process::Command::new(program);
        cmd.arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        detach_background(&mut cmd);
        let mut child = cmd.spawn()?;
        // Reaped off-thread so the launcher never lingers as a zombie.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "opening URLs is not supported on this platform",
        ))
    }
}

/// Name of the process-control mechanism used on this platform.
pub fn mechanism() -> &'static str {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        sys::MECHANISM
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        "unsupported"
    }
}

#[cfg_attr(any(windows, target_os = "linux"), allow(dead_code))]
fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "process inspection is not supported on this platform",
    )
}

pub(crate) fn snapshot() -> io::Result<Vec<ProcEntry>> {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        sys::snapshot()
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        Err(unsupported())
    }
}

pub(crate) fn sample(pid: u32) -> io::Result<ProcSample> {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        sys::sample(pid)
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        Err(unsupported())
    }
}

#[cfg(test)]
mod tests {
    use super::{decode_utf16le, parse_wsl_list};

    fn utf16(text: &str, bom: bool) -> Vec<u8> {
        let units = bom
            .then_some(0xfeff_u16)
            .into_iter()
            .chain(text.encode_utf16());
        units.flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn wsl_list_strips_bom_and_crlf() {
        let raw = utf16("Ubuntu\r\nDebian\r\n", true);
        assert_eq!(parse_wsl_list(&raw), ["Ubuntu", "Debian"]);
    }

    #[test]
    fn wsl_list_without_bom_and_with_trailing_nuls() {
        let mut raw = utf16("Ubuntu-22.04\nkali-linux\n", false);
        raw.extend([0, 0, 0, 0]);
        assert_eq!(parse_wsl_list(&raw), ["Ubuntu-22.04", "kali-linux"]);
    }

    #[test]
    fn wsl_list_drops_blank_lines_and_empty_input() {
        assert!(parse_wsl_list(b"").is_empty());
        assert!(parse_wsl_list(&utf16("\r\n\r\n", true)).is_empty());
        assert_eq!(parse_wsl_list(&utf16("\r\nA\r\n\r\nB", true)), ["A", "B"]);
    }

    #[test]
    fn utf16_decoding_survives_an_odd_byte_and_bad_surrogates() {
        let mut raw = utf16("ok", false);
        raw.push(0x41);
        assert_eq!(decode_utf16le(&raw), "ok");
        assert_eq!(decode_utf16le(&[0x00, 0xd8, 0x41, 0x00]), "\u{fffd}A");
    }

    #[cfg(not(windows))]
    #[test]
    fn wsl_distros_is_empty_off_windows() {
        assert!(super::wsl_distros().is_empty());
        assert_eq!(super::wsl_default_distro(), None);
        assert_eq!(super::wsl_home("Debian"), None);
    }

    #[test]
    fn open_url_rejects_empty_and_nul() {
        for bad in ["", "http://a/\0b"] {
            let e = super::open_url(bad).unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn mechanism_is_named() {
        assert!(!super::mechanism().is_empty());
    }

    #[test]
    fn attach_parent_console_is_harmless() {
        // On Linux and macOS it is a no-op that reports success.
        #[cfg(not(windows))]
        assert!(super::attach_parent_console());
    }

    #[test]
    fn detach_background_keeps_the_command_working() {
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd.exe");
            c.args(["/c", "exit", "0"]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", "exit 0"]);
            c
        };
        super::detach_background(&mut cmd);
        assert!(cmd.status().unwrap().success());
    }
}
