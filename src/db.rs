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

use crate::media::{self, Entry, Kind, Version};

pub mod boards;
mod scan;
#[cfg(test)]
pub(crate) use scan::sync_source_with;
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
-- Book view per folder or book (crate::book::Layout as bits). A folder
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
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
    // A new one is made in one go: each table on its own waits for the disk.
    let new: bool = conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM sqlite_master)", [], |r| r.get(0))?;
    if new {
        conn.execute_batch("BEGIN IMMEDIATE")?;
    }
    conn.execute_batch(SCHEMA)?;
    migrate(&conn)?;
    if new {
        conn.execute_batch("COMMIT")?;
    }
    Ok(conn)
}

/// Brings a database made by an older rosier up to `SCHEMA`.
fn migrate(conn: &Connection) -> Result<()> {
    add_column(conn, "item", "mtime_ns")?;
    // Whether the source's files were last seen on a device of its own (a
    // mount point), so an empty folder left there reads as a drive out.
    add_column(conn, "source", "mounted")?;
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
    if name.starts_with("tag") && !has_table(conn, "item_tag")? {
        return Ok(0);
    }
    Ok(conn.query_row(sql, of, |r| r.get(0))?)
}

fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = ?1)", [name], |r| r.get(0))?)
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

/// Where the user is in a video or a book.
///
/// For a video, `duration` is its length and `position` where playback stopped,
/// in seconds. For a book they are its page count and the page reading stopped
/// at (counted from 0). `position` 0 means from the start (never watched or
/// read, or finished).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Watch {
    pub duration: Option<f64>,
    pub position: f64,
    pub at: i64,
    /// Watched or read to its end, also while it is seen again.
    pub finished: bool,
}

#[derive(Debug, Clone)]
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

/// Whether file `id` of the library is not `file` but another. One that another rosier
/// found moved has the same size and time, and a name changed in case only is the same
/// file's where the system ignores case. With `content` one written over since is another too.
pub fn is_another(conn: &Connection, id: i64, file: &Path, was: Version, content: bool) -> Result<bool> {
    let row = |r: &rusqlite::Row| {
        let version =
            Version { size: r.get::<_, i64>(1)? as u64, mtime: r.get::<_, i64>(2)? as u64, mtime_ns: r.get(3)? };
        Ok((r.get::<_, Vec<u8>>(0)?, version))
    };
    let now = conn.query_row("SELECT path, size, mtime, mtime_ns FROM item WHERE id = ?1", [id], row).optional()?;
    let same = |now: &[u8]| {
        let ignore_case = cfg!(any(windows, target_os = "macos"));
        now == path_blob(file) || (ignore_case && scan::fold(now) == scan::fold(path_blob(file)))
    };
    Ok(now.is_some_and(|(path, version)| !version.same_as(was) && (content || !same(&path))))
}

/// Whether two paths differ at most in case.
pub fn same_but_case(a: &Path, b: &Path) -> bool {
    scan::fold(path_blob(a)) == scan::fold(path_blob(b))
}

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
                   AND (length(path) = length(?1) OR substr(path, length(?1) + 1, 1) IN (x'2f', x'5c'))"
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

/// Adds `path` as a source, in private mode or not (see `add_source`).
///
/// A folder new to the library in private mode is marked, so a crash does not
/// leave it in for good (see `forget_private_sources`). One added outside
/// private mode is the library's from then on. The folder and its mark are
/// saved together or not at all.
pub fn add_source_in(conn: &Connection, path: &Path, private: bool) -> Result<()> {
    let path = crate::media::canonical_or_original(path);
    let tx = conn.unchecked_transaction()?;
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
    tx.execute(
        "INSERT INTO source (path, added, private) VALUES (?1, ?2, ?3)",
        params![path_blob(&path), now(), i64::from(private)],
    )?;
    let parent = tx.last_insert_rowid();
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

/// The files the user has marked in any way.
pub struct Marked {
    ids: HashSet<i64>,
    paths: HashSet<PathBuf>,
}

impl Marked {
    pub fn has(&self, e: &Entry) -> bool {
        self.ids.contains(&e.id) || self.paths.contains(&e.path)
    }
}

/// Those with stars, favorites, tags, hidden files, turns, bookmarks and
/// margins cropped.
pub fn marked(conn: &Connection) -> Result<Marked> {
    let mut ids = hidden_items(conn)?;
    ids.extend(favorites(conn)?);
    ids.extend(ratings(conn)?.into_keys());
    ids.extend(tags(conn)?.into_values().flatten());
    let paths = turns(conn)?.into_keys().chain(bookmarks(conn)?.into_keys()).chain(crops(conn)?.into_keys()).collect();
    Ok(Marked { ids, paths })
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

const FAVORITES: &str = "favorites";

/// The built-in favorites playlist, created on first use.
fn favorites_id(conn: &Connection) -> Result<i64> {
    conn.execute("INSERT OR IGNORE INTO playlist (name, created) VALUES (?1, ?2)", params![FAVORITES, now()])?;
    Ok(conn.query_row("SELECT id FROM playlist WHERE name = ?1", [FAVORITES], |r| r.get(0))?)
}

/// Item ids in the favorites playlist, in the order they were added.
pub fn favorites(conn: &Connection) -> Result<Vec<i64>> {
    let id = favorites_id(conn)?;
    let mut st = conn.prepare("SELECT item_id FROM playlist_item WHERE playlist_id = ?1 ORDER BY position")?;
    let rows = st.query_map([id], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_favorite(conn: &Connection, item_id: i64, on: bool) -> Result<()> {
    let id = favorites_id(conn)?;
    if on {
        conn.execute(
            "INSERT OR IGNORE INTO playlist_item (playlist_id, item_id, position)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position), 0) + 1 FROM playlist_item WHERE playlist_id = ?1))",
            params![id, item_id],
        )?;
    } else {
        conn.execute("DELETE FROM playlist_item WHERE playlist_id = ?1 AND item_id = ?2", params![id, item_id])?;
    }
    Ok(())
}

/// Stars of every rated file, by item id.
pub fn ratings(conn: &Connection) -> Result<HashMap<i64, u8>> {
    let mut st = conn.prepare("SELECT item_id, stars FROM rating")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Gives a file 1 to 5 stars. 0 takes its rating away.
pub fn set_rating(conn: &Connection, item_id: i64, stars: u8) -> Result<()> {
    if stars == 0 {
        conn.execute("DELETE FROM rating WHERE item_id = ?1", [item_id])?;
    } else {
        conn.execute(
            "INSERT INTO rating (item_id, stars) VALUES (?1, ?2)
             ON CONFLICT(item_id) DO UPDATE SET stars = excluded.stars",
            params![item_id, stars.min(5)],
        )?;
    }
    Ok(())
}

/// The names of the tags made in private mode, by whichever rosier.
pub fn private_tags(conn: &Connection) -> Result<HashSet<String>> {
    let mut st = conn.prepare("SELECT name FROM tag WHERE private")?;
    let names = st.query_map([], |r| r.get(0))?;
    Ok(names.collect::<Result<_, _>>()?)
}

/// The files of every tag, by its name.
pub fn tags(conn: &Connection) -> Result<HashMap<String, HashSet<i64>>> {
    let mut st = conn.prepare("SELECT name, item_id FROM tag LEFT JOIN item_tag ON tag = name")?;
    let mut all: HashMap<String, HashSet<i64>> = HashMap::new();
    for row in st.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?)))? {
        let (name, id) = row?;
        all.entry(name).or_default().extend(id);
    }
    Ok(all)
}

/// Makes `change` to the tags.
pub fn change_tags(conn: &Connection, change: &crate::tags::Change) -> Result<()> {
    use crate::tags::Change;
    let new = |name: &str, private: bool| {
        conn.prepare_cached("INSERT OR IGNORE INTO tag (name, private) VALUES (?1, ?2)")?
            .execute(params![name, private])
    };
    match change {
        Change::New { name, private } => {
            new(name, *private)?;
            // Made in private mode by another rosier, it is there for this one from now on.
            if !private {
                conn.execute("UPDATE tag SET private = 0 WHERE name = ?1", [name])?;
            }
        }
        Change::Delete(name) => _ = conn.execute("DELETE FROM tag WHERE name = ?1", [name])?,
        Change::Rename { from, to } => {
            // Onto another one, its files are added to that one's.
            conn.execute_batch("SAVEPOINT rename_tag")?;
            let done = conn.execute("UPDATE OR IGNORE tag SET name = ?2 WHERE name = ?1", [from, to]).and_then(|n| {
                if n == 0 {
                    let more = "INSERT OR IGNORE INTO item_tag (item_id, tag) SELECT item_id, ?2 FROM item_tag
                                WHERE tag = ?1 AND EXISTS (SELECT 1 FROM tag WHERE name = ?2)";
                    conn.execute(more, [from, to])?;
                    conn.execute("DELETE FROM tag WHERE name = ?1", [from])?;
                }
                Ok(())
            });
            let end = if done.is_ok() { "RELEASE" } else { "ROLLBACK TO rename_tag; RELEASE" };
            conn.execute_batch(&format!("{end} rename_tag"))?;
            done?;
        }
        Change::Put { id, name, on: true } => {
            new(name, false)?;
            // Not where the file went from the library meanwhile.
            let put = "INSERT OR IGNORE INTO item_tag (item_id, tag) SELECT id, ?2 FROM item WHERE id = ?1";
            conn.prepare_cached(put)?.execute(params![id, name])?;
        }
        Change::Put { id, name, on: false } => {
            conn.prepare_cached("DELETE FROM item_tag WHERE item_id = ?1 AND tag = ?2")?.execute(params![id, name])?;
        }
    }
    Ok(())
}

/// The searches kept under a name. One with a filter this rosier does not know is left out.
pub fn searches(conn: &Connection) -> Result<Vec<crate::saved::Search>> {
    use crate::filters::{KindFilter, Orientation};
    let mut st = conn.prepare("SELECT name, text, kind, orientation, used FROM search")?;
    let rows = st.query_map([], |r| {
        let kinds = [KindFilter::All, KindFilter::Photos, KindFilter::Videos, KindFilter::Books];
        let orientations = [Orientation::All, Orientation::Tall, Orientation::Wide, Orientation::Square];
        let at = |k: usize| r.get::<_, u32>(k).map(|n| n as usize);
        let (kind, orientation) = (kinds.get(at(2)?), orientations.get(at(3)?));
        let Some((&kind, &orientation)) = kind.zip(orientation) else { return Ok(None) };
        Ok(Some(crate::saved::Search { name: r.get(0)?, text: r.get(1)?, kind, orientation, used: r.get(4)? }))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect())
}

/// Makes `change` to the searches. Another rosier can have kept another search under the
/// name meanwhile. Both stay, as nobody was asked, and the later one has a number after its
/// name.
pub fn change_searches(conn: &Connection, change: &crate::saved::Change) -> Result<()> {
    use crate::saved::{Change, Search};
    let of = |s: &Search| (s.text.clone(), s.kind as i64, s.orientation as i64);
    // The one row `s` is, by its name or the one with a number.
    let row = |s: &Search| -> Result<Option<i64>> {
        let (text, kind, orientation) = of(s);
        let mut st = conn.prepare(
            "SELECT rowid, name FROM search WHERE text = ?1 AND kind = ?2 AND orientation = ?3 ORDER BY name <> ?4, rowid",
        )?;
        let rows =
            st.query_map(params![text, kind, orientation, s.name], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, name) = row?;
            let number = name.strip_prefix(s.name.as_str());
            let numbered = |n: &str| n.strip_prefix(' ').is_some_and(|n| n.parse::<u32>().is_ok());
            if number.is_some_and(|n| n.is_empty() || numbered(n)) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    };
    // `name`, with a number if another has it.
    let free = |name: &str, but: Option<i64>| -> Result<String> {
        let mut st = conn.prepare("SELECT 1 FROM search WHERE name = ?1 AND rowid IS NOT ?2")?;
        let mut new = name.to_string();
        for n in 2.. {
            if !st.exists(params![new, but])? {
                break;
            }
            new = format!("{name} {n}");
        }
        Ok(new)
    };
    match change {
        Change::New(s) => {
            if row(s)?.is_none() {
                let (text, kind, orientation) = of(s);
                conn.execute(
                    "INSERT INTO search (name, text, kind, orientation, used) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![free(&s.name, None)?, text, kind, orientation, s.used],
                )?;
            }
        }
        Change::Rename { search, to } => {
            if let Some(id) = row(search)? {
                conn.execute("UPDATE search SET name = ?2 WHERE rowid = ?1", params![id, free(to, Some(id))?])?;
            }
        }
        Change::Used(s, at) => {
            if let Some(id) = row(s)? {
                conn.execute("UPDATE search SET used = ?2 WHERE rowid = ?1", params![id, at])?;
            }
        }
        Change::Delete(s) => {
            if let Some(id) = row(s)? {
                conn.execute("DELETE FROM search WHERE rowid = ?1", [id])?;
            }
        }
    }
    Ok(())
}

/// Deletes the tag `name`, made in private mode, if no file has it once the mode's own files are
/// gone. One that is there is as any other from now on.
pub fn forget_private_tag(conn: &Connection, name: &str) -> Result<()> {
    let unused = "DELETE FROM tag WHERE name = ?1 AND private AND NOT EXISTS (SELECT 1 FROM item_tag WHERE tag = name)";
    conn.execute(unused, [name])?;
    conn.execute("UPDATE tag SET private = 0 WHERE name = ?1", [name])?;
    Ok(())
}

/// As `forget_private_tag` for all of them, while no other rosier runs.
pub fn forget_private_tags(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM tag WHERE private AND NOT EXISTS (SELECT 1 FROM item_tag WHERE tag = name);
         UPDATE tag SET private = 0 WHERE private;",
    )?;
    Ok(())
}

/// Book view of each folder or book that has one.
pub fn layouts(conn: &Connection) -> Result<HashMap<PathBuf, i64>> {
    let mut st = conn.prepare("SELECT path, bits FROM book_layout")?;
    let rows = st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Remembers the book view of `path`. None forgets it.
pub fn set_layout(conn: &Connection, path: &Path, bits: Option<i64>) -> Result<()> {
    match bits {
        Some(b) => conn.execute(
            "INSERT INTO book_layout (path, bits) VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET bits = excluded.bits",
            params![path_blob(path), b],
        )?,
        None => conn.execute("DELETE FROM book_layout WHERE path = ?1", [path_blob(path)])?,
    };
    Ok(())
}

/// The books whose margins the user had cropped (true) or kept, each for
/// itself.
pub fn crops(conn: &Connection) -> Result<HashMap<PathBuf, bool>> {
    let mut st = conn.prepare("SELECT path, crop FROM book_crop")?;
    let rows = st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get::<_, i64>(1)? != 0)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_crop(conn: &Connection, path: &Path, crop: bool) -> Result<()> {
    conn.execute(
        "INSERT INTO book_crop (path, crop) VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET crop = excluded.crop",
        params![path_blob(path), i64::from(crop)],
    )?;
    Ok(())
}

/// The folders and books opened last, and when.
pub fn recent(conn: &Connection) -> Result<Vec<(PathBuf, i64)>> {
    let mut st = conn.prepare("SELECT path, at FROM recent ORDER BY at DESC")?;
    let rows = st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Remembers that `path` was opened at `at`. None forgets it. Only the last
/// `recent::KEPT` are kept.
pub fn set_recent(conn: &Connection, path: &Path, at: Option<i64>) -> Result<()> {
    let Some(at) = at else {
        conn.execute("DELETE FROM recent WHERE path = ?1", [path_blob(path)])?;
        return Ok(());
    };
    conn.execute(
        "INSERT INTO recent (path, at) VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET at = max(at, excluded.at)",
        params![path_blob(path), at],
    )?;
    conn.execute(
        "DELETE FROM recent WHERE path NOT IN (SELECT path FROM recent ORDER BY at DESC LIMIT ?1)",
        [crate::recent::KEPT as i64],
    )?;
    Ok(())
}

/// The pictures the user turned, as `turn` counts them.
pub fn turns(conn: &Connection) -> Result<HashMap<PathBuf, u8>> {
    let mut st = conn.prepare("SELECT path, quarter FROM turn")?;
    let mut out = HashMap::new();
    for row in st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get::<_, i64>(1)?)))? {
        let (path, q) = row?;
        out.insert(path, (q.rem_euclid(i64::from(crate::turn::ALL))) as u8);
    }
    Ok(out)
}

/// Keeps the picture at `path` with the turn `quarter`. 0 is as the file has it.
pub fn set_turn(conn: &Connection, path: &Path, quarter: u8) -> Result<()> {
    if quarter == 0 {
        conn.execute("DELETE FROM turn WHERE path = ?1", params![path_blob(path)])?;
    } else {
        conn.execute(
            "INSERT OR REPLACE INTO turn (path, quarter) VALUES (?1, ?2)",
            params![path_blob(path), i64::from(quarter)],
        )?;
    }
    Ok(())
}

/// The bookmarked pages of each book.
pub fn bookmarks(conn: &Connection) -> Result<HashMap<PathBuf, std::collections::BTreeSet<usize>>> {
    let mut st = conn.prepare("SELECT path, page FROM bookmark")?;
    let mut out: HashMap<PathBuf, std::collections::BTreeSet<usize>> = HashMap::new();
    for row in st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get::<_, i64>(1)?)))? {
        let (path, page) = row?;
        out.entry(path).or_default().insert(page as usize);
    }
    Ok(out)
}

/// Bookmarks page `page` of the book at `path`, or takes the bookmark away with
/// `on` false.
pub fn set_bookmark(conn: &Connection, path: &Path, page: usize, on: bool) -> Result<()> {
    if on {
        conn.execute(
            "INSERT OR IGNORE INTO bookmark (path, page) VALUES (?1, ?2)",
            params![path_blob(path), page as i64],
        )?;
    } else {
        conn.execute("DELETE FROM bookmark WHERE path = ?1 AND page = ?2", params![path_blob(path), page as i64])?;
    }
    Ok(())
}

/// Pages of a book the user set alone in a spread.
///
/// The pairs after each one move by a page, for a book whose pairs came out of
/// step, as after a missing or doubled page. They hold only for the file of
/// this size and modification time, because another file under that name has
/// other pages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookShift {
    pub size: u64,
    pub mtime: u64,
    pub mtime_ns: u32,
    pub pages: std::collections::BTreeSet<usize>,
    /// Pages the book has alone that the user paired.
    pub paired: std::collections::BTreeSet<usize>,
    /// Pages left out when turning pages.
    pub skipped: std::collections::BTreeSet<usize>,
}

/// The pages each book has set alone, with the size and modification time
/// of the file they were set for.
pub fn shifts(conn: &Connection) -> Result<HashMap<PathBuf, BookShift>> {
    let mut st = conn.prepare("SELECT path, size, mtime, mtime_ns, pages FROM book_shift")?;
    let rows = st.query_map([], shift_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A row of `book_shift`, its path first.
fn shift_row(r: &rusqlite::Row) -> rusqlite::Result<(PathBuf, BookShift)> {
    let pages: String = r.get(4)?;
    let shift = BookShift {
        size: r.get::<_, i64>(1)? as u64,
        mtime: r.get::<_, i64>(2)? as u64,
        mtime_ns: r.get::<_, i64>(3)? as u32,
        pages: pages.split(',').filter_map(|p| p.parse().ok()).collect(),
        paired: pages.split(',').filter_map(|p| p.strip_prefix('p')?.parse().ok()).collect(),
        skipped: pages.split(',').filter_map(|p| p.strip_prefix('s')?.parse().ok()).collect(),
    };
    Ok((blob_path(r.get(0)?), shift))
}

/// Remembers the pages of the book at `path` set alone, paired or skipped. With
/// none it forgets them. A paired one has a "p" before it and a skipped one an
/// "s", which older versions pass over.
pub fn set_shift(conn: &Connection, path: &Path, shift: &BookShift) -> Result<()> {
    if shift.pages.is_empty() && shift.paired.is_empty() && shift.skipped.is_empty() {
        conn.execute("DELETE FROM book_shift WHERE path = ?1", [path_blob(path)])?;
        return Ok(());
    }
    let paired = shift.paired.iter().map(|p| format!("p{p}"));
    let skipped = shift.skipped.iter().map(|p| format!("s{p}"));
    let pages = shift.pages.iter().map(usize::to_string).chain(paired).chain(skipped).collect::<Vec<_>>().join(",");
    conn.execute(
        "INSERT INTO book_shift (path, size, mtime, mtime_ns, pages) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime,
         mtime_ns = excluded.mtime_ns, pages = excluded.pages",
        params![path_blob(path), shift.size as i64, shift.mtime as i64, i64::from(shift.mtime_ns), pages],
    )?;
    Ok(())
}

/// Saves what the user changed in the pages of the book at `path`, from `was` to
/// `now`. What another rosier changed in them since stays.
pub fn change_shift(conn: &Connection, path: &Path, was: &BookShift, now: &BookShift) -> Result<()> {
    let of = |s: &BookShift| (s.size, s.mtime, s.mtime_ns);
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    // Another file is under the name by now, and has pages of its own.
    let there = tx
        .query_row("SELECT size, mtime, mtime_ns FROM item WHERE path = ?1", [path_blob(path)], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64, r.get::<_, u32>(2)?))
        })
        .optional()?;
    if there.is_some_and(|there| there != of(now)) {
        return Ok(());
    }
    let empty = || BookShift { size: now.size, mtime: now.mtime, mtime_ns: now.mtime_ns, ..Default::default() };
    let kept = tx
        .query_row(
            "SELECT path, size, mtime, mtime_ns, pages FROM book_shift WHERE path = ?1",
            [path_blob(path)],
            shift_row,
        )
        .optional()?;
    let mut kept = kept.map_or_else(empty, |(_, shift)| shift);
    // Those of the file that was there before are no longer its own.
    if of(&kept) != of(now) {
        kept = now.clone();
    }
    let sets: [fn(&mut BookShift) -> &mut std::collections::BTreeSet<usize>; 3] =
        [|s| &mut s.pages, |s| &mut s.paired, |s| &mut s.skipped];
    let (mut was, mut now) = (was.clone(), now.clone());
    for set in sets {
        let (was, now) = (set(&mut was), set(&mut now));
        let kept = set(&mut kept);
        kept.retain(|p| now.contains(p) || !was.contains(p));
        kept.extend(now.difference(was));
    }
    set_shift(&tx, path, &kept)?;
    Ok(tx.commit()?)
}

/// When each picture was taken (0 for those without a date), by item id.
pub fn taken(conn: &Connection) -> Result<HashMap<i64, i64>> {
    let mut st = conn.prepare("SELECT item_id, at FROM taken")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
pub fn set_taken(conn: &Connection, item_id: i64, at: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO taken (item_id, at) VALUES (?1, ?2) ON CONFLICT(item_id) DO UPDATE SET at = excluded.at",
        params![item_id, at],
    )?;
    Ok(())
}

/// Width and height of the pictures whose header was read (0, 0 where it
/// did not say), by item id.
pub fn shapes(conn: &Connection) -> Result<HashMap<i64, (u32, u32)>> {
    let mut st = conn.prepare("SELECT item_id, w, h FROM shape")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// True in SQL while item `?1` is still the version read, given as its size
/// (`?2`), mtime (`?3`), nanoseconds (`?4`) and path (`?5`).
///
/// The path is compared because an id can go to another file.
/// `Entry::same_version` says the same of two entries.
const STILL_THAT_FILE: &str = "EXISTS (SELECT 1 FROM item WHERE id = ?1 AND size = ?2 AND mtime = ?3 \
     AND (mtime_ns = ?4 OR mtime_ns = 0 OR ?4 = 0) AND path = ?5)";

/// Writes `values` (`?6` on) with `insert`, up to its values, and `update`,
/// while the item is still the file `read`. A scan may have found it edited
/// since. Returns whether they were kept.
fn keep_if_unchanged(
    conn: &Connection,
    read: &Entry,
    insert: &str,
    update: &str,
    values: &[&dyn rusqlite::ToSql],
) -> Result<bool> {
    let (size, mtime, path) = (read.size as i64, read.mtime as i64, path_blob(&read.path));
    let file: [&dyn rusqlite::ToSql; 5] = [&read.id, &size, &mtime, &read.mtime_ns, &path];
    let all: Vec<&dyn rusqlite::ToSql> = file.into_iter().chain(values.iter().copied()).collect();
    let n = conn
        .prepare_cached(&format!("{insert} WHERE {STILL_THAT_FILE} ON CONFLICT(item_id) DO UPDATE SET {update}"))?
        .execute(&all[..])?;
    Ok(n > 0)
}

/// Keeps the width and height of the picture `read`, if it is unchanged (see
/// `keep_if_unchanged`).
pub fn set_shape_if_unchanged(conn: &Connection, read: &Entry, wh: (u32, u32)) -> Result<bool> {
    let insert = "INSERT INTO shape (item_id, w, h) SELECT ?1, ?6, ?7";
    keep_if_unchanged(conn, read, insert, "w = excluded.w, h = excluded.h", &[&wh.0, &wh.1])
}

/// Keeps the date the picture `read` was taken, if it is unchanged (see
/// `keep_if_unchanged`).
pub fn set_taken_if_unchanged(conn: &Connection, read: &Entry, at: i64) -> Result<bool> {
    let insert = "INSERT INTO taken (item_id, at) SELECT ?1, ?6";
    keep_if_unchanged(conn, read, insert, "at = excluded.at", &[&at])
}

/// What the search compares of each picture's prompt (empty for those without
/// one), by item id, with the version the file had at its last scan. A scan
/// that finds a file edited drops its prompt.
pub fn prompts(conn: &Connection) -> Result<HashMap<i64, (Version, Box<str>)>> {
    let mut st = conn.prepare("SELECT id, size, mtime, mtime_ns, text FROM prompt JOIN item ON id = item_id")?;
    let rows = st.query_map([], |r| {
        let version =
            Version { size: r.get::<_, i64>(1)? as u64, mtime: r.get::<_, i64>(2)? as u64, mtime_ns: r.get(3)? };
        Ok((r.get(0)?, (version, r.get::<_, String>(4)?.into_boxed_str())))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Keeps the prompt of the picture `read`, if it is unchanged (see
/// `keep_if_unchanged`).
pub fn set_prompt_if_unchanged(conn: &Connection, read: &Entry, text: &str) -> Result<bool> {
    let insert = "INSERT INTO prompt (item_id, text) SELECT ?1, ?6";
    keep_if_unchanged(conn, read, insert, "text = excluded.text", &[&text])
}

/// Drops every prompt kept, once prompts are no longer searched.
pub fn forget_prompts(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM prompt", [])?;
    Ok(())
}

/// Keeps the length of the video or the page count of the book `read`, if it is
/// unchanged (see `keep_if_unchanged`).
pub fn set_duration_if_unchanged(conn: &Connection, read: &Entry, duration: f64) -> Result<bool> {
    let insert = "INSERT INTO watch (item_id, duration) SELECT ?1, ?6";
    keep_if_unchanged(conn, read, insert, "duration = excluded.duration", &[&duration])
}

/// Length and stopping point of every video and book rosier has seen, by item
/// id.
pub fn watch(conn: &Connection) -> Result<HashMap<i64, Watch>> {
    let mut st = conn.prepare("SELECT item_id, duration, position, at, finished FROM watch")?;
    let rows = st.query_map([], |r| {
        Ok((r.get(0)?, Watch { duration: r.get(1)?, position: r.get(2)?, at: r.get(3)?, finished: r.get(4)? }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
pub fn set_duration(conn: &Connection, item_id: i64, duration: f64) -> Result<()> {
    conn.execute(
        "INSERT INTO watch (item_id, duration) VALUES (?1, ?2)
         ON CONFLICT(item_id) DO UPDATE SET duration = excluded.duration",
        params![item_id, duration],
    )?;
    Ok(())
}

/// Saves where the user is in a video or a book (0 at its end), and whether it
/// was watched or read to its end. One finished in another rosier stays so (see
/// [`set_unfinished`]).
pub fn set_position(conn: &Connection, item_id: i64, w: &Watch) -> Result<()> {
    conn.execute(
        "INSERT INTO watch (item_id, duration, position, at, finished) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(item_id) DO UPDATE SET
             duration = COALESCE(excluded.duration, watch.duration),
             position = excluded.position, at = excluded.at,
             finished = MAX(excluded.finished, watch.finished)",
        params![item_id, w.duration, w.position, w.at, w.finished],
    )?;
    Ok(())
}

/// Takes the mark of a finished video or book off.
pub fn set_unfinished(conn: &Connection, item_id: i64) -> Result<()> {
    conn.execute("UPDATE watch SET finished = 0 WHERE item_id = ?1", [item_id])?;
    Ok(())
}

/// Watch profiles of the videos, by item id.
pub fn heat(conn: &Connection) -> Result<HashMap<i64, Vec<f32>>> {
    let mut st = conn.prepare("SELECT item_id, bins FROM heat")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, bins_of(&r.get::<_, Vec<u8>>(1)?))))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn bins_of(blob: &[u8]) -> Vec<f32> {
    blob.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

/// Saves the watch profile of a video. What was watched of it in another rosier
/// since stays.
pub fn set_heat(conn: &Connection, item_id: i64, bins: &[f32]) -> Result<()> {
    // The caller may hold the database already.
    let tx = conn
        .is_autocommit()
        .then(|| rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate))
        .transpose()?;
    let kept =
        conn.query_row("SELECT bins FROM heat WHERE item_id = ?1", [item_id], |r| r.get::<_, Vec<u8>>(0)).optional()?;
    let kept = kept.map(|b| bins_of(&b)).filter(|k| k.len() == bins.len());
    let most = |(i, v): (usize, &f32)| kept.as_ref().map_or(*v, |k| v.max(k[i]));
    let b: Vec<u8> = bins.iter().enumerate().map(most).flat_map(f32::to_le_bytes).collect();
    conn.execute("INSERT OR REPLACE INTO heat (item_id, bins) VALUES (?1, ?2)", params![item_id, b])?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}

/// A-B loops of the videos, by item id.
pub fn loops(conn: &Connection) -> Result<HashMap<i64, (f64, f64)>> {
    let mut st = conn.prepare("SELECT item_id, a, b FROM ab_loop")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Keeps the A-B loop of a video, or forgets it (None).
pub fn set_loop(conn: &Connection, item_id: i64, ab: Option<(f64, f64)>) -> Result<()> {
    match ab {
        Some((a, b)) => {
            conn.execute("INSERT OR REPLACE INTO ab_loop (item_id, a, b) VALUES (?1, ?2, ?3)", params![item_id, a, b])?
        }
        None => conn.execute("DELETE FROM ab_loop WHERE item_id = ?1", [item_id])?,
    };
    Ok(())
}

/// Folders the user hid from the library.
pub fn excluded(conn: &Connection) -> Result<Vec<PathBuf>> {
    let mut st = conn.prepare("SELECT path FROM excluded ORDER BY path")?;
    let rows = st.query_map([], |r| Ok(blob_path(r.get(0)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Item ids of the files hidden one by one.
pub fn hidden_items(conn: &Connection) -> Result<HashSet<i64>> {
    let mut st = conn.prepare("SELECT item_id FROM hidden_item")?;
    let rows = st.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_hidden_item(conn: &Connection, item_id: i64, hidden: bool) -> Result<()> {
    if hidden {
        conn.execute("INSERT OR IGNORE INTO hidden_item (item_id) VALUES (?1)", [item_id])?;
    } else {
        conn.execute("DELETE FROM hidden_item WHERE item_id = ?1", [item_id])?;
    }
    Ok(())
}

pub fn set_excluded(conn: &Connection, path: &Path, hidden: bool) -> Result<()> {
    if hidden {
        conn.execute("INSERT OR IGNORE INTO excluded (path) VALUES (?1)", [path_blob(path)])?;
    } else {
        conn.execute("DELETE FROM excluded WHERE path = ?1", [path_blob(path)])?;
    }
    Ok(())
}

/// Forgets a source, its files (and their playlist entries) and the colors of
/// its folders. The folder on disk is untouched.
///
/// Returns the files that went with it, missing ones too. SQLite gives their ids
/// to the next files that come in.
pub fn remove_source(conn: &Connection, id: i64) -> Result<Vec<Entry>> {
    let path = conn.query_row("SELECT path FROM source WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    let Some(path) = path else { return Ok(Vec::new()) };
    let files = conn
        .prepare("SELECT id, path, kind, size, mtime, mtime_ns FROM item WHERE source_id = ?1")?
        .query_map([id], entry_row)?
        .collect::<rusqlite::Result<_>>()?;
    let path = blob_path(path);
    all_or_nothing(conn, || {
        // Added in private mode, it leaves nothing: once it is out, no start
        // knows any more that there is something to forget.
        let private = is_private(conn, id);
        forget_source(conn, &path)?;
        if private { forget_private_marks(conn, &path) } else { Ok(()) }
    })?;
    Ok(files)
}

/// Marks the source at `path` as added in private mode (`on`), or as the
/// library's for good.
#[cfg(test)]
pub fn set_private(conn: &Connection, path: &Path, on: bool) -> Result<()> {
    let path = crate::media::canonical_or_original(path);
    conn.execute("UPDATE source SET private = ?2 WHERE path = ?1", params![path_blob(&path), i64::from(on)])?;
    Ok(())
}

/// Forgets the sources added in private mode that a crash or a kill left. The
/// first viewer on the database runs it as it starts.
pub fn forget_private_sources(conn: &Connection) -> Result<()> {
    let paths: Vec<Vec<u8>> = {
        let mut st = conn.prepare("SELECT path FROM source WHERE private != 0")?;
        st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for p in paths {
        forget_private_source(conn, &blob_path(p))?;
    }
    forget_private_tags(conn)
}

/// Forgets the private source stored as `path`, and what is kept by path for it
/// and under it (turns, a book's bookmarks, view and pages set alone).
///
/// A folder removed by hand keeps those for when it is added again, but one
/// looked at in private mode leaves nothing. A folder that is the library's by
/// now (added in another rosier, or a folder around it or in it was) stays as
/// it is. Folders in it that were added for good become sources of their own. One
/// taken out by hand left nothing then, and what is there now is another's.
pub fn forget_private_source(conn: &Connection, path: &Path) -> Result<()> {
    // Together with the source: the next start finds what is left to forget
    // by the source's row alone.
    all_or_nothing(conn, || {
        let touches = |s: &Source| path.starts_with(&s.path) || s.path.starts_with(path);
        let all = sources(conn)?;
        if !all.iter().any(|s| s.path == path) || all.iter().any(|s| touches(s) && !is_private(conn, s.id)) {
            return Ok(());
        }
        keep_folders_in(conn, path)?;
        forget_source(conn, path)?;
        forget_private_marks(conn, path)
    })
}

/// Makes the folders in the source at `path` that were added for good (see
/// `add_source_in`) sources of their own, with their files.
fn keep_folders_in(conn: &Connection, path: &Path) -> Result<()> {
    let Some(from) = sources(conn)?.into_iter().find(|s| s.path == path) else { return Ok(()) };
    let mut kept = paths_in(conn, "kept_folder", path)?;
    // The outer one first. It holds those in it.
    kept.sort();
    let mut done: Vec<PathBuf> = Vec::new();
    for folder in kept {
        if done.iter().any(|d| folder.starts_with(d)) {
            continue;
        }
        conn.execute("INSERT INTO source (path, added) VALUES (?1, ?2)", params![path_blob(&folder), now()])?;
        let to = conn.last_insert_rowid();
        for table in ["item", "drive"] {
            conn.execute(
                &format!(
                    "UPDATE {table} SET source_id = ?1
                     WHERE source_id = ?2 AND (path = ?3 OR substr(path, 1, length(?4)) = ?4)"
                ),
                params![to, from.id, path_blob(&folder), path_blob(&folder.join(""))],
            )?;
        }
        done.push(folder);
    }
    Ok(())
}

/// The tables of what the user set for a file and is kept by its path (see
/// `by_path::ByPath`). A renamed file takes it along, and a folder added in
/// private mode leaves none of it.
const BY_PATH: [&str; 5] = ["turn", "bookmark", "book_layout", "book_shift", "book_crop"];

/// Those of `BY_PATH` that a new file under a deleted one's name starts
/// without. The way to read a book stays with the name. The pages set alone
/// carry the file's size and time, and count for that file only.
const OF_THE_FILE: [&str; 3] = ["turn", "bookmark", "book_crop"];

/// What is kept by a file's id and was read from it, or is a place in it.
const OF_THE_CONTENT: [&str; 6] = ["taken", "shape", "prompt", "watch", "heat", "ab_loop"];

/// Forgets what file `id` had that is not so any more once it is edited. It keeps its marks.
fn forget_content(conn: &Connection, id: i64) -> Result<()> {
    for table in OF_THE_CONTENT {
        conn.prepare_cached(&format!("DELETE FROM {table} WHERE item_id = ?1"))?.execute([id])?;
    }
    Ok(())
}

/// Forgets file `id`, deleted, as another has its name `path` now.
fn forget_replaced(conn: &Connection, id: i64, path: &Path) -> Result<()> {
    conn.prepare_cached("DELETE FROM item WHERE id = ?1")?.execute([id])?;
    for table in OF_THE_FILE {
        conn.prepare_cached(&format!("DELETE FROM {table} WHERE path = ?1"))?.execute([path_blob(path)])?;
    }
    Ok(())
}

/// Puts by what is kept by path of the folder at `path` and of all in it, which is added in
/// private mode now. It was in the library before, and has that again after the mode.
fn put_public_marks_by(conn: &Connection, path: &Path) -> Result<()> {
    let inside = "(path = ? OR substr(path, 1, length(?)) = ?)";
    let mut dirs = vec![path.to_path_buf()];
    // What a folder in it had was put by when that was added in private mode.
    dirs.extend(sources(conn)?.into_iter().map(|s| s.path).filter(|p| p != path && p.starts_with(path)));
    let only = format!("{inside}{}", format!(" AND NOT {inside}").repeat(dirs.len() - 1));
    let within: Vec<PathBuf> = dirs.iter().map(|d| d.join("")).collect();
    let of = || {
        let each = dirs.iter().zip(&within).flat_map(|(d, w)| [path_blob(d), path_blob(w), path_blob(w)]);
        rusqlite::params_from_iter(each)
    };
    for table in BY_PATH {
        conn.execute_batch(&format!("CREATE TABLE IF NOT EXISTS public_{table} AS SELECT * FROM {table} WHERE 0"))?;
        conn.execute(&format!("DELETE FROM public_{table} WHERE {only}"), of())?;
        conn.execute(&format!("INSERT INTO public_{table} SELECT * FROM {table} WHERE {only}"), of())?;
    }
    Ok(())
}

/// Deletes what private mode kept by path of the folder at `path` and of all in it, and puts back
/// what was there before (see `put_public_marks_by`).
fn forget_private_marks(conn: &Connection, path: &Path) -> Result<()> {
    forget_kept_by_path(conn, path)?;
    let within = path.join("");
    // A folder in it that stays in the library keeps what it has now.
    let stay: Vec<Source> = sources(conn)?.into_iter().filter(|s| s.path.starts_with(path)).collect();
    for table in BY_PATH {
        // Added before anything was put by.
        if !has_column(conn, &format!("public_{table}"), "path")? {
            continue;
        }
        let inside = "path = ?1 OR substr(path, 1, length(?2)) = ?2";
        for s in &stay {
            let within = s.path.join("");
            let own = params![path_blob(&s.path), path_blob(&within)];
            conn.execute(&format!("DELETE FROM public_{table} WHERE {inside}"), own)?;
        }
        let of = params![path_blob(path), path_blob(&within)];
        conn.execute(&format!("INSERT OR IGNORE INTO {table} SELECT * FROM public_{table} WHERE {inside}"), of)?;
        conn.execute(&format!("DELETE FROM public_{table} WHERE {inside}"), of)?;
    }
    Ok(())
}

/// Deletes what is kept by path of the folder at `path` and of all in it.
fn forget_kept_by_path(conn: &Connection, path: &Path) -> Result<()> {
    for table in BY_PATH {
        delete_in(conn, table, path)?;
    }
    Ok(())
}

/// The paths `table` has of the folder at `path` and of all in it.
fn paths_in(conn: &Connection, table: &'static str, path: &Path) -> Result<Vec<PathBuf>> {
    let mut st = conn
        .prepare(&format!("SELECT DISTINCT path FROM {table} WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2"))?;
    let rows = st.query_map(params![path_blob(path), path_blob(&path.join(""))], |r| Ok(blob_path(r.get(0)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Deletes what `table` keeps for the folder at `path` and for all in it,
/// whose paths go on after its own and a separator. A source in it, which
/// `keep_folders_in` made, keeps its own.
fn delete_in(conn: &Connection, table: &'static str, path: &Path) -> Result<()> {
    let inside: Vec<Source> =
        sources(conn)?.into_iter().filter(|s| s.path != path && s.path.starts_with(path)).collect();
    if !inside.is_empty() {
        for p in paths_in(conn, table, path)?.iter().filter(|p| source_of(&inside, p).is_none()) {
            conn.execute(&format!("DELETE FROM {table} WHERE path = ?1"), [path_blob(p)])?;
        }
        return Ok(());
    }
    conn.execute(
        &format!("DELETE FROM {table} WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2"),
        params![path_blob(path), path_blob(&path.join(""))],
    )?;
    Ok(())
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

/// Has the next file take the number of one that went, as with a rosier up to
/// 0.23 on the same library.
#[cfg(test)]
pub fn give_numbers_again(conn: &Connection) {
    conn.execute_batch("DELETE FROM last_gone").unwrap();
}

#[cfg(test)]
pub fn remove_source_at(conn: &Connection, path: &Path) -> Result<()> {
    forget_source(conn, &crate::media::canonical_or_original(path))
}

/// Forgets the source stored as `path`, if there is one.
fn forget_source(conn: &Connection, path: &Path) -> Result<()> {
    all_or_nothing(conn, || {
        if conn.execute("DELETE FROM source WHERE path = ?1", [path_blob(path)])? > 0 {
            delete_in(conn, "folder_color", path)?;
            delete_in(conn, "recent", path)?;
            // Its hidden folders too. The sidebar lists them, and adding the
            // folder again would find them still hidden.
            delete_in(conn, "excluded", path)?;
            conn.execute(
                "DELETE FROM kept_folder WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2",
                params![path_blob(path), path_blob(&path.join(""))],
            )?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    /// The bytes older versions wrote for a Windows path, half a surrogate
    /// pair in it or not, read back as the same UTF-16.
    /// Explorer renames a folder in case only, and it is added once more.
    #[test]
    fn a_source_renamed_in_case_keeps_what_was_hidden_in_it() {
        let (_d, c) = tmpdb();
        let (old, now) = (PathBuf::from("/x/Photos"), PathBuf::from("/x/PHOTOS"));
        add_source(&c, &old).unwrap();
        c.execute("INSERT INTO excluded (path) VALUES (?1)", [path_blob(&old.join("private"))]).unwrap();
        for (k, path) in ["private/a.jpg", "b.jpg"].iter().enumerate() {
            let put = "INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (?1, 1, ?2, 0, 1, 1)";
            c.execute(put, params![k as i64 + 1, path_blob(&old.join(path))]).unwrap();
        }
        // A bookmark in a book since deleted, and a folder that only starts the same.
        for path in ["/x/Photos/gone.cbz", "/x/Photos2/other.cbz"] {
            c.execute("INSERT INTO bookmark (path, page) VALUES (?1, 3)", [path_blob(Path::new(path))]).unwrap();
        }
        let mut s = sources(&c).unwrap().remove(0);
        assert!(near_but_case(&s.path, &now) && near_but_case(&s.path, Path::new("/x/photos/trip")));
        assert!(!near_but_case(&s.path, Path::new("/x/Photos2")));
        rename_source_in_case(&c, &mut s, PathBuf::from("/x/other")).unwrap();
        assert_eq!(sources(&c).unwrap()[0].path, old, "another folder");
        rename_source_in_case(&c, &mut s, now.clone()).unwrap();
        assert_eq!((s.path, sources(&c).unwrap()[0].path.clone()), (now.clone(), now.clone()));
        assert_eq!(excluded(&c).unwrap(), [now.join("private")]);
        let seen: Vec<PathBuf> = visible_items(&c).unwrap().into_iter().map(|e| e.path).collect();
        assert_eq!(seen, [now.join("b.jpg")], "at once, before a scan");
        let mut st = c.prepare("SELECT path FROM bookmark ORDER BY path").unwrap();
        let kept: Vec<_> = st.query_map([], |r| Ok(blob_path(r.get(0)?))).unwrap().map(Result::unwrap).collect();
        assert_eq!(kept, [PathBuf::from("/x/PHOTOS/gone.cbz"), PathBuf::from("/x/Photos2/other.cbz")]);
        add_source(&c, &now).unwrap();
        assert_eq!(sources(&c).unwrap().len(), 1);
    }

    #[test]
    fn a_windows_path_reads_back_as_it_was() {
        assert_eq!(wide("C:\\絵 📷.png".as_bytes()), "C:\\絵 📷.png".encode_utf16().collect::<Vec<_>>());
        // U+D800 alone, and U+DFFF alone after a letter.
        assert_eq!(wide(b"\xED\xA0\x80"), [0xD800]);
        assert_eq!(wide(b"a\xED\xBF\xBFb"), [0x61, 0xDFFF, 0x62]);
        // U+D7FF, the last letter before them, is no half.
        assert_eq!(wide("\u{D7FF}".as_bytes()), [0xD7FF]);
        assert_eq!(wide(b"cut\xED\xA0"), [0x63, 0x75, 0x74, 0xFFFD, 0xFFFD]);
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt as _;
            let name: PathBuf = std::ffi::OsString::from_wide(&[0x61, 0xD83D, 0x62]).into();
            assert_eq!(blob_path(path_blob(&name).to_vec()), name);
        }
    }

    #[test]
    fn the_database_lives_in_a_rosier_folder() {
        assert!(crate::dirs::rosier_data().join("rosier.db").ends_with("rosier/rosier.db"));
    }

    #[test]
    fn regression_parent_source_preserves_items_and_metadata() {
        let (d, mut c) = tmpdb();
        let parent = d.0.join("pictures");
        let child = parent.join("trip");
        std::fs::create_dir_all(&child).unwrap();
        // Sources are stored canonical (/private/var on macOS, \\?\ on Windows).
        let (parent, child) = (parent.canonicalize().unwrap(), child.canonicalize().unwrap());
        std::fs::write(child.join("a.jpg"), b"a").unwrap();
        add_source(&c, &child).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_favorite(&c, id, true).unwrap();
        set_rating(&c, id, 4).unwrap();
        set_position(&c, id, &Watch { duration: Some(60.0), position: 12.0, at: 7, ..Default::default() }).unwrap();
        set_heat(&c, id, &[1.0, 2.0]).unwrap();
        std::fs::write(parent.join("b.jpg"), b"b").unwrap();
        add_source(&c, &parent).unwrap();
        let all = sources(&c).unwrap();
        let src = all.iter().find(|s| s.path == parent).unwrap();
        sync_source(&mut c, src).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(present_items(&c).unwrap().len(), 2);
        assert_eq!(present_items(&c).unwrap().iter().find(|e| e.path == child.join("a.jpg")).unwrap().id, id);
        assert_eq!(favorites(&c).unwrap(), vec![id]);
        assert_eq!(ratings(&c).unwrap()[&id], 4);
        assert_eq!(watch(&c).unwrap()[&id].position, 12.0);
        assert_eq!(heat(&c).unwrap()[&id], vec![1.0, 2.0]);
    }

    pub(super) fn tmpdb() -> (TempDir, Connection) {
        let d = TempDir::new("db");
        let c = open(&d.0.join("t.db")).unwrap();
        (d, c)
    }

    #[test]
    fn a_removed_folder_takes_its_hidden_folders_with_it() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("Photos");
        std::fs::create_dir_all(folder.join("Work")).unwrap();
        std::fs::write(folder.join("Work/a.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let other = d.0.join("Photos2/Work");
        set_excluded(&c, &src.path.join("Work"), true).unwrap();
        set_excluded(&c, &other, true).unwrap();
        remove_source(&c, src.id).unwrap();
        assert_eq!(excluded(&c).unwrap(), vec![other], "only the other folder's hidden folder stays");
    }

    /// A folder looked at in private mode, and then the one around it, both have back what they
    /// had before the mode.
    #[test]
    fn a_folder_around_a_private_one_leaves_what_that_had() {
        let (d, c) = tmpdb();
        let outer = d.0.join("outer");
        let inner = outer.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        let (outer, inner) = (outer.canonicalize().unwrap(), inner.canonicalize().unwrap());
        let (book, other) = (inner.join("b.cbz"), outer.join("a.cbz"));
        set_bookmark(&c, &book, 1, true).unwrap();
        set_bookmark(&c, &other, 3, true).unwrap();
        add_source_in(&c, &inner, true).unwrap();
        set_bookmark(&c, &book, 1, false).unwrap();
        set_bookmark(&c, &book, 2, true).unwrap();
        add_source_in(&c, &outer, true).unwrap();
        forget_private_source(&c, &outer).unwrap();
        let now = bookmarks(&c).unwrap();
        assert_eq!(
            (now[&book].iter().collect::<Vec<_>>(), now[&other].iter().collect::<Vec<_>>()),
            (vec![&1], vec![&3])
        );
    }

    /// What a folder had in the library is back once private mode forgets it, but for a folder in
    /// it that was added for good since. That keeps what it has by then.
    #[test]
    fn a_folder_kept_from_private_mode_keeps_its_marks_as_they_are() {
        let (d, c) = tmpdb();
        let outer = d.0.join("outer");
        let inner = outer.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        let (outer, inner) = (outer.canonicalize().unwrap(), inner.canonicalize().unwrap());
        let books = [outer.join("a.cbz"), inner.join("b.cbz")];
        books.iter().for_each(|b| set_bookmark(&c, b, 1, true).unwrap());
        add_source_in(&c, &outer, true).unwrap();
        add_source_in(&c, &inner, false).unwrap();
        for b in &books {
            set_bookmark(&c, b, 1, false).unwrap();
            set_bookmark(&c, b, 2, true).unwrap();
        }
        forget_private_source(&c, &outer).unwrap();
        let now = bookmarks(&c).unwrap();
        let pages = |b: &PathBuf| now[b].iter().copied().collect::<Vec<_>>();
        assert_eq!(books.each_ref().map(pages), [[1], [2]]);
    }

    /// A folder added in private mode is forgotten at the next start, with what
    /// is kept by path under it, when rosier ended without quitting (killed,
    /// crashed, power cut).
    #[test]
    fn a_private_folder_left_by_a_crash_is_forgotten_at_the_next_start() {
        let (d, c) = tmpdb();
        let (private, kept) = (d.0.join("secret"), d.0.join("photos"));
        for f in [&private, &kept] {
            std::fs::create_dir_all(f).unwrap();
            add_source(&c, f).unwrap();
        }
        set_private(&c, &private, true).unwrap();
        // The files are kept by the path the folder is scanned under.
        let inside = crate::media::canonical_or_original(&private);
        let book = inside.join("comic.cbz");
        set_turn(&c, &inside.join("a.jpg"), 1).unwrap();
        set_bookmark(&c, &book, 3, true).unwrap();
        set_layout(&c, &book, Some(1)).unwrap();
        // The next start.
        forget_private_sources(&c).unwrap();
        let left: Vec<PathBuf> = sources(&c).unwrap().into_iter().map(|s| s.path).collect();
        assert_eq!(left, vec![crate::media::canonical_or_original(&kept)]);
        assert!(turns(&c).unwrap().is_empty() && bookmarks(&c).unwrap().is_empty() && layouts(&c).unwrap().is_empty());
        // Added again outside private mode, a folder is the library's.
        add_source(&c, &private).unwrap();
        set_private(&c, &private, true).unwrap();
        set_private(&c, &private, false).unwrap();
        forget_private_sources(&c).unwrap();
        assert_eq!(sources(&c).unwrap().len(), 2);
    }

    /// A folder added for good inside a private one keeps its files and
    /// bookmarks when its name changes in case before the private one goes.
    #[test]
    fn a_kept_folder_renamed_in_case_is_kept() {
        let (d, mut c) = tmpdb();
        let secret = crate::media::canonical_or_original(&d.0).join("secret");
        std::fs::create_dir_all(secret.join("Keep")).unwrap();
        std::fs::write(secret.join("Keep/a.jpg"), b"x").unwrap();
        add_source_in(&c, &secret, true).unwrap();
        add_source(&c, &secret.join("Keep")).unwrap();
        let src = sources(&c).unwrap()[0].clone();
        sync_source_with(&mut c, &src, true).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_turn(&c, &secret.join("Keep/a.jpg"), 1).unwrap();
        std::fs::rename(secret.join("Keep"), secret.join("KEEP")).unwrap();
        assert_eq!(sync_source_with(&mut c, &src, true).unwrap().renamed.len(), 1);
        forget_private_sources(&c).unwrap();
        let left: Vec<PathBuf> = sources(&c).unwrap().into_iter().map(|s| s.path).collect();
        assert_eq!(left, vec![secret.join("KEEP")]);
        assert_eq!(present_items(&c).unwrap()[0].id, id);
        assert!(turns(&c).unwrap().contains_key(&secret.join("KEEP/a.jpg")));
    }

    /// A private folder taken out by hand is not forgotten once more at quit,
    /// with what was made in a folder added since.
    #[test]
    fn a_private_folder_taken_out_takes_nothing_later() {
        let (d, c) = tmpdb();
        let outer = crate::media::canonical_or_original(&d.0).join("secret");
        let (sub, keep) = (outer.join("sub"), outer.join("sub/Keep"));
        std::fs::create_dir_all(&keep).unwrap();
        add_source_in(&c, &sub, true).unwrap();
        remove_source(&c, sources(&c).unwrap()[0].id).unwrap();
        add_source_in(&c, &outer, true).unwrap();
        add_source(&c, &keep).unwrap();
        set_bookmark(&c, &keep.join("a.cbz"), 3, true).unwrap();
        for private in [&sub, &outer] {
            forget_private_source(&c, private).unwrap();
        }
        assert_eq!(sources(&c).unwrap()[0].path, keep);
        assert_eq!(bookmarks(&c).unwrap().len(), 1);
    }

    /// Databases made by released versions, v0.1.0 and v0.15.0, with a folder,
    /// a file and what the user did to it.
    ///
    /// All of it is there once this version has opened them, and a start does
    /// not take the folder for one added in private mode.
    #[test]
    fn a_released_versions_database_keeps_everything() {
        for (version, schema) in [
            ("0.1.0", include_str!("../tests/fixtures/schema-v0.1.0.sql")),
            ("0.15.0", include_str!("../tests/fixtures/schema-v0.15.0.sql")),
        ] {
            let d = TempDir::new("db");
            let path = d.0.join("old.db");
            {
                let c = Connection::open(&path).unwrap();
                c.execute_batch(schema).unwrap();
                c.execute_batch(
                    "INSERT INTO source (id, path, added) VALUES (3, x'2f61', 1);
                     INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (7, 3, x'2f612f62', 1, 10, 20);
                     INSERT INTO playlist (id, name, created) VALUES (1, 'favorites', 1);
                     INSERT INTO playlist_item (playlist_id, item_id, position) VALUES (1, 7, 0);",
                )
                .unwrap();
                if version != "0.1.0" {
                    c.execute_batch(
                        "INSERT INTO rating (item_id, stars) VALUES (7, 4);
                         INSERT INTO watch (item_id, duration, position, at) VALUES (7, 60, 30, 5);",
                    )
                    .unwrap();
                }
            }
            // `rosier list` only looks, before anything brought it up to date.
            {
                let c = open_read_only(&path).unwrap();
                assert!(private_elsewhere(&c, &[]).unwrap().is_empty(), "{version}");
                let counts: Vec<_> = source_counts(&c).unwrap().iter().map(|s| (s.present, s.missing)).collect();
                assert_eq!(counts, [(1, 0)], "{version}");
                assert!(!has_column(&c, "source", "private").unwrap(), "{version}: not written to");
            }
            for start in ["first", "second"] {
                let c = open(&path).unwrap_or_else(|e| panic!("{version}, {start} start: {e:#}"));
                forget_private_sources(&c).unwrap();
                let found = sources(&c).unwrap();
                assert_eq!(found.len(), 1, "{version}, {start} start");
                assert_eq!((found[0].id, found[0].path.as_path()), (3, Path::new("/a")));
                assert_eq!(present_items(&c).unwrap()[0].id, 7);
                assert_eq!(favorites(&c).unwrap(), vec![7]);
                if version != "0.1.0" {
                    assert_eq!(ratings(&c).unwrap()[&7], 4);
                    assert_eq!(watch(&c).unwrap()[&7].position, 30.0);
                }
                // The columns added since can be written.
                c.execute_batch(
                    "UPDATE source SET mounted = 1, private = 0; UPDATE item SET mtime_ns = 5;
                     UPDATE watch SET finished = 1",
                )
                .unwrap();
            }
        }
    }

    /// The disk fills or rosier is killed between adding a private folder and
    /// marking it. The folder is then not there, or it is marked.
    #[test]
    fn a_private_folder_is_never_added_without_its_mark() {
        let (d, c) = tmpdb();
        let private = d.0.join("secret");
        std::fs::create_dir_all(&private).unwrap();
        c.execute_batch(
            "CREATE TRIGGER full BEFORE UPDATE OF private ON source BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .unwrap();
        let _ = add_source_in(&c, &private, true);
        c.execute_batch("DROP TRIGGER full").unwrap();
        forget_private_sources(&c).unwrap();
        assert!(sources(&c).unwrap().is_empty(), "left in the library for good");
        // One a crash left, added again with `rosier add`, is the library's.
        add_source_in(&c, &private, true).unwrap();
        add_source(&c, &private).unwrap();
        forget_private_sources(&c).unwrap();
        assert_eq!(sources(&c).unwrap().len(), 1);
        // The library's own folder, added again in private mode, stays its.
        add_source_in(&c, &private, false).unwrap();
        add_source_in(&c, &private, true).unwrap();
        forget_private_sources(&c).unwrap();
        assert_eq!(sources(&c).unwrap().len(), 1);
    }

    /// A private folder around one of the library's leaves the library's own
    /// files and their stars when it is forgotten.
    #[test]
    fn a_private_folder_around_the_librarys_takes_nothing_with_it() {
        let (d, mut c) = tmpdb();
        let trip = d.0.join("photos/trip");
        std::fs::create_dir_all(&trip).unwrap();
        std::fs::write(trip.join("a.jpg"), b"x").unwrap();
        add_source(&c, &trip).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 5).unwrap();
        let book = src.path.join("a.cbz");
        set_bookmark(&c, &book, 3, true).unwrap();
        let around = d.0.join("photos");
        add_source_in(&c, &around, true).unwrap();
        forget_private_sources(&c).unwrap();
        // What the rosier that tried to add it does as it quits.
        forget_private_source(&c, &crate::media::canonical_or_original(&around)).unwrap();
        assert!(bookmarks(&c).unwrap().contains_key(&book));
        assert_eq!(sources(&c).unwrap().iter().map(|s| s.id).collect::<Vec<_>>(), vec![src.id]);
        assert_eq!(ratings(&c).unwrap().get(&id), Some(&5));
    }

    /// One rosier quits after another made its private folder the library's.
    #[test]
    fn a_private_folder_made_the_librarys_elsewhere_stays() {
        let (d, c) = tmpdb();
        let folder = d.0.join("secret");
        std::fs::create_dir_all(&folder).unwrap();
        let stored = crate::media::canonical_or_original(&folder);
        add_source_in(&c, &folder, true).unwrap();
        assert_eq!(private_elsewhere(&c, &[]).unwrap(), vec![stored.clone()]);
        assert!(private_elsewhere(&c, std::slice::from_ref(&stored)).unwrap().is_empty());
        add_source(&c, &folder).unwrap();
        assert!(private_elsewhere(&c, &[]).unwrap().is_empty());
        forget_private_source(&c, &stored).unwrap();
        assert_eq!(sources(&c).unwrap().len(), 1);
    }

    /// The view set for the folder itself goes too, and not that of a folder
    /// whose name only starts the same.
    #[test]
    fn a_private_folder_leaves_no_view_of_its_own() {
        let (d, c) = tmpdb();
        let folder = d.0.join("secret");
        std::fs::create_dir_all(&folder).unwrap();
        add_source_in(&c, &folder, true).unwrap();
        let stored = crate::media::canonical_or_original(&folder);
        let beside = stored.with_file_name("secrets");
        for p in [&stored, &stored.join("a.cbz"), &beside] {
            set_layout(&c, p, Some(1)).unwrap();
            set_crop(&c, p, true).unwrap();
        }
        forget_private_sources(&c).unwrap();
        assert_eq!(layouts(&c).unwrap().into_keys().collect::<Vec<_>>(), vec![beside.clone()]);
        assert_eq!(crops(&c).unwrap().into_keys().collect::<Vec<_>>(), vec![beside]);
    }

    /// Pages set alone, paired and skipped come back as they were, and with none left
    /// the row goes.
    #[test]
    fn pages_set_alone_and_paired_are_kept() {
        let (_d, c) = tmpdb();
        let book = Path::new("/books/a.cbz");
        let (pages, paired, skipped) = ([1, 12].into(), [3].into(), [0, 40].into());
        let mut shift = BookShift { size: 7, mtime: 8, mtime_ns: 9, pages, paired, skipped };
        set_shift(&c, book, &shift).unwrap();
        assert_eq!(shifts(&c).unwrap()[book], shift);
        shift.pages.clear();
        set_shift(&c, book, &shift).unwrap();
        assert_eq!(shifts(&c).unwrap()[book], shift);
        shift.paired.clear();
        set_shift(&c, book, &shift).unwrap();
        assert_eq!(shifts(&c).unwrap()[book], shift);
        shift.skipped.clear();
        set_shift(&c, book, &shift).unwrap();
        assert!(shifts(&c).unwrap().is_empty());
    }

    /// Taken out of the library by hand, a private folder leaves nothing either.
    /// One of the library's keeps the views for when it is added again.
    #[test]
    fn a_private_folder_taken_out_by_hand_leaves_nothing() {
        for private in [true, false] {
            let (d, c) = tmpdb();
            let folder = d.0.join("secret");
            std::fs::create_dir_all(&folder).unwrap();
            add_source_in(&c, &folder, private).unwrap();
            let src = sources(&c).unwrap().remove(0);
            set_crop(&c, &src.path.join("a.cbz"), true).unwrap();
            remove_source(&c, src.id).unwrap();
            assert_eq!(crops(&c).unwrap().is_empty(), private);
        }
    }

    /// Forgetting a private folder that fails halfway is tried again at the
    /// next start, which finds the folder by its row.
    #[test]
    fn a_private_folder_half_forgotten_is_forgotten_at_the_next_start() {
        let (d, c) = tmpdb();
        let private = d.0.join("secret");
        std::fs::create_dir_all(&private).unwrap();
        add_source_in(&c, &private, true).unwrap();
        let book = crate::media::canonical_or_original(&private).join("comic.cbz");
        set_bookmark(&c, &book, 3, true).unwrap();
        c.execute_batch("CREATE TRIGGER full BEFORE DELETE ON bookmark BEGIN SELECT RAISE(ABORT, 'disk full'); END;")
            .unwrap();
        assert!(forget_private_sources(&c).is_err());
        c.execute_batch("DROP TRIGGER full").unwrap();
        forget_private_sources(&c).unwrap();
        assert!(sources(&c).unwrap().is_empty() && bookmarks(&c).unwrap().is_empty());
    }

    /// An answer read from the file as it was is not kept for the file written
    /// over it in the same second at the same size.
    #[test]
    fn an_answer_for_the_file_of_a_moment_ago_is_not_kept() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        c.execute_batch("UPDATE item SET mtime_ns = 500").unwrap();
        let now = present_items(&c).unwrap().remove(0);
        let before = Entry { mtime_ns: 400, ..now.clone() };
        assert!(!set_shape_if_unchanged(&c, &before, (1, 1)).unwrap());
        assert!(!set_taken_if_unchanged(&c, &before, 1).unwrap());
        assert!(!set_duration_if_unchanged(&c, &before, 1.0).unwrap());
        assert!(shapes(&c).unwrap().is_empty() && taken(&c).unwrap().is_empty() && watch(&c).unwrap().is_empty());
        // Another file under the id, of the same size and time.
        let other = Entry { path: folder.join("b.jpg"), ..now };
        assert!(!set_shape_if_unchanged(&c, &other, (1, 1)).unwrap());
        assert!(!set_taken_if_unchanged(&c, &other, 1).unwrap());
        assert!(!set_duration_if_unchanged(&c, &other, 1.0).unwrap());
        // The file as it is, and one whose nanoseconds are not known.
        for read in [now.clone(), Entry { mtime_ns: 0, ..now }] {
            assert!(set_shape_if_unchanged(&c, &read, (2, 2)).unwrap());
            assert!(set_taken_if_unchanged(&c, &read, 2).unwrap());
            assert!(set_duration_if_unchanged(&c, &read, 2.0).unwrap());
        }
    }

    #[test]
    fn an_items_favorites_are_found_without_reading_them_all() {
        let (_d, c) = tmpdb();
        let plan: String =
            c.query_row("EXPLAIN QUERY PLAN DELETE FROM playlist_item WHERE item_id = 1", [], |r| r.get(3)).unwrap();
        assert!(plan.contains("SEARCH"), "{plan}");
    }

    #[test]
    fn an_older_database_gets_the_nanoseconds_column() {
        let d = TempDir::new("db");
        let path = d.0.join("old.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE item (id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, path BLOB NOT NULL UNIQUE,
                 kind INTEGER NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL, missing INTEGER NOT NULL DEFAULT 0);
                 INSERT INTO item (source_id, path, kind, size, mtime) VALUES (1, x'2f61', 0, 1, 2);",
            )
            .unwrap();
        }
        let c = open(&path).unwrap();
        assert_eq!(c.query_row("SELECT mtime_ns FROM item", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        drop(c);
        open(&path).expect("opens again once migrated");
    }

    #[test]
    fn removing_a_source_tells_the_ids_that_went() {
        let dir = TempDir::new("removed-ids");
        for f in ["a/1.jpg", "a/2.jpg", "b/1.jpg"] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let mut c = open(&dir.join("t.db")).unwrap();
        for d in ["a", "b"] {
            add_source(&c, &dir.join(d)).unwrap();
        }
        let all = sources(&c).unwrap();
        for s in &all {
            sync_source(&mut c, s).unwrap();
        }
        let a = all.into_iter().find(|s| s.path.ends_with("a")).unwrap();
        // One gone from disk still has its row, and its id.
        std::fs::remove_file(dir.join("a/2.jpg")).unwrap();
        sync_source(&mut c, &a).unwrap();
        assert_eq!(remove_source(&c, a.id).unwrap().len(), 2);
        assert!(remove_source(&c, a.id).unwrap().is_empty());
    }

    #[test]
    fn read_only_inspection_never_initializes_schema_or_favorites() {
        let (d, c) = tmpdb();
        let ro = open_read_only(&d.0.join("t.db")).unwrap();
        assert!(source_counts(&ro).unwrap().is_empty());
        assert!(counts(&ro).unwrap().iter().all(|(_, n)| *n == 0));
        assert_eq!(c.query_row("SELECT COUNT(*) FROM playlist", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert!(ro.execute("INSERT INTO source (path, added) VALUES (x'61', 0)", []).is_err());
        let empty = d.0.join("empty.db");
        Connection::open(&empty).unwrap();
        let ro = open_read_only(&empty).unwrap();
        assert!(counts(&ro).is_err());
        assert_eq!(ro.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn excluded_folders_round_trip() {
        let (_d, c) = tmpdb();
        let p = std::path::Path::new("/media/x/sub");
        set_excluded(&c, p, true).unwrap();
        set_excluded(&c, p, true).unwrap();
        assert_eq!(excluded(&c).unwrap(), vec![p.to_path_buf()]);
        set_excluded(&c, p, false).unwrap();
        assert!(excluded(&c).unwrap().is_empty());
    }

    #[test]
    fn hidden_folders_drop_out_of_the_visible_items() {
        let (d, mut c) = tmpdb();
        let media = d.0.join("m");
        std::fs::create_dir_all(media.join("keep")).unwrap();
        std::fs::create_dir_all(media.join("hide/deep")).unwrap();
        for n in ["keep/1.jpg", "hide/2.jpg", "hide/deep/3.png", "top.mp4"] {
            std::fs::write(media.join(n), b"x").unwrap();
        }
        add_source(&c, &media).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        set_excluded(&c, &src.path.join("hide"), true).unwrap();
        let names: Vec<String> =
            visible_items(&c).unwrap().iter().map(|e| e.path.file_name().unwrap().to_string_lossy().into()).collect();
        assert_eq!(names, vec!["1.jpg", "top.mp4"]);
        // One file read alone agrees with the whole list.
        let keep = visible_item(&c, &src.path.join("keep/1.jpg")).unwrap().expect("a visible file");
        let listed = visible_items(&c).unwrap().into_iter().find(|e| e.path == keep.path).unwrap();
        assert_eq!((keep.id, keep.kind, keep.size, keep.mtime), (listed.id, listed.kind, listed.size, listed.mtime));
        assert!(visible_item(&c, &src.path.join("hide/2.jpg")).unwrap().is_none(), "hidden");
        assert!(visible_item(&c, &src.path.join("nope.jpg")).unwrap().is_none(), "not indexed");
    }

    #[test]
    fn favorites_keep_order_and_toggle() {
        let (d, mut c) = tmpdb();
        let media = d.0.join("m");
        std::fs::create_dir_all(&media).unwrap();
        for n in ["1.jpg", "2.jpg", "3.jpg"] {
            std::fs::write(media.join(n), b"x").unwrap();
        }
        add_source(&c, &media).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
        set_favorite(&c, ids[2], true).unwrap();
        set_favorite(&c, ids[0], true).unwrap();
        set_favorite(&c, ids[0], true).unwrap(); // idempotent
        assert_eq!(favorites(&c).unwrap(), vec![ids[2], ids[0]]);
        set_favorite(&c, ids[2], false).unwrap();
        assert_eq!(favorites(&c).unwrap(), vec![ids[0]]);
        // Removing the source drops its playlist entries too.
        remove_source(&c, src.id).unwrap();
        assert!(favorites(&c).unwrap().is_empty());
    }

    #[test]
    fn a_folder_inside_a_source_is_not_added_again() {
        let (d, c) = tmpdb();
        let inner = d.0.join("m/trip");
        std::fs::create_dir_all(&inner).unwrap();
        add_source(&c, &d.0.join("m")).unwrap();
        add_source(&c, &inner).unwrap();
        add_source(&c, &d.0.join("m")).unwrap();
        assert_eq!(sources(&c).unwrap().len(), 1);
    }

    #[test]
    fn ratings_are_set_changed_and_taken_away() {
        let (d, mut c) = tmpdb();
        let media = d.0.join("m");
        std::fs::create_dir_all(&media).unwrap();
        for n in ["1.jpg", "2.jpg"] {
            std::fs::write(media.join(n), b"x").unwrap();
        }
        add_source(&c, &media).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
        set_rating(&c, ids[0], 3).unwrap();
        set_rating(&c, ids[1], 5).unwrap();
        set_rating(&c, ids[0], 4).unwrap();
        assert_eq!(ratings(&c).unwrap(), HashMap::from([(ids[0], 4), (ids[1], 5)]));
        set_rating(&c, ids[1], 0).unwrap();
        assert_eq!(ratings(&c).unwrap(), HashMap::from([(ids[0], 4)]));
        // Forgetting the folder forgets its ratings.
        remove_source(&c, src.id).unwrap();
        assert!(ratings(&c).unwrap().is_empty());
    }

    #[test]
    fn watch_keeps_length_and_position_apart() {
        let (d, mut c) = tmpdb();
        let media = d.0.join("m");
        std::fs::create_dir_all(&media).unwrap();
        for n in ["a.mp4", "b.mp4"] {
            std::fs::write(media.join(n), b"x").unwrap();
        }
        add_source(&c, &media).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
        set_duration(&c, ids[0], 120.0).unwrap();
        // A position saved without a length keeps the one already known.
        set_position(&c, ids[0], &Watch { duration: None, position: 30.0, at: 7, finished: false }).unwrap();
        set_position(&c, ids[1], &Watch { duration: Some(60.0), position: 12.5, at: 9, finished: true }).unwrap();
        // And a length read later keeps the position.
        set_duration(&c, ids[1], 61.0).unwrap();
        let w = watch(&c).unwrap();
        assert_eq!(w[&ids[0]], Watch { duration: Some(120.0), position: 30.0, at: 7, finished: false });
        assert_eq!(w[&ids[1]], Watch { duration: Some(61.0), position: 12.5, at: 9, finished: true });
        set_heat(&c, ids[0], &[0.0, 1.5, 3.25]).unwrap();
        assert_eq!(heat(&c).unwrap()[&ids[0]], vec![0.0, 1.5, 3.25]);
        remove_source(&c, src.id).unwrap();
        assert!(watch(&c).unwrap().is_empty(), "removing the source forgets its videos");
        assert!(heat(&c).unwrap().is_empty());
    }

    /// RAW files whose date rosier could not read are looked at again, once.
    #[test]
    fn dates_that_could_not_be_read_are_read_again() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        for file in ["a.CR3", "b.raf", "c.nef", "d.orf"] {
            std::fs::write(folder.join(file), b"x").unwrap();
        }
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let undated = |c: &Connection| {
            for e in present_items(c).unwrap() {
                set_taken(c, e.id, if e.path.ends_with("d.orf") { 5 } else { 0 }).unwrap();
            }
        };
        let dated = |c: &Connection| {
            let taken = taken(c).unwrap();
            let items = present_items(c).unwrap().into_iter().filter(|e| taken.contains_key(&e.id));
            let mut names: Vec<_> = items.map(|e| e.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        undated(&c);
        c.execute_batch("PRAGMA user_version = 0").unwrap();
        let c = open(&d.0.join("t.db")).unwrap();
        assert_eq!(dated(&c), ["c.nef", "d.orf"]);
        undated(&c);
        assert_eq!(dated(&open(&d.0.join("t.db")).unwrap()).len(), 4, "once");
    }

    /// A tag has the files it was put on, follows its new name, and goes from a file with the
    /// file. One onto the name of another leaves one tag with the files of both.
    #[test]
    fn tags_are_kept_with_their_files() {
        use crate::tags::Change;
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        for file in ["a.png", "b.png", "c.png"] {
            std::fs::write(folder.join(file), file).unwrap();
        }
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
        let put = |c: &Connection, id: i64, name: &str, on: bool| {
            change_tags(c, &Change::Put { id, name: name.into(), on }).unwrap();
        };
        let rename = |c: &Connection, from: &str, to: &str| {
            change_tags(c, &Change::Rename { from: from.into(), to: to.into() }).unwrap();
        };
        let of = |all: &[(&str, &[i64])]| -> HashMap<String, HashSet<i64>> {
            all.iter().map(|(name, ids)| (name.to_string(), ids.iter().copied().collect())).collect()
        };
        change_tags(&c, &Change::New { name: "empty".into(), private: false }).unwrap();
        put(&c, ids[0], "owl", true);
        put(&c, ids[1], "owl", true);
        put(&c, ids[1], "owl", true);
        put(&c, ids[2], "bear", true);
        put(&c, 999, "bear", true);
        put(&c, ids[1], "owl", false);
        assert_eq!(tags(&c).unwrap(), of(&[("empty", &[]), ("owl", &[ids[0]]), ("bear", &[ids[2]])]));
        assert!(marked(&c).unwrap().ids.contains(&ids[0]));
        rename(&c, "owl", "Owl");
        rename(&c, "gone", "new");
        rename(&c, "bear", "Owl");
        assert_eq!(tags(&c).unwrap(), of(&[("empty", &[]), ("Owl", &[ids[0], ids[2]])]));
        // A renamed file keeps it, and one that is gone for another of its name does not.
        std::fs::rename(folder.join("a.png"), folder.join("z.png")).unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(tags(&c).unwrap()["Owl"].len(), 2);
        change_tags(&c, &Change::Delete("empty".into())).unwrap();
        remove_source(&c, src.id).unwrap();
        assert_eq!(tags(&c).unwrap(), of(&[("Owl", &[])]), "the tag stays for other files");
    }

    #[test]
    fn searches_are_kept_by_their_names() {
        use crate::filters::{KindFilter, Orientation};
        use crate::saved::{Change, Search};
        let (_d, c) = tmpdb();
        let one = |name: &str, kind, orientation, used| Search {
            name: name.into(),
            text: "夜 -draft".into(),
            kind,
            orientation,
            used,
        };
        let mut all = vec![
            one("a", KindFilter::Books, Orientation::Square, 1),
            one("b", KindFilter::Videos, Orientation::Wide, 2),
            one("c", KindFilter::Photos, Orientation::Tall, 3),
            one("d", KindFilter::All, Orientation::All, 4),
        ];
        for s in &all {
            change_searches(&c, &Change::New(s.clone())).unwrap();
        }
        assert_eq!(searches(&c).unwrap(), all);
        change_searches(&c, &Change::Rename { search: all[0].clone(), to: "z".into() }).unwrap();
        change_searches(&c, &Change::Used(all[1].clone(), 9)).unwrap();
        change_searches(&c, &Change::Delete(all[2].clone())).unwrap();
        (all[0].name, all[1].used) = ("z".into(), 9);
        all.remove(2);
        let mut now = searches(&c).unwrap();
        now.sort_by(|a, b| (a.name == "z").cmp(&(b.name == "z")).reverse().then(a.name.cmp(&b.name)));
        assert_eq!(now, all);
        c.execute("UPDATE search SET kind = 77 WHERE name = 'z'", []).unwrap();
        assert_eq!(searches(&c).unwrap().len(), 2, "a kind of a newer rosier");
    }

    /// A tag made in private mode goes with it, unless a file of the library has it.
    #[test]
    fn tags_made_in_private_mode_leave_nothing() {
        use crate::tags::Change;
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.png"), "a").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        for (name, private) in [("public", false), ("secret", true), ("used", true)] {
            change_tags(&c, &Change::New { name: name.into(), private }).unwrap();
        }
        change_tags(&c, &Change::Put { id, name: "used".into(), on: true }).unwrap();
        for _ in 0..2 {
            forget_private_sources(&c).unwrap();
            let mut left: Vec<String> = tags(&c).unwrap().into_keys().collect();
            left.sort();
            assert_eq!(left, ["public", "used"]);
            forget_private_tag(&c, "public").unwrap();
            // It is as any other from now on.
            change_tags(&c, &Change::Put { id, name: "used".into(), on: false }).unwrap();
        }
    }

    /// What was kept of the pictures before their settings were is read again, once.
    #[test]
    fn prompts_kept_without_the_settings_are_read_again() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.png"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let note = |c: &Connection| {
            assert!(set_prompt_if_unchanged(c, &present_items(c).unwrap()[0], "anowl").unwrap());
        };
        for version in 1..=3 {
            note(&c);
            c.execute_batch(&format!("PRAGMA user_version = {version}")).unwrap();
            c = open(&d.0.join("t.db")).unwrap();
            assert!(prompts(&c).unwrap().is_empty(), "from version {version}");
        }
        note(&c);
        assert_eq!(prompts(&open(&d.0.join("t.db")).unwrap()).unwrap().len(), 1, "once");
    }

    /// Only the last opened are kept, and an older time does not take a
    /// place back.
    #[test]
    fn the_folders_opened_last_are_kept() {
        let (_d, c) = tmpdb();
        for i in 0..crate::recent::KEPT as i64 + 3 {
            set_recent(&c, Path::new(&format!("/{i}")), Some(i)).unwrap();
        }
        set_recent(&c, Path::new("/100"), Some(1000)).unwrap();
        set_recent(&c, Path::new("/100"), Some(5)).unwrap();
        set_recent(&c, Path::new("/202"), None).unwrap();
        let kept = recent(&c).unwrap();
        assert_eq!(kept.len(), crate::recent::KEPT - 1);
        assert_eq!(kept[..2], [("/100".into(), 1000), ("/201".into(), 201)]);
        assert_eq!(kept.last().unwrap().0, Path::new("/3"));
    }

    /// A number SQLite gave to another file after the first one was taken out is told
    /// from the file it was.
    #[test]
    fn a_number_that_went_to_another_file_is_told() {
        let dir = TempDir::new("numbers");
        for sub in ["a", "b"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
            std::fs::write(dir.join(sub).join("1.jpg"), b"x").unwrap();
        }
        let mut conn = open(&dir.join("r.db")).unwrap();
        let add = |conn: &mut Connection, sub: &str| {
            add_source(conn, &dir.join(sub)).unwrap();
            let s = sources(conn).unwrap().pop().unwrap();
            sync_source(conn, &s).unwrap();
            present_items(conn).unwrap().remove(0)
        };
        let a = add(&mut conn, "a");
        let v = a.version();
        assert!(!is_another(&conn, a.id, &a.path, v, false).unwrap());
        // Found moved by another rosier it is the same file, and written over since what is in
        // it is another.
        assert!(!is_another(&conn, a.id, &dir.join("moved/1.jpg"), v, true).unwrap());
        let edited = Version { size: v.size + 1, ..v };
        assert!(!is_another(&conn, a.id, &a.path, edited, false).unwrap());
        assert!(is_another(&conn, a.id, &a.path, edited, true).unwrap());
        let source = sources(&conn).unwrap()[0].id;
        remove_source(&conn, source).unwrap();
        // As a rosier up to 0.23 does.
        give_numbers_again(&conn);
        let b = add(&mut conn, "b");
        assert_eq!(a.id, b.id);
        assert!(is_another(&conn, a.id, &a.path, Version { mtime: v.mtime + 1, ..v }, false).unwrap());
    }

    /// Two rosiers on one library do not take each other's tags and searches.
    #[test]
    fn what_two_rosiers_name_alike_stays_apart() {
        use crate::saved::Search;
        let dir = TempDir::new("alike");
        let c = open(&dir.join("r.db")).unwrap();
        let tag = |name: &str, private| crate::tags::Change::New { name: name.into(), private };
        change_tags(&c, &tag("owl", false)).unwrap();
        change_tags(&c, &tag("secret", true)).unwrap();
        assert_eq!(private_tags(&c).unwrap(), HashSet::from(["secret".to_string()]));
        // Made here too, it stays when the other one quits.
        change_tags(&c, &tag("secret", false)).unwrap();
        forget_private_tag(&c, "secret").unwrap();
        assert!(private_tags(&c).unwrap().is_empty() && tags(&c).unwrap().contains_key("secret"));

        let kept = |name: &str, text: &str| Search {
            name: name.into(),
            text: text.into(),
            kind: crate::filters::KindFilter::All,
            orientation: crate::filters::Orientation::All,
            used: 1,
        };
        let keep = |s: Search| change_searches(&c, &crate::saved::Change::New(s)).unwrap();
        keep(kept("Print", "model:owl"));
        keep(kept("Print", "model:bear"));
        // Tried again after a failure.
        keep(kept("Print", "model:owl"));
        let change = |change| change_searches(&c, &change).unwrap();
        change(crate::saved::Change::Rename { search: kept("Print 2", "model:bear"), to: "Print".into() });
        let mut all: Vec<_> = searches(&c).unwrap().into_iter().map(|s| (s.name, s.text)).collect();
        all.sort();
        assert_eq!(all, [("Print".into(), "model:owl".into()), ("Print 2".to_string(), "model:bear".to_string())]);
        // The rosier that kept the second one knows it as "Print".
        change(crate::saved::Change::Delete(kept("Print", "model:bear")));
        let left: Vec<_> = searches(&c).unwrap().into_iter().map(|s| s.text).collect();
        assert_eq!(left, ["model:owl"]);
    }

    /// A new file never gets the number of one that went. Another rosier that
    /// has the library open would give it the stars and favorites of that one.
    #[test]
    fn a_number_is_given_to_one_file_only() {
        let dir = TempDir::new("numbers-once");
        for sub in ["a", "b", "c"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
            std::fs::write(dir.join(sub).join("1.jpg"), b"x").unwrap();
        }
        let mut conn = open(&dir.join("r.db")).unwrap();
        for sub in ["a", "b"] {
            add_source(&conn, &dir.join(sub)).unwrap();
        }
        let all = sources(&conn).unwrap();
        all.iter().for_each(|s| drop(sync_source(&mut conn, s).unwrap()));
        let last = present_items(&conn).unwrap().iter().map(|e| e.id).max().unwrap();
        // Each way out and in: with its folder, over a deleted name, and one
        // file on its own.
        remove_source(&conn, all[1].id).unwrap();
        std::fs::write(dir.join("a/2.jpg"), b"x").unwrap();
        sync_source(&mut conn, &all[0]).unwrap();
        let second = present_items(&conn).unwrap().iter().map(|e| e.id).max().unwrap();
        assert!(second > last, "{second} after {last}");
        std::fs::remove_file(dir.join("a/2.jpg")).unwrap();
        sync_source(&mut conn, &all[0]).unwrap();
        std::fs::write(dir.join("a/2.jpg"), b"another").unwrap();
        assert!(add_file(&conn, &all[0].path.join("2.jpg")).unwrap());
        let third = present_items(&conn).unwrap().iter().map(|e| e.id).max().unwrap();
        assert!(third > second, "{third} after {second}");
    }

    /// The parts of a video watched in two rosiers add up to what either saw.
    #[test]
    fn the_parts_watched_elsewhere_stay() {
        let (_d, c) = tmpdb();
        c.execute_batch(
            "INSERT INTO source (id, path, added) VALUES (1, x'2f', 0);
             INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (1, 1, x'2f61', 1, 1, 1);",
        )
        .unwrap();
        set_heat(&c, 1, &[0.0, 2.0, 5.0]).unwrap();
        set_heat(&c, 1, &[1.0, 3.0, 0.0]).unwrap();
        assert_eq!(heat(&c).unwrap()[&1], [1.0, 3.0, 5.0]);
    }

    /// A change of pages saved late, for the book that was under the name before,
    /// leaves the pages of the one there now.
    #[test]
    fn a_late_change_of_pages_is_not_for_another_book() {
        let (_d, c) = tmpdb();
        c.execute_batch(
            "INSERT INTO source (id, path, added) VALUES (1, x'2f', 0);
             INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (1, 1, x'2f61', 2, 20, 2);",
        )
        .unwrap();
        let book = Path::new("/a");
        let of = |size, mtime, page| BookShift { size, mtime, skipped: [page].into(), ..Default::default() };
        let none = |s: &BookShift| BookShift { skipped: Default::default(), ..s.clone() };
        let now = of(20, 2, 4);
        change_shift(&c, book, &none(&now), &now).unwrap();
        let late = of(10, 1, 2);
        change_shift(&c, book, &none(&late), &late).unwrap();
        assert_eq!(shifts(&c).unwrap()[book], now);
    }
}
