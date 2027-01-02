//! On-disk compatibility. See docs/decisions/0003-shared-library.md.
use std::path::Path;

use anyhow::{Context, Result, ensure};
use rosier_core::LibraryId;
use rusqlite::{Connection, MAIN_DB, OpenFlags, TransactionBehavior, config::DbConfig};

use super::{Store, path_blob};

// These two counters advance independently. Cleanup can be delayed by a reader.
const SCHEMA_VERSION: i64 = 2;
pub(super) const CLEAN: i64 = 5;
const TABLES: &str = include_str!("schema.sql");
const SETTINGS: &str = "PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;";

/// A library that a newer rosier wrote, which this one does not read. Nothing is written to it.
#[derive(Debug)]
pub struct Unsupported(String);

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unsupported {}

struct State {
    user: i64,
    schema: i64,
    id: Option<LibraryId>,
}

impl State {
    fn read(sql: &Connection) -> Result<Self> {
        let user = sql.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if !(0..=CLEAN).contains(&user) {
            return Err(Unsupported(format!("unsupported Rosier user_version {user}")).into());
        }
        let meta: bool =
            sql.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'library')", [], |r| r.get(0))?;
        let (schema, id) = if meta {
            let (version, id): (i64, [u8; 16]) =
                sql.query_row("SELECT version, id FROM library WHERE one = 1", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            if !(1..=SCHEMA_VERSION).contains(&version) {
                return Err(Unsupported(format!("unsupported Rosier schema {version}")).into());
            }
            (version, Some(LibraryId(id)))
        } else {
            (0, None)
        };
        Ok(Self { user, schema, id })
    }

    fn needs_migration(&self) -> bool {
        self.schema < SCHEMA_VERSION || self.user < 4
    }
}

/// SQLite can create -wal and -shm even on a read-only open. When the main
/// file stands alone, reject future versions before SQLite creates either.
/// Never use an immutable view to serve data or decide to migrate. The normal
/// connection rechecks the version including any concurrent writer's WAL.
fn probe(path: &Path) -> Result<bool> {
    for suffix in ["-wal", "-journal"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        if Path::new(&sidecar).try_exists()? {
            return Ok(false);
        }
    }
    // Escape URI delimiters as well as arbitrary native path bytes.
    use std::fmt::Write as _;
    let mut uri = String::from("file:");
    for &byte in path_blob(path) {
        if byte.is_ascii_alphanumeric() || b"/.-_".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            write!(uri, "%{byte:02X}")?;
        }
    }
    uri.push_str("?immutable=1");
    let probe = Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
    State::read(&probe)?;
    Ok(true)
}

/// Check compatibility before creating even the desktop's lock and session files.
pub fn check_version(path: &Path) -> Result<()> {
    let path = path.canonicalize()?;
    if !probe(&path)? {
        let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        State::read(&reader)?;
    }
    Ok(())
}

fn writable(path: &Path) -> Result<Connection> {
    // Keep rusqlite's NO_MUTEX. Each Store owns its connection and cannot be
    // shared across threads. SQLite's serialized mode locks every column read.
    let sql = Connection::open_with_flags(path, OpenFlags::default() - OpenFlags::SQLITE_OPEN_CREATE)?;
    // SQLite may fall back to read-only even with READ_WRITE.
    if sql.is_readonly(MAIN_DB)? {
        // Keep pending saves queued if the owner temporarily loses write access.
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "database is read-only").into());
    }
    Ok(sql)
}

fn wal(sql: &Connection) -> Result<()> {
    let mode: String = sql.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    ensure!(mode == "wal", "could not enable WAL");
    Ok(())
}

/// Initialize a new library. Publish the complete database without overwriting
/// an existing file, even when another process is starting at the same time.
pub fn initialize(path: &Path) -> Result<Store> {
    let path = std::path::absolute(path)?;
    ensure!(!path.try_exists()?, "library already exists at {}", path.display());
    let dir = path.parent().context("library path has no parent")?;
    std::fs::create_dir_all(dir)?;
    let file = tempfile::Builder::new().prefix(".rosier-init-").tempfile_in(dir)?;
    {
        let mut sql = writable(file.path())?;
        // Nobody sees the file before it is whole: it is synced once below, not at each step.
        // On a disk the syncs SQLite makes of a new file took up to 20 ms of the first start.
        sql.pragma_update(None, "synchronous", "OFF")?;
        sql.execute_batch(SETTINGS)?;
        wal(&sql)?;
        let tx = sql.transaction()?;
        install(&tx, CLEAN)?;
        tx.pragma_update(None, "user_version", CLEAN)?;
        tx.commit()?;
        // All of it in the file itself, not left in its log: closing does not say when that fails.
        let busy: bool = sql.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
        ensure!(!busy, "could not write the new library out of its log");
        sql.close().map_err(|(_, err)| err)?;
    }
    // All of it on the disk before it takes the library's name.
    file.as_file().sync_all()?;
    file.persist_noclobber(&path).with_context(|| format!("initializing {}", path.display()))?;
    open(&path)
}

/// Open an existing library for writing. Never create files in place of a missing library.
pub fn open(path: &Path) -> Result<Store> {
    open_with(path, || Ok(())).with_context(|| format!("opening {}", path.display()))
}

fn open_with(path: &Path, before_commit: impl FnOnce() -> Result<()>) -> Result<Store> {
    let path = path.canonicalize()?;
    probe(&path)?;
    let mut sql = writable(&path)?;
    // Even closing a rejected database should not checkpoint a newer writer's WAL.
    sql.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    let mut state = State::read(&sql)?;
    sql.execute_batch(SETTINGS)?;
    if state.needs_migration() {
        let tx = sql.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Another opener may have migrated it while we waited.
        state = State::read(&tx)?;
        if state.needs_migration() {
            ensure!(has_column(&tx, "item", "source_id")?, "not a Rosier library");
            let _private_backup = backup(&path, &tx)?;
            install(&tx, state.user)?;
            state = State::read(&tx)?;
            before_commit()?;
            tx.commit()?;
        }
    }
    sql.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
    wal(&sql)?;
    Ok(Store { sql, path, id: state.id })
}

/// Inspect a library as it stands, including releases without library metadata.
pub fn open_read_only(path: &Path) -> Result<Store> {
    let path = path.canonicalize()?;
    probe(&path)?;
    let sql = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let state = State::read(&sql)?;
    Ok(Store { sql, path, id: state.id })
}

/// VACUUM INTO includes committed WAL pages and omits deleted records. It needs
/// its own reader because the migration holds the write transaction.
fn backup(path: &Path, locked: &Connection) -> Result<Option<Connection>> {
    // A named backup would keep the private session past the viewer's cleanup,
    // even after a crash. Hold a SQLite temporary database until commit instead.
    for table in ["source", "tag"] {
        if has_column(locked, table, "private")?
            && locked.query_row(&format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE private)"), [], |r| r.get(0))?
        {
            use rusqlite::backup::{Backup, StepResult};
            let reader = open_read_only(path)?;
            let mut temporary = Connection::open("")?;
            let result = Backup::new(&reader.sql, &mut temporary)?.step(-1)?;
            ensure!(matches!(result, StepResult::Done), "could not back up private library");
            return Ok(Some(temporary));
        }
    }
    let dir = path.parent().context("library path has no parent")?;
    let file = tempfile::Builder::new()
        .prefix(&format!("rosier-before-v{SCHEMA_VERSION}-"))
        .suffix(".bak")
        .tempfile_in(dir)?;
    copy_library(path, file.path())?;
    file.as_file().sync_all()?;
    file.keep()?;
    Ok(None)
}

/// Copy the committed contents of a library without migrating it.
pub fn copy_library(path: &Path, destination: &Path) -> Result<()> {
    let reader = open_read_only(path)?;
    reader.sql.execute("VACUUM INTO CAST(?1 AS TEXT)", [path_blob(destination)])?;
    Ok(())
}

/// Rewrites the database once if deleted rows may still be in its file. Up to 0.27.0 they were not
/// overwritten.
pub fn clean(conn: &Store) -> Result<()> {
    let version: i64 = conn.sql.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < CLEAN {
        conn.sql.execute_batch("VACUUM")?;
        // While another program reads the database, the next start does it again.
        if empty_log(conn)? {
            conn.sql.pragma_update(None, "user_version", CLEAN)?;
        }
    }
    Ok(())
}

/// Empties the write-ahead log beside the database. Deleted rows stay in it until the last rosier
/// closes, and longer if that one is killed. Returns false when another program was still reading.
pub fn empty_log(conn: &Store) -> Result<bool> {
    let busy: bool = conn.sql.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    Ok(!busy)
}

/// The release schema and additive upgrades share one definition.
fn install(conn: &Connection, version: i64) -> Result<()> {
    conn.execute_batch(TABLES)?;
    add_column(conn, "item", "mtime_ns")?;
    // Whether the source's files were last seen on a device of its own (a
    // mount point), so an empty folder left there reads as a drive out.
    add_column(conn, "source", "mounted")?;
    // How often what the index has of the source changed (see `scan::noting_change`).
    add_column(conn, "source", "changes")?;
    // Folders added in private mode, forgotten when rosier quits or, after
    // a crash, at the next start.
    add_column(conn, "source", "private")?;
    for column in ["color", "turn", "gray", "on_item"] {
        add_column(conn, "board_item", column)?;
    }
    add_column(conn, "watch", "finished")?;
    // These say when they were taken, which rosier could not read up to
    // 0.18.0: those noted as without a date are looked at once more.
    if version < 1 {
        conn.execute_batch(
            "DELETE FROM taken WHERE at = 0 AND item_id IN (SELECT id FROM item
                WHERE lower(substr(CAST(path AS TEXT), -4)) IN ('.cr3', '.raf', '.orf', '.rw2'));
             PRAGMA user_version = 1;",
        )?;
    }
    // What is kept of a prompt has the settings too now, and more generators are
    // known: every picture is looked at once more when something is searched for.
    if version < 4 {
        conn.execute_batch("DELETE FROM prompt; PRAGMA user_version = 4;")?;
    }
    conn.execute(
        "INSERT INTO library (one, version, id) VALUES (1, ?1, randomblob(16))
        ON CONFLICT(one) DO UPDATE SET version = excluded.version",
        [SCHEMA_VERSION],
    )?;
    Ok(())
}

pub(super) fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let asked = "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)";
    Ok(conn.query_row(asked, [table, column], |r| r.get(0))?)
}

fn add_column(conn: &Connection, table: &str, column: &str) -> Result<()> {
    if !has_column(conn, table, column)? {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
