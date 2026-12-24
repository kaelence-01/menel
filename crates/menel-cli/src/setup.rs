//! `menel-cli setup`: the steps the Windows setup runs (ADR-0011), as thin calls to `menel-update`.

use std::path::{Path, PathBuf};

use menel_update::GuestReport;

use crate::client::CliError;
use crate::commands::{Io, parse, put};

const USAGE: &str =
    "usage: menel-cli setup path add|remove DIR | setup guest [FILE] [--distro NAME]";

pub(crate) fn cmd_setup(args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("setup", args, &[], &["distro"])?;
    let distro = p.opt("distro");
    let pos: Vec<&str> = p.pos.iter().map(String::as_str).collect();
    match pos.as_slice() {
        ["path", action @ ("add" | "remove"), dir] if distro.is_none() => {
            path(action == &"add", dir, io)
        }
        ["guest"] => guest(&installed_copy()?, distro, io),
        ["guest", file] => guest(Path::new(file), distro, io),
        _ => Err(CliError::usage(USAGE)),
    }
}

fn path(add: bool, dir: &str, io: &mut Io) -> Result<(), CliError> {
    let dir_path = Path::new(dir);
    let text = if add {
        match menel_update::add_to_user_path(dir_path) {
            Ok(true) => format!("Added {dir} to the user Path.\n"),
            Ok(false) => format!("{dir} is already on the user Path.\n"),
            Err(e) => return Err(CliError::error(e.to_string())),
        }
    } else {
        match menel_update::remove_from_user_path(dir_path) {
            Ok(true) => format!("Removed {dir} from the user Path.\n"),
            Ok(false) => format!("{dir} was not on the user Path.\n"),
            Err(e) => return Err(CliError::error(e.to_string())),
        }
    };
    put(io.out, &text)
}

/// The guest the setup and the updates keep next to `menel-cli`.
fn installed_copy() -> Result<PathBuf, CliError> {
    let bin = menel_update::bin_dir().map_err(|e| CliError::error(e.to_string()))?;
    let copy = bin.join(menel_update::GUEST);
    if !copy.is_file() {
        // Installs older than the copy (and their first in-app update) have none.
        return Err(CliError::error(format!(
            "{}: not found; run the MENEL setup again, or pass the menel-guest of a release",
            copy.display()
        )));
    }
    Ok(copy)
}

fn guest(file: &Path, distro: Option<&str>, io: &mut Io) -> Result<(), CliError> {
    if !file.exists() {
        return Err(CliError::error(format!("{}: not found", file.display())));
    }
    if std::env::consts::OS != "windows" {
        return Err(CliError::error(
            "the WSL guest is only installed from Windows",
        ));
    }
    menel_update::wsl_available().map_err(|e| CliError::error(e.to_string()))?;
    let report = match distro {
        Some(name) => menel_update::install_guest_into(file, name).map(|()| GuestReport {
            installed: vec![name.to_string()],
            failed: Vec::new(),
        }),
        None => menel_update::install_guest(file),
    }
    .map_err(|e| CliError::error(e.to_string()))?;
    if report.installed.is_empty() {
        return Err(CliError::error("no WSL distro to install the guest into"));
    }
    let mut text = format!("WSL guest installed in: {}\n", report.installed.join(", "));
    if let Some(failures) = report.failure_text() {
        text.push_str(&failures);
        text.push('\n');
    }
    put(io.out, &text)
}
