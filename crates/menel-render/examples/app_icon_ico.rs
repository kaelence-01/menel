//! Writes the Windows icon embedded in `menel.exe` and used by the setup. Run through
//! `make icon` after changing [`menel_render::icons::app_icon`].
//!
//! Usage: `cargo run -p menel-render --example app_icon_ico -- OUT.ico`

use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(out) = std::env::args_os().nth(1) else {
        eprintln!("usage: app_icon_ico OUT.ico");
        return ExitCode::from(2);
    };
    let written = menel_render::icons::app_icon_ico()
        .and_then(|ico| std::fs::write(&out, ico).map_err(|e| e.to_string()));
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("app_icon_ico: {e}");
            ExitCode::FAILURE
        }
    }
}
