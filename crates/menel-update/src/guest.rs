use std::path::Path;
use std::process::{Command, Output, Stdio};

use menel_proc::hide_console_window;
use menel_proc::wsl_guest::{decode_wsl_list, guest_install_args, guest_targets};

use crate::UpdateError;

/// Label of the distro in a [`GuestReport`] when `wsl.exe` listed none.
const DEFAULT_LABEL: &str = "(default)";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuestReport {
    pub installed: Vec<String>,
    /// `(distro, reason)`.
    pub failed: Vec<(String, String)>,
}

impl GuestReport {
    /// One line per failed distro, or `None` when none failed.
    pub fn failure_text(&self) -> Option<String> {
        let lines: Vec<String> = self
            .failed
            .iter()
            .map(|(distro, reason)| format!("installing the guest into {distro} failed: {reason}"))
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    fn into_result(self) -> Result<Self, UpdateError> {
        match self.failure_text() {
            Some(text) if self.installed.is_empty() => Err(UpdateError::Io(text)),
            _ => Ok(self),
        }
    }
}

fn wsl(args: &[String]) -> Result<Output, UpdateError> {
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

/// `Err` carries what `wsl.exe` said, on one line.
fn install_one(path: &str, distro: Option<&str>) -> Result<(), String> {
    let out = wsl(&guest_install_args(distro, path)).map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    // wsl.exe's own errors (unknown distro, no distro) go to stdout, the script's to stderr.
    let mut said = decode_wsl_list(&out.stderr);
    said.extend(decode_wsl_list(&out.stdout));
    Err(if said.is_empty() {
        out.status.to_string()
    } else {
        said.join(" ")
    })
}

/// Installs the guest into every WSL distro but Docker Desktop's, or into the default distro when
/// `wsl.exe` lists none. One failing distro does not stop the others; `Err` only when `wsl.exe`
/// cannot run or every install failed. Does nothing outside Windows.
pub fn install_guest(guest: &Path) -> Result<GuestReport, UpdateError> {
    if std::env::consts::OS != "windows" {
        return Ok(GuestReport::default());
    }
    let path = guest.to_string_lossy();
    let list = wsl(&["-l".into(), "-q".into()])?;
    // A failed listing prints a message, not names.
    let distros = if list.status.success() {
        decode_wsl_list(&list.stdout)
    } else {
        Vec::new()
    };
    let targets: Vec<Option<String>> = if distros.is_empty() {
        vec![None]
    } else {
        guest_targets(&distros).into_iter().map(Some).collect()
    };
    let mut report = GuestReport::default();
    for distro in targets {
        let label = distro.as_deref().unwrap_or(DEFAULT_LABEL).to_string();
        match install_one(&path, distro.as_deref()) {
            Ok(()) => report.installed.push(label),
            Err(reason) => report.failed.push((label, reason)),
        }
    }
    report.into_result()
}

/// Installs the guest into `distro`, whether or not it already has one. Does nothing outside
/// Windows.
pub fn install_guest_into(guest: &Path, distro: &str) -> Result<(), UpdateError> {
    if std::env::consts::OS != "windows" {
        return Ok(());
    }
    install_one(&guest.to_string_lossy(), Some(distro)).map_err(|reason| {
        UpdateError::Io(format!(
            "installing the guest into {distro} failed: {reason}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(installed: &[&str], failed: &[(&str, &str)]) -> GuestReport {
        GuestReport {
            installed: installed.iter().map(|d| d.to_string()).collect(),
            failed: failed
                .iter()
                .map(|(d, r)| (d.to_string(), r.to_string()))
                .collect(),
        }
    }

    #[test]
    fn a_report_is_an_error_only_when_every_install_failed() {
        let partial = report(&["Ubuntu"], &[("Debian", "no space")]);
        assert_eq!(partial.clone().into_result(), Ok(partial));
        assert_eq!(report(&[], &[]).into_result(), Ok(GuestReport::default()));
        assert_eq!(
            report(&[], &[("A", "x"), ("B", "y")]).into_result(),
            Err(UpdateError::Io(
                "installing the guest into A failed: x\ninstalling the guest into B failed: y"
                    .into()
            ))
        );
    }
}
