//! MENEL session host.
//!
//! Usage: `menel-host serve [--name NAME] [--state-dir DIR] [--wsl-guest PATH_INSIDE_WSL |
//! --guest-direct PATH]`.
//!
//! OS-specific code: NOT allowed (ADR-0006); it goes through `menel-pty`/`menel-proc`/`menel-ipc`.
#![forbid(unsafe_code)]

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use menel_host::guest::{GuestBackend, GuestConfig, GuestLauncher};
use menel_host::{HostConfig, agent_templates_from_env, default_state_dir, run};

const HELP: &str = "menel-host: MENEL session host

USAGE:
    menel-host serve [--name NAME] [--state-dir DIR]
                     [--wsl-guest PATH_INSIDE_WSL | --guest-direct PATH]
    menel-host --help | --version

OPTIONS:
    --name NAME               transport name clients connect to (default: default)
    --state-dir DIR           where state.json lives (default: %LOCALAPPDATA%\\menel or
                              $XDG_STATE_HOME/menel)
    --wsl-guest PATH          path of menel-guest inside WSL, enables WSL sessions (runs
                              `wsl.exe -d <distro> -e PATH --stdio`)
    --guest-direct PATH       run menel-guest directly on this machine for WSL sessions
                              (testing on Linux); excludes --wsl-guest

ENVIRONMENT:
    MENEL_AGENT_TEMPLATES     JSON array of extra agent templates merged with the built-in
                              ones, e.g. [{\"kind\":\"aider\",\"match_any\":[{\"name\":\"aider\"}]}]
                              Matchers: {\"name\":..} {\"argv0\":..} {\"argv_contains\":..};
                              optional \"prompt_hints\":[..]. A kind that is also built-in
                              replaces the built-in template.

EXIT CODES: 0 ok, 2 usage error, 3 another host already serves this name, 1 other failure";

fn usage(msg: &str) -> ExitCode {
    eprintln!("menel-host: {msg}\n\n{HELP}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--help" | "-h" | "help") => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Some("--version" | "-V") => {
            println!("menel-host {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some("serve") => {}
        Some(other) => return usage(&format!("unknown command `{other}`")),
        None => return usage("missing command"),
    }

    let mut name = "default".to_string();
    let mut state_dir: Option<PathBuf> = None;
    let mut wsl_guest: Option<String> = None;
    let mut guest_direct: Option<String> = None;
    while let Some(a) = args.next() {
        let mut value = |flag: &str| args.next().ok_or_else(|| format!("{flag} needs a value"));
        let r = match a.as_str() {
            "--name" => value("--name").map(|v| name = v),
            "--state-dir" => value("--state-dir").map(|v| state_dir = Some(v.into())),
            "--wsl-guest" => value("--wsl-guest").map(|v| wsl_guest = Some(v)),
            "--guest-direct" => value("--guest-direct").map(|v| guest_direct = Some(v)),
            "--help" | "-h" => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            other => Err(format!("unknown option `{other}`")),
        };
        if let Err(m) = r {
            return usage(&m);
        }
    }
    let Some(state_dir) = state_dir.or_else(default_state_dir) else {
        return usage("cannot determine a state directory; pass --state-dir");
    };
    let launcher = match (wsl_guest, guest_direct) {
        (Some(_), Some(_)) => return usage("--wsl-guest and --guest-direct exclude each other"),
        (Some(guest_path), None) => Some(GuestLauncher::Wsl {
            wsl_exe: "wsl.exe".into(),
            guest_path,
        }),
        (None, Some(guest_path)) => Some(GuestLauncher::Direct { guest_path }),
        (None, None) => None,
    };
    let agent_templates = match agent_templates_from_env() {
        Ok(t) => t,
        Err(m) => return usage(&m),
    };

    let mut config = HostConfig::new(name.clone(), state_dir);
    config.guest = launcher.map(|launcher| {
        Box::new(GuestBackend::new(GuestConfig { launcher }))
            as Box<dyn menel_host::backend::Backend>
    });
    config.agent_templates = agent_templates;
    match run(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
            eprintln!("menel-host: another host is already serving `{name}` ({e})");
            ExitCode::from(3)
        }
        Err(e) => {
            eprintln!("menel-host: {e}");
            ExitCode::FAILURE
        }
    }
}
