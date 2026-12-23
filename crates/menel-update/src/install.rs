use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use crate::{BINARIES, GUEST, UpdateError, io_err};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    pub dir: PathBuf,
    /// In [`BINARIES`] order.
    pub binaries: Vec<PathBuf>,
    pub guest: Option<PathBuf>,
}

/// Last component of an archive entry name, or `None` when the entry could write outside the
/// target (`..`, absolute or drive-prefixed paths) or names a directory.
fn safe_file_name(entry: &str) -> Option<&str> {
    let absolute = entry.starts_with(['/', '\\']) || entry.as_bytes().get(1) == Some(&b':');
    let mut parts = entry.split(['/', '\\']);
    if absolute || parts.clone().any(|p| p == "..") {
        return None;
    }
    parts.next_back().filter(|n| !n.is_empty())
}

/// Extracts the programs of the release into `dir`, matching entries by file name and ignoring
/// their folders. Everything else in the archive is skipped.
pub fn extract(archive: &Path, dir: &Path, exe_suffix: &str) -> Result<Staged, UpdateError> {
    let file = File::open(archive).map_err(|e| io_err(archive, e))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| UpdateError::Archive(format!("{}: {e}", archive.display())))?;
    fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
    let wanted: Vec<String> = BINARIES
        .iter()
        .map(|b| format!("{b}{exe_suffix}"))
        .chain([GUEST.to_string()])
        .collect();
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| UpdateError::Archive(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = safe_file_name(entry.name()).map(str::to_owned) else {
            continue;
        };
        if !wanted.contains(&name) {
            continue;
        }
        let target = dir.join(&name);
        let mut out = File::create(&target).map_err(|e| io_err(&target, e))?;
        io::copy(&mut entry, &mut out).map_err(|e| io_err(&target, e))?;
    }
    let mut binaries = Vec::new();
    for b in BINARIES {
        let path = dir.join(format!("{b}{exe_suffix}"));
        if !path.is_file() {
            return Err(UpdateError::Archive(format!("{b}{exe_suffix} is missing")));
        }
        binaries.push(path);
    }
    let guest = Some(dir.join(GUEST)).filter(|p| p.is_file());
    Ok(Staged {
        dir: dir.to_path_buf(),
        binaries,
        guest,
    })
}

pub fn is_install_dir(bin_dir: &Path, exe_suffix: &str) -> bool {
    BINARIES
        .iter()
        .all(|b| bin_dir.join(format!("{b}{exe_suffix}")).is_file())
}

/// Swaps every staged binary and the guest into `bin_dir`: `<file>` is renamed to
/// `<file>.<stamp>.old`, the new one is copied to `<file>.<stamp>.new` and renamed to `<file>`.
///
/// Renaming is what makes this work while MENEL runs: Windows refuses to overwrite or delete a
/// running `.exe` but allows renaming it. On any failure the new files already in place are
/// removed and every `.old` of this `stamp` is renamed back, so the folder ends as it was.
pub fn install(
    staged: &Staged,
    bin_dir: &Path,
    exe_suffix: &str,
    stamp: &str,
) -> Result<(), UpdateError> {
    if !is_install_dir(bin_dir, exe_suffix) {
        return Err(UpdateError::NotInstalled(bin_dir.to_path_buf()));
    }
    // Each entry is (installed path, its .old path); `placed` says the new file is at the path.
    let mut swapped: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
    let result = swap_all(staged, bin_dir, stamp, &mut swapped);
    if result.is_err() {
        for (dest, old, placed) in swapped.iter().rev() {
            if *placed {
                let _ = fs::remove_file(dest);
            }
            let _ = fs::rename(old, dest);
        }
        for (dest, ..) in &swapped {
            let _ = fs::remove_file(with_suffix(dest, &format!("{stamp}.new")));
        }
    }
    result
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".");
    s.push(suffix);
    PathBuf::from(s)
}

fn swap_all(
    staged: &Staged,
    bin_dir: &Path,
    stamp: &str,
    swapped: &mut Vec<(PathBuf, PathBuf, bool)>,
) -> Result<(), UpdateError> {
    for src in staged.guest.iter().chain(&staged.binaries) {
        let name = src
            .file_name()
            .ok_or_else(|| UpdateError::Io(format!("{}: no file name", src.display())))?;
        let dest = bin_dir.join(name);
        let old = with_suffix(&dest, &format!("{stamp}.old"));
        let new = with_suffix(&dest, &format!("{stamp}.new"));
        // Installs made before the guest was kept here have none to move aside.
        if dest.exists() {
            fs::rename(&dest, &old).map_err(|e| io_err(&dest, e))?;
        }
        swapped.push((dest.clone(), old, false));
        fs::copy(src, &new).map_err(|e| io_err(&new, e))?;
        fs::rename(&new, &dest).map_err(|e| io_err(&dest, e))?;
        if let Some(last) = swapped.last_mut() {
            last.2 = true;
        }
    }
    Ok(())
}

/// Deletes the `.old` files a previous [`install`] left. Errors are ignored: a running old host
/// still holds its file. Returns how many were deleted.
pub fn cleanup_old(bin_dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(bin_dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.ends_with(".old") && BINARIES.iter().any(|b| name.starts_with(b))
        })
        .filter(|e| fs::remove_file(e.path()).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::io::Write;

    const SUFFIX: &str = ".exe";

    fn build_zip(path: &Path, entries: &[(&str, &str)]) {
        let mut w = zip::ZipWriter::new(File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }

    fn full_entries() -> Vec<(&'static str, &'static str)> {
        vec![
            ("menel-v0.2.0-windows-x64/menel.exe", "ui"),
            ("menel-v0.2.0-windows-x64/menel-host.exe", "host"),
            ("menel-v0.2.0-windows-x64/menel-cli.exe", "cli"),
            ("menel-v0.2.0-windows-x64/menel-guest", "guest"),
            ("menel-v0.2.0-windows-x64/README.md", "readme"),
            ("../evil", "evil"),
        ]
    }

    #[test]
    fn extract_stages_programs_and_ignores_the_rest() {
        let t = TempDir::new();
        let zip_path = t.path().join("a.zip");
        build_zip(&zip_path, &full_entries());
        let out = t.path().join("out");
        let staged = extract(&zip_path, &out, SUFFIX).unwrap();
        assert_eq!(
            staged.binaries,
            vec![
                out.join("menel.exe"),
                out.join("menel-host.exe"),
                out.join("menel-cli.exe")
            ]
        );
        assert_eq!(staged.guest, Some(out.join("menel-guest")));
        assert_eq!(
            fs::read_to_string(out.join("menel-host.exe")).unwrap(),
            "host"
        );
        assert!(!t.path().join("evil").exists());
        assert!(!out.join("evil").exists());
        assert!(!out.join("README.md").exists());
    }

    #[test]
    fn extract_without_guest_and_with_missing_binary() {
        let t = TempDir::new();
        let zip_path = t.path().join("a.zip");
        let mut entries = full_entries();
        entries.retain(|(n, _)| !n.ends_with("menel-guest"));
        build_zip(&zip_path, &entries);
        let staged = extract(&zip_path, &t.path().join("o1"), SUFFIX).unwrap();
        assert_eq!(staged.guest, None);

        entries.retain(|(n, _)| !n.ends_with("menel-cli.exe"));
        build_zip(&zip_path, &entries);
        match extract(&zip_path, &t.path().join("o2"), SUFFIX) {
            Err(UpdateError::Archive(m)) => assert!(m.contains("menel-cli.exe"), "{m}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn safe_names() {
        assert_eq!(safe_file_name("a/b/c.exe"), Some("c.exe"));
        assert_eq!(safe_file_name("c.exe"), Some("c.exe"));
        assert_eq!(safe_file_name("../c.exe"), None);
        assert_eq!(safe_file_name("a/../../c.exe"), None);
        assert_eq!(safe_file_name("/etc/c"), None);
        assert_eq!(safe_file_name("C:\\x\\c.exe"), None);
        assert_eq!(safe_file_name("dir/"), None);
    }

    fn installed(t: &TempDir) -> PathBuf {
        let bin = t.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        for b in BINARIES {
            fs::write(bin.join(format!("{b}{SUFFIX}")), format!("old-{b}")).unwrap();
        }
        bin
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn stage(t: &TempDir, skip: Option<&str>) -> Staged {
        let dir = t.path().join("stage");
        fs::create_dir_all(&dir).unwrap();
        let mut binaries = Vec::new();
        for b in BINARIES {
            let p = dir.join(format!("{b}{SUFFIX}"));
            if skip != Some(b) {
                fs::write(&p, format!("new-{b}")).unwrap();
            }
            binaries.push(p);
        }
        Staged {
            dir,
            binaries,
            guest: None,
        }
    }

    #[test]
    fn install_swaps_and_keeps_old_files() {
        let t = TempDir::new();
        let bin = installed(&t);
        let staged = stage(&t, None);
        install(&staged, &bin, SUFFIX, "7").unwrap();
        for b in BINARIES {
            let f = format!("{b}{SUFFIX}");
            assert_eq!(
                fs::read_to_string(bin.join(&f)).unwrap(),
                format!("new-{b}")
            );
            assert_eq!(
                fs::read_to_string(bin.join(format!("{f}.7.old"))).unwrap(),
                format!("old-{b}")
            );
            assert!(!bin.join(format!("{f}.7.new")).exists());
        }
    }

    #[test]
    fn install_rolls_back_on_failure() {
        let t = TempDir::new();
        let bin = installed(&t);
        let staged = stage(&t, Some("menel-host"));
        assert!(install(&staged, &bin, SUFFIX, "7").is_err());
        assert_eq!(
            names(&bin),
            vec!["menel-cli.exe", "menel-host.exe", "menel.exe"]
        );
        for b in BINARIES {
            assert_eq!(
                fs::read_to_string(bin.join(format!("{b}{SUFFIX}"))).unwrap(),
                format!("old-{b}")
            );
        }
    }

    #[test]
    fn install_adds_the_guest_to_a_folder_without_one() {
        let t = TempDir::new();
        let bin = installed(&t);
        let mut staged = stage(&t, Some("menel-host"));
        let guest = staged.dir.join(GUEST);
        fs::write(&guest, "new-guest").unwrap();
        staged.guest = Some(guest);

        assert!(install(&staged, &bin, SUFFIX, "7").is_err());
        assert_eq!(
            names(&bin),
            vec!["menel-cli.exe", "menel-host.exe", "menel.exe"]
        );

        fs::write(staged.dir.join("menel-host.exe"), "new-menel-host").unwrap();
        install(&staged, &bin, SUFFIX, "8").unwrap();
        assert_eq!(fs::read_to_string(bin.join(GUEST)).unwrap(), "new-guest");
        assert!(!bin.join("menel-guest.8.old").exists());
    }

    #[test]
    fn install_requires_a_complete_folder() {
        let t = TempDir::new();
        let bin = installed(&t);
        fs::remove_file(bin.join("menel-cli.exe")).unwrap();
        let staged = stage(&t, None);
        assert!(!is_install_dir(&bin, SUFFIX));
        assert_eq!(
            install(&staged, &bin, SUFFIX, "7"),
            Err(UpdateError::NotInstalled(bin))
        );
    }

    #[test]
    fn cleanup_old_only_removes_old_programs() {
        let t = TempDir::new();
        let bin = t.path().to_path_buf();
        for n in [
            "menel.exe.123.old",
            "menel-host.exe.9.old",
            "menel.exe",
            "notes.old",
            "menel.exe.123.new",
        ] {
            fs::write(bin.join(n), "x").unwrap();
        }
        assert_eq!(cleanup_old(&bin), 2);
        assert_eq!(
            names(&bin),
            vec!["menel.exe", "menel.exe.123.new", "notes.old"]
        );
    }
}
