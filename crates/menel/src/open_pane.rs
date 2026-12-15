//! "Open in pane ↗" (ADR-0017 §3): the program and arguments of the session that opens a file in
//! the user's editor.

use std::path::Path;

use menel_ipc::msg::SessionKind;

/// What the new session runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// `<editor> <file>` for a session of `kind`.
///
/// `editor` is split on whitespace into the program and its arguments; quoting inside it is not
/// supported, so a program path with spaces cannot be used. The pieces go to the host as separate
/// arguments and never through a shell, so a file name with spaces or quotes needs no quoting. In
/// a WSL session the path becomes the one the guest sees (`C:\x` is `/mnt/c/x`,
/// `\\wsl.localhost\D\x` is `/x`), as `menel_workspace::resolve_cwd` does for folders. `None`
/// when `editor` is blank.
pub fn edit_command(editor: &str, file: &Path, kind: &SessionKind) -> Option<EditCommand> {
    let mut parts = editor.split_whitespace().map(str::to_owned);
    let program = parts.next()?;
    let mut args: Vec<String> = parts.collect();
    let shown = file.to_string_lossy();
    let path = match kind {
        SessionKind::Wsl { .. } => {
            menel_workspace::resolve_cwd(Path::new("/"), Some(&shown), kind)?
        }
        SessionKind::Native => shown.into_owned(),
    };
    args.push(path);
    Some(EditCommand { program, args })
}

/// Whether `shell` (a `shell` value of a workspace or of `config.toml`) opens a WSL session.
pub fn is_wsl_shell(shell: &str) -> bool {
    shell == "wsl" || shell.starts_with("wsl:")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wsl() -> SessionKind {
        SessionKind::Wsl {
            distro: String::new(),
        }
    }

    #[test]
    fn a_native_session_gets_the_path_as_it_is() {
        let c = edit_command(
            "notepad",
            Path::new(r"C:\Users\a b\menel.toml"),
            &SessionKind::Native,
        )
        .unwrap();
        assert_eq!(c.program, "notepad");
        assert_eq!(c.args, [r"C:\Users\a b\menel.toml"]);
    }

    #[test]
    fn a_wsl_session_gets_the_guest_path() {
        let c = edit_command("nano", Path::new(r"C:\Users\x\echo.toml"), &wsl()).unwrap();
        assert_eq!(c.args, ["/mnt/c/Users/x/echo.toml"]);
        let c = edit_command(
            "nano",
            Path::new(r"\\wsl.localhost\Ubuntu\home\x\echo.toml"),
            &wsl(),
        )
        .unwrap();
        assert_eq!(c.args, ["/home/x/echo.toml"]);
        let c = edit_command("nano", Path::new("/home/x/echo.toml"), &wsl()).unwrap();
        assert_eq!(c.args, ["/home/x/echo.toml"]);
    }

    #[test]
    fn the_editor_command_is_split_on_whitespace() {
        let c = edit_command(
            "  code   --wait -n ",
            Path::new("/a/b.toml"),
            &SessionKind::Native,
        )
        .unwrap();
        assert_eq!(c.program, "code");
        assert_eq!(c.args, ["--wait", "-n", "/a/b.toml"]);
    }

    #[test]
    fn a_blank_editor_gives_nothing() {
        assert_eq!(
            edit_command("  ", Path::new("/a"), &SessionKind::Native),
            None
        );
    }

    #[test]
    fn wsl_shells_are_recognised() {
        assert!(is_wsl_shell("wsl"));
        assert!(is_wsl_shell("wsl:Ubuntu"));
        assert!(!is_wsl_shell("pwsh"));
        assert!(!is_wsl_shell("/bin/wslfoo"));
    }
}
