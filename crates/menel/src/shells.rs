//! The shells offered for a new session on Windows: the WSL distros and the native shells.

use menel_ipc::msg::SessionKind;

/// The installed WSL distros and the one Windows uses when none is named.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Distros {
    pub names: Vec<String>,
    pub default: Option<String>,
}

impl Distros {
    /// The only distro is the default one even when `default` is not known.
    pub fn new(names: Vec<String>, default: Option<String>) -> Self {
        let default = default.or_else(|| match names.as_slice() {
            [only] => Some(only.clone()),
            _ => None,
        });
        Self { names, default }
    }

    /// The distros a session can be opened in, the default one first: Docker's internal ones are
    /// not for shells.
    pub fn for_sessions(mut self) -> Self {
        self.names.retain(|d| !d.starts_with("docker-desktop"));
        let default = self.default.as_deref();
        self.names.sort_by_key(|d| Some(d.as_str()) != default);
        self
    }

    pub fn is_default(&self, name: &str) -> bool {
        self.same("", name)
    }

    /// Whether two distros of a [`SessionKind::Wsl`] are the same one; the empty name is the
    /// default distro. `false` when that takes a default that is not known.
    pub fn same(&self, a: &str, b: &str) -> bool {
        a == b
            || matches!(
                (self.named(a), self.named(b)),
                (Some(a), Some(b)) if a.eq_ignore_ascii_case(b)
            )
    }

    fn named<'a>(&'a self, distro: &'a str) -> Option<&'a str> {
        match distro {
            "" => self.default.as_deref(),
            d => Some(d),
        }
    }

    /// Whether two `shell` values open the same shell.
    fn same_shell(&self, a: &str, b: &str) -> bool {
        a == b
            || matches!(
                (kind(a), kind(b)),
                (SessionKind::Wsl { distro: a }, SessionKind::Wsl { distro: b }) if self.same(&a, &b)
            )
    }
}

fn kind(shell: &str) -> SessionKind {
    menel_workspace::resolve_shell(shell, "windows").0
}

/// A row of the new session menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    /// The `shell` value it opens.
    pub shell: String,
}

/// The rows of the new session menu and the position of the default shell's. That row keeps
/// `default_shell` as written, so it opens exactly what the setting says. A default that is none
/// of the usual shells gets a row of its own, the first.
pub fn new_session_choices(
    distros: &Distros,
    pwsh: bool,
    default_shell: &str,
) -> (Vec<Choice>, usize) {
    let mut shells: Vec<String> = distros.names.iter().map(|d| format!("wsl:{d}")).collect();
    if shells.is_empty() {
        shells.push("wsl".into());
    }
    shells.push("powershell".into());
    if pwsh {
        shells.push("pwsh".into());
    }
    let found = shells
        .iter()
        .position(|s| distros.same_shell(s, default_shell));
    if found.is_none() {
        shells.insert(0, default_shell.to_owned());
    }
    let at = found.unwrap_or(0);
    let mut choices: Vec<Choice> = shells
        .into_iter()
        .map(|shell| Choice {
            label: label(&shell),
            shell,
        })
        .collect();
    choices[at].label.push_str(" (default)");
    choices[at].shell = default_shell.to_owned();
    (choices, at)
}

pub(crate) fn label(shell: &str) -> String {
    match shell {
        "wsl" => "WSL".into(),
        "powershell" => "PowerShell".into(),
        "pwsh" => "PowerShell 7".into(),
        "cmd" => "Command Prompt".into(),
        s => match s.strip_prefix("wsl:") {
            Some(distro) => format!("WSL {distro}"),
            None => s.to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn distros(names: &[&str], default: Option<&str>) -> Distros {
        let names = names.iter().map(|n| (*n).to_owned()).collect();
        Distros::new(names, default.map(str::to_owned)).for_sessions()
    }

    fn labels(choices: &[Choice]) -> Vec<&str> {
        choices.iter().map(|c| c.label.as_str()).collect()
    }

    #[test]
    fn session_distros_start_with_the_default_and_skip_docker() {
        let d = distros(&["Debian", "docker-desktop", "Ubuntu"], Some("Ubuntu"));
        assert_eq!(d.names, ["Ubuntu", "Debian"]);
    }

    #[test]
    fn the_empty_name_is_the_default_distro() {
        let d = distros(&["Ubuntu", "Debian"], Some("Ubuntu"));
        assert!(d.same("", "ubuntu") && d.is_default("Ubuntu"));
        assert!(!d.same("", "Debian"));
        let unknown = distros(&["Ubuntu", "Debian"], None);
        assert!(!unknown.same("", "Ubuntu") && unknown.same("", ""));
        assert!(distros(&["Ubuntu"], None).is_default("Ubuntu"));
    }

    #[test]
    fn the_menu_marks_the_default_shell_and_keeps_its_value() {
        let d = distros(&["Ubuntu", "Ubuntu-26.04"], Some("Ubuntu"));
        let (list, at) = new_session_choices(&d, true, "wsl");
        assert_eq!(
            labels(&list),
            [
                "WSL Ubuntu (default)",
                "WSL Ubuntu-26.04",
                "PowerShell",
                "PowerShell 7"
            ]
        );
        assert_eq!((at, list[0].shell.as_str()), (0, "wsl"));
        assert_eq!(list[1].shell, "wsl:Ubuntu-26.04");

        let (list, at) = new_session_choices(&d, false, "powershell");
        assert_eq!(at, 2);
        assert_eq!(
            labels(&list),
            ["WSL Ubuntu", "WSL Ubuntu-26.04", "PowerShell (default)"]
        );
    }

    #[test]
    fn a_default_out_of_the_list_gets_the_first_row() {
        let d = distros(&["Ubuntu"], None);
        let (list, at) = new_session_choices(&d, false, "cmd");
        assert_eq!(at, 0);
        assert_eq!(
            labels(&list),
            ["Command Prompt (default)", "WSL Ubuntu", "PowerShell"]
        );
    }

    #[test]
    fn without_a_distro_list_the_menu_offers_plain_wsl() {
        let (list, _) = new_session_choices(&Distros::default(), false, "powershell");
        assert_eq!(labels(&list), ["WSL", "PowerShell (default)"]);
    }
}
