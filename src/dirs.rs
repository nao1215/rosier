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
/// under HOME when one was set (Git Bash and MSYS set it, and HOME is then
/// the user's profile folder), else in the temporary folder. Nothing when
/// XDG_DATA_HOME is set (it was honoured before too) or elsewhere than
/// Windows, where the folder has not moved.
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
    let cache = cache_in(var, windows);
    // Never the data folder itself (XDG_CACHE_HOME set to LOCALAPPDATA):
    // clearing the cache, or counting its size, would take in the library.
    if cache == rosier_data_in(var, windows) { cache.join("cache") } else { cache }
}

fn cache_in(var: &dyn Fn(&str) -> Option<OsString>, windows: bool) -> PathBuf {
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
    if set(var, "XDG_DATA_HOME").is_some() {
        return Vec::new();
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for home in [set(var, "HOME"), set(var, "USERPROFILE")].into_iter().flatten() {
        let dir = home.join(".local/share").join("rosier");
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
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

/// The small files kept beside the database: the session and the language.
const SIDE_FILES: [&str; 2] = ["session", "lang"];

/// Brings the library of the first `old` folder that has one into `new`,
/// when `new` has none: the database through SQLite's `VACUUM INTO`, which
/// writes one consistent copy (what is still in the write-ahead log
/// included) even while an older rosier has it open, then the session and
/// language files. The copy is made under another name and renamed into
/// place last, so a stop half way leaves nothing that looks like a library.
/// The old files are left as they were. Returns the folder copied from.
pub fn copy_library(old: &[PathBuf], new: &Path) -> anyhow::Result<Option<PathBuf>> {
    let db = new.join("rosier.db");
    if db.exists() {
        return Ok(None);
    }
    let Some(from) = old.iter().find(|d| d.join("rosier.db").is_file() && d.as_path() != new) else {
        return Ok(None);
    };
    std::fs::create_dir_all(new)?;
    let part = new.join(format!("rosier.db.moving-{}", std::process::id()));
    let _ = std::fs::remove_file(&part);
    let copied = (|| -> anyhow::Result<()> {
        let src =
            rusqlite::Connection::open_with_flags(from.join("rosier.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        src.execute("VACUUM INTO ?1", [part.to_string_lossy()])?;
        Ok(())
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    // Another rosier started at the same time may have finished first:
    // keep its library (it may already have been written to).
    if db.exists() {
        let _ = std::fs::remove_file(&part);
        return Ok(None);
    }
    std::fs::rename(&part, &db)?;
    for f in SIDE_FILES {
        if from.join(f).is_file() && !new.join(f).exists() {
            let _ = std::fs::copy(from.join(f), new.join(f));
        }
    }
    Ok(Some(from.clone()))
}

/// Where the library is: `new`, or while it has none, the old folder that
/// still holds one (so a command run before the viewer reads it there).
pub fn library_in(old: &[PathBuf], new: &Path) -> PathBuf {
    if new.join("rosier.db").exists() {
        return new.to_path_buf();
    }
    old.iter().find(|d| d.join("rosier.db").is_file()).cloned().unwrap_or_else(|| new.to_path_buf())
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
    fn the_library_is_copied_once_from_an_old_folder_with_what_is_in_its_log() {
        let root = std::env::temp_dir().join(format!("rosier-move-{}", std::process::id()));
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(old.join("thumbs")).unwrap();
        // A library with a rating still in the write-ahead log: the
        // connection stays open, so nothing is checkpointed into the file.
        let conn = crate::db::open(&old.join("rosier.db")).unwrap();
        crate::db::add_source(&conn, &root.join("Pictures")).unwrap();
        std::fs::write(old.join("session"), "s").unwrap();
        std::fs::write(old.join("lang"), "ja").unwrap();
        let missing = root.join("never");
        assert_eq!(library_in(&[missing.clone(), old.clone()], &new), old, "read where it is until copied");
        assert_eq!(copy_library(&[missing, old.clone()], &new).unwrap(), Some(old.clone()));
        drop(conn);
        let copied = crate::db::open(&new.join("rosier.db")).unwrap();
        assert_eq!(crate::db::sources(&copied).unwrap().len(), 1);
        assert_eq!(std::fs::read_to_string(new.join("lang")).unwrap(), "ja");
        assert!(old.join("rosier.db").exists(), "the old library is left as it was");
        assert!(!new.join("thumbs").exists(), "the old cache is not copied");
        assert!(std::fs::read_dir(&new).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains("moving")));
        // Once there, nothing is copied again.
        assert_eq!(copy_library(std::slice::from_ref(&old), &new).unwrap(), None);
        assert_eq!(library_in(std::slice::from_ref(&old), &new), new);
        // A copy that fails leaves no library behind to be mistaken for one.
        let (bad, dest) = (root.join("bad"), root.join("dest"));
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("rosier.db"), "not a database").unwrap();
        assert!(copy_library(std::slice::from_ref(&bad), &dest).is_err());
        assert!(!dest.join("rosier.db").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn old_folders_are_looked_for_only_where_the_default_moved() {
        let bash = [("HOME", "C:/Users/u"), ("USERPROFILE", "C:/Users/u")];
        let found = legacy_in(&env(&bash));
        assert_eq!(found[0], PathBuf::from("C:/Users/u/.local/share/rosier"));
        assert_eq!(found.len(), 2, "the profile folder once, then the temporary folder");
        // Started from the Start menu (no HOME) after Git Bash had used HOME.
        let start_menu = [("USERPROFILE", "C:/Users/u")];
        assert_eq!(legacy_in(&env(&start_menu))[0], PathBuf::from("C:/Users/u/.local/share/rosier"));
        // XDG_DATA_HOME was honoured before too: nothing moved.
        assert!(legacy_in(&env(&[("XDG_DATA_HOME", "D:/x")])).is_empty());
        // The cache never is the data folder.
        let same = [("LOCALAPPDATA", "C:/L"), ("XDG_CACHE_HOME", "C:/L")];
        assert_eq!(rosier_cache_in(&env(&same), true), PathBuf::from("C:/L/rosier/cache"));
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
