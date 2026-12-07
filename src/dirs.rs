//! Where rosier keeps its library and its cache.
//!
//! Linux and macOS follow the XDG base directory spec: `$XDG_DATA_HOME` and
//! `$XDG_CACHE_HOME`, or `~/.local/share` and `~/.cache` under HOME. Windows
//! has no HOME as a rule: its own per-user folder, `%LOCALAPPDATA%`, holds
//! both (an XDG variable set on purpose still wins). Only with none of them
//! does anything go to the temporary folder, which the system may empty.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// `$XDG_DATA_HOME`, or `~/.local/share` when it is unset or empty (where
/// the desktop entry goes on Linux).
#[cfg_attr(not(any(target_os = "linux", target_os = "freebsd")), allow(dead_code))]
pub fn data_home() -> Option<PathBuf> {
    xdg(|k| std::env::var_os(k), "XDG_DATA_HOME", ".local/share")
}

/// Rosier's own data folder: the library database, the session and the
/// chosen language.
pub fn rosier_data() -> PathBuf {
    rosier_data_in(&|k| std::env::var_os(k), cfg!(windows))
}

/// Rosier's cache folder: thumbnails and decoded pages.
pub fn rosier_cache() -> PathBuf {
    rosier_cache_in(&|k| std::env::var_os(k), cfg!(windows))
}

/// Where earlier versions kept the data folder on Windows, newest first:
/// under HOME when one was set (Git Bash and MSYS set it), else in the
/// temporary folder. Elsewhere the folder has not moved.
pub fn legacy_rosier_data() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return Vec::new();
    }
    legacy_in(&|k| std::env::var_os(k))
}

fn rosier_data_in(var: &dyn Fn(&str) -> Option<OsString>, windows: bool) -> PathBuf {
    let base = set(var, "XDG_DATA_HOME")
        .or_else(|| windows.then(|| set(var, "LOCALAPPDATA")).flatten())
        .or_else(|| xdg(var, "XDG_DATA_HOME", ".local/share"));
    base.unwrap_or_else(std::env::temp_dir).join("rosier")
}

fn rosier_cache_in(var: &dyn Fn(&str) -> Option<OsString>, windows: bool) -> PathBuf {
    if let Some(dir) = set(var, "XDG_CACHE_HOME") {
        return dir.join("rosier");
    }
    // Beside the data on Windows, in a folder of its own, so the cache's
    // size (rosier info) and clearing it never take in the library.
    if windows && let Some(local) = set(var, "LOCALAPPDATA") {
        return local.join("rosier").join("cache");
    }
    xdg(var, "XDG_CACHE_HOME", ".cache").unwrap_or_else(std::env::temp_dir).join("rosier")
}

fn legacy_in(var: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> =
        xdg(var, "XDG_DATA_HOME", ".local/share").into_iter().map(|d| d.join("rosier")).collect();
    out.push(std::env::temp_dir().join("rosier"));
    out
}

/// The variable `key`, unless unset or empty.
fn set(var: &dyn Fn(&str) -> Option<OsString>, key: &str) -> Option<PathBuf> {
    var(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The folder `key` names, or `under_home` inside HOME. The spec says an
/// empty value counts as unset.
fn xdg(var: impl Fn(&str) -> Option<OsString>, key: &str, under_home: &str) -> Option<PathBuf> {
    var(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| var("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(under_home)))
}

/// The files of a data folder that belong to the library: the database
/// with its write-ahead log, the session and the language. The cache that
/// earlier versions kept in the same temporary folder is left behind.
pub const DATA_FILES: [&str; 5] = ["rosier.db", "rosier.db-wal", "rosier.db-shm", "session", "lang"];

/// Moves the library from the first of `old` folders that has one into
/// `new`, when `new` has none yet. Returns the folder it came from. A file
/// that cannot be moved (another drive) is copied, and the copy kept only
/// once every file has arrived.
pub fn move_library(old: &[PathBuf], new: &Path) -> std::io::Result<Option<PathBuf>> {
    if new.join("rosier.db").exists() {
        return Ok(None);
    }
    let Some(from) = old.iter().find(|d| d.join("rosier.db").is_file() && d.as_path() != new) else {
        return Ok(None);
    };
    std::fs::create_dir_all(new)?;
    let present: Vec<&str> = DATA_FILES.iter().copied().filter(|f| from.join(f).is_file()).collect();
    // Copy everything first, then remove the old files: a failure half way
    // leaves the old library whole and the new folder without a database.
    for f in &present {
        if let Err(e) = std::fs::copy(from.join(f), new.join(f)) {
            for f in &present {
                let _ = std::fs::remove_file(new.join(f));
            }
            return Err(e);
        }
    }
    for f in &present {
        let _ = std::fs::remove_file(from.join(f));
    }
    Ok(Some(from.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn the_variable_wins_then_home_then_nothing() {
        let both = [("XDG_DATA_HOME", "/data"), ("HOME", "/home/u")];
        assert_eq!(xdg(env(&both), "XDG_DATA_HOME", ".local/share"), Some(PathBuf::from("/data")));
        let home = [("HOME", "/home/u")];
        assert_eq!(xdg(env(&home), "XDG_CACHE_HOME", ".cache"), Some(PathBuf::from("/home/u/.cache")));
        let empty = [("XDG_DATA_HOME", ""), ("HOME", "/home/u")];
        assert_eq!(xdg(env(&empty), "XDG_DATA_HOME", ".local/share"), Some(PathBuf::from("/home/u/.local/share")));
        assert_eq!(xdg(env(&[("HOME", "")]), "XDG_DATA_HOME", ".local/share"), None);
        assert_eq!(xdg(env(&[]), "XDG_DATA_HOME", ".local/share"), None);
    }

    #[test]
    fn windows_keeps_the_library_in_local_app_data_not_the_temporary_folder() {
        let win = [("LOCALAPPDATA", "C:/Users/u/AppData/Local")];
        assert_eq!(rosier_data_in(&env(&win), true), PathBuf::from("C:/Users/u/AppData/Local/rosier"));
        assert_eq!(rosier_cache_in(&env(&win), true), PathBuf::from("C:/Users/u/AppData/Local/rosier/cache"));
        // Git Bash sets HOME; the library still goes to the Windows folder.
        let bash = [("LOCALAPPDATA", "C:/L"), ("HOME", "C:/Users/u")];
        assert_eq!(rosier_data_in(&env(&bash), true), PathBuf::from("C:/L/rosier"));
        assert_eq!(legacy_in(&env(&bash))[0], PathBuf::from("C:/Users/u/.local/share/rosier"));
        // An XDG variable set on purpose wins everywhere.
        let xdg_set = [("LOCALAPPDATA", "C:/L"), ("XDG_DATA_HOME", "D:/data"), ("XDG_CACHE_HOME", "D:/cache")];
        assert_eq!(rosier_data_in(&env(&xdg_set), true), PathBuf::from("D:/data/rosier"));
        assert_eq!(rosier_cache_in(&env(&xdg_set), true), PathBuf::from("D:/cache/rosier"));
        // Elsewhere LOCALAPPDATA means nothing.
        let unix = [("LOCALAPPDATA", "/x"), ("HOME", "/home/u")];
        assert_eq!(rosier_data_in(&env(&unix), false), PathBuf::from("/home/u/.local/share/rosier"));
        assert_eq!(rosier_cache_in(&env(&unix), false), PathBuf::from("/home/u/.cache/rosier"));
    }

    #[test]
    fn the_library_moves_once_from_an_old_folder_and_leaves_its_cache() {
        let root = std::env::temp_dir().join(format!("rosier-move-{}", std::process::id()));
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(old.join("thumbs")).unwrap();
        for (f, body) in [("rosier.db", "db"), ("rosier.db-wal", "wal"), ("session", "s"), ("lang", "ja")] {
            std::fs::write(old.join(f), body).unwrap();
        }
        let missing = root.join("never");
        assert_eq!(move_library(&[missing, old.clone()], &new).unwrap(), Some(old.clone()));
        assert_eq!(std::fs::read_to_string(new.join("rosier.db")).unwrap(), "db");
        assert_eq!(std::fs::read_to_string(new.join("rosier.db-wal")).unwrap(), "wal");
        assert_eq!(std::fs::read_to_string(new.join("lang")).unwrap(), "ja");
        assert!(!old.join("rosier.db").exists() && !old.join("session").exists());
        assert!(old.join("thumbs").is_dir(), "the old cache stays where it was");
        // Once there, nothing moves again (even if an old one reappears).
        std::fs::write(old.join("rosier.db"), "stale").unwrap();
        assert_eq!(move_library(std::slice::from_ref(&old), &new).unwrap(), None);
        assert_eq!(std::fs::read_to_string(new.join("rosier.db")).unwrap(), "db");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_real_folders_are_read_from_this_process() {
        // Whatever this machine sets, a data folder is found from HOME.
        if std::env::var_os("HOME").is_some_and(|h| !h.is_empty()) {
            assert!(data_home().is_some());
        }
        assert!(rosier_data().ends_with("rosier"));
        let cache = rosier_cache();
        assert!(cache.ends_with("rosier") || cache.ends_with("rosier/cache"), "{}", cache.display());
    }
}
