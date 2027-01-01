//! Run the public CLI without a display server or a user's library.

#![expect(clippy::unwrap_used, reason = "a test may panic")]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Sandbox {
    root: PathBuf,
    db: PathBuf,
}
impl Sandbox {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "rosier-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&root).unwrap();
        let db = root.join("data/library.db");
        Self { root, db }
    }
    fn initialized() -> Self {
        let sandbox = Self::new();
        sandbox.run(&["init".as_ref()], 0);
        sandbox
    }
    fn run(&self, args: &[&OsStr], code: i32) -> Output {
        let out = Command::new(env!("CARGO_BIN_EXE_rosier"))
            .args(args)
            .env("ROSIER_DB", &self.db)
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("XDG_DATA_HOME", self.root.join("data-home"))
            .env("HOME", &self.root)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("ROSIER_OPTRACE")
            .current_dir(&self.root)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(code),
            "args={args:?}\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }
    fn text(&self, args: &[&OsStr], code: i32) -> String {
        String::from_utf8(self.run(args, code).stdout).unwrap()
    }
    fn folder(&self, name: &str) -> PathBuf {
        let p = self.root.join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn conn(&self) -> rusqlite::Connection {
        let c = rusqlite::Connection::open(&self.db).unwrap();
        c.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        c
    }
    fn lock(&self) -> std::fs::File {
        let mut p = self.db.as_os_str().to_os_string();
        p.push(".lock");
        std::fs::OpenOptions::new().read(true).write(true).open(Path::new(&p)).unwrap()
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(unix)]
#[expect(unsafe_code, reason = "a call of the C library")]
fn is_root() -> bool {
    // SAFETY: geteuid takes nothing and cannot fail.
    unsafe { libc::geteuid() == 0 }
}
#[cfg(unix)]
struct RestorePermissions(PathBuf, std::fs::Permissions);
#[cfg(unix)]
impl RestorePermissions {
    fn set(path: &Path, mode: u32) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let original = std::fs::metadata(path).unwrap().permissions();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        Self(path.to_path_buf(), original)
    }
}
#[cfg(unix)]
impl Drop for RestorePermissions {
    fn drop(&mut self) {
        std::fs::set_permissions(&self.0, self.1.clone()).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn unreadable_source_or_parent_keeps_items_in_scan_json() {
    // Root bypasses the permission checks this test exercises.
    if is_root() {
        return;
    }
    for blocked in ["mount", "mount/photos"] {
        let s = Sandbox::initialized();
        let source = s.folder("mount/photos");
        std::fs::write(source.join("a.jpg"), b"a").unwrap();
        s.run(&["add".as_ref(), source.as_os_str()], 0);
        s.run(&["scan".as_ref()], 0);
        let _permissions = RestorePermissions::set(&s.root.join(blocked), 0);
        let out = s.run(&["scan".as_ref(), "--json".as_ref()], 0);
        let json = String::from_utf8(out.stdout).unwrap();
        assert!(json.contains("\"added\":0,\"changed\":0,\"missing\":0,\"unreadable\":1"), "{blocked}: {json}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("could not read"));
        assert_eq!(
            s.conn().query_row("SELECT COUNT(*) FROM item WHERE missing=0", [], |r| r.get::<_, i64>(0)).unwrap(),
            1
        );
    }
}

#[cfg(unix)]
#[test]
fn lock_permission_errors_are_failures_not_contention() {
    if is_root() {
        return;
    }
    for blocked in ["data/library.db.lock", "data"] {
        let s = Sandbox::new();
        s.run(&["scan".as_ref()], 0);
        let _permissions = RestorePermissions::set(&s.root.join(blocked), 0o400);
        for command in ["scan", "info"] {
            let out = s.run(&[command.as_ref()], 1);
            let error = String::from_utf8_lossy(&out.stderr);
            assert!(error.contains(&std::io::Error::from_raw_os_error(libc::EACCES).to_string()), "{error}");
            assert!(!error.contains("close rosier"), "{error}");
        }
    }
}

#[cfg(unix)]
#[test]
fn lock_directory_creation_errors_are_failures_not_contention() {
    if is_root() {
        return;
    }
    let mut s = Sandbox::new();
    let parent = s.folder("read-only");
    s.db = parent.join("new/library.db");
    let _permissions = RestorePermissions::set(&parent, 0o500);
    let out = s.run(&["scan".as_ref(), "--json".as_ref()], 1);
    let json = String::from_utf8_lossy(&out.stdout);
    assert!(json.contains("\"code\":1"), "{json}");
    assert!(json.contains(&std::io::Error::from_raw_os_error(libc::EACCES).to_string()), "{json}");
    assert!(!json.contains("close rosier"), "{json}");
}

#[cfg(unix)]
#[test]
fn lock_open_errors_are_failures_not_contention() {
    let s = Sandbox::new();
    s.folder("data/library.db.lock");
    let out = s.run(&["scan".as_ref()], 1);
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains(&std::io::Error::from_raw_os_error(libc::EISDIR).to_string()), "{error}");
    assert!(!error.contains("close rosier"), "{error}");
}

#[test]
fn absent_database_and_help_have_no_startup_side_effects() {
    let s = Sandbox::new();
    let info = s.text(&["info".as_ref(), "--json".as_ref()], 0);
    assert!(info.starts_with('{') && info.ends_with("}\n"));
    assert!(info.contains("\"database_status\":\"not created\""));
    assert!(info.contains("\"gui_running\":false"));
    let encoded_path = s.db.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    assert!(info.contains(&format!("\"database\":\"{encoded_path}\"")));
    s.run(&["list".as_ref()], 3);
    let error = s.text(&["list".as_ref(), "--json".as_ref()], 3);
    assert!(error.contains("\"code\":3"));
    let none = s.text(&["scan".as_ref()], 0);
    assert_eq!(none.split_whitespace().collect::<Vec<_>>().join(" "), "PATH ADDED CHANGED MISSING UNREADABLE ERROR");
    for name in ["add", "remove", "list", "scan", "info", "install-desktop"] {
        assert!(s.text(&[name.as_ref(), "--help".as_ref()], 0).contains("Usage: rosier"));
    }
    s.run(&["--version".as_ref()], 0);
    s.run(&["lsit".as_ref()], 2);
    s.run(&["list".as_ref(), "-j".as_ref()], 2);
    let invalid = s.text(&["list".as_ref(), "--json".as_ref(), "--unknown".as_ref()], 2);
    assert!(invalid.contains("\"code\":2"));
    assert_eq!(invalid.lines().count(), 1);
    assert!(!s.db.exists());
    assert!(!s.root.join("cache").exists());
    assert!(!s.root.join("data-home").exists());
    assert!(!s.db.with_file_name("session").exists());
}

#[test]
fn configured_libraries_require_explicit_initialization() {
    let s = Sandbox::new();
    let folder = s.folder("pictures");
    s.run(&[], 1);
    s.run(&["add".as_ref(), folder.as_os_str()], 1);
    assert!(!s.db.exists());
    s.run(&["init".as_ref()], 0);
    let before = s.text(&["info".as_ref(), "--json".as_ref()], 0);
    assert!(before.contains("\"library_id\""));
    s.run(&["init".as_ref()], 1);
    assert_eq!(before, s.text(&["info".as_ref(), "--json".as_ref()], 0));
}

#[test]
fn a_newer_library_is_left_alone_before_the_viewer_or_cli_creates_files() {
    let s = Sandbox::new();
    std::fs::create_dir_all(s.db.parent().unwrap()).unwrap();
    s.conn().execute_batch("PRAGMA journal_mode=WAL; PRAGMA user_version=99").unwrap();
    let before = std::fs::read(&s.db).unwrap();
    s.run(&[], 1);
    for command in ["info", "scan", "init"] {
        s.run(&[command.as_ref()], 1);
    }
    assert_eq!(std::fs::read(&s.db).unwrap(), before);
    assert_eq!(std::fs::read_dir(s.db.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn library_round_trip_and_dry_run_counts() {
    let s = Sandbox::initialized();
    let folder = s.folder("photos");
    std::fs::write(folder.join("a.jpg"), b"a").unwrap();
    std::fs::write(folder.join("b.mp4"), b"b").unwrap();
    s.run(&["add".as_ref(), folder.as_os_str()], 0);
    let list = s.text(&["list".as_ref(), "--json".as_ref()], 0);
    assert!(list.contains("\"present\":0,\"missing\":0")); // Registration does not scan.
    s.run(&["add".as_ref(), folder.as_os_str()], 0);
    let scan = s.text(&["scan".as_ref(), folder.as_os_str(), "--json".as_ref()], 0);
    assert!(scan.contains("\"added\":2,\"changed\":0,\"missing\":0"));
    let c = s.conn();
    c.execute_batch(
        "INSERT INTO rating SELECT id, 4 FROM item;
        INSERT INTO playlist VALUES (1, 'favorites', 0);
        INSERT INTO playlist_item SELECT 1, id, id FROM item;
        INSERT INTO watch (item_id, duration, position, at) SELECT id, 30, 5, 1 FROM item WHERE kind=1;
        INSERT INTO heat SELECT id, x'00000000' FROM item WHERE kind=1;
        INSERT INTO tag (name) VALUES ('owl'), ('bear');
        INSERT INTO item_tag SELECT id, name FROM item, tag WHERE kind=0;
        INSERT INTO hidden_item SELECT id FROM item WHERE kind=0;",
    )
    .unwrap();
    let dry = s.text(&["remove".as_ref(), "--dry-run".as_ref(), folder.as_os_str()], 0);
    assert!(dry.contains("RATINGS") && dry.contains("WATCH_RECORDS"));
    let row: Vec<_> = dry.lines().nth(1).unwrap().split_whitespace().collect();
    assert_eq!(&row[row.len() - 8..], &["2", "2", "2", "1", "1", "1", "1", "true"]);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM item", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    std::fs::remove_file(folder.join("a.jpg")).unwrap();
    std::fs::write(folder.join("b.mp4"), b"changed").unwrap();
    let scan = s.text(&["scan".as_ref(), "--json".as_ref()], 0);
    assert!(scan.contains("\"added\":0,\"changed\":1,\"missing\":1"));
    assert!(s.text(&["list".as_ref(), "--json".as_ref()], 0).contains("\"present\":1,\"missing\":1"));
    let info = s.text(&["info".as_ref(), "--json".as_ref()], 0);
    for field in ["\"sources\":1", "\"items\":2", "\"images\":1", "\"videos\":1", "\"favorites\":2", "\"ratings\":2"] {
        assert!(info.contains(field), "{info}");
    }
    s.run(&["remove".as_ref(), folder.as_os_str()], 0);
    for table in ["source", "item", "rating", "playlist_item", "watch", "heat"] {
        assert_eq!(c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }
    assert!(folder.join("b.mp4").exists());
    assert_eq!(s.text(&["list".as_ref(), "--json".as_ref()], 0), "[]\n");
    s.run(&["remove".as_ref(), folder.as_os_str()], 3);
    s.run(&["scan".as_ref(), folder.as_os_str()], 3);
}

#[test]
fn locks_block_writers_but_allow_inspection() {
    let s = Sandbox::initialized();
    let folder = s.folder("photos");
    s.run(&["add".as_ref(), folder.as_os_str()], 0);
    let first = s.lock();
    first.lock_shared().unwrap();
    let second = s.lock();
    second.try_lock_shared().unwrap(); // Multiple GUIs still work.
    for name in ["add", "remove", "scan"] {
        let out = s.run(&[name.as_ref(), folder.as_os_str()], 4);
        assert!(String::from_utf8_lossy(&out.stderr).contains("close rosier"));
    }
    s.run(&["remove".as_ref(), "--dry-run".as_ref(), folder.as_os_str()], 4);
    // Whatever else is wrong. Without it, the folder that is not there is named.
    let both = ["add".as_ref(), folder.as_os_str(), "Offline".as_ref()];
    s.run(&both, 4);
    s.run(&["list".as_ref()], 0);
    assert!(s.text(&["info".as_ref(), "--json".as_ref()], 0).contains("\"gui_running\":true"));
    drop(first);
    drop(second);
    assert!(String::from_utf8_lossy(&s.run(&both, 1).stderr).contains("Offline"));
    let writer = s.lock();
    writer.lock().unwrap();
    s.run(&["scan".as_ref()], 4);
    // The viewer waits for the writer instead (unit test in cli.rs).
    assert!(s.text(&["info".as_ref(), "--json".as_ref()], 0).contains("\"gui_running\":false"));
    drop(writer);
    s.run(&["scan".as_ref()], 0);
}

#[test]
fn sqlite_busy_has_exit_code_four() {
    let s = Sandbox::initialized();
    let folder = s.folder("photos");
    s.run(&["add".as_ref(), folder.as_os_str()], 0);
    let c = s.conn();
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    s.run(&["remove".as_ref(), folder.as_os_str()], 4);
    s.run(&["list".as_ref()], 0);
}

#[test]
fn offline_sources_are_preserved_and_can_be_removed() {
    let s = Sandbox::initialized();
    let a = s.folder("offline");
    let b = s.folder("online");
    std::fs::write(a.join("photo.jpg"), b"a").unwrap();
    s.run(&["add".as_ref(), a.as_os_str(), b.as_os_str()], 0);
    s.run(&["scan".as_ref()], 0);
    std::fs::rename(&a, s.root.join("unmounted")).unwrap();
    std::fs::write(b.join("new.jpg"), b"b").unwrap();
    let scan = s.text(&["scan".as_ref(), "--json".as_ref()], 0);
    assert_eq!(scan.lines().count(), 1);
    // A disk taken out: its items go missing (kept, hidden) until it is back.
    assert!(scan.contains("\"added\":0,\"changed\":0,\"missing\":1"));
    assert!(scan.contains("\"added\":1,\"changed\":0,\"missing\":0"));
    assert_eq!(s.conn().query_row("SELECT COUNT(*) FROM item WHERE missing=0", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert_eq!(s.conn().query_row("SELECT COUNT(*) FROM item", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    s.run(&["remove".as_ref(), a.as_os_str()], 0);
}

#[test]
fn source_replaced_by_a_regular_file_still_marks_items_missing() {
    let s = Sandbox::initialized();
    let source = s.folder("photos");
    std::fs::write(source.join("a.jpg"), b"a").unwrap();
    s.run(&["add".as_ref(), source.as_os_str()], 0);
    s.run(&["scan".as_ref()], 0);
    std::fs::remove_dir_all(&source).unwrap();
    std::fs::write(&source, b"not a directory").unwrap();
    let json = s.text(&["scan".as_ref(), "--json".as_ref()], 0);
    assert!(json.contains("\"missing\":1,\"unreadable\":0"), "{json}");
    assert_eq!(
        s.conn().query_row("SELECT COUNT(*) FROM item WHERE missing!=0", [], |r| r.get::<_, i64>(0)).unwrap(),
        1
    );
}

#[test]
fn parent_registration_preserves_records_and_targets_are_exact() {
    let s = Sandbox::initialized();
    let child = s.folder("parent/child");
    let parent = child.parent().unwrap();
    std::fs::write(child.join("a.jpg"), b"a").unwrap();
    s.run(&["add".as_ref(), child.as_os_str()], 0);
    s.run(&["scan".as_ref()], 0);
    s.conn().execute_batch("INSERT INTO rating SELECT id, 5 FROM item").unwrap();
    s.run(&["add".as_ref(), parent.as_os_str()], 0);
    assert_eq!(s.conn().query_row("SELECT COUNT(*) FROM rating", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    s.run(&["remove".as_ref(), child.as_os_str()], 3);
    s.run(&["scan".as_ref(), child.as_os_str()], 3);
    let absent = s.root.join("absent");
    s.run(&["remove".as_ref(), parent.as_os_str(), absent.as_os_str()], 3);
    assert_eq!(s.conn().query_row("SELECT COUNT(*) FROM source", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    s.run(&["add".as_ref(), absent.as_os_str()], 1);
}

#[cfg(unix)]
#[test]
fn unreadable_subfolder_keeps_its_items_and_the_rest_is_indexed() {
    let s = Sandbox::initialized();
    let folder = s.folder("photos");
    let child = s.folder("photos/private");
    std::fs::write(child.join("a.jpg"), b"a").unwrap();
    s.run(&["add".as_ref(), folder.as_os_str()], 0);
    s.run(&["scan".as_ref()], 0);
    std::fs::write(folder.join("new.jpg"), b"new").unwrap();
    let permissions = RestorePermissions::set(&child, 0);
    if std::fs::read_dir(&child).is_ok() {
        // Root can read mode 000; metadata injection is tested separately.
        return;
    }
    let result = s.run(&["scan".as_ref(), "--json".as_ref()], 0);
    drop(permissions);
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("\"added\":1,\"changed\":0,\"missing\":0,\"unreadable\":1")
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("could not read"));
    assert_eq!(s.conn().query_row("SELECT COUNT(*) FROM item WHERE missing=0", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
}

#[cfg(unix)]
#[test]
fn paths_with_controls_and_non_utf8_round_trip_and_symlinks_share_locks() {
    use std::os::unix::{ffi::OsStringExt, fs::symlink};
    let s = Sandbox::initialized();
    let folder = s.folder("photos\n\t\x1b");
    s.run(&["add".as_ref(), folder.as_os_str()], 0);
    let list = s.text(&["list".as_ref()], 0);
    assert_eq!(list.lines().count(), 2);
    assert!(list.contains("photos\\n\\t\\u001b"));
    let json = s.text(&["list".as_ref(), "--json".as_ref()], 0);
    assert_eq!(json.lines().count(), 1);
    assert!(json.contains("photos\\n\\t\\u001b"));
    let alias = s.root.join("alias.db");
    symlink(&s.db, &alias).unwrap();
    let lock = s.lock();
    lock.lock_shared().unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_rosier")).arg("scan").env("ROSIER_DB", &alias).output().unwrap();
    assert_eq!(result.status.code(), Some(4));
    drop(lock);
    // Linux file systems take any bytes; APFS refuses names that are not UTF-8.
    let bytes = s.root.join(std::ffi::OsString::from_vec(b"nonutf8-\xff".to_vec()));
    if std::fs::create_dir(&bytes).is_ok() {
        s.run(&["add".as_ref(), bytes.as_os_str()], 0);
        s.run(&["scan".as_ref(), bytes.as_os_str()], 0);
        s.run(&["remove".as_ref(), bytes.as_os_str()], 0);
    }
}

#[test]
fn cache_counts_and_read_only_schema_errors() {
    let s = Sandbox::new();
    let cache = s.folder("cache/rosier/square-320");
    std::fs::write(cache.join("one"), b"abc").unwrap();
    std::fs::write(cache.join("two"), b"12345").unwrap();
    let info = s.text(&["info".as_ref(), "--json".as_ref()], 0);
    assert!(info.contains("\"cache_files\":2,\"cache_bytes\":8"));
    assert!(cache.join("one").exists(), "inspection must not clean old caches");
    assert!(!s.db.exists());
    std::fs::create_dir_all(s.db.parent().unwrap()).unwrap();
    let c = s.conn(); // Empty SQLite database, not initialized by rosier.
    s.run(&["list".as_ref()], 1);
    s.run(&["info".as_ref()], 1);
    assert_eq!(c.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

/// A folder a viewer shows in private mode is not in the list, which another
/// program or person reads.
#[test]
fn list_leaves_out_a_private_folder() {
    let s = Sandbox::initialized();
    let (open, secret) = (s.folder("open"), s.folder("secret"));
    s.run(&["add".as_ref(), open.as_os_str(), secret.as_os_str()], 0);
    assert!(s.text(&["list".as_ref()], 0).contains("secret"));
    s.conn().execute("UPDATE source SET private = 1 WHERE CAST(path AS TEXT) LIKE '%secret'", []).unwrap();
    let list = s.text(&["list".as_ref(), "--json".as_ref()], 0);
    assert!(list.contains("open") && !list.contains("secret"), "{list}");
    std::fs::write(secret.join("a.jpg"), b"a").unwrap();
    let scan = s.text(&["scan".as_ref(), "--json".as_ref()], 0);
    assert!(scan.contains("open") && !scan.contains("secret"), "{scan}");
    assert_eq!(s.conn().query_row("SELECT COUNT(*) FROM item", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

/// Whoever reads what a command says may stop, which is no failure of the command.
#[test]
fn nobody_reading_the_answer_is_no_failure() {
    let s = Sandbox::initialized();
    let folder = s.folder("photos");
    s.run(&["add".as_ref(), folder.as_os_str()], 0);
    for (args, code) in [(vec!["scan", "--json"], 0), (vec!["list", "x"], 2)] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = Command::new(env!("CARGO_BIN_EXE_rosier"))
            .args(args)
            .env("ROSIER_DB", &s.db)
            .env("HOME", &s.root)
            .env("XDG_CACHE_HOME", s.root.join("cache"))
            .stdout(writer)
            .stderr(std::process::Stdio::piped())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.code() == Some(code) && !said.contains("panicked"), "{:?}: {said}", out.status);
    }
}

/// The database of a rosier from before tags is counted as it is, and not changed.
#[test]
fn commands_that_only_look_read_an_older_database() {
    let s = Sandbox::initialized();
    let folder = s.folder("photos");
    std::fs::write(folder.join("a.jpg"), b"a").unwrap();
    s.run(&["add".as_ref(), folder.as_os_str()], 0);
    s.conn().execute_batch("DROP TABLE item_tag; DROP TABLE tag; DROP TABLE search;").unwrap();
    assert!(s.text(&["info".as_ref(), "--json".as_ref()], 0).contains("\"tags\":0"));
    s.run(&["remove".as_ref(), "--dry-run".as_ref(), folder.as_os_str()], 0);
    let there: i64 =
        s.conn().query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'tag'", [], |r| r.get(0)).unwrap();
    assert_eq!(there, 0);
}
