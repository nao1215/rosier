use super::*;
use crate::{boards, bookmarks, favorites, hidden_items, present_items, ratings, sources, tags, watch};
use std::fs;
use std::path::PathBuf;
use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::tempdir;

// An unpaired surrogate on Windows, invalid UTF-8 on Unix.
const BOOK: &[u8] = b"/gallery/\xed\xa0\x80.cbz";

/// Generate a real release file independently of the current schema and writers.
/// Leaving the writer alive keeps the last commits in the WAL for the backup test.
fn previous(path: &Path) -> Connection {
    let sql = Connection::open(path).unwrap();
    sql.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA wal_autocheckpoint=0;").unwrap();
    sql.execute_batch(include_str!("v0.27.0.sql")).unwrap();
    sql.execute_batch(include_str!("sample.sql")).unwrap();
    sql
}

fn check_rows(db: &Store) {
    assert_eq!(sources(db).unwrap()[0].id, 3);
    let entries = present_items(db).unwrap();
    let book = &entries[0];
    assert_eq!(book.id, 7);
    assert_eq!(path_blob(&book.path), BOOK);
    assert!(book.path.to_str().is_none());
    assert_eq!(book.mtime_ns, 123);
    assert_eq!(favorites(db).unwrap(), [7]);
    assert_eq!(ratings(db).unwrap()[&7], 4);
    assert!(tags(db).unwrap()["paper"].contains(&7));
    assert!(hidden_items(db).unwrap().contains(&7));
    assert_eq!(
        watch(db).unwrap()[&7],
        rosier_core::Watch { duration: Some(30.), position: 12.5, at: 17, finished: true }
    );
    assert!(bookmarks(db).unwrap()[&book.path].contains(&12));
    assert_eq!(boards::list(db).unwrap()[0].name, "Desk");
    let rows = boards::load(db, 9, std::convert::identity).unwrap().unwrap();
    let (path, page) = rows.items[0].source.as_ref().unwrap();
    assert_eq!(path.as_ref(), book.path);
    assert_eq!(*page, Some(12));
}

fn backups(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|s| s == "bak"))
        .collect()
}

fn check_settings(db: &Store) {
    let mode: String = db.sql.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(mode, "wal");
    for pragma in ["PRAGMA foreign_keys", "PRAGMA secure_delete"] {
        assert_eq!(db.sql.query_row(pragma, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }
}

#[test]
fn only_explicit_initialization_can_create_a_library() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("new/rosier.db");
    assert!(open(&path).is_err());
    assert!(open_read_only(&path).is_err());
    assert!(!path.parent().unwrap().exists());
    assert!(open(dir.path()).is_err());
    let db = initialize(&path).unwrap();
    check_settings(&db);
    assert_eq!(db.database_path(), path.canonicalize().unwrap());
    let id = db.library_id().unwrap();
    assert_eq!(State::read(&db.sql).unwrap().user, CLEAN);
    drop(db);
    assert!(initialize(&path).is_err());
    let reopened = open(&path).unwrap();
    check_settings(&reopened);
    assert_eq!(reopened.library_id(), Some(id));
    assert_eq!(open_read_only(&path).unwrap().library_id(), Some(id));
    assert!(backups(path.parent().unwrap()).is_empty());
}

#[test]
fn previous_release_and_its_wal_survive_upgrade_cleanup_and_reopen() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rosier.db");
    let writer = previous(&path);
    let reader = open_read_only(&path).unwrap();
    assert_eq!(reader.library_id(), None);
    check_rows(&reader);
    assert!(crate::set_rating(&reader, 7, 5).is_err());
    assert!(!has_column(&writer, "source", "changes").unwrap());
    assert!(backups(dir.path()).is_empty());
    drop(reader);

    let db = open(&path).unwrap();
    check_settings(&db);
    check_rows(&db);
    let id = db.library_id().unwrap();
    assert!(has_column(&writer, "source", "changes").unwrap());
    assert_eq!(State::read(&writer).unwrap().user, 4);
    drop(writer);
    clean(&db).unwrap();
    assert_eq!(State::read(&db.sql).unwrap().user, CLEAN);
    drop(db);
    for db in [open(&path).unwrap(), open_read_only(&path).unwrap()] {
        assert_eq!(db.library_id(), Some(id));
        check_rows(&db);
    }
    let copies = backups(dir.path());
    assert_eq!(copies.len(), 1);
    let copy = open_read_only(&copies[0]).unwrap();
    assert_eq!(copy.library_id(), None);
    assert!(!has_column(&copy.sql, "source", "changes").unwrap());
    check_rows(&copy);
}

#[test]
fn a_pre_extraction_library_already_cleaned_stays_clean() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rosier.db");
    drop(previous(&path));
    let sql = writable(&path).unwrap();
    sql.execute_batch(
        "ALTER TABLE source ADD COLUMN changes INTEGER NOT NULL DEFAULT 0;
                       UPDATE source SET changes=42; PRAGMA user_version=5;",
    )
    .unwrap();
    drop(sql);
    let db = open(&path).unwrap();
    assert_eq!(State::read(&db.sql).unwrap().user, CLEAN);
    assert_eq!(db.sql.query_row("SELECT changes FROM source", [], |r| r.get::<_, i64>(0)).unwrap(), 42);
    check_rows(&db);
}

#[test]
fn interruption_rolls_back_schema_and_data_together() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rosier.db");
    drop(previous(&path));
    let result = open_with(&path, || {
        assert_eq!(backups(dir.path()).len(), 1);
        anyhow::bail!("interrupted")
    });
    assert_eq!(result.err().unwrap().to_string(), "interrupted");
    let old = writable(&path).unwrap();
    assert!(!has_column(&old, "source", "changes").unwrap());
    let state = State::read(&old).unwrap();
    assert_eq!(state.user, 4);
    assert!(state.id.is_none());
    old.execute("UPDATE source SET added=2", []).unwrap();
    check_rows(&open_read_only(&path).unwrap());
    check_rows(&open(&path).unwrap());
}

#[test]
fn two_writers_migrate_once() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rosier.db");
    drop(previous(&path));
    let started = Barrier::new(2);
    let migrations = AtomicUsize::new(0);
    let migrate = || {
        started.wait();
        open_with(&path, || {
            migrations.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .unwrap()
        .library_id()
        .unwrap()
    };
    std::thread::scope(|scope| {
        let first = scope.spawn(migrate);
        assert_eq!(migrate(), first.join().unwrap());
    });
    assert_eq!(migrations.load(Ordering::SeqCst), 1);
    assert_eq!(backups(dir.path()).len(), 1);
    check_rows(&open(&path).unwrap());
}

#[test]
fn newer_files_are_refused_before_wal_or_migration() {
    for mode in ["DELETE", "WAL"] {
        for change in ["UPDATE library SET version=999", "PRAGMA user_version=6"] {
            let dir = tempdir().unwrap();
            let path = dir.path().join("rosier.db");
            let db = initialize(&path).unwrap();
            db.sql.pragma_update(None, "journal_mode", mode).unwrap();
            db.sql.execute_batch(change).unwrap();
            drop(db);
            let before = fs::read(&path).unwrap();
            assert!(open(&path).is_err());
            assert!(open_read_only(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), before);
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }
}

#[test]
fn a_private_source_is_not_left_in_a_backup() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rosier.db");
    previous(&path).execute("UPDATE source SET private=1", []).unwrap();
    let db = open(&path).unwrap();
    crate::forget_private_sources(&db).unwrap();
    assert!(sources(&db).unwrap().is_empty());
    assert!(backups(dir.path()).is_empty());
}

#[test]
fn a_newer_version_in_the_log_is_neither_ignored_nor_checkpointed() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("rosier.db");
    let db = initialize(&path).unwrap();
    db.sql.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).unwrap();
    db.sql.execute("UPDATE library SET version=999", []).unwrap();
    drop(db);
    let wal = dir.path().join("rosier.db-wal");
    let old = fs::read(&path).unwrap();
    let log = fs::read(&wal).unwrap();
    assert!(!log.is_empty());
    assert!(open(&path).is_err());
    assert!(open_read_only(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), old);
    assert_eq!(fs::read(&wal).unwrap(), log);
    assert!(backups(dir.path()).is_empty());
}

#[test]
fn an_existing_non_library_is_never_initialized_in_place() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("other #100%.db");
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch("CREATE TABLE files(id INTEGER PRIMARY KEY)").unwrap();
    drop(sql);
    let before = fs::read(&path).unwrap();
    assert!(open(&path).is_err());
    assert!(initialize(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(backups(dir.path()).is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn a_non_utf8_library_path_is_used_for_the_probe_and_backup_too() {
    use std::os::unix::ffi::OsStrExt as _;
    let dir = tempdir().unwrap();
    let parent = dir.path().join(std::ffi::OsStr::from_bytes(b"folder?#%\xff"));
    fs::create_dir(&parent).unwrap();
    let path = parent.join("rosier.db");
    drop(previous(&path));
    check_rows(&open(&path).unwrap());
    check_rows(&open_read_only(&backups(&parent)[0]).unwrap());
}

#[cfg(unix)]
#[test]
fn a_read_only_disk_keeps_pending_saves_retryable() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempdir().unwrap();
    let path = dir.path().join("rosier.db");
    let id = initialize(&path).unwrap().library_id();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
    // A privileged test runner may still have write access.
    if fs::OpenOptions::new().write(true).open(&path).is_ok() {
        return;
    }
    let error = open(&path).err().unwrap();
    assert!(crate::retryable(&error), "{error:#}");
    assert_eq!(open_read_only(&path).unwrap().library_id(), id);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(open(&path).unwrap().library_id(), id);
}

#[test]
fn v1_upgrades_once_preserving_identity_and_cleanup_progress() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("library.db");
    let db = initialize(&path).unwrap();
    let id = db.library_id();
    db.sql.execute_batch("DROP TABLE mark_revision; UPDATE library SET version=1; PRAGMA user_version=4").unwrap();
    drop(db);
    let reader = open_read_only(&path).unwrap();
    assert_eq!(reader.library_id(), id);
    assert!(!has_column(&reader.sql, "mark_revision", "revision").unwrap());
    let db = open(&path).unwrap();
    assert_eq!(State::read(&db.sql).unwrap().user, 4);
    assert_eq!(db.library_id(), id);
    assert!(has_column(&db.sql, "mark_revision", "revision").unwrap());
    assert_eq!(open(&path).unwrap().library_id(), id);
    assert_eq!(backups(dir.path()).len(), 1);
}

#[test]
fn v2_gets_empty_authentication_tables_without_provisioning_an_owner() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("library.db");
    let db = initialize(&path).unwrap();
    let id = db.library_id();
    db.sql
        .execute_batch(
            "DROP TABLE server_session; DROP TABLE server_owner; DROP TABLE server_audit;
                          DROP TABLE server_recovery; UPDATE library SET version=2",
        )
        .unwrap();
    drop(db);
    let db = open(&path).unwrap();
    assert_eq!(db.library_id(), id);
    assert!(crate::server::owner(&db).unwrap().is_none());
    assert!(crate::server::devices(&db).unwrap().is_empty());
    assert_eq!(backups(dir.path()).len(), 1);
}
