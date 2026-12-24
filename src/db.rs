//! The library index, in one SQLite file under the user's data dir. It holds
//! which folders are sources and what files they hold, and what rosier
//! learned or was told about each file (favorites, stars, hidden files,
//! where a video or book was left, dates taken, shapes, turns, bookmarks
//! and page layouts). rosier never writes the media files themselves.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use rayon::slice::ParallelSliceMut as _;
use rusqlite::{Connection, OptionalExtension as _, params};

use crate::media::{self, Entry, Kind};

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
-- Seconds watched in each stretch of a video (little-endian f32s).
CREATE TABLE IF NOT EXISTS heat (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    bins    BLOB NOT NULL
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
-- Book view per folder or book (crate::book::Layout as bits). A folder
-- without a row is shown one item at a time.
CREATE TABLE IF NOT EXISTS book_layout (
    path BLOB PRIMARY KEY,
    bits INTEGER NOT NULL
);
-- Pictures the user turned, in quarter turns clockwise (1 to 3).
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
-- them (comma separated, from 0); kept for the file of that size and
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
    Ok(())
}

/// Adds the integer `column`, 0 in every row, to a `table` made without it.
fn add_column(conn: &Connection, table: &str, column: &str) -> Result<()> {
    let has: bool =
        conn.query_row("SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)", [table, column], |r| {
            r.get(0)
        })?;
    if !has {
        conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"))?;
    }
    Ok(())
}

/// Inspection must not create a database or migrate its schema.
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
        ("excluded", "SELECT COUNT(*) FROM excluded"),
    ];
    queries.into_iter().map(|(name, sql)| Ok((name, conn.query_row(sql, [], |r| r.get(0))?))).collect()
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
    ];
    queries.into_iter().map(|(name, sql)| Ok((name, conn.query_row(sql, [source], |r| r.get(0))?))).collect()
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Paths are stored as the platform's own encoding of the OS string, so any
/// file name round-trips (not only valid UTF-8).
pub(crate) fn path_blob(p: &Path) -> &[u8] {
    p.as_os_str().as_encoded_bytes()
}

/// The path `path_blob` wrote as `b`. An older rosier may have written it,
/// built with another Rust, so nothing is taken for granted of the bytes.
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

/// The UTF-16 of a Windows path in the encoding `path_blob` keeps: UTF-8, in
/// which half a surrogate pair, as a file name may have, takes three bytes
/// of its own.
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

/// A video's length and where playback stopped, in seconds; for a book,
/// its page count and the page reading stopped at (counted from 0).
/// `position` 0 means from the start (never watched or read, or finished).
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

/// Adds `path` as a source, unless a source already holds it (then its
/// files are already in the library).
pub fn add_source(conn: &Connection, path: &Path) -> Result<()> {
    add_source_in(conn, path, false)
}

/// Adds `path` as a source, in private mode or not (see `add_source`). A folder
/// new to the library in private mode is marked, so a crash does not leave
/// it in for good (see `forget_private_sources`). One added outside private
/// mode is the library's from then on. The folder and its mark are saved
/// together or not at all.
pub fn add_source_in(conn: &Connection, path: &Path, private: bool) -> Result<()> {
    let path = crate::media::canonical_or_original(path);
    let tx = conn.unchecked_transaction()?;
    let existing = sources(&tx)?;
    if existing.iter().any(|s| path.starts_with(&s.path)) {
        if !private {
            tx.execute("UPDATE source SET private = 0 WHERE path = ?1", [path_blob(&path)])?;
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
    // Keep item ids: favorites, ratings and playback history refer to them.
    for child in existing.iter().filter(|s| s.path.starts_with(&path)) {
        tx.execute("UPDATE item SET source_id = ?1 WHERE source_id = ?2", params![parent, child.id])?;
        tx.execute("DELETE FROM source WHERE id = ?1", [child.id])?;
    }
    tx.commit()?;
    Ok(())
}

fn is_private(conn: &Connection, source: i64) -> bool {
    conn.query_row("SELECT private FROM source WHERE id = ?1", [source], |r| r.get::<_, i64>(0)).is_ok_and(|p| p != 0)
}

/// The folders another rosier on this database added in private mode: those
/// marked so and not among `own`. They are shown in that one alone. Shown
/// here too, their thumbnails and names were kept.
pub fn private_elsewhere(conn: &Connection, own: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut st = conn.prepare("SELECT path FROM source WHERE private != 0")?;
    let all = st.query_map([], |r| Ok(blob_path(r.get(0)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(all.into_iter().filter(|p| !own.contains(p)).collect())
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

/// Those with stars, favorites, hidden files, turns and bookmarks.
pub fn marked(conn: &Connection) -> Result<Marked> {
    let mut ids = hidden_items(conn)?;
    ids.extend(favorites(conn)?);
    ids.extend(ratings(conn)?.into_keys());
    Ok(Marked { ids, paths: turns(conn)?.into_keys().chain(bookmarks(conn)?.into_keys()).collect() })
}

/// Sums over the files in the index. They differ once a file was added,
/// changed or went, by this rosier or another one on the same library.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp([f64; 5]);

/// The stamp of the files `present_items` lists, without reading them all in.
pub fn stamp(conn: &Connection) -> Result<Stamp> {
    let sums =
        "SELECT COUNT(*) * 1.0, TOTAL(id), TOTAL(size), TOTAL(mtime), TOTAL(mtime_ns) FROM item WHERE missing = 0";
    Ok(conn.query_row(sums, [], |r| Ok(Stamp([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?])))?)
}

/// Every file that the last scans found outside the hidden folders.
pub fn visible_items(conn: &Connection) -> Result<Vec<Entry>> {
    let hidden = excluded(conn)?;
    let mut items = present_items(conn)?;
    items.retain(|e| !hidden.iter().any(|x| e.path.starts_with(x)));
    Ok(items)
}

/// The file at `path`, if it is in the index, present and not hidden: one
/// row of `visible_items`, read without reading the rest.
pub fn visible_item(conn: &Connection, path: &Path) -> Result<Option<Entry>> {
    if excluded(conn)?.iter().any(|x| path.starts_with(x)) {
        return Ok(None);
    }
    let mut st =
        conn.prepare("SELECT id, path, kind, size, mtime, mtime_ns FROM item WHERE missing = 0 AND path = ?1")?;
    Ok(st.query_map([path_blob(path)], entry_row)?.next().transpose()?)
}

/// What a source sync changed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncStats {
    /// Items whose file changed (size or time): their date taken is read
    /// again, since the file may now say another, and a video's length,
    /// place and watch profile are forgotten, since it may be another video.
    pub changed_ids: Vec<i64>,
    pub added: usize,
    pub changed: usize,
    pub missing: usize,
    /// Folders and files that could not be read; their items were left as
    /// they were.
    pub unreadable: usize,
    /// Files deleted while their folder was there and made again under the
    /// same name. Their turns and bookmarks are forgotten with them.
    pub replaced: Vec<PathBuf>,
    /// The ids of the files `replaced` dropped. SQLite may give the new
    /// file the same id, so what is kept in memory by id is dropped too.
    pub replaced_ids: Vec<i64>,
    /// Files renamed in case only on a folder that ignores case, from and
    /// to. Their turns and bookmarks go with them.
    pub renamed: Vec<(PathBuf, PathBuf)>,
    /// Items indexed before rosier kept the nanoseconds of mtime, which
    /// now has them: nothing changed for the user, but the index is read
    /// again so the next change within a second is seen.
    pub backfilled: usize,
}

impl SyncStats {
    /// Adds what another source's sync changed. Every field is named, so one
    /// added later is not left out here.
    pub fn add(&mut self, other: SyncStats) {
        let SyncStats { changed_ids, added, changed, missing, unreadable, replaced, replaced_ids, renamed, backfilled } =
            other;
        self.changed_ids.extend(changed_ids);
        self.added += added;
        self.changed += changed;
        self.missing += missing;
        self.unreadable += unreadable;
        self.replaced.extend(replaced);
        self.replaced_ids.extend(replaced_ids);
        self.renamed.extend(renamed);
        self.backfilled += backfilled;
    }

    pub fn is_empty(&self) -> bool {
        // Unreadable paths alone change nothing in the index.
        self.added == 0 && self.changed == 0 && self.missing == 0 && self.backfilled == 0 && self.renamed.is_empty()
    }
}

fn kind_code(kind: Kind) -> i64 {
    match kind {
        Kind::Image => 0,
        Kind::Video => 1,
        Kind::Book => 2,
    }
}

/// Puts one file into the index ahead of its source's scan, so a file
/// opened from the command line shows before the rest of its folder is
/// read. The scan then finds it known and leaves it alone. Does nothing for
/// a file no source holds or rosier does not show.
pub fn add_file(conn: &Connection, path: &Path) -> Result<()> {
    let Some(src) = sources(conn)?.into_iter().find(|s| path.starts_with(&s.path)) else { return Ok(()) };
    let Some(e) = media::entry(path.to_path_buf(), || std::fs::metadata(path).ok()) else { return Ok(()) };
    conn.execute(
        "INSERT OR IGNORE INTO item (source_id, path, kind, size, mtime, mtime_ns, missing) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
        params![src.id, path_blob(&e.path), kind_code(e.kind), e.size as i64, e.mtime as i64, e.mtime_ns],
    )?;
    Ok(())
}

/// `item.missing` of a file deleted while its source folder was there.
const GONE: i64 = 1;
/// `item.missing` of a file whose source folder, or the drive below it that
/// has the file, was not there (a drive taken out).
const OUT: i64 = 2;

/// Rescans one source and reconciles the index with what is on disk.
pub fn sync_source(conn: &mut Connection, src: &Source) -> Result<SyncStats> {
    sync_source_with(conn, src, cfg!(any(windows, target_os = "macos")))
}

#[cfg(test)]
std::thread_local! {
    /// Run once by the next sync right after its scan of the disk: another
    /// rosier syncing in between, in the tests.
    static AFTER_SCAN: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

/// Whether `dir` is on another device than its parent folder: a mount
/// point with its drive in. None where that cannot be told (not Unix).
fn own_device(dir: &Path) -> Option<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let parent = dir.parent()?;
        Some(std::fs::metadata(dir).ok()?.dev() != std::fs::metadata(parent).ok()?.dev())
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        None
    }
}

/// [`sync_source`] on a folder whose names ignore case (`ignore_case`) or not.
fn sync_source_with(conn: &mut Connection, src: &Source, ignore_case: bool) -> Result<SyncStats> {
    sync_scan(conn, src, ignore_case, media::scan(&src.path), &own_device)
}

/// Which of the drives seen below `src` are out now: nothing of theirs was
/// found, and their folder is gone or on the device around it. Notes the
/// drives `scan` found, for when they go.
fn drives_out(
    tx: &rusqlite::Transaction,
    src: &Source,
    scan: &media::Scan,
    own_device: &dyn Fn(&Path) -> Option<bool>,
) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let known: Vec<PathBuf> = {
        let mut st = tx.prepare("SELECT path FROM drive WHERE source_id = ?1")?;
        let rows = st.query_map([src.id], |r| r.get(0))?;
        rows.map(|r| r.map(blob_path)).collect::<Result<_, _>>()?
    };
    for d in &known {
        if scan.drives.contains(d) || own_device(d) == Some(true) {
            continue;
        }
        if scan.entries.iter().any(|e| e.path.starts_with(d)) {
            // A plain folder with files of its own by now.
            tx.execute("DELETE FROM drive WHERE source_id = ?1 AND path = ?2", params![src.id, path_blob(d)])?;
        } else {
            out.push(d.clone());
        }
    }
    for d in scan.drives.iter().filter(|d| !known.contains(d)) {
        tx.execute("INSERT INTO drive (source_id, path) VALUES (?1, ?2)", params![src.id, path_blob(d)])?;
    }
    Ok(out)
}

/// Reconciles the index with what `scan` found in `src`, `own_device`
/// telling whether a folder is a mount point with its drive in.
fn sync_scan(
    conn: &mut Connection,
    src: &Source,
    ignore_case: bool,
    scan: media::Scan,
    own_device: &dyn Fn(&Path) -> Option<bool>,
) -> Result<SyncStats> {
    let scanned = &scan.entries;
    #[cfg(test)]
    if let Some(hook) = AFTER_SCAN.with(|h| h.take()) {
        hook();
    }
    // What the database knows is read with the write lock held: another
    // rosier on the same library (opened twice) can add the same new file
    // between a read and the writes, which then failed on the duplicate.
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    // Taken out of the library meanwhile, by another rosier. Its id may be
    // another folder's by now, whose files are not these.
    let still: Option<Vec<u8>> =
        tx.query_row("SELECT path FROM source WHERE id = ?1", [src.id], |r| r.get(0)).optional()?;
    if still.is_none_or(|p| p != path_blob(&src.path)) {
        return Ok(SyncStats::default());
    }
    // Not there at all (a drive taken out): its files keep their marks
    // for when it is back, edited elsewhere or not. A mount point the drive
    // left empty (/mnt/nas, WSL's /mnt/d) is a folder still: its files were
    // last seen on a device of its own, and it is on its parent's now. A
    // folder emptied by hand stays on its device, and its files are gone.
    let mounted_before: bool =
        tx.query_row("SELECT mounted FROM source WHERE id = ?1", [src.id], |r| r.get::<_, i64>(0)).unwrap_or(0) != 0;
    let mount_now = own_device(&src.path);
    let unmounted = scanned.is_empty() && mounted_before && mount_now == Some(false);
    let source_there = src.path.is_dir() && !unmounted;
    if !scanned.is_empty()
        && let Some(m) = mount_now
        && m != mounted_before
    {
        tx.execute("UPDATE source SET mounted = ?2 WHERE id = ?1", params![src.id, i64::from(m)])?;
    }
    let drives_out = drives_out(&tx, src, &scan, own_device)?;
    let mut known: HashMap<Vec<u8>, (i64, media::Version, i64)> = {
        let mut st = tx.prepare("SELECT path, id, size, mtime, mtime_ns, missing FROM item WHERE source_id = ?1")?;
        let rows = st.query_map([src.id], |r| {
            let was = media::Version {
                size: r.get::<_, i64>(2)? as u64,
                mtime: r.get::<_, i64>(3)? as u64,
                mtime_ns: r.get(4)?,
            };
            Ok((r.get(0)?, (r.get(1)?, was, r.get(5)?)))
        })?;
        rows.collect::<Result<_, _>>()?
    };
    let mut stats = SyncStats::default();
    // Where names ignore case, a file renamed in case only ("Photo.jpg" to
    // "PHOTO.jpg") is the same file, found by its name folded.
    let fold = |p: &[u8]| String::from_utf8_lossy(p).to_lowercase();
    let mut folded: HashMap<String, Vec<u8>> =
        if ignore_case { known.keys().map(|k| (fold(k), k.clone())).collect() } else { HashMap::new() };
    // A name still on disk as it was is that file's own, even where a
    // volume tells case apart after all (case-sensitive APFS).
    let on_disk: HashSet<&[u8]> =
        if ignore_case { scanned.iter().map(|e| path_blob(&e.path)).collect() } else { HashSet::new() };
    {
        let mut insert = tx.prepare(
            "INSERT INTO item (source_id, path, kind, size, mtime, mtime_ns, missing) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
        )?;
        let mut update =
            tx.prepare("UPDATE item SET kind = ?2, size = ?3, mtime = ?4, mtime_ns = ?5, missing = 0 WHERE id = ?1")?;
        let mut forget_taken = tx.prepare("DELETE FROM taken WHERE item_id = ?1")?;
        let mut forget_shape = tx.prepare("DELETE FROM shape WHERE item_id = ?1")?;
        let mut forget_watch = tx.prepare("DELETE FROM watch WHERE item_id = ?1")?;
        let mut forget_heat = tx.prepare("DELETE FROM heat WHERE item_id = ?1")?;
        let mut forget_item = tx.prepare("DELETE FROM item WHERE id = ?1")?;
        // A picture's turn and a book's bookmarks are kept by path.
        let mut forget_turn = tx.prepare("DELETE FROM turn WHERE path = ?1")?;
        let mut forget_bookmarks = tx.prepare("DELETE FROM bookmark WHERE path = ?1")?;
        let mut rename = tx.prepare("UPDATE item SET path = ?2 WHERE id = ?1")?;
        let mut rename_turn = tx.prepare("UPDATE turn SET path = ?2 WHERE path = ?1")?;
        let mut rename_bookmarks = tx.prepare("UPDATE bookmark SET path = ?2 WHERE path = ?1")?;
        let mut rename_layout = tx.prepare("UPDATE book_layout SET path = ?2 WHERE path = ?1")?;
        let mut rename_recent = tx.prepare("UPDATE OR REPLACE recent SET path = ?2 WHERE path = ?1")?;
        let mut rename_shift = tx.prepare("UPDATE book_shift SET path = ?2 WHERE path = ?1")?;
        for e in scanned {
            let kind = kind_code(e.kind);
            let (size, mtime, ns) = (e.size as i64, e.mtime as i64, e.mtime_ns);
            let mut found = known.remove(path_blob(&e.path));
            if found.is_none()
                && ignore_case
                && let key = fold(path_blob(&e.path))
                && folded
                    .get(&key)
                    .is_some_and(|old| !on_disk.contains(old.as_slice()) && !scan.unseen(&blob_path(old.clone())))
                && let Some(old) = folded.remove(&key)
                && let Some(was) = known.remove(&old)
            {
                rename.execute(params![was.0, path_blob(&e.path)])?;
                // What an earlier file of the new name left (a folder removed
                // keeps turns and bookmarks by path) gives way to the file's
                // own.
                for table in ["turn", "bookmark", "book_layout", "book_shift"] {
                    tx.execute(&format!("DELETE FROM {table} WHERE path = ?1"), [path_blob(&e.path)])?;
                }
                rename_turn.execute(params![old, path_blob(&e.path)])?;
                rename_bookmarks.execute(params![old, path_blob(&e.path)])?;
                rename_layout.execute(params![old, path_blob(&e.path)])?;
                for (was, now) in crate::recent::renamed(&blob_path(old.clone()), &e.path) {
                    rename_recent.execute(params![path_blob(was), path_blob(now)])?;
                }
                rename_shift.execute(params![old, path_blob(&e.path)])?;
                stats.renamed.push((blob_path(old), e.path.clone()));
                found = Some(was);
            }
            // Deleted while its folder was there, and another file under
            // its name now (an image generator counting from 1 again): a new
            // file, without the old one's favourite, stars or place.
            if let Some((id, was, GONE)) = &found
                && !was.same_as(e.version())
            {
                forget_item.execute([id])?;
                forget_turn.execute([path_blob(&e.path)])?;
                forget_bookmarks.execute([path_blob(&e.path)])?;
                stats.replaced.push(e.path.clone());
                stats.replaced_ids.push(*id);
                found = None;
            }
            match found {
                None => {
                    insert.execute(params![src.id, path_blob(&e.path), kind, size, mtime, ns])?;
                    stats.added += 1;
                }
                Some((id, was, missing)) => {
                    let missing = missing != 0;
                    let edited = !was.same_as(e.version());
                    if edited || missing {
                        update.execute(params![id, kind, size, mtime, ns])?;
                        stats.changed += 1;
                    } else if was.mtime_ns != e.mtime_ns {
                        // Indexed before the nanoseconds were kept.
                        update.execute(params![id, kind, size, mtime, ns])?;
                        stats.backfilled += 1;
                    }
                    // Edited (not only back from a drive taken out): the date
                    // taken it had may not be the file's any more, nor a
                    // video's length or where the user stopped in it.
                    if edited {
                        forget_taken.execute([id])?;
                        forget_shape.execute([id])?;
                        forget_watch.execute([id])?;
                        forget_heat.execute([id])?;
                        stats.changed_ids.push(id);
                    }
                }
            }
        }
        // Whatever is left in `known` was not found on disk this time.
        let mut gone = tx.prepare("UPDATE item SET missing = ?2 WHERE id = ?1")?;
        for (path, (id, _, missing)) in known {
            let path = blob_path(path);
            // Not read this time (no permission, an I/O error) is not gone.
            if scan.unseen(&path) {
                continue;
            }
            let out = !source_there || drives_out.iter().any(|d| path.starts_with(d));
            let how = if out { OUT } else { GONE };
            if missing == 0 {
                gone.execute([id, how])?;
                stats.missing += 1;
            } else if missing == OUT && how == GONE {
                // Its drive is back without it: deleted meanwhile.
                gone.execute([id, GONE])?;
            }
        }
    }
    tx.commit()?;
    stats.unreadable = scan.unreadable.len();
    Ok(stats)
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

/// Gives a file 1 to 5 stars; 0 takes its rating away.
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

/// Book view of each folder or book that has one.
pub fn layouts(conn: &Connection) -> Result<HashMap<PathBuf, i64>> {
    let mut st = conn.prepare("SELECT path, bits FROM book_layout")?;
    let rows = st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Remembers the book view of `path`; None forgets it.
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

/// The folders and books opened last, and when.
pub fn recent(conn: &Connection) -> Result<Vec<(PathBuf, i64)>> {
    let mut st = conn.prepare("SELECT path, at FROM recent ORDER BY at DESC")?;
    let rows = st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Remembers that `path` was opened at `at`; None forgets it. Only the last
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

/// The pictures the user turned, in quarter turns clockwise.
pub fn turns(conn: &Connection) -> Result<HashMap<PathBuf, u8>> {
    let mut st = conn.prepare("SELECT path, quarter FROM turn")?;
    let mut out = HashMap::new();
    for row in st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get::<_, i64>(1)?)))? {
        let (path, q) = row?;
        out.insert(path, (q.rem_euclid(4)) as u8);
    }
    Ok(out)
}

/// Keeps the picture at `path` turned `quarter` quarters clockwise; 0 is
/// as the file has it.
pub fn set_turn(conn: &Connection, path: &Path, quarter: u8) -> Result<()> {
    if quarter.is_multiple_of(4) {
        conn.execute("DELETE FROM turn WHERE path = ?1", params![path_blob(path)])?;
    } else {
        conn.execute(
            "INSERT OR REPLACE INTO turn (path, quarter) VALUES (?1, ?2)",
            params![path_blob(path), i64::from(quarter % 4)],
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

/// Bookmarks page `page` of the book at `path`, or with `on` false takes
/// the bookmark away.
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

/// Pages of a book the user set alone in a spread. The pairs after each one
/// move by a page, for a book whose pairs came out of step, as after a
/// missing or doubled page. They hold only for the file of this size and
/// modification time, because another file under that name has other pages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookShift {
    pub size: u64,
    pub mtime: u64,
    pub mtime_ns: u32,
    pub pages: std::collections::BTreeSet<usize>,
}

/// The pages each book has set alone, with the size and modification time
/// of the file they were set for.
pub fn shifts(conn: &Connection) -> Result<HashMap<PathBuf, BookShift>> {
    let mut st = conn.prepare("SELECT path, size, mtime, mtime_ns, pages FROM book_shift")?;
    let rows = st.query_map([], |r| {
        let pages: String = r.get(4)?;
        let shift = BookShift {
            size: r.get::<_, i64>(1)? as u64,
            mtime: r.get::<_, i64>(2)? as u64,
            mtime_ns: r.get::<_, i64>(3)? as u32,
            pages: pages.split(',').filter_map(|p| p.parse().ok()).collect(),
        };
        Ok((blob_path(r.get(0)?), shift))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Remembers the pages of the book at `path` set alone; none forgets them.
pub fn set_shift(conn: &Connection, path: &Path, shift: &BookShift) -> Result<()> {
    if shift.pages.is_empty() {
        conn.execute("DELETE FROM book_shift WHERE path = ?1", [path_blob(path)])?;
        return Ok(());
    }
    let pages = shift.pages.iter().map(usize::to_string).collect::<Vec<_>>().join(",");
    conn.execute(
        "INSERT INTO book_shift (path, size, mtime, mtime_ns, pages) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime,
         mtime_ns = excluded.mtime_ns, pages = excluded.pages",
        params![path_blob(path), shift.size as i64, shift.mtime as i64, i64::from(shift.mtime_ns), pages],
    )?;
    Ok(())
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
/// (`?2`), mtime (`?3`), nanoseconds (`?4`) and path (`?5`), as an id can go
/// to another file. `Entry::same_version` says the same of two entries.
const STILL_THAT_FILE: &str = "EXISTS (SELECT 1 FROM item WHERE id = ?1 AND size = ?2 AND mtime = ?3 \
     AND (mtime_ns = ?4 OR mtime_ns = 0 OR ?4 = 0) AND path = ?5)";

/// Writes `values` (`?6` on) with `insert`, up to its values, and `update`
/// while the item is still the file `read`: a scan may have found it edited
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

/// Keeps the width and height of the picture `read` (see
/// `keep_if_unchanged`, as for the two below).
pub fn set_shape_if_unchanged(conn: &Connection, read: &Entry, wh: (u32, u32)) -> Result<bool> {
    let insert = "INSERT INTO shape (item_id, w, h) SELECT ?1, ?6, ?7";
    keep_if_unchanged(conn, read, insert, "w = excluded.w, h = excluded.h", &[&wh.0, &wh.1])
}

/// Keeps the date a picture was taken.
pub fn set_taken_if_unchanged(conn: &Connection, read: &Entry, at: i64) -> Result<bool> {
    let insert = "INSERT INTO taken (item_id, at) SELECT ?1, ?6";
    keep_if_unchanged(conn, read, insert, "at = excluded.at", &[&at])
}

/// Keeps a video's length or a book's page count.
pub fn set_duration_if_unchanged(conn: &Connection, read: &Entry, duration: f64) -> Result<bool> {
    let insert = "INSERT INTO watch (item_id, duration) SELECT ?1, ?6";
    keep_if_unchanged(conn, read, insert, "duration = excluded.duration", &[&duration])
}

/// Length and stopping point of every video rosier has seen.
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

/// Saves where the user is in a video or a book (0 at its end), and whether
/// the book was read to its end.
pub fn set_position(conn: &Connection, item_id: i64, w: &Watch) -> Result<()> {
    conn.execute(
        "INSERT INTO watch (item_id, duration, position, at, finished) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(item_id) DO UPDATE SET
             duration = COALESCE(excluded.duration, watch.duration),
             position = excluded.position, at = excluded.at, finished = excluded.finished",
        params![item_id, w.duration, w.position, w.at, w.finished],
    )?;
    Ok(())
}

/// Watch profiles of the videos, by item id.
pub fn heat(conn: &Connection) -> Result<HashMap<i64, Vec<f32>>> {
    let mut st = conn.prepare("SELECT item_id, bins FROM heat")?;
    let rows = st.query_map([], |r| {
        let b: Vec<u8> = r.get(1)?;
        let bins = b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        Ok((r.get(0)?, bins))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_heat(conn: &Connection, item_id: i64, bins: &[f32]) -> Result<()> {
    let b: Vec<u8> = bins.iter().flat_map(|v| v.to_le_bytes()).collect();
    conn.execute("INSERT OR REPLACE INTO heat (item_id, bins) VALUES (?1, ?2)", params![item_id, b])?;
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

/// Forgets a source, its files (and their playlist entries) and the colors
/// of its folders. The folder on disk is untouched.
/// Returns the ids of the files that went with it, missing ones too. SQLite
/// gives them to the next files that come in.
pub fn remove_source(conn: &Connection, id: i64) -> Result<HashSet<i64>> {
    let path = conn.query_row("SELECT path FROM source WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    let Some(path) = path else { return Ok(HashSet::new()) };
    let ids = conn
        .prepare("SELECT id FROM item WHERE source_id = ?1")?
        .query_map([id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    forget_source(conn, &blob_path(path))?;
    Ok(ids)
}

/// Marks the source at `path` as added in private mode (`on`), or as the
/// library's for good.
#[cfg(test)]
pub fn set_private(conn: &Connection, path: &Path, on: bool) -> Result<()> {
    let path = crate::media::canonical_or_original(path);
    conn.execute("UPDATE source SET private = ?2 WHERE path = ?1", params![path_blob(&path), i64::from(on)])?;
    Ok(())
}

/// Forgets the sources added in private mode: run as rosier starts, for
/// those a crash or a kill left.
pub fn forget_private_sources(conn: &Connection) -> Result<()> {
    let paths: Vec<Vec<u8>> = {
        let mut st = conn.prepare("SELECT path FROM source WHERE private != 0")?;
        st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for p in paths {
        forget_private_source(conn, &blob_path(p))?;
    }
    Ok(())
}

/// Forgets the private source stored as `path`, and what is kept by path for
/// it and under it (turns, a book's bookmarks, view and pages set alone). A
/// folder removed by hand keeps those for when it is added again; one looked
/// at in private mode leaves nothing. A folder that is the library's by now
/// (added in another rosier, or a folder around it or in it was) stays as
/// it is.
pub fn forget_private_source(conn: &Connection, path: &Path) -> Result<()> {
    // Together with the source: the next start finds what is left to forget
    // by the source's row alone.
    all_or_nothing(conn, || {
        let touches = |s: &Source| path.starts_with(&s.path) || s.path.starts_with(path);
        if sources(conn)?.iter().any(|s| touches(s) && !is_private(conn, s.id)) {
            return Ok(());
        }
        forget_source(conn, path)?;
        for table in ["turn", "bookmark", "book_layout", "book_shift"] {
            delete_in(conn, table, path)?;
        }
        Ok(())
    })
}

/// Deletes what `table` keeps for the folder at `path` and for all in it,
/// whose paths go on after its own and a separator.
fn delete_in(conn: &Connection, table: &'static str, path: &Path) -> Result<()> {
    conn.execute(
        &format!("DELETE FROM {table} WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2"),
        params![path_blob(path), path_blob(&path.join(""))],
    )?;
    Ok(())
}

/// Runs `f` so that its changes are all saved, or none when it fails. A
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

    fn tmpdb() -> (TempDir, Connection) {
        let d = TempDir::new("db");
        let c = open(&d.0.join("t.db")).unwrap();
        (d, c)
    }

    #[test]
    fn an_unreadable_folder_keeps_its_items_and_a_removed_disk_hides_them() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        std::fs::write(folder.join("sub/inner.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 5).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let sub = folder.join("sub");
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o000)).unwrap();
            // Root reads every folder; the check only means something without it.
            if std::fs::read_dir(&sub).is_err() {
                let s = sync_source(&mut c, &src).unwrap();
                assert_eq!((s.missing, s.unreadable), (0, 1));
                assert_eq!(present_items(&c).unwrap().len(), 2, "inner.jpg was not seen, not deleted");
            }
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // A disk taken out: its items go missing, keeping their ratings.
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 2);
        assert!(present_items(&c).unwrap().is_empty());
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed, 2);
        assert_eq!(ratings(&c).unwrap()[&id], 5);
    }

    #[test]
    fn regression_a_new_file_under_a_deleted_files_name_starts_without_its_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"first").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_favorite(&c, id, true).unwrap();
        set_rating(&c, id, 5).unwrap();
        let path = present_items(&c).unwrap()[0].path.clone();
        set_turn(&c, &path, 1).unwrap();
        set_bookmark(&c, &path, 2, true).unwrap();
        // Deleted while its folder is there, then another picture is saved
        // under the same name (an image generator counting from 1 again).
        std::fs::remove_file(folder.join("ComfyUI_00001_.png")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"another picture").unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(present_items(&c).unwrap().len(), 1);
        assert!(favorites(&c).unwrap().is_empty(), "the new picture is not a favorite");
        assert!(ratings(&c).unwrap().is_empty(), "the new picture has no stars");
        assert!(turns(&c).unwrap().is_empty(), "nor the old one's turn");
        assert!(bookmarks(&c).unwrap().is_empty(), "nor its bookmarks");
    }

    /// The id of a file dropped for a new one under its name is given back,
    /// as SQLite may give the new file that id.
    #[test]
    fn a_replaced_file_gives_back_its_id() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"first").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        std::fs::remove_file(folder.join("ComfyUI_00001_.png")).unwrap();
        sync_source(&mut c, &src).unwrap();
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"another picture").unwrap();
        let stats = sync_source(&mut c, &src).unwrap();
        assert_eq!(stats.replaced_ids, vec![id]);
        // The last id freed: the new file has it again.
        assert_eq!(present_items(&c).unwrap()[0].id, id);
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

    #[test]
    fn a_case_rename_onto_a_name_with_old_marks_still_scans() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let old = present_items(&c).unwrap()[0].path.clone();
        set_turn(&c, &old, 1).unwrap();
        // A turn left under the new name by a file there before (a folder
        // removed keeps turns by path).
        let new = old.with_file_name("PHOTO.jpg");
        set_turn(&c, &new, 3).unwrap();
        std::fs::rename(folder.join("Photo.jpg"), folder.join("PHOTO.jpg")).unwrap();
        sync_source_with(&mut c, &src, true).expect("the scan goes through");
        assert_eq!(turns(&c).unwrap().get(&new), Some(&1), "the file keeps its own turn");
    }

    #[test]
    fn two_files_that_differ_in_case_keep_their_own_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        // A volume that tells case apart (case-sensitive APFS) holds another
        // file beside it, named in capitals. It sorts first. Where the
        // volume ignores case (Windows, macOS by default) there is no such
        // second file to make.
        if folder.join("PHOTO.jpg").exists() {
            return;
        }
        std::fs::write(folder.join("PHOTO.jpg"), b"another").unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.len(), 2);
        let lower = items.iter().find(|e| e.path.ends_with("photo.jpg")).unwrap();
        assert_eq!(lower.id, id, "the file keeps its own row");
        assert_eq!(ratings(&c).unwrap().len(), 1);
    }

    #[test]
    fn a_name_changed_in_case_only_keeps_the_file_on_a_folder_that_ignores_case() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        set_hidden_item(&c, id, true).unwrap();
        // Windows and macOS ignore case, so Explorer renames Photo.jpg to
        // PHOTO.jpg in place.
        std::fs::rename(folder.join("Photo.jpg"), folder.join("PHOTO.jpg")).unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].path.ends_with("PHOTO.jpg"));
        assert_eq!(items[0].id, id, "the same file, with its stars");
        assert_eq!(ratings(&c).unwrap()[&id], 4);
        assert!(hidden_items(&c).unwrap().contains(&id), "and still hidden");
    }

    #[test]
    fn a_file_edited_while_its_disk_was_out_keeps_its_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_favorite(&c, id, true).unwrap();
        set_rating(&c, id, 4).unwrap();
        // The disk is taken out, the photo edited on another computer, and
        // the disk put back.
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        std::fs::write(d.0.join("offline/photo.jpg"), b"edited elsewhere").unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(present_items(&c).unwrap()[0].id, id);
        assert_eq!(favorites(&c).unwrap(), vec![id]);
        assert_eq!(ratings(&c).unwrap()[&id], 4);
    }

    /// A mount point left empty while its drive is out (/mnt/nas, WSL's
    /// /mnt/d) is a folder still: its files are out, not deleted, and keep
    /// their marks when they come back edited. (Seen through `own_device`:
    /// mounted, the folder is on a device of its own; unmounted, on its
    /// parent's.)
    #[test]
    fn a_files_marks_survive_an_empty_mount_point() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("nas");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        let mounted = |_: &Path| Some(true);
        let unmounted = |_: &Path| Some(false);
        sync_scan(&mut c, &src, false, media::scan(&src.path), &mounted).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_favorite(&c, id, true).unwrap();
        set_rating(&c, id, 4).unwrap();
        // Unmounted: the folder stays, empty.
        std::fs::rename(&folder, d.0.join("drive")).unwrap();
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(sync_scan(&mut c, &src, false, media::scan(&src.path), &unmounted).unwrap().missing, 1);
        // Edited on another computer, then mounted again.
        std::fs::write(d.0.join("drive/photo.jpg"), b"edited elsewhere").unwrap();
        std::fs::remove_dir(&folder).unwrap();
        std::fs::rename(d.0.join("drive"), &folder).unwrap();
        sync_scan(&mut c, &src, false, media::scan(&src.path), &mounted).unwrap();
        assert_eq!(present_items(&c).unwrap()[0].id, id);
        assert_eq!(favorites(&c).unwrap(), vec![id]);
        assert_eq!(ratings(&c).unwrap()[&id], 4);
    }

    /// The same for a drive mounted at a folder inside the library folder
    /// (Photos/NAS): out, whether its folder stays empty or goes with it,
    /// its files are away. A file deleted beside it is gone all the same,
    /// and so is one deleted from the drive while it is in.
    #[test]
    fn marks_survive_a_drive_inside_the_folder_going_out() {
        for folder_stays in [true, false] {
            let (d, mut c) = tmpdb();
            let photos = d.0.join("photos");
            let nas = photos.join("nas");
            std::fs::create_dir_all(nas.join("2026")).unwrap();
            for f in ["here.jpg", "nas/2026/a.jpg", "nas/b.jpg"] {
                std::fs::write(photos.join(f), b"x").unwrap();
            }
            add_source(&c, &photos).unwrap();
            let src = sources(&c).unwrap().remove(0);
            // As the library has it: the temp folder is behind a link on
            // macOS, and Windows gives the path in its verbatim form.
            let photos = src.path.clone();
            let nas = photos.join("nas");
            let sync = |c: &mut Connection, mounted: bool| {
                let mut scan = media::scan(&src.path);
                if mounted {
                    scan.drives = vec![nas.clone()];
                }
                let own = |p: &Path| p.exists().then_some(mounted && p == nas);
                sync_scan(c, &src, false, scan, &own).unwrap()
            };
            sync(&mut c, true);
            let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
            assert_eq!(ids.len(), 3);
            for id in &ids {
                set_rating(&c, *id, 4).unwrap();
            }
            // The drive goes out, and the file beside it is deleted.
            std::fs::rename(&nas, d.0.join("drive")).unwrap();
            if folder_stays {
                std::fs::create_dir(&nas).unwrap();
            }
            std::fs::remove_file(photos.join("here.jpg")).unwrap();
            assert_eq!(sync(&mut c, false).missing, 3);
            // Both edited elsewhere, and all three are back.
            std::fs::write(d.0.join("drive/2026/a.jpg"), b"edited elsewhere").unwrap();
            std::fs::write(d.0.join("drive/b.jpg"), b"edited elsewhere").unwrap();
            std::fs::write(photos.join("here.jpg"), b"another file").unwrap();
            if folder_stays {
                std::fs::remove_dir(&nas).unwrap();
            }
            std::fs::rename(d.0.join("drive"), &nas).unwrap();
            sync(&mut c, true);
            let rated = |c: &Connection| {
                let stars = ratings(c).unwrap();
                let items = present_items(c).unwrap();
                let rated = items.iter().filter(|e| stars.contains_key(&e.id));
                rated.map(|e| e.path.strip_prefix(&photos).unwrap().to_path_buf()).collect::<Vec<_>>()
            };
            assert_eq!(rated(&c), [Path::new("nas/2026/a.jpg"), Path::new("nas/b.jpg")], "stays: {folder_stays}");
            // Deleted from the drive while it is in: another file under the
            // name is a new one.
            std::fs::remove_file(nas.join("b.jpg")).unwrap();
            sync(&mut c, true);
            std::fs::write(nas.join("b.jpg"), b"yet another").unwrap();
            sync(&mut c, true);
            assert_eq!(rated(&c), [Path::new("nas/2026/a.jpg")]);
            // Deleted while the drive is out: so is one that comes under its
            // name once the drive has been back without it.
            std::fs::rename(&nas, d.0.join("drive")).unwrap();
            sync(&mut c, false);
            std::fs::remove_file(d.0.join("drive/2026/a.jpg")).unwrap();
            std::fs::rename(d.0.join("drive"), &nas).unwrap();
            sync(&mut c, true);
            std::fs::write(nas.join("2026/a.jpg"), b"a new one of that name").unwrap();
            sync(&mut c, true);
            assert!(rated(&c).is_empty(), "stays: {folder_stays}");
        }
    }

    /// Two rosiers on one library (opened twice from the file manager)
    /// both find a new file: the one that writes second found it known by
    /// then, and its rescan failed on the duplicate path.
    #[test]
    fn two_rosiers_finding_the_same_new_file_both_sync() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"a").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        std::fs::write(folder.join("new.jpg"), b"new").unwrap();
        let (db, other_src) = (d.0.join("t.db"), src.clone());
        AFTER_SCAN.with(|h| {
            h.set(Some(Box::new(move || {
                let mut other = open(&db).unwrap();
                sync_source(&mut other, &other_src).unwrap();
            })));
        });
        sync_source(&mut c, &src).unwrap();
        assert_eq!(present_items(&c).unwrap().len(), 2);
    }

    /// A sync while another rosier writes waits for it, instead of failing
    /// at once with "database is locked" (rusqlite waits up to 5 s).
    #[test]
    fn a_sync_waits_for_another_rosiers_write() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"a").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        let db = d.0.join("t.db");
        let (held, release) = std::sync::mpsc::channel::<()>();
        let writer = std::thread::spawn(move || {
            let mut other = open(&db).unwrap();
            let tx = other.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
            held.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            tx.commit().unwrap();
        });
        release.recv().unwrap();
        sync_source(&mut c, &src).unwrap();
        writer.join().unwrap();
        assert_eq!(present_items(&c).unwrap().len(), 1);
    }

    /// A folder added in private mode is forgotten at the next start, when
    /// rosier ended without quitting (killed, crashed, power cut), with what
    /// is kept by path under it.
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

    #[test]
    fn an_edited_file_forgets_its_shape() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let e = present_items(&c).unwrap().remove(0);
        assert!(set_shape_if_unchanged(&c, &e, (40, 30)).unwrap());
        assert_eq!(shapes(&c).unwrap().get(&e.id), Some(&(40, 30)));
        // Read from another version of the file: not kept.
        assert!(!set_shape_if_unchanged(&c, &Entry { size: e.size + 1, ..e.clone() }, (1, 1)).unwrap());
        assert_eq!(shapes(&c).unwrap().get(&e.id), Some(&(40, 30)));
        // Rewritten (another size): read again.
        std::fs::write(folder.join("photo.jpg"), b"xy").unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![e.id]);
        assert_eq!(shapes(&c).unwrap().get(&e.id), None);
    }

    #[test]
    fn an_edited_file_forgets_its_date_taken() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_taken(&c, id, 1_000).unwrap();
        // Unchanged: kept.
        assert!(sync_source(&mut c, &src).unwrap().changed_ids.is_empty());
        assert_eq!(taken(&c).unwrap().get(&id), Some(&1_000));
        // Rewritten (another size): read again.
        std::fs::write(folder.join("photo.jpg"), b"xy").unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![id]);
        assert_eq!(taken(&c).unwrap().get(&id), None);
    }

    #[test]
    fn a_file_rewritten_within_the_same_second_at_the_same_size_is_edited() {
        use std::time::Duration;
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.bmp");
        let write = |bytes: &[u8], ms: u64| {
            std::fs::write(&file, bytes).unwrap();
            let f = std::fs::File::options().write(true).open(&file).unwrap();
            f.set_modified(UNIX_EPOCH + Duration::from_millis(1_000_000 + ms)).unwrap();
        };
        write(b"red", 100);
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_taken(&c, id, 5).unwrap();
        write(b"blu", 700);
        let e = &present_items(&c).unwrap()[0];
        if e.mtime_ns == 0 {
            eprintln!("this file system keeps whole seconds: skipped");
            return;
        }
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![id]);
        assert_eq!(taken(&c).unwrap().get(&id), None, "read again");
        assert_eq!(present_items(&c).unwrap()[0].mtime, 1000);
    }

    #[test]
    fn an_index_from_before_the_nanoseconds_is_filled_in_without_edits() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        let ns = present_items(&c).unwrap()[0].mtime_ns;
        // As an older rosier left it.
        c.execute("UPDATE item SET mtime_ns = 0", []).unwrap();
        set_taken(&c, id, 5).unwrap();
        let stats = sync_source(&mut c, &src).unwrap();
        assert!(stats.changed_ids.is_empty() && stats.changed == 0, "nothing the user did");
        assert_eq!(stats.backfilled, usize::from(ns != 0));
        assert_eq!(stats.is_empty(), ns == 0);
        assert_eq!(taken(&c).unwrap().get(&id), Some(&5), "kept");
        assert_eq!(present_items(&c).unwrap()[0].mtime_ns, ns);
    }

    /// Databases made by released versions, the first and the last, with a
    /// folder, a file and what the user did to it. All of it is there once
    /// this version has opened them, and a start does not take the folder
    /// for one added in private mode.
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

    /// The disk fills or rosier is killed between adding a private folder
    /// and marking it: it is not there, or it is marked.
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

    /// A private folder around one of the library's: the library's own files
    /// and their stars outlive it.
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
        }
        forget_private_sources(&c).unwrap();
        assert_eq!(layouts(&c).unwrap().into_keys().collect::<Vec<_>>(), vec![beside]);
    }

    /// A folder taken out while it was scanned, and another added under its
    /// id: what the scan found is not written to that one.
    #[test]
    fn a_scan_is_not_written_to_the_folder_that_took_the_id() {
        let (d, mut c) = tmpdb();
        let (a, b) = (d.0.join("a"), d.0.join("b"));
        for f in [&a, &b] {
            std::fs::create_dir_all(f).unwrap();
        }
        std::fs::write(a.join("a.jpg"), b"x").unwrap();
        add_source(&c, &a).unwrap();
        let src = sources(&c).unwrap().remove(0);
        let (db, other) = (d.0.join("t.db"), b);
        AFTER_SCAN.with(|h| {
            h.set(Some(Box::new(move || {
                let c = open(&db).unwrap();
                remove_source(&c, 1).unwrap();
                add_source(&c, &other).unwrap();
            })));
        });
        assert!(sync_source(&mut c, &src).unwrap().is_empty());
        assert_eq!(sources(&c).unwrap()[0].id, src.id, "the id is used again");
        assert!(present_items(&c).unwrap().is_empty());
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

    /// An answer read from the file as it was before it was written over in
    /// the same second at the same size.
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
    fn a_replaced_video_forgets_its_length_and_place() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("clip.webm"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_position(&c, id, &Watch { duration: Some(60.0), position: 30.0, at: 1, ..Default::default() }).unwrap();
        set_heat(&c, id, &[1.0, 2.0]).unwrap();
        // Unchanged, or back from a drive taken out: kept.
        sync_source(&mut c, &src).unwrap();
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        sync_source(&mut c, &src).unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(watch(&c).unwrap()[&id].position, 30.0);
        assert_eq!(heat(&c).unwrap()[&id], vec![1.0, 2.0]);
        // Another video under the same name: neither is its.
        std::fs::write(folder.join("clip.webm"), b"xy").unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![id]);
        assert!(watch(&c).unwrap().is_empty());
        assert!(heat(&c).unwrap().is_empty());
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
    fn sync_tracks_added_changed_and_missing_files() {
        let (d, mut c) = tmpdb();
        let media = d.0.join("media");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("a.jpg"), b"x").unwrap();
        std::fs::write(media.join("b.mp4"), b"y").unwrap();
        add_source(&c, &media).unwrap();
        let src = sources(&c).unwrap().remove(0);
        assert_eq!(sync_source(&mut c, &src).unwrap(), SyncStats { added: 2, ..SyncStats::default() });
        assert!(sync_source(&mut c, &src).unwrap().is_empty());
        // Moved out (to the trash, say) and back: the same row comes back
        // instead of a new one.
        std::fs::rename(media.join("a.jpg"), d.0.join("a.jpg")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        assert_eq!(present_items(&c).unwrap().len(), 1);
        std::fs::rename(d.0.join("a.jpg"), media.join("a.jpg")).unwrap();
        let s = sync_source(&mut c, &src).unwrap();
        assert_eq!((s.added, s.changed), (0, 1));
    }

    #[test]
    fn a_file_added_ahead_is_in_the_index_before_the_scan_and_once_after() {
        let (d, mut c) = tmpdb();
        std::fs::create_dir_all(d.0.join("media/sub")).unwrap();
        // Sources are kept canonical (/private/var on macOS).
        let media = d.0.join("media").canonicalize().unwrap();
        std::fs::write(media.join("a.jpg"), b"x").unwrap();
        std::fs::write(media.join("sub/b.jpg"), b"y").unwrap();
        std::fs::write(media.join("notes.txt"), b"z").unwrap();
        add_source(&c, &media).unwrap();
        add_file(&c, &media.join("a.jpg")).unwrap();
        // Not shown by rosier, or outside every source: left out.
        add_file(&c, &media.join("notes.txt")).unwrap();
        add_file(&c, &d.0.join("elsewhere.jpg")).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.iter().map(|e| e.path.clone()).collect::<Vec<_>>(), vec![media.join("a.jpg")]);
        let src = sources(&c).unwrap().remove(0);
        assert_eq!(sync_source(&mut c, &src).unwrap(), SyncStats { added: 1, ..SyncStats::default() });
        assert_eq!(present_items(&c).unwrap().len(), 2);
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

    /// A folder and a book renamed in case only are still among those opened
    /// last, once and by their new names.
    #[test]
    fn what_was_opened_follows_a_change_of_case() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(folder.join("trip")).unwrap();
        for file in ["trip/a.jpg", "trip/b.jpg", "vol.cbz"] {
            std::fs::write(folder.join(file), b"x").unwrap();
        }
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        for (k, name) in ["trip", "vol.cbz", "Trip"].into_iter().enumerate() {
            set_recent(&c, &src.path.join(name), Some(k as i64)).unwrap();
        }
        std::fs::rename(folder.join("trip"), folder.join("Trip")).unwrap();
        std::fs::rename(folder.join("vol.cbz"), folder.join("Vol.cbz")).unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        let mut names: Vec<_> = recent(&c).unwrap().into_iter().map(|(p, _)| p).collect();
        names.sort();
        assert_eq!(names, [src.path.join("Trip"), src.path.join("Vol.cbz")]);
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
}
