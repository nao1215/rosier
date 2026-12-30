//! Where rosier keeps its library and its cache.
//!
//! Linux and macOS follow the XDG base directory spec, with `$XDG_DATA_HOME`
//! and `$XDG_CACHE_HOME`, or `~/.local/share` and `~/.cache` under HOME.
//! Windows has no HOME as a rule, so its own per-user folder, `%LOCALAPPDATA%`,
//! holds both (an XDG variable set on purpose still wins). Only with none of
//! them does anything go to the temporary folder, which the system may empty.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// `$XDG_DATA_HOME`, or `~/.local/share` when it is unset or empty (where
/// the desktop entry goes on Linux).
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
pub fn data_home() -> Option<PathBuf> {
    xdg(|k| std::env::var_os(k), "XDG_DATA_HOME", ".local/share")
}

/// rosier's own data folder, for the library database, the session and the
/// chosen language.
pub fn rosier_data() -> PathBuf {
    rosier_data_in(&|k| std::env::var_os(k), cfg!(windows))
}

/// The file that keeps the chosen display language, beside the library
/// database at `db_path`.
pub fn lang_file(db_path: &Path) -> PathBuf {
    db_path.with_file_name("lang")
}

/// rosier's folder in the user's cache (a fresh one per test run).
pub fn cache_root() -> PathBuf {
    // Tests must not fill the user's own cache.
    #[cfg(test)]
    return test_cache_root().join("rosier");
    #[cfg(not(test))]
    rosier_cache()
}

/// Where the moving parts of motion photos are kept.
pub fn motion_clips() -> PathBuf {
    cache_root().join("motion")
}

/// The cache folder of a test run, shared by test threads and background
/// decoders. Statics are not dropped at exit, so its cleanup is registered
/// explicitly instead of left to a static guard.
#[cfg(test)]
#[expect(unsafe_code, reason = "a call of the C library")]
fn test_cache_root() -> &'static Path {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    extern "C" fn cleanup() {
        if let Some(root) = ROOT.get() {
            let _ = std::fs::remove_dir_all(root);
        }
    }
    ROOT.get_or_init(|| {
        // SAFETY: cleanup has C ABI, takes no arguments and lives for the
        // whole process. OnceLock registers it only once across all workers.
        assert_eq!(unsafe { libc::atexit(cleanup) }, 0, "register test cache cleanup");
        std::env::temp_dir().join(format!("rosier-test-cache-{}", std::process::id()))
    })
}

/// rosier's cache folder, for thumbnails and decoded pages.
pub fn rosier_cache() -> PathBuf {
    rosier_cache_in(&|k| std::env::var_os(k), cfg!(windows))
}

/// Where earlier versions kept the data folder on Windows, in the order an
/// earlier version started the same way would have looked.
///
/// It was under HOME when one was set (Git Bash and MSYS set it, and HOME is
/// then the user's profile folder), else in the temporary folder. Nothing when
/// XDG_DATA_HOME is set (it was honoured before too) or elsewhere than Windows,
/// where the folder has not moved.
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
    // Where an earlier version started the same way would have put it
    // first: under HOME when there is one, else the temporary folder. Then
    // the profile folder, for a library made from Git Bash and now opened
    // from the Start menu.
    let under = |home: PathBuf| home.join(".local/share").join("rosier");
    let mut out: Vec<PathBuf> = set(var, "HOME").map(under).into_iter().collect();
    out.push(std::env::temp_dir().join("rosier"));
    if let Some(profile) = set(var, "USERPROFILE").map(under)
        && !out.contains(&profile)
    {
        out.push(profile);
    }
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

/// The small files kept beside the database: the session, the language, and the
/// lock with its picture. A library moved without its lock opened unlocked.
const SIDE_FILES: [&str; 4] = ["session", "lang", "lock", "lockscreen.jpg"];

/// Copies the library in `from` into `new`, which has none. The caller holds
/// both libraries' locks.
///
/// The small files go first. The database follows through
/// SQLite's `VACUUM INTO`, which writes one consistent copy (what is still in
/// the write-ahead log included). It is written under another name and renamed
/// into place last, so a stop half way leaves nothing that looks like a
/// library. The old files are left as they were.
pub fn copy_library(from: &Path, new: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(new)?;
    // A copy a stopped run left behind.
    let part = new.join("rosier.db.moving");
    let _ = std::fs::remove_file(&part);
    // With no database here yet, side files here come from an earlier try
    // that stopped: the old folder's are newer.
    for f in SIDE_FILES {
        if from.join(f).is_file() {
            std::fs::copy(from.join(f), new.join(f))?;
        }
    }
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
    std::fs::rename(&part, new.join("rosier.db"))?;
    Ok(())
}

/// The first of `old` that holds a library, if `new` has none yet.
pub fn old_library(old: &[PathBuf], new: &Path) -> Option<PathBuf> {
    if new.join("rosier.db").exists() {
        return None;
    }
    old.iter().find(|d| d.join("rosier.db").is_file() && d.as_path() != new).cloned()
}

/// Where the library is. That is `new`, or while it has none, the old folder
/// that still holds one (so a command run before the viewer reads it there).
pub fn library_in(old: &[PathBuf], new: &Path) -> PathBuf {
    old_library(old, new).unwrap_or_else(|| new.to_path_buf())
}

/// The pictures, videos and books under `root`, without rosier's own folders.
pub fn scan(root: &Path) -> rosier_media::media::Scan {
    rosier_media::media::scan(root, &own_dirs())
}

/// rosier's own folders.
///
/// Its thumbnails are JPEGs, and on Windows they sit in the user's profile, so
/// a library that holds the profile would take them in as photos and make
/// thumbnails of them in turn.
pub fn own_dirs() -> Vec<PathBuf> {
    [rosier_data(), rosier_cache()].iter().map(|d| canonical_once_there(d)).collect()
}

/// The canonical form `path` has, or gets once it is made.
fn canonical_once_there(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) if !dir.as_os_str().is_empty() => canonical_once_there(dir).join(name),
        _ => path.to_path_buf(),
    })
}

/// [`own_dirs`] as the system said them a moment ago. A board asks for each of its pictures
/// every time it is drawn.
fn own_dirs_lately() -> Arc<Vec<PathBuf>> {
    type Lately = Option<(Instant, Arc<Vec<PathBuf>>)>;
    static LATELY: Mutex<Lately> = Mutex::new(None);
    let mut lately = LATELY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match &*lately {
        Some((at, own)) if at.elapsed() < Duration::from_secs(2) => own.clone(),
        _ => {
            let own = Arc::new(own_dirs());
            *lately = Some((Instant::now(), own.clone()));
            own
        }
    }
}

/// Whether [`scan`] of `root` leaves `path` out.
pub fn scan_leaves_out(root: &Path, path: &Path) -> bool {
    rosier_media::media::hidden_below(root, path) || {
        let own = own_dirs_lately();
        in_own_dirs(path, &own) && !in_own_dirs(root, &own)
    }
}

/// Whether `path` lies in one of `own` (see [`own_dirs`]).
pub fn in_own_dirs(path: &Path, own: &[PathBuf]) -> bool {
    own.iter().any(|d| path.starts_with(d))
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
        let root = rosier_media::test_dir::TempDir::new("move");
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(old.join("thumbs")).unwrap();
        // A library with a rating still in the write-ahead log: the
        // connection stays open, so nothing is checkpointed into the file.
        let conn = crate::db::open(&old.join("rosier.db")).unwrap();
        crate::db::add_source(&conn, &root.join("Pictures")).unwrap();
        std::fs::write(old.join("session"), "s").unwrap();
        std::fs::write(old.join("lang"), "ja").unwrap();
        std::fs::write(old.join("lock"), "l").unwrap();
        std::fs::write(old.join("lockscreen.jpg"), "p").unwrap();
        let missing = root.join("never");
        let old_dirs = [missing, old.clone()];
        assert_eq!(library_in(&old_dirs, &new), old, "read where it is until copied");
        assert_eq!(old_library(&old_dirs, &new), Some(old.clone()));
        // A stopped earlier copy is cleared away, and its side files
        // replaced by the old folder's; a file merely named alike stays.
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("rosier.db.moving"), "half").unwrap();
        std::fs::write(new.join("lang"), "de").unwrap();
        std::fs::write(new.join("rosier.db.moving-backup"), "mine").unwrap();
        copy_library(&old, &new).unwrap();
        drop(conn);
        {
            let copied = crate::db::open(&new.join("rosier.db")).unwrap();
            assert_eq!(crate::db::sources(&copied).unwrap().len(), 1);
        }
        assert_eq!(std::fs::read_to_string(new.join("lang")).unwrap(), "ja");
        assert!(new.join("lock").is_file() && new.join("lockscreen.jpg").is_file());
        assert!(old.join("rosier.db").exists(), "the old library is left as it was");
        assert!(!new.join("thumbs").exists(), "the old cache is not copied");
        assert!(!new.join("rosier.db.moving").exists());
        assert!(new.join("rosier.db.moving-backup").exists());
        // Once there, it is the library, and no old one is looked for.
        assert_eq!(old_library(&old_dirs, &new), None);
        assert_eq!(library_in(&old_dirs, &new), new);
        // A copy that fails leaves no library behind to be mistaken for one.
        let (bad, dest) = (root.join("bad"), root.join("dest"));
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("rosier.db"), "not a database").unwrap();
        assert!(copy_library(&bad, &dest).is_err());
        assert!(!dest.join("rosier.db").exists() && !dest.join("rosier.db.moving").exists());
    }

    #[test]
    fn old_folders_are_looked_for_only_where_the_default_moved() {
        let bash = [("HOME", "C:/Users/u"), ("USERPROFILE", "C:/Users/u")];
        let found = legacy_in(&env(&bash));
        assert_eq!(found[0], PathBuf::from("C:/Users/u/.local/share/rosier"));
        assert_eq!(found.len(), 2, "the profile folder once, then the temporary folder");
        // From the Start menu (no HOME): the temporary folder an earlier
        // version used there first, then the profile folder Git Bash used.
        let start_menu = [("USERPROFILE", "C:/Users/u")];
        let found = legacy_in(&env(&start_menu));
        assert_eq!(found[0], std::env::temp_dir().join("rosier"));
        assert_eq!(found[1], PathBuf::from("C:/Users/u/.local/share/rosier"));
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

    #[test]
    fn a_scan_leaves_hidden_folders_and_rosiers_own_out() {
        let root = Path::new("/photos/.album");
        assert!(!super::scan_leaves_out(root, Path::new("/photos/.album/trip/1.jpg")), "the root itself was chosen");
        assert!(super::scan_leaves_out(root, Path::new("/photos/.album/.cache/1.jpg")));
        assert!(super::scan_leaves_out(root, Path::new("/photos/.album/trip/.1.jpg")));
        let own = super::own_dirs();
        assert_eq!(own.len(), 2);
        for dir in &own {
            assert!(dir.is_absolute());
            // From above, rosier's folder is left out. Chosen itself, it is
            // read. (On Windows the cache lies in the data folder.)
            let above = dir.ancestors().find(|d| !super::in_own_dirs(d, &own)).unwrap();
            assert!(super::scan_leaves_out(above, &dir.join("thumb.jpg")));
            assert!(!super::scan_leaves_out(dir, &dir.join("thumb.jpg")));
        }
    }
}
