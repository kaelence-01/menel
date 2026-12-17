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
//!
//! [editor]
//! command = "code --wait"    # program and args that open a file; default $EDITOR, else nano/edit
//!
//! [window]
//! title_bar = "integrated"   # integrated | native; default integrated on Windows/macOS (ADR-0020)
//! ```

use std::path::{Path, PathBuf};

pub const DEFAULT_FONT_SIZE: f32 = 14.0;
pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 32.0;

/// The settings the app uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub font_family: Option<String>,
    pub font_size: f32,
    pub shell: Option<String>,
    pub profiles: Vec<Profile>,
    pub warn_multiline_paste: bool,
    pub copy_on_select: bool,
    pub check_updates: bool,
    pub editor_command: Option<String>,
    pub title_bar: menel_window::TitleBar,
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
            editor_command: None,
            title_bar: menel_window::TitleBar::platform_default(),
        }
    }
}

/// A named way to open a session, listed in the command palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub shell: Option<String>,
    pub cwd: Option<String>,
}

/// Where the UI state is kept (the zoom and the known workspaces): `ui-state.toml` next to the
/// config file. A separate file, so the app never rewrites the user's `config.toml`.
pub fn zoom_path(os: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    Some(path(os, env)?.with_file_name("ui-state.toml"))
}

/// Where the project layouts are kept: `layouts.json` in the same folder as the UI state.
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

/// Writes the remembered zoom, or drops it for `None` (back to the config's size). The known
/// workspaces are kept.
pub fn save_zoom(os: &str, zoom: Option<f32>) -> std::io::Result<()> {
    match zoom_path(os, &|k| std::env::var(k).ok()) {
        Some(path) => save_zoom_at(&path, zoom),
        None => Ok(()),
    }
}

fn load_zoom_at(path: &Path) -> Option<f32> {
    parse_zoom(&std::fs::read_to_string(path).ok()?)
}

fn save_zoom_at(path: &Path, zoom: Option<f32>) -> std::io::Result<()> {
    update_state(path, |root| match zoom {
        // Through the shortest decimal form: an f32 widened to f64 would print as 14.100000381.
        Some(z) => {
            let value = z.to_string().parse().unwrap_or(f64::from(z));
            root.insert("zoom".into(), toml::Value::Float(value));
        }
        None => {
            root.remove("zoom");
        }
    })
}

/// The `last_version` of a `ui-state.toml`: the MENEL version that ran last. `None` when missing,
/// empty or not a string.
pub fn parse_last_version(text: &str) -> Option<String> {
    let root: toml::Table = text.parse().ok()?;
    let v = root.get("last_version")?.as_str()?.trim();
    (!v.is_empty()).then(|| v.to_owned())
}

/// The version that ran last, used to tell the first start of a new version.
pub fn load_last_version(os: &str) -> Option<String> {
    parse_last_version(&std::fs::read_to_string(state_path_for(os)?).ok()?)
}

/// Remembers `version` as the one that ran last. Zoom and known workspaces are kept.
pub fn save_last_version(os: &str, version: &str) -> std::io::Result<()> {
    match state_path_for(os) {
        Some(path) => save_last_version_at(&path, version),
        None => Ok(()),
    }
}

fn state_path_for(os: &str) -> Option<PathBuf> {
    zoom_path(os, &|k| std::env::var(k).ok())
}

fn save_last_version_at(path: &Path, version: &str) -> std::io::Result<()> {
    update_state(path, |root| {
        root.insert("last_version".into(), toml::Value::String(version.into()));
    })
}

/// The command that opens a file for editing: the configured one, else `$EDITOR` when not empty,
/// else a terminal editor that runs inside the pane: `edit` (Microsoft Edit) for a native shell on
/// Windows, `nano` otherwise. `os` is a `std::env::consts::OS` value.
///
/// The fallback is never a windowed program such as `notepad`: it would open its own window and
/// leave the pane empty.
pub fn editor_command_for(
    config: Option<&str>,
    env_editor: Option<&str>,
    wsl: bool,
    os: &str,
) -> String {
    let pick = |v: Option<&str>| {
        v.map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let fallback = if !wsl && os == "windows" {
        "edit"
    } else {
        "nano"
    };
    pick(config)
        .or_else(|| pick(env_editor))
        .unwrap_or_else(|| fallback.to_owned())
}

/// Most workspace files `ui-state.toml` remembers.
pub const MAX_KNOWN_WORKSPACES: usize = 20;

/// The `workspaces` list of a `ui-state.toml`: absolute paths of `menel.toml` files, most recent
/// first. Empty when the text is broken or the key is missing; entries that are not strings are
/// skipped.
pub fn parse_workspaces(text: &str) -> Vec<PathBuf> {
    let Ok(root) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    let Some(toml::Value::Array(items)) = root.get("workspaces") else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(toml::Value::as_str)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Whether two workspace paths name the same file: Windows paths ignore case and the kind of
/// slash.
fn same_workspace(os: &str, a: &Path, b: &Path) -> bool {
    if os == "windows" {
        let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
        norm(a) == norm(b)
    } else {
        a == b
    }
}

/// `list` with `path` moved to the front: no duplicates, at most [`MAX_KNOWN_WORKSPACES`].
fn with_workspace_first(os: &str, list: &[PathBuf], path: &Path) -> Vec<PathBuf> {
    let mut out = vec![path.to_path_buf()];
    for p in list {
        if !same_workspace(os, p, path) && !out.iter().any(|q| same_workspace(os, q, p)) {
            out.push(p.clone());
        }
    }
    out.truncate(MAX_KNOWN_WORKSPACES);
    out
}

/// `list` without `path`.
fn without_workspace(os: &str, list: &[PathBuf], path: &Path) -> Vec<PathBuf> {
    list.iter()
        .filter(|p| !same_workspace(os, p, path))
        .cloned()
        .collect()
}

fn set_workspaces(root: &mut toml::Table, list: &[PathBuf]) {
    if list.is_empty() {
        root.remove("workspaces");
    } else {
        let items = list
            .iter()
            .map(|p| toml::Value::String(p.to_string_lossy().into_owned()))
            .collect();
        root.insert("workspaces".into(), toml::Value::Array(items));
    }
}

fn state_path() -> Option<PathBuf> {
    zoom_path(std::env::consts::OS, &|k| std::env::var(k).ok())
}

/// The workspace files the UI opened or created, most recent first. Missing files are still
/// listed: the caller drops them when it opens one.
pub fn load_known_workspaces(os: &str) -> Vec<PathBuf> {
    let Some(path) = zoom_path(os, &|k| std::env::var(k).ok()) else {
        return Vec::new();
    };
    std::fs::read_to_string(path)
        .map(|t| parse_workspaces(&t))
        .unwrap_or_default()
}

/// Moves `path` to the front of the known workspaces (at most [`MAX_KNOWN_WORKSPACES`]).
pub fn remember_workspace(os: &str, path: &Path) -> std::io::Result<()> {
    match state_path() {
        Some(file) => remember_workspace_at(os, &file, path),
        None => Ok(()),
    }
}

/// Removes `path` from the known workspaces.
pub fn forget_workspace(os: &str, path: &Path) -> std::io::Result<()> {
    match state_path() {
        Some(file) => forget_workspace_at(os, &file, path),
        None => Ok(()),
    }
}

fn remember_workspace_at(os: &str, file: &Path, path: &Path) -> std::io::Result<()> {
    update_state(file, |root| {
        let now = std::fs::read_to_string(file)
            .map(|t| parse_workspaces(&t))
            .unwrap_or_default();
        set_workspaces(root, &with_workspace_first(os, &now, path));
    })
}

fn forget_workspace_at(os: &str, file: &Path, path: &Path) -> std::io::Result<()> {
    update_state(file, |root| {
        let now = std::fs::read_to_string(file)
            .map(|t| parse_workspaces(&t))
            .unwrap_or_default();
        set_workspaces(root, &without_workspace(os, &now, path));
    })
}

/// Applies `change` to the table of `ui-state.toml` and writes it back, so one key never drops
/// the others. A missing or broken file starts as an empty table; the file is removed when no key
/// is left. The write goes through a temp file and a rename, so a crash never leaves a
/// half-written file.
fn update_state(path: &Path, change: impl FnOnce(&mut toml::Table)) -> std::io::Result<()> {
    let mut root = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| t.parse::<toml::Table>().ok())
        .unwrap_or_default();
    change(&mut root);
    if root.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let body = toml::to_string(&root).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("toml.tmp");
    let text = format!(
        "# Written by MENEL: the last zoom (Ctrl+0 removes it), known workspaces and last version.\n{body}"
    );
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
        &[
            "font",
            "shell",
            "profile",
            "paste",
            "selection",
            "updates",
            "editor",
            "window",
        ],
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
    if let Some(editor) = sub_table(&root, "editor")? {
        warn_unknown(editor, &["command"], "editor", &mut warnings);
        config.editor_command = opt_string(editor, "command", "editor.command")?;
    }
    if let Some(window) = sub_table(&root, "window")? {
        warn_unknown(window, &["title_bar"], "window", &mut warnings);
        match window.get("title_bar") {
            None => {}
            Some(v) => match v.as_str().and_then(menel_window::TitleBar::parse) {
                Some(t) => config.title_bar = t,
                None => warnings.push(msg(
                    "window.title_bar must be \"integrated\" or \"native\", using the default",
                )),
            },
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

    fn temp_state(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("menel-state-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (dir.clone(), dir.join("ui-state.toml"))
    }

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    fn read_workspaces(file: &Path) -> Vec<PathBuf> {
        parse_workspaces(&std::fs::read_to_string(file).unwrap())
    }

    #[test]
    fn zoom_and_workspaces_keep_each_other() {
        let (dir, file) = temp_state("both");
        remember_workspace_at("linux", &file, Path::new("/a/menel.toml")).unwrap();
        save_zoom_at(&file, Some(18.5)).unwrap();
        assert_eq!(load_zoom_at(&file), Some(18.5));
        assert_eq!(read_workspaces(&file), paths(&["/a/menel.toml"]));

        remember_workspace_at("linux", &file, Path::new("/b/menel.toml")).unwrap();
        assert_eq!(load_zoom_at(&file), Some(18.5));

        save_zoom_at(&file, None).unwrap();
        assert_eq!(load_zoom_at(&file), None);
        assert_eq!(
            read_workspaces(&file),
            paths(&["/b/menel.toml", "/a/menel.toml"])
        );

        forget_workspace_at("linux", &file, Path::new("/a/menel.toml")).unwrap();
        forget_workspace_at("linux", &file, Path::new("/b/menel.toml")).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn remembering_moves_to_the_front_without_duplicates() {
        let list = paths(&["/a", "/b", "/c"]);
        let out = with_workspace_first("linux", &list, Path::new("/b"));
        assert_eq!(out, paths(&["/b", "/a", "/c"]));
        assert_eq!(
            without_workspace("linux", &out, Path::new("/a")),
            paths(&["/b", "/c"])
        );
    }

    #[test]
    fn known_workspaces_are_capped() {
        let mut list = Vec::new();
        for i in 0..30 {
            list = with_workspace_first("linux", &list, Path::new(&format!("/w{i}")));
        }
        assert_eq!(list.len(), MAX_KNOWN_WORKSPACES);
        assert_eq!(list[0], PathBuf::from("/w29"));
        assert_eq!(list[MAX_KNOWN_WORKSPACES - 1], PathBuf::from("/w10"));
    }

    #[test]
    fn windows_workspace_paths_compare_without_case_or_slash_kind() {
        let list = paths(&["C:\\Work\\App\\menel.toml"]);
        let out = with_workspace_first("windows", &list, Path::new("c:/work/app/MENEL.toml"));
        assert_eq!(out, paths(&["c:/work/app/MENEL.toml"]));
        let out = with_workspace_first("linux", &list, Path::new("c:/work/app/MENEL.toml"));
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn a_broken_state_file_gives_no_workspaces_and_is_replaced_on_save() {
        assert!(parse_workspaces("workspaces = [[[").is_empty());
        assert!(parse_workspaces("workspaces = 3\n").is_empty());
        assert!(parse_workspaces("").is_empty());
        assert_eq!(
            parse_workspaces("workspaces = [\"/a\", 4, \"\"]\n"),
            paths(&["/a"])
        );

        let (dir, file) = temp_state("broken");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, "zoom = [[[\n").unwrap();
        remember_workspace_at("linux", &file, Path::new("/a")).unwrap();
        assert_eq!(read_workspaces(&file), paths(&["/a"]));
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
    fn title_bar_defaults_to_the_platform_choice() {
        let want = menel_window::TitleBar::platform_default();
        assert_eq!(parse("").unwrap().0.title_bar, want);
        assert_eq!(parse("[window]\n").unwrap().0.title_bar, want);
    }

    #[test]
    fn title_bar_values_are_parsed() {
        use menel_window::TitleBar;
        let (c, w) = parse("[window]\ntitle_bar = \"native\"\n").unwrap();
        assert_eq!(c.title_bar, TitleBar::Native);
        assert!(w.is_empty());
        let (c, w) = parse("[window]\ntitle_bar = \"integrated\"\n").unwrap();
        assert_eq!(c.title_bar, TitleBar::Integrated);
        assert!(w.is_empty());
    }

    #[test]
    fn title_bar_bad_value_or_type_warns_and_keeps_default() {
        for text in ["Native", "1"] {
            let src = if text == "1" {
                "[window]\ntitle_bar = 1\n".to_owned()
            } else {
                format!("[window]\ntitle_bar = \"{text}\"\n")
            };
            let (c, w) = parse(&src).unwrap();
            assert_eq!(c.title_bar, menel_window::TitleBar::platform_default());
            assert_eq!(
                w,
                vec![
                    "config.toml: window.title_bar must be \"integrated\" or \"native\", using the default"
                ]
            );
        }
    }

    #[test]
    fn unknown_window_key_warns() {
        let (_, w) = parse("[window]\nborder = 1\n").unwrap();
        assert_eq!(w, vec!["config.toml: unknown key `window.border`"]);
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
    fn editor_command_is_parsed_and_trimmed() {
        assert_eq!(parse("").unwrap().0.editor_command, None);
        let (c, w) = parse("[editor]\ncommand = \" code --wait \"\n").unwrap();
        assert_eq!(c.editor_command.as_deref(), Some("code --wait"));
        assert!(w.is_empty());
        assert_eq!(
            parse("[editor]\ncommand = \"  \"\n")
                .unwrap()
                .0
                .editor_command,
            None
        );
        assert_eq!(
            err("[editor]\ncommand = 1\n"),
            "config.toml: editor.command must be a string"
        );
    }

    #[test]
    fn unknown_editor_key_warns() {
        let (_, w) = parse("[editor]\nargs = 1\n").unwrap();
        assert_eq!(w, vec!["config.toml: unknown key `editor.args`"]);
    }

    #[test]
    fn editor_command_for_picks_config_then_env_then_platform() {
        assert_eq!(
            editor_command_for(Some("code -w"), Some("vim"), true, "windows"),
            "code -w"
        );
        assert_eq!(
            editor_command_for(Some("  "), Some("vim"), true, "windows"),
            "vim"
        );
        assert_eq!(
            editor_command_for(None, Some("vim"), false, "windows"),
            "vim"
        );
        assert_eq!(editor_command_for(None, Some(""), true, "windows"), "nano");
        assert_eq!(editor_command_for(None, None, true, "windows"), "nano");
        assert_eq!(editor_command_for(None, None, false, "windows"), "edit");
        assert_eq!(editor_command_for(None, None, false, "linux"), "nano");
        assert_eq!(editor_command_for(None, None, false, "macos"), "nano");
    }

    #[test]
    fn last_version_round_trip_keeps_zoom_and_workspaces() {
        let (dir, file) = temp_state("version");
        assert_eq!(parse_last_version(""), None);
        assert_eq!(parse_last_version("last_version = 2\n"), None);
        assert_eq!(parse_last_version("last_version = \" \"\n"), None);

        save_zoom_at(&file, Some(18.5)).unwrap();
        remember_workspace_at("linux", &file, Path::new("/a/menel.toml")).unwrap();
        save_last_version_at(&file, "0.2.2").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(parse_last_version(&text).as_deref(), Some("0.2.2"));
        assert_eq!(load_zoom_at(&file), Some(18.5));
        assert_eq!(read_workspaces(&file), paths(&["/a/menel.toml"]));

        save_last_version_at(&file, "0.3.0").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(parse_last_version(&text).as_deref(), Some("0.3.0"));
        save_zoom_at(&file, None).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(parse_last_version(&text).as_deref(), Some("0.3.0"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn syntax_error_is_one_line() {
        let m = err("[font\nsize = = 1\n");
        assert!(m.starts_with("config.toml: "), "{m}");
        assert!(!m.contains('\n'), "{m}");
        assert!(warnings("").is_empty());
    }
}
