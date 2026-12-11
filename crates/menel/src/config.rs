//! User settings: `config.toml` (font, default shell, session profiles).
//!
//! Location: `MENEL_CONFIG` when set; on Windows `%APPDATA%\menel\config.toml`; elsewhere
//! `$XDG_CONFIG_HOME/menel/config.toml`, else `~/.config/menel/config.toml`. A missing file
//! means defaults. A broken file also means defaults, plus a message for the banner, so a typo
//! never keeps the app from opening.
//!
//! ```toml
//! [font]
//! family = "Cascadia Mono"   # any installed monospace font
//! size = 15                  # logical px
//!
//! [shell]
//! default = "wsl"            # wsl | wsl:<Distro> | pwsh | powershell | cmd | any program
//!
//! [[profile]]
//! name = "menel"
//! shell = "wsl"
//! cwd = "~/kaelence/menel"
//!
//! [paste]
//! warn_multiline = true      # ask before pasting several lines without bracketed paste
//!
//! [selection]
//! copy_on_select = true      # copy a mouse selection as soon as it is made
//!
//! [updates]
//! check = true               # look for new MENEL releases (ADR-0010)
//! ```

use std::path::{Path, PathBuf};

/// Terminal font size used when the config does not set one, in logical px.
pub const DEFAULT_FONT_SIZE: f32 = 14.0;
/// Smallest terminal font size, for the config and for zoom.
pub const MIN_FONT_SIZE: f32 = 8.0;
/// Largest terminal font size, for the config and for zoom.
pub const MAX_FONT_SIZE: f32 = 32.0;

/// The settings the app uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// `None`: the built-in preference list (JetBrains Mono, Cascadia Mono, Consolas, ...).
    pub font_family: Option<String>,
    /// Logical px, always within `MIN_FONT_SIZE ..= MAX_FONT_SIZE`.
    pub font_size: f32,
    /// A `shell` value as in `menel.toml`. `None`: the platform default.
    pub shell: Option<String>,
    /// In file order, names unique.
    pub profiles: Vec<Profile>,
    /// `[paste] warn_multiline`: ask before pasting several lines into a program without
    /// bracketed paste, where each line break runs a command.
    pub warn_multiline_paste: bool,
    /// `[selection] copy_on_select`: copy a mouse selection to the clipboard when it ends.
    pub copy_on_select: bool,
    /// `[updates] check`: look for new releases in the background. The manual check from the
    /// palette works either way.
    pub check_updates: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            font_family: None,
            font_size: DEFAULT_FONT_SIZE,
            shell: None,
            profiles: Vec::new(),
            warn_multiline_paste: true,
            copy_on_select: true,
            check_updates: true,
        }
    }
}

/// A named way to open a session, listed in the command palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Never empty.
    pub name: String,
    /// `None`: the default shell.
    pub shell: Option<String>,
    /// As typed in the file; the app resolves it (`~`, Windows paths for WSL).
    pub cwd: Option<String>,
}

/// Where the remembered zoom is kept: `ui-state.toml` next to the config file. A separate file,
/// so the app never rewrites the user's `config.toml`.
pub fn zoom_path(os: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    Some(path(os, env)?.with_file_name("ui-state.toml"))
}

/// Where the project layouts are kept: `layouts.json` in the same folder as the zoom.
pub fn layouts_path(os: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    Some(zoom_path(os, env)?.with_file_name("layouts.json"))
}

/// The `zoom` value of a `ui-state.toml`, clamped to the font size range; `None` when missing or
/// invalid.
pub fn parse_zoom(text: &str) -> Option<f32> {
    let root: toml::Table = text.parse().ok()?;
    let value = match root.get("zoom")? {
        toml::Value::Integer(i) => *i as f64,
        toml::Value::Float(f) => *f,
        _ => return None,
    };
    value
        .is_finite()
        .then(|| value.clamp(f64::from(MIN_FONT_SIZE), f64::from(MAX_FONT_SIZE)) as f32)
}

/// Reads the remembered zoom; `None` when there is none or it cannot be read.
pub fn load_zoom(os: &str) -> Option<f32> {
    load_zoom_at(&zoom_path(os, &|k| std::env::var(k).ok())?)
}

/// Writes the remembered zoom, or removes the file for `None` (back to the config's size).
pub fn save_zoom(os: &str, zoom: Option<f32>) -> std::io::Result<()> {
    match zoom_path(os, &|k| std::env::var(k).ok()) {
        Some(path) => save_zoom_at(&path, zoom),
        None => Ok(()),
    }
}

fn load_zoom_at(path: &Path) -> Option<f32> {
    parse_zoom(&std::fs::read_to_string(path).ok()?)
}

/// Writes through a temp file and a rename, so a crash never leaves a half-written file.
fn save_zoom_at(path: &Path, zoom: Option<f32>) -> std::io::Result<()> {
    let Some(zoom) = zoom else {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    let text = format!("# Written by MENEL: the last zoom. Ctrl+0 removes it.\nzoom = {zoom}\n");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Where the config file is for `os` (`std::env::consts::OS`), reading variables through `env`.
/// `None` when no variable gives a location.
pub fn path(os: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let var = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(p) = var("MENEL_CONFIG") {
        return Some(PathBuf::from(p));
    }
    let base = if os == "windows" {
        PathBuf::from(var("APPDATA")?)
    } else if let Some(xdg) = var("XDG_CONFIG_HOME") {
        PathBuf::from(xdg)
    } else {
        PathBuf::from(var("HOME")?).join(".config")
    };
    Some(base.join("menel").join("config.toml"))
}

fn msg(text: impl std::fmt::Display) -> String {
    format!("config.toml: {text}")
}

fn warn_unknown(table: &toml::Table, known: &[&str], prefix: &str, warnings: &mut Vec<String>) {
    for key in table.keys().filter(|k| !known.contains(&k.as_str())) {
        let name = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        warnings.push(msg(format!("unknown key `{name}`")));
    }
}

fn opt_string(table: &toml::Table, key: &str, label: &str) -> Result<Option<String>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(toml::Value::String(s)) => {
            let s = s.trim();
            Ok((!s.is_empty()).then(|| s.to_owned()))
        }
        Some(_) => Err(msg(format!("{label} must be a string"))),
    }
}

fn sub_table<'a>(table: &'a toml::Table, key: &str) -> Result<Option<&'a toml::Table>, String> {
    match table.get(key) {
        None => Ok(None),
        Some(toml::Value::Table(t)) => Ok(Some(t)),
        Some(_) => Err(msg(format!("{key} must be a table"))),
    }
}

fn font_size(font: &toml::Table, warnings: &mut Vec<String>) -> Result<Option<f32>, String> {
    let (value, shown) = match font.get("size") {
        None => return Ok(None),
        Some(toml::Value::Integer(i)) => (*i as f64, i.to_string()),
        Some(toml::Value::Float(f)) if !f.is_nan() => (*f, f.to_string()),
        Some(_) => return Err(msg("font.size must be a number")),
    };
    let (min, max) = (f64::from(MIN_FONT_SIZE), f64::from(MAX_FONT_SIZE));
    let size = value.clamp(min, max) as f32;
    if !(min..=max).contains(&value) {
        warnings.push(msg(format!(
            "font.size {shown} is out of range, using {size}"
        )));
    }
    Ok(Some(size))
}

fn profiles(root: &toml::Table, warnings: &mut Vec<String>) -> Result<Vec<Profile>, String> {
    let entries = match root.get("profile") {
        None => return Ok(Vec::new()),
        Some(toml::Value::Array(a)) => a,
        Some(_) => return Err(msg("profile must be an array of tables")),
    };
    let mut out: Vec<Profile> = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let toml::Value::Table(t) = entry else {
            return Err(msg("profile must be an array of tables"));
        };
        warn_unknown(t, &["name", "shell", "cwd"], "profile", warnings);
        let Some(name) = opt_string(t, "name", "profile.name")? else {
            return Err(msg(format!("profile {} has no name", i + 1)));
        };
        if out.iter().any(|p| p.name == name) {
            warnings.push(msg(format!("duplicate profile `{name}` ignored")));
            continue;
        }
        out.push(Profile {
            name,
            shell: opt_string(t, "shell", "profile.shell")?,
            cwd: opt_string(t, "cwd", "profile.cwd")?,
        });
    }
    Ok(out)
}

/// Parses the file text. `Err` is a message for the banner. `Ok` carries warnings that do not
/// stop the file from being used (unknown keys, a size out of range, a duplicate profile).
pub fn parse(text: &str) -> Result<(Config, Vec<String>), String> {
    let root: toml::Table = text.parse().map_err(|e: toml::de::Error| {
        let line = e.message().lines().next().unwrap_or("invalid TOML");
        match e.span() {
            Some(span) => {
                let n = text[..span.start.min(text.len())].matches('\n').count() + 1;
                msg(format!("{line} (line {n})"))
            }
            None => msg(line),
        }
    })?;
    let mut warnings = Vec::new();
    let mut config = Config::default();
    warn_unknown(
        &root,
        &["font", "shell", "profile", "paste", "selection", "updates"],
        "",
        &mut warnings,
    );

    if let Some(font) = sub_table(&root, "font")? {
        warn_unknown(font, &["family", "size"], "font", &mut warnings);
        config.font_family = opt_string(font, "family", "font.family")?;
        if let Some(size) = font_size(font, &mut warnings)? {
            config.font_size = size;
        }
    }
    if let Some(shell) = sub_table(&root, "shell")? {
        warn_unknown(shell, &["default"], "shell", &mut warnings);
        config.shell = opt_string(shell, "default", "shell.default")?;
    }
    config.profiles = profiles(&root, &mut warnings)?;
    if let Some(paste) = sub_table(&root, "paste")? {
        warn_unknown(paste, &["warn_multiline"], "paste", &mut warnings);
        match paste.get("warn_multiline") {
            None => {}
            Some(toml::Value::Boolean(b)) => config.warn_multiline_paste = *b,
            Some(_) => warnings.push(msg(
                "paste.warn_multiline must be true or false, using true",
            )),
        }
    }
    if let Some(selection) = sub_table(&root, "selection")? {
        warn_unknown(selection, &["copy_on_select"], "selection", &mut warnings);
        match selection.get("copy_on_select") {
            None => {}
            Some(toml::Value::Boolean(b)) => config.copy_on_select = *b,
            Some(_) => warnings.push(msg(
                "selection.copy_on_select must be true or false, using true",
            )),
        }
    }
    if let Some(updates) = sub_table(&root, "updates")? {
        warn_unknown(updates, &["check"], "updates", &mut warnings);
        match updates.get("check") {
            None => {}
            Some(toml::Value::Boolean(b)) => config.check_updates = *b,
            Some(_) => warnings.push(msg("updates.check must be true or false, using true")),
        }
    }
    Ok((config, warnings))
}

/// Reads the config for this machine. Returns the settings to use, the file path (when one could
/// be worked out, even if the file does not exist) and the messages for the banner.
pub fn load(os: &str) -> (Config, Option<PathBuf>, Vec<String>) {
    let Some(path) = path(os, &|k| std::env::var(k).ok()) else {
        return (Config::default(), None, Vec::new());
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (Config::default(), Some(path), Vec::new());
        }
        Err(e) => {
            let m = msg(format!("cannot read {}: {e}", path.display()));
            return (Config::default(), Some(path), vec![m]);
        }
    };
    match parse(&text) {
        Ok((config, warnings)) => (config, Some(path), warnings),
        Err(m) => (Config::default(), Some(path), vec![m]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    fn err(text: &str) -> String {
        parse(text).expect_err("expected an error")
    }

    fn warnings(text: &str) -> Vec<String> {
        parse(text).expect("parse").1
    }

    #[test]
    fn path_prefers_menel_config() {
        let env = env_of(&[("MENEL_CONFIG", "/x/c.toml"), ("APPDATA", "/a")]);
        assert_eq!(path("windows", &env), Some(PathBuf::from("/x/c.toml")));
        assert_eq!(path("linux", &env), Some(PathBuf::from("/x/c.toml")));
    }

    #[test]
    fn path_windows_uses_appdata() {
        let env = env_of(&[("APPDATA", "C:/Users/u/AppData/Roaming"), ("HOME", "/h")]);
        let want = PathBuf::from("C:/Users/u/AppData/Roaming")
            .join("menel")
            .join("config.toml");
        assert_eq!(path("windows", &env), Some(want));
        assert_eq!(path("windows", &env_of(&[("HOME", "/h")])), None);
    }

    #[test]
    fn path_unix_xdg_then_home() {
        let xdg = env_of(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/h")]);
        let want = PathBuf::from("/xdg").join("menel").join("config.toml");
        assert_eq!(path("linux", &xdg), Some(want));

        let home = env_of(&[("HOME", "/h")]);
        let want = PathBuf::from("/h")
            .join(".config")
            .join("menel")
            .join("config.toml");
        assert_eq!(path("macos", &home), Some(want));
        assert_eq!(path("linux", &env_of(&[])), None);
    }

    #[test]
    fn path_ignores_empty_variables() {
        let env = env_of(&[
            ("MENEL_CONFIG", ""),
            ("XDG_CONFIG_HOME", ""),
            ("HOME", "/h"),
        ]);
        let want = PathBuf::from("/h")
            .join(".config")
            .join("menel")
            .join("config.toml");
        assert_eq!(path("linux", &env), Some(want));
    }

    #[test]
    fn zoom_path_sits_next_to_the_config() {
        let win = env_of(&[("APPDATA", "C:/Users/u/AppData/Roaming")]);
        let want = PathBuf::from("C:/Users/u/AppData/Roaming")
            .join("menel")
            .join("ui-state.toml");
        assert_eq!(zoom_path("windows", &win), Some(want));

        let xdg = env_of(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/h")]);
        let want = PathBuf::from("/xdg").join("menel").join("ui-state.toml");
        assert_eq!(zoom_path("linux", &xdg), Some(want));

        let custom = env_of(&[("MENEL_CONFIG", "/x/my.toml")]);
        assert_eq!(
            zoom_path("linux", &custom),
            Some(PathBuf::from("/x/ui-state.toml"))
        );
        assert_eq!(zoom_path("linux", &env_of(&[])), None);
    }

    #[test]
    fn layouts_path_sits_next_to_the_zoom() {
        let xdg = env_of(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/h")]);
        let want = PathBuf::from("/xdg").join("menel").join("layouts.json");
        assert_eq!(layouts_path("linux", &xdg), Some(want));
        assert_eq!(layouts_path("linux", &env_of(&[])), None);
    }

    #[test]
    fn parse_zoom_reads_numbers_and_clamps() {
        assert_eq!(parse_zoom("zoom = 18.5\n"), Some(18.5));
        assert_eq!(parse_zoom("zoom = 20\n"), Some(20.0));
        assert_eq!(parse_zoom("zoom = 99\n"), Some(MAX_FONT_SIZE));
        assert_eq!(parse_zoom("zoom = 1.5\n"), Some(MIN_FONT_SIZE));
        assert_eq!(parse_zoom("other = 1\nzoom = 12\n"), Some(12.0));
    }

    #[test]
    fn parse_zoom_rejects_bad_input() {
        assert_eq!(parse_zoom(""), None);
        assert_eq!(parse_zoom("other = 12\n"), None);
        assert_eq!(parse_zoom("zoom = [[[\n"), None);
        assert_eq!(parse_zoom("zoom = \"big\"\n"), None);
        assert_eq!(parse_zoom("zoom = nan\n"), None);
        assert_eq!(parse_zoom("zoom = inf\n"), None);
    }

    #[test]
    fn zoom_round_trip_in_a_temp_folder() {
        let dir = std::env::temp_dir().join(format!("menel-zoom-test-{}", std::process::id()));
        let file = dir.join("nested").join("ui-state.toml");
        assert_eq!(load_zoom_at(&file), None);

        save_zoom_at(&file, Some(17.5)).unwrap();
        assert_eq!(load_zoom_at(&file), Some(17.5));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("# Written by MENEL"), "{text}");
        assert!(!file.with_extension("toml.tmp").exists());

        save_zoom_at(&file, Some(20.0)).unwrap();
        assert_eq!(load_zoom_at(&file), Some(20.0));

        save_zoom_at(&file, None).unwrap();
        assert_eq!(load_zoom_at(&file), None);
        assert!(!file.exists());
        save_zoom_at(&file, None).unwrap();

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn empty_text_is_default() {
        assert_eq!(parse(""), Ok((Config::default(), vec![])));
    }

    #[test]
    fn full_example() {
        let text = r#"
[font]
family = "Cascadia Mono"
size = 15

[shell]
default = "wsl"

[[profile]]
name = "menel"
shell = "wsl"
cwd = "~/kaelence/menel"
"#;
        let (config, warns) = parse(text).unwrap();
        assert!(warns.is_empty());
        assert_eq!(config.font_family.as_deref(), Some("Cascadia Mono"));
        assert_eq!(config.font_size, 15.0);
        assert_eq!(config.shell.as_deref(), Some("wsl"));
        assert_eq!(
            config.profiles,
            vec![Profile {
                name: "menel".into(),
                shell: Some("wsl".into()),
                cwd: Some("~/kaelence/menel".into()),
            }]
        );
    }

    #[test]
    fn strings_are_trimmed_and_empty_is_none() {
        let text = "[font]\nfamily = \"  \"\n[shell]\ndefault = \" pwsh \"\n\
                    [[profile]]\nname = \" a \"\nshell = \"\"\ncwd = \"  \"\n";
        let (config, _) = parse(text).unwrap();
        assert_eq!(config.font_family, None);
        assert_eq!(config.shell.as_deref(), Some("pwsh"));
        assert_eq!(
            config.profiles,
            vec![Profile {
                name: "a".into(),
                shell: None,
                cwd: None
            }]
        );
    }

    #[test]
    fn unknown_keys_warn_at_each_level() {
        let text = "extra = 1\n[font]\ncolour = 1\n[shell]\nargs = 1\n\
                    [[profile]]\nname = \"a\"\ncmd = 1\n";
        let (_, warns) = parse(text).unwrap();
        assert_eq!(
            warns,
            vec![
                "config.toml: unknown key `extra`",
                "config.toml: unknown key `font.colour`",
                "config.toml: unknown key `shell.args`",
                "config.toml: unknown key `profile.cmd`",
            ]
        );
    }

    #[test]
    fn size_is_clamped_with_a_warning() {
        let (c, w) = parse("[font]\nsize = 50\n").unwrap();
        assert_eq!(c.font_size, MAX_FONT_SIZE);
        assert_eq!(
            w,
            vec!["config.toml: font.size 50 is out of range, using 32"]
        );

        let (c, w) = parse("[font]\nsize = 2\n").unwrap();
        assert_eq!(c.font_size, MIN_FONT_SIZE);
        assert_eq!(w, vec!["config.toml: font.size 2 is out of range, using 8"]);
    }

    #[test]
    fn size_accepts_integer_and_float() {
        assert_eq!(parse("[font]\nsize = 12\n").unwrap().0.font_size, 12.0);
        let (c, w) = parse("[font]\nsize = 13.5\n").unwrap();
        assert_eq!(c.font_size, 13.5);
        assert!(w.is_empty());
        assert_eq!(parse("[font]\nsize = 8\n").unwrap().0.font_size, 8.0);
        assert_eq!(parse("[font]\nsize = 32.0\n").unwrap().0.font_size, 32.0);
    }

    #[test]
    fn duplicate_profile_keeps_the_first() {
        let text = "[[profile]]\nname = \"a\"\nshell = \"cmd\"\n\
                    [[profile]]\nname = \"a\"\nshell = \"pwsh\"\n";
        let (c, w) = parse(text).unwrap();
        assert_eq!(c.profiles.len(), 1);
        assert_eq!(c.profiles[0].shell.as_deref(), Some("cmd"));
        assert_eq!(w, vec!["config.toml: duplicate profile `a` ignored"]);
    }

    #[test]
    fn profile_without_name_is_an_error() {
        let text = "[[profile]]\nname = \"a\"\n[[profile]]\nshell = \"cmd\"\n";
        assert_eq!(err(text), "config.toml: profile 2 has no name");
        assert_eq!(
            err("[[profile]]\nname = \"  \"\n"),
            "config.toml: profile 1 has no name"
        );
    }

    #[test]
    fn wrong_types_are_errors() {
        assert_eq!(
            err("[font]\nfamily = 3\n"),
            "config.toml: font.family must be a string"
        );
        assert_eq!(
            err("[font]\nsize = \"big\"\n"),
            "config.toml: font.size must be a number"
        );
        assert_eq!(
            err("[shell]\ndefault = true\n"),
            "config.toml: shell.default must be a string"
        );
        assert_eq!(err("font = 1\n"), "config.toml: font must be a table");
        assert_eq!(err("shell = 1\n"), "config.toml: shell must be a table");
        assert_eq!(
            err("profile = 1\n"),
            "config.toml: profile must be an array of tables"
        );
        assert_eq!(
            err("profile = [1]\n"),
            "config.toml: profile must be an array of tables"
        );
        assert_eq!(
            err("[[profile]]\nname = \"a\"\nshell = 1\n"),
            "config.toml: profile.shell must be a string"
        );
        assert_eq!(
            err("[[profile]]\nname = \"a\"\ncwd = 1\n"),
            "config.toml: profile.cwd must be a string"
        );
    }

    #[test]
    fn warn_multiline_defaults_to_true() {
        assert!(parse("").unwrap().0.warn_multiline_paste);
        assert!(parse("[paste]\n").unwrap().0.warn_multiline_paste);
    }

    #[test]
    fn warn_multiline_false_is_parsed() {
        let (c, w) = parse("[paste]\nwarn_multiline = false\n").unwrap();
        assert!(!c.warn_multiline_paste);
        assert!(w.is_empty());
    }

    #[test]
    fn warn_multiline_wrong_type_warns_and_keeps_true() {
        let (c, w) = parse("[paste]\nwarn_multiline = \"no\"\n").unwrap();
        assert!(c.warn_multiline_paste);
        assert_eq!(
            w,
            vec!["config.toml: paste.warn_multiline must be true or false, using true"]
        );
    }

    #[test]
    fn unknown_paste_key_warns() {
        let (c, w) = parse("[paste]\nconfirm = true\n").unwrap();
        assert!(c.warn_multiline_paste);
        assert_eq!(w, vec!["config.toml: unknown key `paste.confirm`"]);
    }

    #[test]
    fn copy_on_select_defaults_to_true() {
        assert!(parse("").unwrap().0.copy_on_select);
        assert!(parse("[selection]\n").unwrap().0.copy_on_select);
    }

    #[test]
    fn copy_on_select_false_is_parsed() {
        let (c, w) = parse("[selection]\ncopy_on_select = false\n").unwrap();
        assert!(!c.copy_on_select);
        assert!(w.is_empty());
    }

    #[test]
    fn copy_on_select_wrong_type_warns_and_keeps_true() {
        let (c, w) = parse("[selection]\ncopy_on_select = 1\n").unwrap();
        assert!(c.copy_on_select);
        assert_eq!(
            w,
            vec!["config.toml: selection.copy_on_select must be true or false, using true"]
        );
    }

    #[test]
    fn unknown_selection_key_warns() {
        let (c, w) = parse("[selection]\nauto = true\n").unwrap();
        assert!(c.copy_on_select);
        assert_eq!(w, vec!["config.toml: unknown key `selection.auto`"]);
    }

    #[test]
    fn update_check_defaults_to_true() {
        assert!(parse("").unwrap().0.check_updates);
        assert!(parse("[updates]\n").unwrap().0.check_updates);
    }

    #[test]
    fn update_check_false_is_parsed() {
        let (c, w) = parse("[updates]\ncheck = false\n").unwrap();
        assert!(!c.check_updates);
        assert!(w.is_empty());
    }

    #[test]
    fn update_check_wrong_type_warns_and_keeps_true() {
        let (c, w) = parse("[updates]\ncheck = 0\n").unwrap();
        assert!(c.check_updates);
        assert_eq!(
            w,
            vec!["config.toml: updates.check must be true or false, using true"]
        );
    }

    #[test]
    fn unknown_updates_key_warns() {
        let (c, w) = parse("[updates]\nchannel = \"beta\"\n").unwrap();
        assert!(c.check_updates);
        assert_eq!(w, vec!["config.toml: unknown key `updates.channel`"]);
    }

    #[test]
    fn syntax_error_is_one_line() {
        let m = err("[font\nsize = = 1\n");
        assert!(m.starts_with("config.toml: "), "{m}");
        assert!(!m.contains('\n'), "{m}");
        assert!(warnings("").is_empty());
    }
}
