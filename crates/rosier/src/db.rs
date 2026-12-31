//! The library index, in one SQLite file under the user's data dir.
//!
//! It holds which folders are sources and what files they hold, and what rosier
//! learned or was told about each file (favorites, stars, hidden files, where a
//! video or book was left, dates taken, shapes, turns, bookmarks and page
//! layouts). rosier never writes the media files themselves.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use rayon::slice::ParallelSliceMut as _;
use rusqlite::{Connection, OptionalExtension as _, params};

use rosier_media::media::{self, Entry, Kind, Version};

pub mod boards;
mod learned;
mod marks;
mod places;
mod removal;
mod scan;

#[cfg(test)]
pub use removal::remove_source_at;
use removal::{BY_PATH, forget_content, forget_replaced, put_public_marks_by};
pub use removal::{forget_private_source, forget_private_sources, remove_source};

#[cfg(test)]
pub use learned::set_taken;
pub use learned::{
    forget_prompts, prompts, set_duration_if_unchanged, set_prompt_if_unchanged, set_shape_if_unchanged,
    set_taken_if_unchanged, shapes, taken,
};

#[cfg(test)]
pub use places::set_shift;
pub use places::{
    Watch, bookmarks, change_shift, crops, heat, layouts, loops, most_watched, recent, set_bookmark, set_crop,
    set_heat, set_layout, set_loop, set_position, set_recent, set_turn, set_unfinished, shifts, turns, watch,
};

pub use marks::{
    Marked, change_searches, change_tags, favorites, forget_private_tag, hidden_items, marked, private_tags, ratings,
    searches, set_favorite, set_hidden_item, set_rating, tags,
};
#[cfg(test)]
pub(crate) use scan::sync_source_with;
#[cfg(test)]
pub(crate) use scan::{Look, look, write_look};
pub use scan::{SyncStats, add_file, folders_in_case, folders_moved, same_set, sync_source};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS source (
    id    INTEGER PRIMARY KEY,
    path  BLOB NOT NULL UNIQUE,
    added INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS item (
    id        INTEGER PRIMARY KEY,
    source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE,
    path      BLOB NOT NULL UNIQUE,
    kind      INTEGER NOT NULL,
    size      INTEGER NOT NULL,
    mtime     INTEGER NOT NULL,
    -- Not 0 when the last scan did not find the file: 1 when its source
    -- folder was there (deleted), 2 when it was not (a drive taken out).
    -- Kept so playlists can show it as missing instead of losing it.
    missing   INTEGER NOT NULL DEFAULT 0,
    -- The nanoseconds of mtime (see Entry::mtime_ns); added after 0.10.2, so
    -- 0 in rows indexed before it until the next scan reads them.
    mtime_ns  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS item_source ON item(source_id);
-- The highest number of an item deleted. New ones go on from there, as another
-- rosier may still have marks for the file that had it.
CREATE TABLE IF NOT EXISTS last_gone (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    id  INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS item_gone AFTER DELETE ON item BEGIN
    INSERT INTO last_gone (one, id) VALUES (1, OLD.id)
        ON CONFLICT(one) DO UPDATE SET id = MAX(id, excluded.id);
END;
-- The same for the folders of the library. A question about one that was taken out is not
-- answered for another.
CREATE TABLE IF NOT EXISTS last_source_gone (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    id  INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS source_gone AFTER DELETE ON source BEGIN
    INSERT INTO last_source_gone (one, id) VALUES (1, OLD.id)
        ON CONFLICT(one) DO UPDATE SET id = MAX(id, excluded.id);
END;
-- How many files were renamed, which no sum over the files tells.
CREATE TABLE IF NOT EXISTS case_renames (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    n   INTEGER NOT NULL
);
-- Folders inside a source that the user chose to hide (files untouched).
CREATE TABLE IF NOT EXISTS excluded (
    path BLOB PRIMARY KEY
);
-- Files the user hid from the library one by one (files untouched).
CREATE TABLE IF NOT EXISTS hidden_item (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE
);
-- What rosier knows about each video: its length (read once in the
-- background, for the tiles) and where the user stopped watching it. For a
-- book, its page count and the first page shown where the user stopped.
CREATE TABLE IF NOT EXISTS watch (
    item_id  INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    duration REAL,
    position REAL NOT NULL DEFAULT 0,
    -- When the position was saved (seconds since the epoch).
    at       INTEGER NOT NULL DEFAULT 0,
    -- 1 once a book was read to its end.
    finished INTEGER NOT NULL DEFAULT 0
);
-- Folders below a source where another drive was mounted when its files were
-- last seen. While it is out, its files are away, not deleted.
CREATE TABLE IF NOT EXISTS drive (
    source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE,
    path      BLOB NOT NULL,
    PRIMARY KEY (source_id, path)
);
-- Folders inside one added in private mode that the user added for good. They
-- become sources when that one is forgotten.
CREATE TABLE IF NOT EXISTS kept_folder (
    path BLOB PRIMARY KEY
);
-- Seconds watched in each stretch of a video (little-endian f32s).
CREATE TABLE IF NOT EXISTS heat (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    bins    BLOB NOT NULL
);
-- The A-B loop the user set in a video, in seconds.
CREATE TABLE IF NOT EXISTS ab_loop (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    a       REAL NOT NULL,
    b       REAL NOT NULL
);
-- Stars the user gave a file (1 to 5; no row is unrated).
CREATE TABLE IF NOT EXISTS rating (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    stars   INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5)
);
-- When each picture was taken, read once from its Exif (seconds since 1970
-- on the camera's clock; 0: it has no date).
CREATE TABLE IF NOT EXISTS taken (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    at      INTEGER NOT NULL
);
-- Width and height of each picture as shown (turned by its Exif), read
-- from its header for the justified grid (0, 0: the header did not say).
CREATE TABLE IF NOT EXISTS shape (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    w       INTEGER NOT NULL,
    h       INTEGER NOT NULL
);
-- What the search compares of the prompt and settings an AI image generator
-- wrote into each picture or video (crate::query::Made, empty: it has none).
-- Filled only while prompts are searched.
CREATE TABLE IF NOT EXISTS prompt (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    text    TEXT NOT NULL
);
-- Book view per folder or book (rosier_media::book::Layout as bits). A folder
-- without a row is shown one item at a time.
CREATE TABLE IF NOT EXISTS book_layout (
    path BLOB PRIMARY KEY,
    bits INTEGER NOT NULL
);
-- Whether a book's pages show without their margins, where the user said so for
-- that book. The others follow the setting.
CREATE TABLE IF NOT EXISTS book_crop (
    path BLOB PRIMARY KEY,
    crop INTEGER NOT NULL
);
-- Pictures the user turned, in quarter turns clockwise (1 to 3). 4 more is mirrored
-- after that.
CREATE TABLE IF NOT EXISTS turn (
    path    BLOB PRIMARY KEY,
    quarter INTEGER NOT NULL
);
-- Pages of a book the user bookmarked (from 0).
CREATE TABLE IF NOT EXISTS bookmark (
    path BLOB NOT NULL,
    page INTEGER NOT NULL,
    PRIMARY KEY (path, page)
);
-- Pages of a book the user set alone in a spread, shifting the pairs after
-- them, and those to skip (comma separated, from 0); kept for the file of that size and
-- modification time only.
CREATE TABLE IF NOT EXISTS book_shift (
    path  BLOB PRIMARY KEY,
    size     INTEGER NOT NULL,
    mtime    INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL,
    pages    TEXT NOT NULL
);
-- Colors the user gave folders on Windows and Linux, in the order they
-- were put on (on macOS they are the folders' Finder tags).
CREATE TABLE IF NOT EXISTS folder_color (
    path  BLOB NOT NULL,
    color INTEGER NOT NULL CHECK (color BETWEEN 1 AND 7),
    PRIMARY KEY (path, color)
);
-- Folders and books opened, and when last (milliseconds since 1970).
CREATE TABLE IF NOT EXISTS recent (
    path BLOB PRIMARY KEY,
    at   INTEGER NOT NULL
);
-- Boards, on which pictures lie where the user put them.
CREATE TABLE IF NOT EXISTS board (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    name   TEXT NOT NULL,
    -- When it was shown last (milliseconds since 1970).
    used   INTEGER NOT NULL,
    x      REAL NOT NULL DEFAULT 0,
    y      REAL NOT NULL DEFAULT 0,
    zoom   REAL NOT NULL DEFAULT 1,
    locked INTEGER NOT NULL DEFAULT 0
);
-- What lies on each, `z` from the back to the front. A sticky note has no path. The
-- size and time are the file's when it was put there.
CREATE TABLE IF NOT EXISTS board_item (
    board_id INTEGER NOT NULL REFERENCES board(id) ON DELETE CASCADE,
    id       INTEGER NOT NULL,
    z        INTEGER NOT NULL,
    path     BLOB,
    page     INTEGER,
    size     INTEGER,
    mtime    INTEGER,
    mtime_ns INTEGER,
    x        REAL NOT NULL,
    y        REAL NOT NULL,
    w        REAL NOT NULL,
    h        REAL NOT NULL,
    note     TEXT NOT NULL DEFAULT '',
    color    INTEGER NOT NULL DEFAULT 0,
    turn     INTEGER NOT NULL DEFAULT 0,
    gray     INTEGER NOT NULL DEFAULT 0,
    -- The picture a note is stuck on, or 0.
    on_item  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (board_id, id)
);
-- The user's own tags, by name. One made in private mode goes with the mode, unless
-- a file that stays has it.
CREATE TABLE IF NOT EXISTS tag (
    name    TEXT PRIMARY KEY,
    private INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS item_tag (
    item_id INTEGER NOT NULL REFERENCES item(id) ON DELETE CASCADE,
    tag     TEXT NOT NULL REFERENCES tag(name) ON UPDATE CASCADE ON DELETE CASCADE,
    PRIMARY KEY (item_id, tag)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS item_tag_tag ON item_tag(tag);
-- Searches the user keeps, with the filters for kind and orientation as numbers.
CREATE TABLE IF NOT EXISTS search (
    name        TEXT PRIMARY KEY,
    text        TEXT NOT NULL,
    kind        INTEGER NOT NULL,
    orientation INTEGER NOT NULL,
    used        INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS playlist (
    id      INTEGER PRIMARY KEY,
    name    TEXT NOT NULL UNIQUE,
    created INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS playlist_item (
    playlist_id INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE,
    item_id     INTEGER NOT NULL REFERENCES item(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, item_id)
);
-- Deleting an item looks its rows here up by item alone. Without this, a
-- folder taken out read every favorite once per file in it.
CREATE INDEX IF NOT EXISTS playlist_item_item ON playlist_item(item_id);
-- A folder renamed looks each of its files up on the boards.
CREATE INDEX IF NOT EXISTS board_item_path ON board_item(path);
";

/// Opens the database at `path`, creating it and its tables if needed.
/// Every open checks the tables, because the file may have been replaced
/// since the last one (by an older database, for one).
pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
    // Deleted rows are overwritten. SQLite would leave them in the file, and with them the names
    // of what private mode forgot.
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;")?;
    // A new one is made in one go: each table on its own waits for the disk.
    let new: bool = conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM sqlite_master)", [], |r| r.get(0))?;
    if new {
        conn.execute_batch("BEGIN IMMEDIATE")?;
    }
    conn.execute_batch(SCHEMA)?;
    migrate(&conn)?;
    if new {
        conn.execute_batch(&format!("PRAGMA user_version = {CLEAN}; COMMIT"))?;
    }
    Ok(conn)
}

/// The version of a database with no deleted rows left in its file.
const CLEAN: i64 = 5;

/// Rewrites the database once if deleted rows may still be in its file. Up to 0.27.0 they were not
/// overwritten.
pub fn clean(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < CLEAN {
        conn.execute_batch("VACUUM")?;
        // While another program reads the database, the next start does it again.
        if empty_log(conn)? {
            conn.pragma_update(None, "user_version", CLEAN)?;
        }
    }
    Ok(())
}

/// Empties the write-ahead log beside the database. Deleted rows stay in it until the last rosier
/// closes, and longer if that one is killed. Returns false when another program was still reading.
pub fn empty_log(conn: &Connection) -> Result<bool> {
    let busy: bool = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    Ok(!busy)
}

/// Brings a database made by an older rosier up to `SCHEMA`.
fn migrate(conn: &Connection) -> Result<()> {
    add_column(conn, "item", "mtime_ns")?;
    // Whether the source's files were last seen on a device of its own (a
    // mount point), so an empty folder left there reads as a drive out.
    add_column(conn, "source", "mounted")?;
    // How often what the index has of the source changed (see `scan::noting_change`).
    add_column(conn, "source", "changes")?;
    // Folders added in private mode, forgotten when rosier quits or, after
    // a crash, at the next start.
    add_column(conn, "source", "private")?;
    // Books read to their end.
    for column in ["color", "turn", "gray", "on_item"] {
        add_column(conn, "board_item", column)?;
    }
    add_column(conn, "watch", "finished")?;
    // These say when they were taken, which rosier could not read up to
    // 0.18.0: those noted as without a date are looked at once more.
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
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
    Ok(())
}

/// Adds the integer `column`, 0 in every row, to a `table` made without it.
fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let asked = "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)";
    Ok(conn.query_row(asked, [table, column], |r| r.get(0))?)
}

fn add_column(conn: &Connection, table: &str, column: &str) -> Result<()> {
    if !has_column(conn, table, column)? {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"))?;
    }
    Ok(())
}

/// Opens the database at `path` for reading only, for commands that only look
/// at it. It must not create a database or migrate its schema.
pub fn open_read_only(path: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?)
}

pub struct SourceCounts {
    pub source: Source,
    pub present: i64,
    pub missing: i64,
}

pub fn source_counts(conn: &Connection) -> Result<Vec<SourceCounts>> {
    let mut st = conn.prepare(
        "SELECT s.id, s.path, COUNT(CASE WHEN i.missing = 0 THEN 1 END),
         COUNT(CASE WHEN i.missing != 0 THEN 1 END)
         FROM source s LEFT JOIN item i ON i.source_id = s.id GROUP BY s.id ORDER BY s.id",
    )?;
    Ok(st
        .query_map([], |r| {
            Ok(SourceCounts {
                source: Source { id: r.get(0)?, path: blob_path(r.get(1)?) },
                present: r.get(2)?,
                missing: r.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Counts rows, including missing items. A rating counts once, not per star.
pub fn counts(conn: &Connection) -> Result<Vec<(&'static str, i64)>> {
    let queries = [
        ("sources", "SELECT COUNT(*) FROM source"),
        ("items", "SELECT COUNT(*) FROM item"),
        ("present", "SELECT COUNT(*) FROM item WHERE missing = 0"),
        ("missing", "SELECT COUNT(*) FROM item WHERE missing != 0"),
        ("images", "SELECT COUNT(*) FROM item WHERE kind = 0"),
        ("videos", "SELECT COUNT(*) FROM item WHERE kind = 1"),
        ("books", "SELECT COUNT(*) FROM item WHERE kind = 2"),
        (
            "favorites",
            "SELECT COUNT(*) FROM playlist_item pi JOIN playlist p ON p.id = pi.playlist_id WHERE p.name = 'favorites'",
        ),
        ("ratings", "SELECT COUNT(*) FROM rating"),
        ("tags", "SELECT COUNT(*) FROM tag"),
        ("excluded", "SELECT COUNT(*) FROM excluded"),
    ];
    queries.into_iter().map(|(name, sql)| Ok((name, count(conn, name, sql, [])?))).collect()
}

/// The number `sql` gives. The commands that only look read a database as an older rosier left
/// it, which has no tags.
fn count(conn: &Connection, name: &str, sql: &str, of: impl rusqlite::Params) -> Result<i64> {
    const HAS_TAGS: &str = "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'item_tag')";
    if name.starts_with("tag") && !conn.query_row(HAS_TAGS, [], |r| r.get::<_, bool>(0))? {
        return Ok(0);
    }
    Ok(conn.query_row(sql, of, |r| r.get(0))?)
}

pub fn removal_counts(conn: &Connection, source: i64) -> Result<Vec<(&'static str, i64)>> {
    let queries = [
        ("items", "SELECT COUNT(*) FROM item WHERE source_id = ?1"),
        ("ratings", "SELECT COUNT(*) FROM rating JOIN item ON item.id = rating.item_id WHERE source_id = ?1"),
        (
            "favorites",
            "SELECT COUNT(*) FROM playlist_item pi JOIN playlist p ON p.id = pi.playlist_id JOIN item ON item.id = pi.item_id WHERE source_id = ?1 AND p.name = 'favorites'",
        ),
        ("watch_records", "SELECT COUNT(*) FROM watch JOIN item ON item.id = watch.item_id WHERE source_id = ?1"),
        ("heat_records", "SELECT COUNT(*) FROM heat JOIN item ON item.id = heat.item_id WHERE source_id = ?1"),
        ("tagged", "SELECT COUNT(DISTINCT item_id) FROM item_tag JOIN item ON item.id = item_id WHERE source_id = ?1"),
        ("hidden", "SELECT COUNT(*) FROM hidden_item h JOIN item ON item.id = h.item_id WHERE source_id = ?1"),
    ];
    queries.into_iter().map(|(name, sql)| Ok((name, count(conn, name, sql, [source])?))).collect()
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Paths are stored as the platform's own encoding of the OS string, so any
/// file name round-trips (not only valid UTF-8).
pub(crate) fn path_blob(p: &Path) -> &[u8] {
    p.as_os_str().as_encoded_bytes()
}

/// The path `path_blob` wrote as `b`. An older rosier, built with another Rust,
/// may have written it, so nothing is taken for granted of the bytes.
#[cfg(not(windows))]
fn blob_path(b: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt as _;
    std::ffi::OsString::from_vec(b).into()
}

#[cfg(windows)]
fn blob_path(b: Vec<u8>) -> PathBuf {
    use std::os::windows::ffi::OsStringExt as _;
    match String::from_utf8(b) {
        Ok(path) => path.into(),
        Err(e) => std::ffi::OsString::from_wide(&wide(e.as_bytes())).into(),
    }
}

/// The UTF-16 of a Windows path in the encoding `path_blob` keeps. That is
/// UTF-8 in which half a surrogate pair, as a file name may have, takes three
/// bytes of its own.
#[cfg(any(windows, test))]
fn wide(mut b: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(b.len());
    let half = |w: &[u8]| w[0] == 0xED && w[1] & 0xE0 == 0xA0 && w[2] & 0xC0 == 0x80;
    while let Some(k) = b.windows(3).position(half) {
        out.extend(String::from_utf8_lossy(&b[..k]).encode_utf16());
        out.push(0xD000 | u16::from(b[k + 1] & 0x3F) << 6 | u16::from(b[k + 2] & 0x3F));
        b = &b[k + 3..];
    }
    out.extend(String::from_utf8_lossy(b).encode_utf16());
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub id: i64,
    pub path: PathBuf,
}

pub fn sources(conn: &Connection) -> Result<Vec<Source>> {
    let mut st = conn.prepare("SELECT id, path FROM source ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(Source { id: r.get(0)?, path: blob_path(r.get(1)?) }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Which of `sources` the file or folder `path` is in.
pub fn source_of(sources: &[Source], path: &Path) -> Option<usize> {
    sources.iter().position(|s| path.starts_with(&s.path))
}

/// The version of file `id` as the library has it now, or None when it has no such file. No other
/// file ever gets the number (see `last_gone`).
pub fn version_of(conn: &Connection, id: i64) -> Result<Option<Version>> {
    let version = |r: &rusqlite::Row| {
        Ok(Version { size: r.get::<_, i64>(0)? as u64, mtime: r.get::<_, i64>(1)? as u64, mtime_ns: r.get(2)? })
    };
    Ok(conn.query_row("SELECT size, mtime, mtime_ns FROM item WHERE id = ?1", [id], version).optional()?)
}

/// Where the file `id` is, as the library has it now.
pub fn path_of(conn: &Connection, id: i64) -> Result<Option<PathBuf>> {
    let path = conn.query_row("SELECT path FROM item WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    Ok(path.map(blob_path))
}

/// Whether two paths differ at most in case.
pub fn same_but_case(a: &Path, b: &Path) -> bool {
    scan::fold(path_blob(a)) == scan::fold(path_blob(b))
}

/// What stands between two folders of a path in the database. A backslash is a letter of a name
/// anywhere but on Windows.
const SEPARATORS: &str = if cfg!(windows) { "x'2f', x'5c'" } else { "x'2f'" };

/// Whether one of two folders holds the other but for case.
fn near_but_case(a: &Path, b: &Path) -> bool {
    let (a, b) = (PathBuf::from(scan::fold(path_blob(a))), PathBuf::from(scan::fold(path_blob(b))));
    a.starts_with(&b) || b.starts_with(&a)
}

/// Has source `s`, renamed in case only where names ignore it, or in a folder that was, keep
/// its files under the name `now`. Under both names it would be in the library twice, once
/// without what was hidden.
///
/// All that is kept by path goes along at once. Between a hidden folder and its files, one
/// renamed before the other would show them.
fn rename_source_in_case(conn: &Connection, s: &mut Source, now: PathBuf) -> Result<()> {
    if s.path == now || !same_but_case(&s.path, &now) {
        return Ok(());
    }
    let by_path = ["source", "item", "board_item", "excluded", "kept_folder", "drive", "folder_color", "recent"];
    for table in by_path.into_iter().chain(BY_PATH) {
        conn.execute(
            &format!(
                "UPDATE OR IGNORE {table} SET path = CAST(?2 || substr(path, length(?1) + 1) AS BLOB)
                 WHERE substr(path, 1, length(?1)) = ?1
                   AND (length(path) = length(?1) OR substr(path, length(?1) + 1, 1) IN ({SEPARATORS}))"
            ),
            params![path_blob(&s.path), path_blob(&now)],
        )?;
    }
    scan::count_rename(conn)?;
    s.path = now;
    Ok(())
}

/// Adds `path` as a source, unless a source already holds it, as its files are
/// then already in the library.
pub fn add_source(conn: &Connection, path: &Path) -> Result<()> {
    add_source_in(conn, path, false)
}

/// Puts the folder `path` in with a number no folder had before it (see `last_source_gone`), and
/// returns that.
fn insert_source(conn: &Connection, path: &Path, private: bool) -> Result<i64> {
    conn.execute(
        "INSERT INTO source (id, path, added, private)
         VALUES (1 + MAX(IFNULL((SELECT MAX(id) FROM source), 0), IFNULL((SELECT id FROM last_source_gone), 0)),
                 ?1, ?2, ?3)",
        params![path_blob(path), now(), i64::from(private)],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Adds `path` as a source, in private mode or not (see `add_source`).
///
/// A folder new to the library in private mode is marked, so a crash does not
/// leave it in for good (see `forget_private_sources`). One added outside
/// private mode is the library's from then on. The folder and its mark are
/// saved together or not at all.
pub fn add_source_in(conn: &Connection, path: &Path, private: bool) -> Result<()> {
    let path = rosier_media::media::canonical_or_original(path);
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    let mut existing = sources(&tx)?;
    if cfg!(any(windows, target_os = "macos")) {
        for s in &mut existing {
            // One in private mode goes as that ends, by the name it was added under.
            if near_but_case(&s.path, &path)
                && !is_private(&tx, s.id)
                && let Ok(now) = s.path.canonicalize()
            {
                rename_source_in_case(&tx, s, now)?;
            }
        }
    }
    if let Some(si) = source_of(&existing, &path) {
        if !private {
            tx.execute("UPDATE source SET private = 0 WHERE path = ?1", [path_blob(&path)])?;
            // The rest of the private folder still goes (see `forget_private_source`).
            if is_private(&tx, existing[si].id) {
                tx.execute("INSERT OR IGNORE INTO kept_folder (path) VALUES (?1)", [path_blob(&path)])?;
            }
            tx.commit()?;
        }
        return Ok(());
    }
    // Not a private folder around one of the library's: it would take that
    // one's files over, and forgetting it would forget their stars.
    if private && existing.iter().any(|s| s.path.starts_with(&path) && !is_private(&tx, s.id)) {
        return Ok(());
    }
    let parent = insert_source(&tx, &path, private)?;
    if private {
        put_public_marks_by(&tx, &path)?;
    }
    // Keep item ids: favorites, ratings and playback history refer to them.
    for child in existing.iter().filter(|s| s.path.starts_with(&path)) {
        tx.execute("UPDATE item SET source_id = ?1 WHERE source_id = ?2", params![parent, child.id])?;
        // A drive that is out now, with its files kept for when it is back, is
        // known by where it was mounted. The child itself may be such a place.
        tx.execute("UPDATE drive SET source_id = ?1 WHERE source_id = ?2", params![parent, child.id])?;
        tx.execute(
            "INSERT OR IGNORE INTO drive (source_id, path) SELECT ?1, path FROM source WHERE id = ?2 AND mounted != 0",
            params![parent, child.id],
        )?;
        tx.execute("DELETE FROM source WHERE id = ?1", [child.id])?;
    }
    tx.commit()?;
    Ok(())
}

fn is_private(conn: &Connection, source: i64) -> bool {
    conn.query_row("SELECT private FROM source WHERE id = ?1", [source], |r| r.get::<_, i64>(0)).is_ok_and(|p| p != 0)
}

/// The folders another rosier on this database added in private mode, which are
/// those marked so and not among `own`.
///
/// They are shown in that one alone. Shown here too, their thumbnails and names
/// were kept.
pub fn private_elsewhere(conn: &Connection, own: &[PathBuf]) -> Result<Vec<PathBuf>> {
    // `rosier list` only looks at a database, which an older rosier may have made.
    if !has_column(conn, "source", "private")? {
        return Ok(Vec::new());
    }
    let mut st = conn.prepare("SELECT path FROM source WHERE private != 0")?;
    let all = st.query_map([], |r| Ok(blob_path(r.get(0)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(all.into_iter().filter(|p| !own.contains(p)).collect())
}

/// The hidden folders, but for those inside `elsewhere`, which another rosier
/// shows in private mode.
pub fn excluded_here(conn: &Connection, elsewhere: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut hidden = excluded(conn)?;
    hidden.retain(|x| !elsewhere.iter().any(|d| x.starts_with(d)));
    Ok(hidden)
}

/// Every file that the last scans found, sorted by path.
pub fn present_items(conn: &Connection) -> Result<Vec<Entry>> {
    let mut st = conn.prepare("SELECT id, path, kind, size, mtime, mtime_ns FROM item WHERE missing = 0")?;
    let mut v: Vec<Entry> = st.query_map([], entry_row)?.collect::<Result<_, _>>()?;
    // A large library has hundreds of thousands of paths: sorted on every
    // core, the sort takes a quarter of the time.
    v.par_sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
    Ok(v)
}

fn entry_row(r: &rusqlite::Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: r.get(0)?,
        path: blob_path(r.get(1)?),
        kind: match r.get::<_, i64>(2)? {
            1 => Kind::Video,
            2 => Kind::Book,
            _ => Kind::Image,
        },
        size: r.get::<_, i64>(3)? as u64,
        mtime: r.get::<_, i64>(4)? as u64,
        mtime_ns: r.get::<_, i64>(5)? as u32,
    })
}

/// Sums over the files in the index. They differ once a file was added,
/// changed, renamed or went, by this rosier or another one on the same library.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp([f64; 6]);

/// The stamp of the files `present_items` lists, without reading them all in.
pub fn stamp(conn: &Connection) -> Result<Stamp> {
    let sums = "SELECT COUNT(*) * 1.0, TOTAL(id), TOTAL(size), TOTAL(mtime), TOTAL(mtime_ns),
                    (SELECT TOTAL(n) FROM case_renames)
                FROM item WHERE missing = 0";
    Ok(conn.query_row(sums, [], |r| Ok(Stamp([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?])))?)
}

/// Every file that the last scans found outside the hidden folders.
pub fn visible_items(conn: &Connection) -> Result<Vec<Entry>> {
    let hidden = excluded(conn)?;
    let mut items = present_items(conn)?;
    items.retain(|e| !hidden.iter().any(|x| e.path.starts_with(x)));
    Ok(items)
}

/// The file at `path`, if it is in the index, present and not hidden. This is
/// one row of `visible_items`, read without reading the rest.
pub fn visible_item(conn: &Connection, path: &Path) -> Result<Option<Entry>> {
    if excluded(conn)?.iter().any(|x| path.starts_with(x)) {
        return Ok(None);
    }
    let mut st =
        conn.prepare("SELECT id, path, kind, size, mtime, mtime_ns FROM item WHERE missing = 0 AND path = ?1")?;
    Ok(st.query_map([path_blob(path)], entry_row)?.next().transpose()?)
}

/// Folders the user hid from the library.
fn excluded(conn: &Connection) -> Result<Vec<PathBuf>> {
    let mut st = conn.prepare("SELECT path FROM excluded ORDER BY path")?;
    let rows = st.query_map([], |r| Ok(blob_path(r.get(0)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_excluded(conn: &Connection, path: &Path, hidden: bool) -> Result<()> {
    if hidden {
        conn.execute("INSERT OR IGNORE INTO excluded (path) VALUES (?1)", [path_blob(path)])?;
    } else {
        conn.execute("DELETE FROM excluded WHERE path = ?1", [path_blob(path)])?;
    }
    Ok(())
}

/// Holds the database for a look and the write that follows from it, unless the caller does already.
fn alone(conn: &Connection) -> Result<Option<rusqlite::Transaction<'_>>> {
    let held = || rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate);
    Ok(conn.is_autocommit().then(held).transpose()?)
}

/// Runs `f` so that its changes are all saved, or none when it fails. This is a
/// savepoint, which also works inside a caller's transaction.
fn all_or_nothing(conn: &Connection, f: impl FnOnce() -> Result<()>) -> Result<()> {
    conn.execute_batch("SAVEPOINT all_or_nothing")?;
    let done = f();
    if done.is_err() {
        conn.execute_batch("ROLLBACK TO all_or_nothing")?;
    }
    conn.execute_batch("RELEASE all_or_nothing")?;
    done
}

#[cfg(test)]
mod tests;
