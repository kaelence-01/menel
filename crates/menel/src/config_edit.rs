//! Editing layer for `config.toml` (ADR-0017): a [`ConfigDoc`] keeps the file as a `toml_edit`
//! document, so saving the Settings › General form changes only the keys the user changed.
//! Comments, key order, `[[profile]]` and unknown tables survive. Validation is
//! [`config::parse`] on the text a save would write.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use toml_edit::{DocumentMut, Item, Table, Value};

use menel_window::TitleBar;

use crate::config::{self, Config, DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};

/// The settings the Settings › General form edits. Profiles are not part of it.
#[derive(Debug, Clone, PartialEq)]
pub struct General {
    pub font_family: Option<String>,
    /// `None`: the key is absent and the default size applies.
    pub font_size: Option<f32>,
    pub shell: Option<String>,
    pub warn_multiline: bool,
    pub copy_on_select: bool,
    pub check_updates: bool,
    pub editor_command: Option<String>,
    /// `None`: the key is absent and the platform default applies.
    pub title_bar: Option<TitleBar>,
}

/// Result of [`ConfigDoc::save`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    Written,
    /// The file changed on disk since it was opened or last saved; nothing was written.
    Conflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    hash: u64,
}

fn hash_of(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// `None` when the file does not exist or cannot be read.
fn stamp_of(path: &Path) -> Option<Stamp> {
    let bytes = std::fs::read(path).ok()?;
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    Some(Stamp {
        modified,
        len: bytes.len() as u64,
        hash: hash_of(&bytes),
    })
}

/// A `config.toml` opened for editing.
#[derive(Debug)]
pub struct ConfigDoc {
    doc: DocumentMut,
    path: PathBuf,
    /// `None` while the file does not exist.
    stamp: Option<Stamp>,
}

impl ConfigDoc {
    /// Reads and validates the file. A missing file gives an empty document and the defaults.
    pub fn open(path: &Path) -> Result<(ConfigDoc, General), String> {
        let (doc, stamp) = read_doc(path)?;
        let general = general_of(&doc)?;
        let me = ConfigDoc {
            doc,
            path: path.to_path_buf(),
            stamp,
        };
        Ok((me, general))
    }

    /// The file text that saving `general` would write. Fails when the font size is outside
    /// `MIN_FONT_SIZE..=MAX_FONT_SIZE` or when the text would not load cleanly.
    pub fn render(&self, general: &General) -> Result<String, String> {
        if let Some(size) = general.font_size
            && !(MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&size)
        {
            return Err(format!(
                "font size {size} is out of range ({MIN_FONT_SIZE} to {MAX_FONT_SIZE})"
            ));
        }
        let old_text = self.doc.to_string();
        let old_warnings = config::parse(&old_text)?.1;
        let current = general_of(&self.doc)?;

        let mut doc = self.doc.clone();
        apply(&mut doc, &current, general)?;
        let text = doc.to_string();
        let (_, warnings) = config::parse(&text)?;
        if let Some(new) = warnings.iter().find(|w| !old_warnings.contains(w)) {
            return Err(new.clone());
        }
        Ok(text)
    }

    /// Writes `general` through a temporary file and a rename, creating the folder when needed.
    /// Unless `overwrite`, returns [`Saved::Conflict`] without writing when the file differs from
    /// what was seen at open or last save (or it appeared or vanished).
    pub fn save(&mut self, general: &General, overwrite: bool) -> Result<Saved, String> {
        let text = self.render(general)?;
        if !overwrite && stamp_of(&self.path) != self.stamp {
            return Ok(Saved::Conflict);
        }
        let io = |e: std::io::Error| format!("cannot write {}: {e}", self.path.display());
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let name = self.path.file_name().map_or_else(
            || "config.toml".to_owned(),
            |n| n.to_string_lossy().into_owned(),
        );
        let tmp = self
            .path
            .with_file_name(format!(".{name}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, &text).map_err(io)?;
        if let Err(e) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(io(e));
        }
        self.doc = text
            .parse()
            .map_err(|e: toml_edit::TomlError| e.to_string())?;
        self.stamp = stamp_of(&self.path);
        Ok(Saved::Written)
    }

    /// Re-reads the file, replacing the document and the stamp.
    pub fn reload(&mut self) -> Result<General, String> {
        let (doc, stamp) = read_doc(&self.path)?;
        let general = general_of(&doc)?;
        self.doc = doc;
        self.stamp = stamp;
        Ok(general)
    }

    /// Whether the file differs from what was seen at open or last save. Looks at the modification
    /// time and size first and hashes the content only when one of them differs.
    pub fn changed_on_disk(&self) -> bool {
        let Ok(meta) = std::fs::metadata(&self.path) else {
            return self.stamp.is_some();
        };
        let Some(seen) = self.stamp else {
            return true;
        };
        if meta.modified().ok() == seen.modified && meta.len() == seen.len {
            return false;
        }
        stamp_of(&self.path).is_none_or(|now| now.hash != seen.hash)
    }
}

fn read_doc(path: &Path) -> Result<(DocumentMut, Option<Stamp>), String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok((DocumentMut::new(), None));
        }
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let stamp = stamp_of(path);
    config::parse(&text)?;
    let doc = text
        .parse::<DocumentMut>()
        .map_err(|e| format!("config.toml: {e}"))?;
    Ok((doc, stamp))
}

/// What the document holds today, as the form shows it.
fn general_of(doc: &DocumentMut) -> Result<General, String> {
    let text = doc.to_string();
    let Config {
        font_family,
        font_size,
        shell,
        warn_multiline_paste,
        copy_on_select,
        check_updates,
        editor_command,
        title_bar,
        ..
    } = config::parse(&text)?.0;
    let has_size = doc
        .get("font")
        .and_then(Item::as_table_like)
        .is_some_and(|t| t.contains_key("size"));
    let has_title_bar = doc
        .get("window")
        .and_then(Item::as_table_like)
        .is_some_and(|t| t.contains_key("title_bar"));
    Ok(General {
        font_family,
        font_size: has_size.then_some(font_size),
        shell,
        warn_multiline: warn_multiline_paste,
        copy_on_select,
        check_updates,
        editor_command,
        title_bar: has_title_bar.then_some(title_bar),
    })
}

fn clean(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

/// Changes only what differs between `current` (read from `doc`) and `new`.
fn apply(doc: &mut DocumentMut, current: &General, new: &General) -> Result<(), String> {
    let strings = [
        ("font", "family", &current.font_family, &new.font_family),
        ("shell", "default", &current.shell, &new.shell),
        (
            "editor",
            "command",
            &current.editor_command,
            &new.editor_command,
        ),
    ];
    for (table, key, old, new) in strings {
        if clean(old) != clean(new) {
            put(doc, table, key, clean(new).map(Value::from))?;
        }
    }
    if current.font_size != new.font_size {
        let value = new.font_size.map(size_value);
        // An absent key already means the default size.
        let skip = current.font_size.is_none() && new.font_size == Some(DEFAULT_FONT_SIZE);
        if !skip {
            put(doc, "font", "size", value)?;
        }
    }
    if current.title_bar != new.title_bar {
        // An absent key already means the platform default.
        let skip =
            current.title_bar.is_none() && new.title_bar == Some(TitleBar::platform_default());
        if !skip {
            put(
                doc,
                "window",
                "title_bar",
                new.title_bar.map(|t| Value::from(t.as_str())),
            )?;
        }
    }
    let bools = [
        (
            "paste",
            "warn_multiline",
            current.warn_multiline,
            new.warn_multiline,
        ),
        (
            "selection",
            "copy_on_select",
            current.copy_on_select,
            new.copy_on_select,
        ),
        ("updates", "check", current.check_updates, new.check_updates),
    ];
    for (table, key, old, new) in bools {
        if old != new {
            put(doc, table, key, Some(Value::from(new)))?;
        }
    }
    Ok(())
}

/// Whole sizes are written as integers (`size = 15`), others through the shortest decimal form
/// (an f32 widened to f64 would print as 14.100000381).
fn size_value(size: f32) -> Value {
    if size.fract() == 0.0 {
        Value::from(size as i64)
    } else {
        Value::from(size.to_string().parse().unwrap_or(f64::from(size)))
    }
}

/// Sets `table.key`, keeping the key's decor and the old value's trailing comment, or removes it
/// for `None`. A table left empty is removed unless it carries a comment.
fn put(doc: &mut DocumentMut, table: &str, key: &str, value: Option<Value>) -> Result<(), String> {
    let Some(mut value) = value else {
        remove(doc, table, key);
        return Ok(());
    };
    let first_table = doc.as_table().is_empty();
    let item = doc.entry(table).or_insert_with(|| {
        let mut t = Table::new();
        if !first_table {
            t.decor_mut().set_prefix("\n");
        }
        Item::Table(t)
    });
    let t = item
        .as_table_like_mut()
        .ok_or_else(|| format!("config.toml: {table} must be a table"))?;
    match t.get_mut(key) {
        Some(Item::Value(old)) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        Some(other) => *other = Item::Value(value),
        None => {
            t.insert(key, Item::Value(value));
        }
    }
    Ok(())
}

fn remove(doc: &mut DocumentMut, table: &str, key: &str) {
    let Some(item) = doc.get_mut(table) else {
        return;
    };
    let Some(t) = item.as_table_like_mut() else {
        return;
    };
    t.remove(key);
    let commented = match item {
        Item::Table(t) => t
            .decor()
            .prefix()
            .and_then(|p| p.as_str())
            .is_some_and(|p| p.contains('#')),
        _ => true,
    };
    let empty = item.as_table_like().is_some_and(|t| t.is_empty());
    if empty && !commented {
        doc.remove(table);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("menel-cfgedit-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Dir(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("nested").join("config.toml")
        }

        fn write(&self, text: &str) {
            std::fs::create_dir_all(self.0.join("nested")).unwrap();
            std::fs::write(self.file(), text).unwrap();
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn defaults() -> General {
        General {
            font_family: None,
            font_size: None,
            shell: None,
            warn_multiline: true,
            copy_on_select: true,
            check_updates: true,
            editor_command: None,
            title_bar: None,
        }
    }

    const SAMPLE: &str = "# my settings\n[font]\nfamily = \"Cascadia Mono\" # nice\nsize = 15\n\n\
                          [[profile]]\nname = \"menel\"\nshell = \"wsl\"\n\n[paste]\nwarn_multiline = true\n";

    #[test]
    fn missing_file_gives_defaults() {
        let dir = Dir::new("missing");
        let (doc, g) = ConfigDoc::open(&dir.file()).unwrap();
        assert_eq!(g, defaults());
        assert_eq!(doc.render(&g).unwrap(), "");
        assert!(!doc.changed_on_disk());
    }

    #[test]
    fn open_reads_the_values() {
        let dir = Dir::new("open");
        dir.write(SAMPLE);
        let (_, g) = ConfigDoc::open(&dir.file()).unwrap();
        assert_eq!(g.font_family.as_deref(), Some("Cascadia Mono"));
        assert_eq!(g.font_size, Some(15.0));
        assert!(g.warn_multiline);
    }

    #[test]
    fn unchanged_form_renders_the_same_bytes() {
        let dir = Dir::new("same");
        dir.write(SAMPLE);
        let (doc, g) = ConfigDoc::open(&dir.file()).unwrap();
        assert_eq!(doc.render(&g).unwrap(), SAMPLE);
    }

    #[test]
    fn a_change_touches_only_its_key() {
        let dir = Dir::new("change");
        dir.write(SAMPLE);
        let (doc, mut g) = ConfigDoc::open(&dir.file()).unwrap();
        g.font_family = Some("Consolas".into());
        let want = SAMPLE.replace("\"Cascadia Mono\"", "\"Consolas\"");
        assert_eq!(doc.render(&g).unwrap(), want);

        g.font_family = Some("Cascadia Mono".into());
        g.copy_on_select = false;
        g.editor_command = Some("code --wait".into());
        let text = doc.render(&g).unwrap();
        assert!(text.starts_with(SAMPLE), "{text}");
        assert!(
            text.contains("[selection]\ncopy_on_select = false\n"),
            "{text}"
        );
        assert!(
            text.contains("[editor]\ncommand = \"code --wait\"\n"),
            "{text}"
        );
        let (c, w) = config::parse(&text).unwrap();
        assert!(w.is_empty());
        assert!(!c.copy_on_select);
        assert_eq!(c.profiles.len(), 1);
    }

    #[test]
    fn setting_a_value_and_back_to_default_restores_the_file() {
        let dir = Dir::new("back");
        dir.write(SAMPLE);
        let (mut doc, g) = ConfigDoc::open(&dir.file()).unwrap();
        let mut changed = g.clone();
        changed.shell = Some("pwsh".into());
        changed.font_size = Some(13.5);
        assert_eq!(doc.save(&changed, false), Ok(Saved::Written));
        let text = std::fs::read_to_string(dir.file()).unwrap();
        assert!(text.contains("[shell]\ndefault = \"pwsh\"\n"), "{text}");
        assert!(text.contains("size = 13.5"), "{text}");

        assert_eq!(doc.save(&g, false), Ok(Saved::Written));
        assert_eq!(std::fs::read_to_string(dir.file()).unwrap(), SAMPLE);
    }

    #[test]
    fn default_values_stay_absent() {
        let dir = Dir::new("absent");
        let (doc, mut g) = ConfigDoc::open(&dir.file()).unwrap();
        g.font_size = Some(DEFAULT_FONT_SIZE);
        assert_eq!(doc.render(&g).unwrap(), "");
    }

    #[test]
    fn title_bar_is_written_alone_and_removed_when_unset() {
        let dir = Dir::new("titlebar");
        let with_comment =
            format!("{SAMPLE}\n# frame\n[window]\n# keep\ntitle_bar = \"native\" # now\n");
        dir.write(&with_comment);
        let (doc, g) = ConfigDoc::open(&dir.file()).unwrap();
        assert_eq!(g.title_bar, Some(TitleBar::Native));
        assert_eq!(doc.render(&g).unwrap(), with_comment);

        let mut changed = g.clone();
        changed.title_bar = Some(TitleBar::Integrated);
        let text = doc.render(&changed).unwrap();
        assert_eq!(text, with_comment.replace("\"native\"", "\"integrated\""));

        changed.title_bar = None;
        let text = doc.render(&changed).unwrap();
        assert!(!text.contains("title_bar"), "{text}");
        assert!(
            text.contains("# frame") && text.starts_with(SAMPLE),
            "{text}"
        );
    }

    #[test]
    fn title_bar_set_on_a_fresh_file_round_trips() {
        let dir = Dir::new("titlebar-new");
        dir.write(SAMPLE);
        let (mut doc, g) = ConfigDoc::open(&dir.file()).unwrap();
        assert_eq!(g.title_bar, None);
        let other = if TitleBar::platform_default() == TitleBar::Native {
            TitleBar::Integrated
        } else {
            TitleBar::Native
        };
        let mut changed = g.clone();
        changed.title_bar = Some(other);
        assert_eq!(doc.save(&changed, false), Ok(Saved::Written));
        let text = std::fs::read_to_string(dir.file()).unwrap();
        assert!(
            text.contains(&format!("[window]\ntitle_bar = \"{}\"\n", other.as_str())),
            "{text}"
        );
        let (_, again) = ConfigDoc::open(&dir.file()).unwrap();
        assert_eq!(again.title_bar, Some(other));

        assert_eq!(doc.save(&g, false), Ok(Saved::Written));
        assert_eq!(std::fs::read_to_string(dir.file()).unwrap(), SAMPLE);
    }

    #[test]
    fn the_platform_default_stays_absent() {
        let dir = Dir::new("titlebar-default");
        let (doc, mut g) = ConfigDoc::open(&dir.file()).unwrap();
        g.title_bar = Some(TitleBar::platform_default());
        assert_eq!(doc.render(&g).unwrap(), "");
    }

    #[test]
    fn size_out_of_range_is_refused() {
        let dir = Dir::new("range");
        let (doc, mut g) = ConfigDoc::open(&dir.file()).unwrap();
        for bad in [MIN_FONT_SIZE - 1.0, MAX_FONT_SIZE + 1.0, f32::NAN] {
            g.font_size = Some(bad);
            assert!(doc.render(&g).is_err(), "{bad}");
        }
        g.font_size = Some(MAX_FONT_SIZE);
        assert!(doc.render(&g).unwrap().contains("size = 32"));
    }

    #[test]
    fn save_creates_the_folder_and_leaves_no_temp_file() {
        let dir = Dir::new("create");
        let (mut doc, mut g) = ConfigDoc::open(&dir.file()).unwrap();
        g.check_updates = false;
        assert_eq!(doc.save(&g, false), Ok(Saved::Written));
        assert_eq!(
            std::fs::read_to_string(dir.file()).unwrap(),
            "[updates]\ncheck = false\n"
        );
        let leftovers = std::fs::read_dir(dir.file().parent().unwrap())
            .unwrap()
            .count();
        assert_eq!(leftovers, 1);
        assert!(!doc.changed_on_disk());
    }

    #[test]
    fn external_write_is_a_conflict_unless_overwritten() {
        let dir = Dir::new("conflict");
        dir.write(SAMPLE);
        let (mut doc, mut g) = ConfigDoc::open(&dir.file()).unwrap();
        dir.write("[font]\nsize = 20\n");
        g.shell = Some("cmd".into());
        assert_eq!(doc.save(&g, false), Ok(Saved::Conflict));
        assert_eq!(
            std::fs::read_to_string(dir.file()).unwrap(),
            "[font]\nsize = 20\n"
        );
        assert_eq!(doc.save(&g, true), Ok(Saved::Written));
        assert!(!doc.changed_on_disk());
    }

    #[test]
    fn changed_on_disk_follows_external_writes_and_reload_resets_it() {
        let dir = Dir::new("changed");
        dir.write(SAMPLE);
        let (mut doc, mut g) = ConfigDoc::open(&dir.file()).unwrap();
        assert!(!doc.changed_on_disk());
        g.copy_on_select = false;
        doc.save(&g, false).unwrap();
        assert!(!doc.changed_on_disk());

        std::thread::sleep(std::time::Duration::from_millis(30));
        dir.write("[font]\nsize = 21\n");
        assert!(doc.changed_on_disk());
        let g = doc.reload().unwrap();
        assert_eq!(g.font_size, Some(21.0));
        assert!(!doc.changed_on_disk());
    }

    #[test]
    fn a_broken_file_does_not_open() {
        let dir = Dir::new("broken");
        dir.write("[font\n");
        assert!(ConfigDoc::open(&dir.file()).is_err());
    }
}
