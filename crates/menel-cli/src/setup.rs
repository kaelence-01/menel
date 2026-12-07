//! `menel-cli setup`: the steps the Windows setup runs (ADR-0011), as thin calls to `menel-update`.

use std::path::Path;

use crate::client::CliError;
use crate::commands::{Io, parse, put};

const USAGE: &str = "usage: menel-cli setup path add|remove DIR | setup guest FILE";

pub(crate) fn cmd_setup(args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("setup", args, &[], &[])?;
    let pos: Vec<&str> = p.pos.iter().map(String::as_str).collect();
    match pos.as_slice() {
        ["path", action @ ("add" | "remove"), dir] => path(action == &"add", dir, io),
        ["guest", file] => guest(file, io),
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

fn guest(file: &str, io: &mut Io) -> Result<(), CliError> {
    let file_path = Path::new(file);
    if !file_path.exists() {
        return Err(CliError::error(format!("{file}: not found")));
    }
    if std::env::consts::OS != "windows" {
        return Err(CliError::error(
            "the WSL guest is only installed from Windows",
        ));
    }
    menel_update::wsl_available().map_err(|e| CliError::error(e.to_string()))?;
    let distros =
        menel_update::install_guest(file_path).map_err(|e| CliError::error(e.to_string()))?;
    put(
        io.out,
        &format!("WSL guest installed in: {}\n", distros.join(", ")),
    )
}
