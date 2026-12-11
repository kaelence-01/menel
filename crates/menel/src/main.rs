//! MENEL application: the UI process.
//!
//! The UI is one more client of `menel-host` (ADR-0005): it keeps no sessions of its own, so
//! closing the window never kills them. Rendering goes through `menel-render` (ADR-0004).
//!
//! OS-specific code: NOT allowed (ADR-006); the platform is read at runtime from
//! `std::env::consts`.
#![forbid(unsafe_code)]
// No console window next to the GUI on Windows; ignored on other platforms. Because of it,
// `--help`, `--version`, argument errors and `--selftest` call `menel_proc::attach_parent_console`
// so their output reaches the terminal that launched the program.
#![windows_subsystem = "windows"]

mod app;
mod config;
mod editor;
mod editor_io;
mod gallery;
mod input;
mod keys;
mod layout;
mod layout_store;
mod links;
mod palette;
mod search;
mod selection;
mod selftest;
mod state;
mod switcher;
mod update;
mod view;
mod workspace;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
MENEL - The Developer Terminal

Usage: menel [--host NAME] [--workspace PATH] [--selftest] [--gallery DIR] [--help] [--version]

Options:
  --host NAME   Session host to connect to (started when not running). Default: default
  -w, --workspace PATH
                Start the sessions of a workspace (a directory or a menel.toml) that are
                not running yet, and show its name at the top of the sidebar
  --selftest    Render a test frame off-screen and exit (no window, no host)
  --gallery DIR Render the UI scenes off-screen as PNG files into DIR and exit
                (no window, no host)
  -h, --help    Show this help
  -V, --version Show the version
";

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    /// Open the window and connect to the host.
    Run {
        /// Host name.
        host: String,
        /// Workspace (directory or `menel.toml`) to start, if any.
        workspace: Option<PathBuf>,
    },
    /// Off-screen self-test.
    Selftest,
    /// Off-screen render of the UI scenes into a directory.
    Gallery(PathBuf),
    /// Print the help.
    Help,
    /// Print the version.
    Version,
}

/// Parses the arguments after the program name.
fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut host = "default".to_string();
    let mut workspace = None;
    let mut selftest = false;
    let mut gallery = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--help" | "-h" => return Ok(Command::Help),
            "--version" | "-V" => return Ok(Command::Version),
            "--selftest" => selftest = true,
            "--gallery" => {
                gallery = Some(
                    it.next()
                        .filter(|p| !p.is_empty())
                        .map(PathBuf::from)
                        .ok_or("--gallery needs a directory")?,
                );
            }
            "--host" => {
                host = it
                    .next()
                    .filter(|h| !h.is_empty())
                    .ok_or("--host needs a name")?;
            }
            "--workspace" | "-w" => {
                workspace = Some(
                    it.next()
                        .filter(|p| !p.is_empty())
                        .map(PathBuf::from)
                        .ok_or("--workspace needs a path")?,
                );
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(if selftest {
        Command::Selftest
    } else if let Some(dir) = gallery {
        Command::Gallery(dir)
    } else {
        Command::Run { host, workspace }
    })
}

fn main() -> ExitCode {
    match parse_args(std::env::args().skip(1)) {
        Ok(Command::Help) => {
            menel_proc::attach_parent_console();
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            menel_proc::attach_parent_console();
            println!("menel {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(Command::Selftest) => {
            menel_proc::attach_parent_console();
            selftest::run()
        }
        Ok(Command::Gallery(dir)) => {
            menel_proc::attach_parent_console();
            gallery::run(&dir)
        }
        Ok(Command::Run { host, workspace }) => app::run(host, workspace),
        Err(e) => {
            menel_proc::attach_parent_console();
            eprintln!("menel: {e}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(a: &[&str]) -> Result<Command, String> {
        parse_args(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults_and_flags() {
        assert_eq!(
            parse(&[]),
            Ok(Command::Run {
                host: "default".into(),
                workspace: None
            })
        );
        assert_eq!(
            parse(&["--host", "dev"]),
            Ok(Command::Run {
                host: "dev".into(),
                workspace: None
            })
        );
        assert_eq!(
            parse(&["-w", "proj", "--host", "dev"]),
            Ok(Command::Run {
                host: "dev".into(),
                workspace: Some("proj".into())
            })
        );
        assert_eq!(
            parse(&["--workspace", "a/menel.toml"]),
            Ok(Command::Run {
                host: "default".into(),
                workspace: Some("a/menel.toml".into())
            })
        );
        assert_eq!(parse(&["--selftest"]), Ok(Command::Selftest));
        assert_eq!(
            parse(&["--gallery", "out"]),
            Ok(Command::Gallery("out".into()))
        );
        assert_eq!(parse(&["--version"]), Ok(Command::Version));
        assert_eq!(parse(&["--host", "x", "--help"]), Ok(Command::Help));
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(parse(&["--host"]).is_err());
        assert!(parse(&["--workspace"]).is_err());
        assert!(parse(&["-w", ""]).is_err());
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--gallery"]).is_err());
        assert!(parse(&["--gallery", ""]).is_err());
    }
}
