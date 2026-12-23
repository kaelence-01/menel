//! MENEL in-app updates (`menel-update`): check, download, verify, extract and install a release.
//!
//! Responsibility: the whole update flow of ADR-0010. It reads the release manifest from GitHub,
//! decides whether this platform has a newer version, downloads and verifies the archive, swaps
//! the installed binaries with rollback, installs the Linux guest into WSL and stops the host when
//! the IPC protocol changes. The UI and `menel-cli update` are thin callers.
//!
//! After an update it also refreshes `DisplayVersion` in the setup's uninstall entry, and it holds
//! the `Path` and WSL steps that `menel-cli setup` runs for the Windows setup (ADR-0011).
//!
//! OS-specific code: NOT allowed (ADR-006); the platform is read at runtime from
//! [`std::env::consts`] and the console of `wsl.exe` is hidden through `menel-proc`.
#![forbid(unsafe_code)]

mod guest;
mod host;
mod http;
mod install;
mod manifest;
mod setup;
mod version;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub use guest::{GuestReport, install_guest, install_guest_into};
pub use host::{running_sessions, stop_host};
pub use http::{check, download, manifest_url, verify};
pub use install::{Staged, cleanup_old, extract, install, is_install_dir};
pub use manifest::{
    Asset, Manifest, Release, parse_manifest, platform_key, release_from, this_platform,
};
pub use menel_proc::wsl_guest::{decode_wsl_list, guest_install_args, guest_probe_args};
pub use setup::{
    UNINSTALL_KEY, add_to_user_path, path_with, path_without, record_installed_version,
    remove_from_user_path, wsl_available,
};
pub use version::Version;

pub const REPO: &str = "kaelence-01/menel";
pub const MANIFEST_NAME: &str = "menel-update.json";
/// This build's version (the workspace version).
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// Installed Windows programs, without `EXE_SUFFIX`.
pub const BINARIES: [&str; 3] = ["menel", "menel-host", "menel-cli"];
pub const GUEST: &str = "menel-guest";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Bytes.
    Downloading {
        done: u64,
        total: u64,
    },
    Verifying,
    StoppingHost,
    Installing,
    InstallingGuest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub version: Version,
    pub host_restarted: bool,
    pub guest_distros: Vec<String>,
    /// A guest failure does not undo the Windows update.
    pub guest_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    Network(String),
    BadManifest(String),
    Checksum(String),
    Archive(String),
    NotInstalled(PathBuf),
    Io(String),
    Host(String),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(m) => write!(f, "cannot reach GitHub: {m}"),
            Self::BadManifest(m) => write!(f, "the release manifest is invalid: {m}"),
            Self::Checksum(m) => write!(f, "the download is corrupt: {m}"),
            Self::Archive(m) => write!(f, "the release archive is incomplete: {m}"),
            Self::NotInstalled(d) => write!(
                f,
                "MENEL is not installed in {} (a development build is never updated)",
                d.display()
            ),
            Self::Io(m) => f.write_str(m),
            Self::Host(m) => write!(f, "cannot stop the session host: {m}"),
        }
    }
}

impl std::error::Error for UpdateError {}

pub(crate) fn io_err(path: &Path, e: std::io::Error) -> UpdateError {
    UpdateError::Io(format!("{}: {e}", path.display()))
}

/// The folder of the running executable.
pub fn bin_dir() -> Result<PathBuf, UpdateError> {
    let exe = std::env::current_exe().map_err(|e| UpdateError::Io(format!("current exe: {e}")))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| UpdateError::Io(format!("{}: no parent folder", exe.display())))
}

/// Downloads, verifies and installs `release` into `bin_dir`, stopping `host` first only when the
/// protocol changed (that ends its sessions). Fails with [`UpdateError::NotInstalled`] before
/// downloading anything when `bin_dir` is not an install folder.
pub fn apply(
    release: &Release,
    host: &str,
    bin_dir: &Path,
    progress: &mut dyn FnMut(Progress),
) -> Result<Applied, UpdateError> {
    let suffix = std::env::consts::EXE_SUFFIX;
    if !is_install_dir(bin_dir, suffix) {
        return Err(UpdateError::NotInstalled(bin_dir.to_path_buf()));
    }
    let staging = std::env::temp_dir().join(format!("menel-update-{}", release.version));
    let _ = fs::remove_dir_all(&staging);
    let result = apply_staged(release, host, bin_dir, &staging, suffix, progress);
    let _ = fs::remove_dir_all(&staging);
    result
}

fn apply_staged(
    release: &Release,
    host: &str,
    bin_dir: &Path,
    staging: &Path,
    suffix: &str,
    progress: &mut dyn FnMut(Progress),
) -> Result<Applied, UpdateError> {
    let archive = download(release, staging, &mut |done, total| {
        progress(Progress::Downloading { done, total });
    })?;
    progress(Progress::Verifying);
    let staged = extract(&archive, &staging.join("files"), suffix)?;
    let host_restarted = release.restarts_host();
    if host_restarted {
        progress(Progress::StoppingHost);
        stop_host(host)?;
    }
    progress(Progress::Installing);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
        .to_string();
    install(&staged, bin_dir, suffix, &stamp)?;
    let (mut guest_distros, mut guest_error) = (Vec::new(), None);
    if let Some(guest) = staged
        .guest
        .as_deref()
        .filter(|_| std::env::consts::OS == "windows")
    {
        progress(Progress::InstallingGuest);
        match install_guest(guest) {
            Ok(report) => {
                guest_error = report.failure_text();
                guest_distros = report.installed;
            }
            Err(e) => guest_error = Some(e.to_string()),
        }
    }
    setup::record_installed_version(&release.version.to_string());
    Ok(Applied {
        version: release.version,
        host_restarted,
        guest_distros,
        guest_error,
    })
}

#[cfg(test)]
mod testutil {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    /// Unique temporary directory, removed on drop.
    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new() -> TempDir {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let p =
                std::env::temp_dir().join(format!("menel-update-test-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
