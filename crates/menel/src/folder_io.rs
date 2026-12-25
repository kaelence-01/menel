//! The folder listing of the folder picker (ADR-0025). Every function here blocks, on folders
//! that may sit behind `\\wsl.localhost\…` or on `wsl.exe`, so the app only calls them from worker
//! threads and turns their results into events.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::config;
use crate::folders::{self, Place, System};

/// Above this many subfolders the `menel.toml` check is skipped: each one is a file lookup that
/// may cross into a distro.
const WORKSPACE_CHECK_LIMIT: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub name: String,
    /// The folder holds a `menel.toml`.
    pub workspace: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// The folder listed, with the real distro name and a normalised path.
    pub place: Place,
    pub home: Option<String>,
    pub folders: Vec<Folder>,
}

static WSL_HOMES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

/// Only a found home is cached, so a distro that failed to start is asked again.
fn wsl_home(distro: &str) -> Option<String> {
    let cache = WSL_HOMES.get_or_init(Mutex::default);
    let key = distro.to_ascii_lowercase();
    if let Some(h) = cache.lock().ok()?.get(&key) {
        return Some(h.clone());
    }
    let home = menel_proc::wsl_home(distro)?;
    cache.lock().ok()?.insert(key, home.clone());
    Some(home)
}

fn native_home(os: &str) -> Option<String> {
    let var = if os == "windows" {
        "USERPROFILE"
    } else {
        "HOME"
    };
    std::env::var(var).ok().filter(|h| !h.is_empty())
}

/// Lists the subfolders of `dir`, or of the home of `system` when `dir` is `None`.
pub fn list(os: &str, system: &System, dir: Option<&str>) -> Result<Listing, String> {
    let system = match system {
        System::Wsl(d) if d.is_empty() => {
            System::Wsl(menel_proc::wsl_default_distro().ok_or("No WSL distro is installed")?)
        }
        s => s.clone(),
    };
    let home = match &system {
        System::Native => native_home(os),
        System::Wsl(d) => wsl_home(d),
    };
    let dir = match dir {
        Some(d) => folders::normalize(&system, d, os),
        None => match (&home, &system) {
            (Some(h), _) => folders::normalize(&system, h, os),
            (None, System::Native) if os == "windows" => String::new(),
            (None, _) => "/".to_string(),
        },
    };
    let place = Place { system, dir };
    let folders = if place.system == System::Native && os == "windows" && place.dir.is_empty() {
        drives()
    } else {
        subfolders(os, &place)?
    };
    Ok(Listing {
        place,
        home,
        folders,
    })
}

fn drives() -> Vec<Folder> {
    ('A'..='Z')
        .filter(|l| PathBuf::from(format!("{l}:\\")).is_dir())
        .map(|l| Folder {
            name: format!("{l}:"),
            workspace: false,
        })
        .collect()
}

fn read_error(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => "This folder does not exist".to_string(),
        ErrorKind::PermissionDenied => "MENEL cannot read this folder".to_string(),
        _ => format!("Cannot read this folder: {e}"),
    }
}

fn subfolders(os: &str, place: &Place) -> Result<Vec<Folder>, String> {
    // Windows refuses to list /mnt/<drive> through \\wsl.localhost, and may not show the drives
    // under /mnt either: they come from the Windows side.
    let windows_mnt =
        os == "windows" && matches!(place.system, System::Wsl(_)) && place.dir == "/mnt";
    let mut names: Vec<String> = Vec::new();
    match std::fs::read_dir(folders::reachable(place, os)) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let is_dir = kind.is_dir()
                    || (kind.is_symlink()
                        && std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()));
                if let (true, Ok(name)) = (is_dir, entry.file_name().into_string()) {
                    names.push(name);
                }
            }
        }
        Err(_) if windows_mnt => {}
        Err(e) => return Err(read_error(&e)),
    }
    if windows_mnt {
        for d in drives() {
            let letter = d
                .name
                .to_ascii_lowercase()
                .trim_end_matches(':')
                .to_string();
            if !names.contains(&letter) {
                names.push(letter);
            }
        }
    }
    names.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    let check = names.len() <= WORKSPACE_CHECK_LIMIT;
    Ok(names
        .into_iter()
        .map(|name| {
            let workspace = check && {
                let child = Place {
                    system: place.system.clone(),
                    dir: folders::join(&place.system, &place.dir, &name, os),
                };
                PathBuf::from(folders::reachable(&child, os))
                    .join(menel_workspace::FILE_NAME)
                    .is_file()
            };
            Folder { name, workspace }
        })
        .collect())
}

/// The `paths` that are certainly not folders. One that cannot be read may exist, so it is left out.
pub fn missing(paths: Vec<String>) -> Vec<String> {
    paths
        .into_iter()
        .filter(|p| match std::fs::metadata(p) {
            Ok(m) => !m.is_dir(),
            Err(e) => e.kind() == ErrorKind::NotFound,
        })
        .collect()
}

/// The folders of the known workspaces, most recent first, without duplicates.
pub fn known_places(os: &str) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    for file in config::load_known_workspaces(os) {
        if file.file_name().and_then(|n| n.to_str()) != Some(menel_workspace::FILE_NAME)
            || !file.exists()
        {
            continue;
        }
        let place = file
            .parent()
            .and_then(|p| p.to_str())
            .and_then(|p| folders::parse(p, &System::Native, None, os));
        if let Some(place) = place
            && !out.contains(&place)
        {
            out.push(place);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const OS: &str = std::env::consts::OS;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("menel-folders-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(l: &Listing) -> Vec<&str> {
        l.folders.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn lists_sorted_folders_and_skips_files() {
        let root = tmp("sort");
        let mut dirs = vec!["beta", "Alpha", "ünï code", "with space", ".hidden", "a.b"];
        // Windows folders are case-insensitive: "alpha" would be "Alpha".
        if OS != "windows" {
            dirs.push("alpha");
        }
        for d in dirs {
            std::fs::create_dir(root.join(d)).unwrap();
        }
        let expected: Vec<&str> = [
            ".hidden",
            "a.b",
            "Alpha",
            "alpha",
            "beta",
            "with space",
            "ünï code",
        ]
        .into_iter()
        .filter(|n| OS != "windows" || *n != "alpha")
        .collect();
        std::fs::write(root.join("file.txt"), "x").unwrap();
        let l = list(OS, &System::Native, root.to_str()).unwrap();
        assert_eq!(names(&l), expected);
        assert_eq!(l.place.system, System::Native);
        assert_eq!(
            l.place.dir,
            folders::normalize(&System::Native, root.to_str().unwrap(), OS)
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn marks_the_folders_with_a_workspace() {
        let root = tmp("ws");
        std::fs::create_dir(root.join("plain")).unwrap();
        std::fs::create_dir(root.join("proj")).unwrap();
        std::fs::write(root.join("proj").join("menel.toml"), "").unwrap();
        std::fs::create_dir(root.join("fake")).unwrap();
        std::fs::create_dir(root.join("fake").join("menel.toml")).unwrap();
        let l = list(OS, &System::Native, root.to_str()).unwrap();
        let marks: Vec<(&str, bool)> = l
            .folders
            .iter()
            .map(|f| (f.name.as_str(), f.workspace))
            .collect();
        assert_eq!(marks, [("fake", false), ("plain", false), ("proj", true)]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn skips_the_workspace_check_in_huge_folders() {
        let root = tmp("big");
        for i in 0..=WORKSPACE_CHECK_LIMIT {
            std::fs::create_dir(root.join(format!("d{i:04}"))).unwrap();
        }
        std::fs::write(root.join("d0000").join("menel.toml"), "").unwrap();
        let l = list(OS, &System::Native, root.to_str()).unwrap();
        assert_eq!(l.folders.len(), WORKSPACE_CHECK_LIMIT + 1);
        assert!(l.folders.iter().all(|f| !f.workspace));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn reports_missing_and_non_folder_paths_in_plain_words() {
        let root = tmp("err");
        let missing = root.join("nope");
        let e = list(OS, &System::Native, missing.to_str()).unwrap_err();
        assert_eq!(e, "This folder does not exist");
        std::fs::write(root.join("f"), "x").unwrap();
        let e = list(OS, &System::Native, root.join("f").to_str()).unwrap_err();
        assert!(e.starts_with("Cannot read this folder"), "{e}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_keeps_files_and_absent_paths() {
        let root = tmp("missing");
        std::fs::write(root.join("file"), "x").unwrap();
        let path = |n: &str| root.join(n).to_str().unwrap().to_owned();
        let here = root.to_str().unwrap().to_owned();
        assert_eq!(
            missing(vec![here, path("file"), path("none")]),
            [path("file"), path("none")]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn follows_links_to_folders_only() {
        if OS == "windows" {
            return;
        }
        let root = tmp("links");
        std::fs::create_dir(root.join("real")).unwrap();
        std::fs::write(root.join("file"), "x").unwrap();
        for (target, link) in [("real", "link"), ("none", "dangling"), ("file", "filelink")] {
            let made = std::process::Command::new("ln")
                .arg("-s")
                .arg(root.join(target))
                .arg(root.join(link))
                .status();
            if !made.is_ok_and(|s| s.success()) {
                std::fs::remove_dir_all(&root).unwrap();
                return;
            }
        }
        let l = list(OS, &System::Native, root.to_str()).unwrap();
        assert_eq!(names(&l), ["link", "real"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn io_errors_are_plain_words() {
        use std::io::Error;
        assert_eq!(
            read_error(&Error::from(ErrorKind::NotFound)),
            "This folder does not exist"
        );
        assert_eq!(
            read_error(&Error::from(ErrorKind::PermissionDenied)),
            "MENEL cannot read this folder"
        );
        assert!(read_error(&Error::other("boom")).starts_with("Cannot read this folder: "));
    }

    #[test]
    fn normalizes_the_listed_folder() {
        let root = tmp("norm");
        std::fs::create_dir(root.join("a")).unwrap();
        let odd = format!(
            "{}{}a{}..",
            root.display(),
            std::path::MAIN_SEPARATOR,
            std::path::MAIN_SEPARATOR
        );
        let l = list(OS, &System::Native, Some(&odd)).unwrap();
        assert_eq!(names(&l), ["a"]);
        assert_eq!(
            l.place.dir,
            folders::normalize(&System::Native, root.to_str().unwrap(), OS)
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn lists_the_home_when_no_folder_is_given() {
        let l = list(OS, &System::Native, None).unwrap();
        if let Some(home) = native_home(OS) {
            assert_eq!(l.home.as_deref(), Some(home.as_str()));
        }
    }

    #[test]
    fn wsl_is_not_available_off_windows() {
        if OS == "windows" {
            return;
        }
        assert_eq!(
            list(OS, &System::Wsl(String::new()), None).unwrap_err(),
            "No WSL distro is installed"
        );
    }

    #[test]
    fn known_places_skips_missing_and_duplicate_files() {
        // Only checks it never panics and yields no duplicates with whatever the machine holds.
        let all = known_places(OS);
        for (i, p) in all.iter().enumerate() {
            assert!(!all[..i].contains(p));
        }
    }
}
