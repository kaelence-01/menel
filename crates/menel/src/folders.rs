//! Folder paths of the folder picker (ADR-0025), with no I/O: which system a path belongs to
//! (Windows or one WSL distro), how to read, join and convert it, and how to reach it from
//! this process. `os` is `std::env::consts::OS`; only `Native` on `"windows"` uses Windows
//! paths, everything else is POSIX.

use menel_ipc::msg::SessionKind;

/// Where a folder lives. The distro `""` is the default one.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum System {
    Native,
    Wsl(String),
}

/// A folder as its own system writes it: `C:\src`, `D:\`, `/home/dev`, `/`. The empty `dir` of
/// `Native` on Windows is the list of drives.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub system: System,
    pub dir: String,
}

fn windows_style(system: &System, os: &str) -> bool {
    *system == System::Native && os == "windows"
}

impl System {
    pub fn of_shell(shell: &str, os: &str) -> System {
        match menel_workspace::resolve_shell(shell, os).0 {
            SessionKind::Wsl { distro } => System::Wsl(distro),
            SessionKind::Native => System::Native,
        }
    }

    pub fn label(&self, os: &str) -> String {
        match self {
            System::Native => match os {
                "windows" => "Windows",
                "macos" => "macOS",
                _ => "Linux",
            }
            .to_string(),
            System::Wsl(d) if d.is_empty() => "WSL".to_string(),
            System::Wsl(d) => format!("WSL {d}"),
        }
    }

    /// Distro names compare ignoring ASCII case, as Windows does.
    pub fn same(&self, other: &System) -> bool {
        match (self, other) {
            (System::Native, System::Native) => true,
            (System::Wsl(a), System::Wsl(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        }
    }
}

fn drive_letter(s: &str) -> Option<char> {
    let b = s.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        .then(|| b[0].to_ascii_uppercase() as char)
}

fn components(t: &str) -> Vec<&str> {
    t.split(['\\', '/']).filter(|c| !c.is_empty()).collect()
}

/// Splits a Windows path into its root (`C:\` or `\\server\share`) and the components below.
fn windows_parts(s: &str) -> (String, Vec<&str>) {
    if s.starts_with("\\\\") || s.starts_with("//") {
        let all = components(s);
        let take = all.len().min(2);
        let root = format!("\\\\{}", all[..take].join("\\"));
        return (root, all[take..].to_vec());
    }
    if let Some(d) = drive_letter(s) {
        return (format!("{d}:\\"), components(&s[2..]));
    }
    (String::new(), components(s))
}

fn fold<'a>(comps: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut out: Vec<&str> = Vec::new();
    for c in comps {
        match c {
            "." => {}
            ".." => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// A UNC share root has no folder above it but the list of drives.
fn is_windows_root(dir: &str) -> bool {
    let (root, comps) = windows_parts(dir);
    comps.is_empty() && !root.is_empty()
}

/// Resolves `.` and `..` and fixes separators and the drive letter, so equal folders compare
/// equal. `..` never goes above the root.
pub fn normalize(system: &System, dir: &str, os: &str) -> String {
    if windows_style(system, os) {
        if dir.is_empty() {
            return String::new();
        }
        let (root, comps) = windows_parts(dir);
        let rest = fold(comps).join("\\");
        return match (root.as_str(), rest.is_empty()) {
            ("", _) => rest,
            (r, true) => r.to_string(),
            (r, false) if r.starts_with("\\\\") => format!("{r}\\{rest}"),
            (r, false) => format!("{r}{rest}"),
        };
    }
    format!(
        "/{}",
        fold(dir.split('/').filter(|c| !c.is_empty())).join("/")
    )
}

fn mnt_drive(dir: &str) -> Option<(char, &str)> {
    let rest = dir.strip_prefix("/mnt/")?;
    let (letter, below) = rest.split_once('/').unwrap_or((rest, ""));
    let mut chars = letter.chars();
    let c = chars.next()?;
    (chars.next().is_none() && c.is_ascii_alphabetic()).then_some((c.to_ascii_uppercase(), below))
}

/// Reads `text` as an absolute path. `None` means it is not one and should be used as a filter.
pub fn parse(text: &str, system: &System, home: Option<&str>, os: &str) -> Option<Place> {
    let text = text.trim();
    let windows = os == "windows";
    if windows && (text.starts_with("\\\\") || text.starts_with("//")) {
        let comps: Vec<&str> = text.split(['\\', '/']).filter(|c| !c.is_empty()).collect();
        let server = comps.first()?;
        if server.eq_ignore_ascii_case("wsl$") || server.eq_ignore_ascii_case("wsl.localhost") {
            let distro = comps.get(1)?;
            let dir = format!("/{}", comps[2..].join("/"));
            return Some(Place {
                system: System::Wsl((*distro).to_string()),
                dir: normalize(&System::Wsl(String::new()), &dir, os),
            });
        }
        if comps.len() < 2 {
            return None;
        }
        return Some(Place {
            system: System::Native,
            dir: normalize(&System::Native, text, os),
        });
    }
    if let Some(letter) = drive_letter(text) {
        let b = text.as_bytes();
        if windows && (b.len() == 2 || matches!(b[2], b'\\' | b'/')) {
            let dir = format!("{letter}:\\{}", &text[2..]);
            return Some(Place {
                system: System::Native,
                dir: normalize(&System::Native, &dir, os),
            });
        }
        return None;
    }
    if text == "~" || text.starts_with("~/") || text.starts_with("~\\") {
        let home = home?;
        let rest = text[1..].trim_start_matches(['/', '\\']);
        let sep = if windows_style(system, os) { '\\' } else { '/' };
        let rest = if sep == '/' {
            rest.replace('\\', "/")
        } else {
            rest.to_string()
        };
        return Some(Place {
            system: system.clone(),
            dir: normalize(system, &format!("{home}{sep}{rest}"), os),
        });
    }
    if text.starts_with('/') {
        let system = match system {
            System::Wsl(d) => System::Wsl(d.clone()),
            System::Native if windows => System::Wsl(String::new()),
            System::Native => System::Native,
        };
        let dir = normalize(&system, text, os);
        return Some(Place { system, dir });
    }
    None
}

/// The folder `place` as another system sees it, or `None` when that system cannot reach it.
pub fn seen_from(place: &Place, system: &System, os: &str) -> Option<String> {
    if place.system.same(system) {
        return Some(place.dir.clone());
    }
    match (&place.system, system) {
        (System::Native, System::Wsl(_)) if os == "windows" => {
            if place.dir.is_empty() {
                return Some("/mnt".to_string());
            }
            let (root, comps) = windows_parts(&place.dir);
            let letter = drive_letter(&root)?.to_ascii_lowercase();
            let rest: String = comps.iter().map(|c| format!("/{c}")).collect();
            Some(format!("/mnt/{letter}{rest}"))
        }
        (System::Wsl(_), System::Native) if os == "windows" => {
            let (letter, below) = mnt_drive(&place.dir)?;
            Some(format!("{letter}:\\{}", below.replace('/', "\\")))
        }
        (System::Wsl(_), System::Wsl(_)) => mnt_drive(&place.dir).map(|_| place.dir.clone()),
        _ => None,
    }
}

/// The path this process opens with `std::fs` to read `place`.
pub fn reachable(place: &Place, os: &str) -> String {
    match &place.system {
        System::Wsl(distro) if os == "windows" => {
            if let Some((letter, below)) = mnt_drive(&place.dir) {
                return format!("{letter}:\\{}", below.replace('/', "\\"));
            }
            let below = place.dir.trim_start_matches('/').replace('/', "\\");
            format!("\\\\wsl.localhost\\{distro}\\{below}")
        }
        _ => place.dir.clone(),
    }
}

pub fn join(system: &System, dir: &str, name: &str, os: &str) -> String {
    if windows_style(system, os) {
        if dir.is_empty() {
            return normalize(system, name, os);
        }
        return normalize(system, &format!("{dir}\\{name}"), os);
    }
    normalize(system, &format!("{dir}/{name}"), os)
}

pub fn parent(system: &System, dir: &str, os: &str) -> Option<String> {
    if windows_style(system, os) {
        if dir.is_empty() {
            return None;
        }
        let dir = normalize(system, dir, os);
        if is_windows_root(&dir) {
            return Some(String::new());
        }
        return Some(normalize(system, &format!("{dir}\\.."), os));
    }
    let dir = normalize(system, dir, os);
    (dir != "/").then(|| normalize(system, &format!("{dir}/.."), os))
}

/// Label and folder of each ancestor from the root down to `dir`.
pub fn crumbs(system: &System, dir: &str, os: &str) -> Vec<(String, String)> {
    let windows = windows_style(system, os);
    let mut chain = vec![normalize(system, dir, os)];
    while let Some(p) = parent(system, chain.last().map_or("", String::as_str), os) {
        chain.push(p);
    }
    chain.reverse();
    chain
        .into_iter()
        .map(|d| {
            let label = if windows && d.is_empty() {
                "This PC".to_string()
            } else if windows && d.starts_with("\\\\") && is_windows_root(&d) {
                d.clone()
            } else {
                last(&d).to_string()
            };
            (label, d)
        })
        .collect()
}

/// The last component of `dir`: `C:\` is `C:` and `/` is `/`.
pub fn last(dir: &str) -> &str {
    if dir == "/" {
        return dir;
    }
    let trimmed = dir.trim_end_matches(if dir.starts_with('/') {
        &['/'][..]
    } else {
        &['\\', '/'][..]
    });
    let cut = if dir.starts_with('/') {
        trimmed.rfind('/')
    } else {
        trimmed.rfind(['\\', '/'])
    };
    match cut {
        Some(i) => &trimmed[i + 1..],
        None => trimmed,
    }
}

/// `dir` below `root` with `/` separators (`Some("")` when equal), by whole components.
pub fn relative(root: &str, dir: &str, windows: bool) -> Option<String> {
    let comps = |s: &str| -> Vec<String> {
        let parts: Vec<&str> = if windows {
            s.split(['\\', '/']).collect()
        } else {
            s.split('/').collect()
        };
        parts
            .into_iter()
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (r, d) = (comps(root), comps(dir));
    if d.len() < r.len() {
        return None;
    }
    let same = |a: &String, b: &String| {
        if windows {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    r.iter()
        .zip(&d)
        .all(|(a, b)| same(a, b))
        .then(|| d[r.len()..].join("/"))
}

/// Splits typed text into the part up to and including its last separator and the rest.
pub fn split_typed(text: &str) -> (&str, &str) {
    if text == "~" || (text.len() == 2 && drive_letter(text).is_some()) {
        return (text, "");
    }
    match text.rfind(['\\', '/']) {
        Some(i) => text.split_at(i + 1),
        None => ("", text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = "windows";
    const L: &str = "linux";

    fn wsl(d: &str) -> System {
        System::Wsl(d.to_string())
    }

    fn place(system: System, dir: &str) -> Place {
        Place {
            system,
            dir: dir.to_string(),
        }
    }

    #[test]
    fn shell_maps_to_system() {
        assert_eq!(System::of_shell("wsl", W), wsl(""));
        assert_eq!(System::of_shell("wsl:Debian", W), wsl("Debian"));
        assert_eq!(System::of_shell("pwsh", W), System::Native);
        assert_eq!(System::of_shell("cmd", W), System::Native);
        assert_eq!(System::of_shell("/bin/zsh", L), System::Native);
    }

    #[test]
    fn labels_and_sameness() {
        assert_eq!(System::Native.label(W), "Windows");
        assert_eq!(System::Native.label(L), "Linux");
        assert_eq!(System::Native.label("macos"), "macOS");
        assert_eq!(wsl("").label(W), "WSL");
        assert_eq!(wsl("Debian").label(W), "WSL Debian");
        assert!(wsl("Debian").same(&wsl("debian")));
        assert!(!wsl("Debian").same(&wsl("Ubuntu")));
        assert!(!wsl("").same(&System::Native));
        assert!(System::Native.same(&System::Native));
    }

    #[test]
    fn normalizes_windows_paths() {
        let n = |s: &str| normalize(&System::Native, s, W);
        assert_eq!(n("c:/src/"), "C:\\src");
        assert_eq!(n("C:\\src\\.\\a\\..\\b"), "C:\\src\\b");
        assert_eq!(n("D:"), "D:\\");
        assert_eq!(n("D:\\"), "D:\\");
        assert_eq!(n("C:\\..\\.."), "C:\\");
        assert_eq!(n(""), "");
        assert_eq!(n("//srv/share/x/"), "\\\\srv\\share\\x");
        assert_eq!(n("\\\\srv\\share"), "\\\\srv\\share");
        assert_eq!(n("\\\\srv\\share\\..\\.."), "\\\\srv\\share");
    }

    #[test]
    fn normalizes_posix_paths() {
        let n = |s: &str| normalize(&wsl("D"), s, W);
        assert_eq!(n("/home//dev/"), "/home/dev");
        assert_eq!(n("/a/./b/../c"), "/a/c");
        assert_eq!(n("/.."), "/");
        assert_eq!(n("/"), "/");
        assert_eq!(normalize(&System::Native, "/x/y/", L), "/x/y");
    }

    #[test]
    fn parses_wsl_unc_paths() {
        let d = System::Native;
        for t in [
            "\\\\wsl$\\Debian\\home\\dev",
            "\\\\wsl.localhost\\Debian\\home\\dev\\",
            "//WSL.LocalHost/Debian/home/dev",
            "\\\\WSL$/Debian/home/./dev",
        ] {
            assert_eq!(
                parse(t, &d, None, W),
                Some(place(wsl("Debian"), "/home/dev")),
                "{t}"
            );
        }
        assert_eq!(
            parse("\\\\wsl$\\Debian", &d, None, W),
            Some(place(wsl("Debian"), "/"))
        );
        assert_eq!(parse("\\\\wsl$", &d, None, W), None);
        assert_eq!(parse("\\\\wsl.localhost\\Debian\\x", &d, None, L), None);
    }

    #[test]
    fn parses_drive_and_unc_paths() {
        let d = System::Native;
        let nat = |p: &str| Some(place(System::Native, p));
        assert_eq!(parse("C:", &d, None, W), nat("C:\\"));
        assert_eq!(parse("c:\\src\\", &d, None, W), nat("C:\\src"));
        assert_eq!(parse(" C:/src/a ", &d, None, W), nat("C:\\src\\a"));
        assert_eq!(
            parse("\\\\srv\\share\\x", &d, None, W),
            nat("\\\\srv\\share\\x")
        );
        assert_eq!(parse("\\\\srv", &d, None, W), None);
        assert_eq!(parse("C:src", &d, None, W), None);
        assert_eq!(parse("C:\\src", &d, None, L), None);
        assert_eq!(parse("src", &d, None, W), None);
        assert_eq!(parse("", &d, None, W), None);
        assert_eq!(parse("\\x", &d, None, W), None);
    }

    #[test]
    fn parses_home_paths() {
        let win = System::Native;
        assert_eq!(
            parse("~", &win, Some("C:\\Users\\dev"), W),
            Some(place(System::Native, "C:\\Users\\dev"))
        );
        assert_eq!(
            parse("~/src", &win, Some("C:\\Users\\dev"), W),
            Some(place(System::Native, "C:\\Users\\dev\\src"))
        );
        assert_eq!(
            parse("~\\src\\a", &wsl("D"), Some("/home/dev"), W),
            Some(place(wsl("D"), "/home/dev/src/a"))
        );
        assert_eq!(
            parse("~/", &System::Native, Some("/home/dev"), L),
            Some(place(System::Native, "/home/dev"))
        );
        assert_eq!(parse("~", &win, None, W), None);
        assert_eq!(parse("~root/x", &win, Some("C:\\"), W), None);
    }

    #[test]
    fn parses_rooted_paths_by_system() {
        assert_eq!(
            parse("/home/dev", &wsl("Debian"), None, W),
            Some(place(wsl("Debian"), "/home/dev"))
        );
        assert_eq!(
            parse("/home/dev", &System::Native, None, W),
            Some(place(wsl(""), "/home/dev"))
        );
        assert_eq!(
            parse("/home/dev/..", &System::Native, None, L),
            Some(place(System::Native, "/home"))
        );
    }

    #[test]
    fn converts_between_systems() {
        let c = place(System::Native, "C:\\a\\b");
        assert_eq!(seen_from(&c, &wsl("D"), W), Some("/mnt/c/a/b".to_string()));
        assert_eq!(
            seen_from(&c, &System::Native, W),
            Some("C:\\a\\b".to_string())
        );
        assert_eq!(
            seen_from(&place(System::Native, "D:\\"), &wsl(""), W),
            Some("/mnt/d".to_string())
        );
        assert_eq!(
            seen_from(&place(System::Native, ""), &wsl(""), W),
            Some("/mnt".to_string())
        );
        assert_eq!(
            seen_from(&place(System::Native, "\\\\s\\sh\\x"), &wsl(""), W),
            None
        );
        let w = place(wsl("D"), "/mnt/c/a");
        assert_eq!(seen_from(&w, &System::Native, W), Some("C:\\a".to_string()));
        assert_eq!(
            seen_from(&place(wsl("D"), "/mnt/c"), &System::Native, W),
            Some("C:\\".to_string())
        );
        assert_eq!(
            seen_from(&place(wsl("D"), "/home"), &System::Native, W),
            None
        );
        assert_eq!(
            seen_from(&place(wsl("D"), "/mnt"), &System::Native, W),
            None
        );
        assert_eq!(seen_from(&w, &wsl("E"), W), Some("/mnt/c/a".to_string()));
        assert_eq!(seen_from(&place(wsl("D"), "/home"), &wsl("E"), W), None);
        assert_eq!(
            seen_from(&place(wsl("D"), "/home"), &wsl("d"), W),
            Some("/home".to_string())
        );
        assert_eq!(seen_from(&place(System::Native, "/x"), &wsl(""), L), None);
    }

    #[test]
    fn reaches_folders_with_std_fs() {
        let r = |s, d: &str| reachable(&place(s, d), W);
        assert_eq!(r(System::Native, "C:\\src"), "C:\\src");
        assert_eq!(
            r(wsl("Debian"), "/home/dev"),
            "\\\\wsl.localhost\\Debian\\home\\dev"
        );
        assert_eq!(r(wsl("Debian"), "/"), "\\\\wsl.localhost\\Debian\\");
        assert_eq!(r(wsl("Debian"), "/mnt/c/a/b"), "C:\\a\\b");
        assert_eq!(r(wsl("Debian"), "/mnt/c"), "C:\\");
        assert_eq!(r(wsl("Debian"), "/mnt"), "\\\\wsl.localhost\\Debian\\mnt");
        assert_eq!(
            r(wsl("Debian"), "/mnt/cc"),
            "\\\\wsl.localhost\\Debian\\mnt\\cc"
        );
        assert_eq!(reachable(&place(wsl("D"), "/x"), L), "/x");
    }

    #[test]
    fn joins_names() {
        let n = &System::Native;
        assert_eq!(join(n, "C:\\", "src", W), "C:\\src");
        assert_eq!(join(n, "C:\\src", "a b", W), "C:\\src\\a b");
        assert_eq!(join(n, "", "C:", W), "C:\\");
        assert_eq!(join(n, "", "C:\\", W), "C:\\");
        assert_eq!(join(n, "\\\\s\\sh", "x", W), "\\\\s\\sh\\x");
        assert_eq!(join(&wsl(""), "/", "home", W), "/home");
        assert_eq!(join(&wsl(""), "/home", "dev", W), "/home/dev");
        assert_eq!(join(n, "/tmp", "a\\b", L), "/tmp/a\\b");
    }

    #[test]
    fn finds_parents() {
        let n = &System::Native;
        assert_eq!(parent(n, "C:\\src\\a", W), Some("C:\\src".to_string()));
        assert_eq!(parent(n, "C:\\src", W), Some("C:\\".to_string()));
        assert_eq!(parent(n, "C:\\", W), Some(String::new()));
        assert_eq!(parent(n, "", W), None);
        assert_eq!(parent(n, "\\\\s\\sh", W), Some(String::new()));
        assert_eq!(parent(n, "\\\\s\\sh\\x", W), Some("\\\\s\\sh".to_string()));
        assert_eq!(parent(&wsl(""), "/home/dev", W), Some("/home".to_string()));
        assert_eq!(parent(&wsl(""), "/home", W), Some("/".to_string()));
        assert_eq!(parent(&wsl(""), "/", W), None);
        assert_eq!(parent(n, "/", L), None);
    }

    #[test]
    fn builds_crumbs() {
        let c = |s: &[(&str, &str)]| -> Vec<(String, String)> {
            s.iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect()
        };
        assert_eq!(
            crumbs(&System::Native, "C:\\src", W),
            c(&[("This PC", ""), ("C:", "C:\\"), ("src", "C:\\src")])
        );
        assert_eq!(crumbs(&System::Native, "", W), c(&[("This PC", "")]));
        assert_eq!(
            crumbs(&System::Native, "\\\\s\\sh\\x", W),
            c(&[
                ("This PC", ""),
                ("\\\\s\\sh", "\\\\s\\sh"),
                ("x", "\\\\s\\sh\\x")
            ])
        );
        assert_eq!(
            crumbs(&wsl(""), "/home", W),
            c(&[("/", "/"), ("home", "/home")])
        );
        assert_eq!(crumbs(&System::Native, "/", L), c(&[("/", "/")]));
    }

    #[test]
    fn takes_the_last_component() {
        assert_eq!(last("C:\\src\\a"), "a");
        assert_eq!(last("C:\\"), "C:");
        assert_eq!(last("/"), "/");
        assert_eq!(last("/home/dev"), "dev");
        assert_eq!(last("/a\\b"), "a\\b");
        assert_eq!(last("C:\\src\\"), "src");
        assert_eq!(last(""), "");
    }

    #[test]
    fn computes_relative_paths() {
        assert_eq!(relative("/a/b", "/a/b/c/d", false), Some("c/d".to_string()));
        assert_eq!(relative("/a/b", "/a/b", false), Some(String::new()));
        assert_eq!(relative("/a/b", "/a/bc", false), None);
        assert_eq!(relative("/a/b", "/a", false), None);
        assert_eq!(relative("/a/b", "/A/b/c", false), None);
        assert_eq!(relative("/", "/x", false), Some("x".to_string()));
        assert_eq!(
            relative("C:\\Src", "c:\\src\\a\\b", true),
            Some("a/b".to_string())
        );
        assert_eq!(relative("C:\\", "C:\\x", true), Some("x".to_string()));
        assert_eq!(relative("C:\\src", "C:\\srcs", true), None);
    }

    #[test]
    fn splits_typed_text() {
        assert_eq!(split_typed("C:\\src\\ab"), ("C:\\src\\", "ab"));
        assert_eq!(split_typed("/home/d"), ("/home/", "d"));
        assert_eq!(split_typed("/"), ("/", ""));
        assert_eq!(split_typed("C:"), ("C:", ""));
        assert_eq!(split_typed("~"), ("~", ""));
        assert_eq!(split_typed("~/x"), ("~/", "x"));
        assert_eq!(split_typed("src"), ("", "src"));
        assert_eq!(split_typed(""), ("", ""));
    }
}
