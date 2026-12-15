//! `menel-cli update`: a thin caller of `menel-update`.

use std::io::{BufRead, IsTerminal, Write};
use std::time::{Duration, Instant};

use menel_update::{CURRENT, Progress, Release};
use serde_json::{Value, json};

use crate::client::CliError;
use crate::commands::{Io, parse, put};

const REFRESH: Duration = Duration::from_millis(100);

pub(crate) fn cmd_update(host: &str, args: &[String], io: &mut Io) -> Result<(), CliError> {
    let p = parse("update", args, &["check", "yes", "json"], &[])?;
    p.exact("update", 0)?;
    let (check_only, json) = (p.flag("check"), p.flag("json"));
    if json && !check_only {
        return Err(CliError::usage("--json needs --check"));
    }
    let release = menel_update::check().map_err(|e| CliError::error(e.to_string()))?;
    if check_only {
        let text = if json {
            format!("{}\n", check_json(CURRENT, release.as_ref()))
        } else {
            check_text(CURRENT, release.as_ref())
        };
        return put(io.out, &text);
    }
    let Some(release) = release else {
        return put(io.out, &check_text(CURRENT, None));
    };
    put(io.out, &check_text_available(CURRENT, &release, false))?;
    let n = menel_update::running_sessions(host);
    put(
        io.out,
        &format!("{}\n", sessions_warning(release.restarts_host(), n)),
    )?;
    if !p.flag("yes") {
        if !std::io::stdin().is_terminal() {
            return Err(CliError::usage(
                "not a terminal: use --yes to install without asking",
            ));
        }
        put(
            io.out,
            &format!("Install MENEL {}? [y/N] ", release.version),
        )?;
        let mut answer = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut answer)
            .map_err(|e| CliError::error(e.to_string()))?;
        if !is_yes(&answer) {
            return put(io.out, "Cancelled.\n");
        }
    }
    let bin_dir = menel_update::bin_dir().map_err(|e| CliError::error(e.to_string()))?;
    let mut last: Option<Instant> = None;
    let mut drawing = false;
    let applied = menel_update::apply(&release, host, &bin_dir, &mut |step| {
        progress_line(io.err, step, &mut last, &mut drawing);
    })
    .map_err(|e| CliError::error(e.to_string()))?;
    if drawing {
        let _ = writeln!(io.err);
    }
    put(io.out, &format!("MENEL updated to {}.\n", applied.version))?;
    if applied.host_restarted {
        put(
            io.out,
            "The session host was stopped; it starts again with the next MENEL window or command.\n",
        )?;
    }
    if !applied.guest_distros.is_empty() {
        put(
            io.out,
            &format!(
                "WSL guest installed in: {}\n",
                applied.guest_distros.join(", ")
            ),
        )?;
    }
    if let Some(e) = &applied.guest_error {
        let _ = writeln!(io.err, "warning: the WSL guest was not updated: {e}");
    }
    put(io.out, "Restart the MENEL window to use the new version.\n")
}

fn progress_line(
    err: &mut dyn Write,
    step: Progress,
    last: &mut Option<Instant>,
    drawing: &mut bool,
) {
    let line = match step {
        Progress::Downloading { done, total } => {
            let now = Instant::now();
            if last.is_some_and(|t| now.duration_since(t) < REFRESH) && done < total {
                return;
            }
            *last = Some(now);
            *drawing = true;
            let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
            let _ = write!(err, "\rdownloading {:.1}/{:.1} MB", mb(done), mb(total));
            let _ = err.flush();
            return;
        }
        Progress::Verifying => "verifying",
        Progress::StoppingHost => "stopping the session host",
        Progress::Installing => "installing",
        Progress::InstallingGuest => "installing the WSL guest",
    };
    if *drawing {
        let _ = writeln!(err);
        *drawing = false;
    }
    let _ = writeln!(err, "{line}");
}

fn check_text_available(current: &str, release: &Release, hint: bool) -> String {
    let mut s = format!(
        "MENEL {} is available (installed: {current})\nrelease notes: {}\n",
        release.version, release.notes_url
    );
    if hint {
        s.push_str("run `menel-cli update` to install it\n");
    }
    s
}

fn check_text(current: &str, release: Option<&Release>) -> String {
    match release {
        None => format!("MENEL {current} is up to date\n"),
        Some(r) => check_text_available(current, r, true),
    }
}

fn check_json(current: &str, release: Option<&Release>) -> Value {
    match release {
        None => json!({"current": current, "latest": null, "restarts_host": null, "notes": null}),
        Some(r) => json!({
            "current": current,
            "latest": r.version.to_string(),
            "restarts_host": r.restarts_host(),
            "notes": r.notes_url,
        }),
    }
}

fn sessions_warning(restarts: bool, n: Option<usize>) -> String {
    if !restarts {
        return "Your sessions stay open; the session host moves to the new version the next time it starts.".into();
    }
    match n {
        Some(n) => {
            format!("This update restarts the session host: {n} running session(s) will end.")
        }
        None => "This update restarts the session host: running sessions will end.".into(),
    }
}

fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use menel_update::{Asset, Version};

    fn release(protocol: u16) -> Release {
        Release {
            version: Version::parse("0.2.0").expect("version"),
            tag: "v0.2.0".into(),
            protocol,
            asset: Asset {
                platform: "windows-x86_64".into(),
                name: "menel-v0.2.0-windows-x64.zip".into(),
                sha256: "00".into(),
                size: 1,
            },
            archive_url: "https://example.invalid/a.zip".into(),
            notes_url: "https://example.invalid/notes".into(),
            summary: vec![],
        }
    }

    #[test]
    fn check_text_up_to_date_and_available() {
        assert_eq!(check_text("0.1.0", None), "MENEL 0.1.0 is up to date\n");
        assert_eq!(
            check_text("0.1.0", Some(&release(menel_ipc::PROTOCOL_VERSION))),
            "MENEL 0.2.0 is available (installed: 0.1.0)\nrelease notes: https://example.invalid/notes\nrun `menel-cli update` to install it\n"
        );
    }

    #[test]
    fn check_json_shapes() {
        assert_eq!(
            check_json("0.1.0", None).to_string(),
            r#"{"current":"0.1.0","latest":null,"notes":null,"restarts_host":null}"#
        );
        let v = check_json("0.1.0", Some(&release(menel_ipc::PROTOCOL_VERSION + 1)));
        assert_eq!(v["latest"], "0.2.0");
        assert_eq!(v["restarts_host"], true);
        assert_eq!(v["notes"], "https://example.invalid/notes");
    }

    #[test]
    fn warnings() {
        assert!(sessions_warning(false, Some(3)).starts_with("Your sessions stay open;"));
        assert_eq!(
            sessions_warning(true, Some(2)),
            "This update restarts the session host: 2 running session(s) will end."
        );
        assert_eq!(
            sessions_warning(true, None),
            "This update restarts the session host: running sessions will end."
        );
    }

    #[test]
    fn answers() {
        assert!(is_yes("y\n"));
        assert!(is_yes(" YES \r\n"));
        assert!(!is_yes("\n"));
        assert!(!is_yes("no"));
    }

    #[test]
    fn json_needs_check() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut io = Io {
            out: &mut out,
            err: &mut err,
        };
        let e = cmd_update("default", &["--json".to_string()], &mut io).expect_err("usage");
        assert_eq!(e.code, 2);
        assert_eq!(e.msg, "--json needs --check");
    }
}
