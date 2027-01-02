//! The local Rosier library. Only this crate opens the index and knows its schema.
//! Listing returns the same media entries the scanner uses, including native paths.
//! Callers decide which private sources and individually hidden items to show.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rayon::slice::ParallelSliceMut as _;
use rusqlite::{Connection, OptionalExtension as _, TransactionBehavior, params};

#[cfg(test)]
use rosier_core::Watch;
use rosier_core::{ItemId, LibraryId, Source, SourceId};
use rosier_media::media::{self, Entry, Kind, Version};

pub mod boards;
mod colors;
mod learned;
mod marks;
mod page_shift;
mod places;
mod removal;
mod revisions;
pub use revisions::{mark_revisions, mark_version, position_at, update_mark};
pub mod catalogue;
mod scan;
mod schema;
mod searches;
pub mod server;
mod tables;

pub use colors::{folder_colors, set_folder_color};
pub use page_shift::BookShift;
use schema::has_column;
pub use schema::{Unsupported, check_version, clean, copy_library, empty_log, initialize, open, open_read_only};
pub use searches::{Search, SearchChange, change_searches, searches};

#[cfg(test)]
pub use learned::set_taken;
pub use learned::{
    forget_prompts, prompts, set_duration_if_unchanged, set_prompt_if_unchanged, set_shape_if_unchanged,
    set_taken_if_unchanged, shapes, taken,
};
use removal::{forget_content, forget_replaced, put_public_marks_by};
pub use removal::{forget_private_source, forget_private_sources, remove_source};

pub use places::set_shift;
pub use places::{
    bookmarks, change_shift, crops, heat, layouts, loops, most_watched, recent, set_bookmark, set_crop, set_heat,
    set_layout, set_loop, set_position, set_recent, set_turn, set_unfinished, shifts, turns, watch,
};

pub use marks::{
    Marked, change_tags, favorites, forget_private_tag, hidden_items, marked, private_tags, ratings, set_favorite,
    set_hidden_item, set_rating, tags,
};
pub use scan::{
    Look, SyncStats, add_file, folders_in_case, folders_moved, look, look_until, same_set, sync_source, write_look,
};

/// One session on a local library. A read-only session can inspect a legacy file
/// that has never been assigned a library ID.
pub struct Store {
    sql: Connection,
    path: PathBuf,
    id: Option<LibraryId>,
}

impl Store {
    pub fn database_path(&self) -> &Path {
        &self.path
    }

    pub fn library_id(&self) -> Option<LibraryId> {
        self.id
    }

    /// Compare only on this same connection, outside transactions. Polling
    /// never holds a read snapshot between calls. Other connections include
    /// background writers in this process.
    pub fn data_version(&self) -> Result<i64> {
        anyhow::ensure!(self.sql.is_autocommit(), "poll outside a transaction");
        Ok(self.sql.query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    pub fn busy_timeout(&self, timeout: Duration) -> Result<()> {
        Ok(self.sql.busy_timeout(timeout)?)
    }

    /// Hold one snapshot across a group of reads, or a deferred batch of writes.
    pub fn transaction(&self) -> Result<Transaction<'_>> {
        self.begin(TransactionBehavior::Deferred)
    }

    /// Take the write lock before checking the current version of an item.
    pub fn immediate(&self) -> Result<Transaction<'_>> {
        self.begin(TransactionBehavior::Immediate)
    }

    fn begin(&self, how: TransactionBehavior) -> Result<Transaction<'_>> {
        let tx = rusqlite::Transaction::new_unchecked(&self.sql, how)?;
        Ok(Transaction { store: self, tx })
    }
}

/// A group of library operations. Dropping it without committing rolls it back.
pub struct Transaction<'a> {
    store: &'a Store,
    tx: rusqlite::Transaction<'a>,
}

impl std::ops::Deref for Transaction<'_> {
    type Target = Store;

    fn deref(&self) -> &Store {
        self.store
    }
}

impl Transaction<'_> {
    pub fn commit(self) -> Result<()> {
        Ok(self.tx.commit()?)
    }
}

pub struct SourceCounts {
    pub source: Source,
    pub present: i64,
    pub missing: i64,
}

pub fn source_counts(conn: &Store) -> Result<Vec<SourceCounts>> {
    let mut st = conn.sql.prepare(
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
pub fn counts(conn: &Store) -> Result<Vec<(&'static str, i64)>> {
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
fn count(conn: &Store, name: &str, sql: &str, of: impl rusqlite::Params) -> Result<i64> {
    const HAS_TAGS: &str = "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'item_tag')";
    if name.starts_with("tag") && !conn.sql.query_row(HAS_TAGS, [], |r| r.get::<_, bool>(0))? {
        return Ok(0);
    }
    Ok(conn.sql.query_row(sql, of, |r| r.get(0))?)
}

pub fn removal_counts(conn: &Store, source: SourceId) -> Result<Vec<(&'static str, i64)>> {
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

pub fn sources(conn: &Store) -> Result<Vec<Source>> {
    let mut st = conn.sql.prepare("SELECT id, path FROM source ORDER BY id")?;
    let rows = st.query_map([], |r| Ok(Source { id: r.get(0)?, path: blob_path(r.get(1)?) }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Which of `sources` the file or folder `path` is in.
pub fn source_of(sources: &[Source], path: &Path) -> Option<usize> {
    sources.iter().position(|s| path.starts_with(&s.path))
}

/// The version of file `id` as the library has it now, or None when it has no such file. No other
/// file ever gets the number (see `last_gone`).
pub fn version_of(conn: &Store, id: ItemId) -> Result<Option<Version>> {
    let version = |r: &rusqlite::Row| {
        Ok(Version { size: r.get::<_, i64>(0)? as u64, mtime: r.get::<_, i64>(1)? as u64, mtime_ns: r.get(2)? })
    };
    Ok(conn.sql.query_row("SELECT size, mtime, mtime_ns FROM item WHERE id = ?1", [id], version).optional()?)
}

/// Where the file `id` is, as the library has it now.
pub fn path_of(conn: &Store, id: ItemId) -> Result<Option<PathBuf>> {
    let path = conn.sql.query_row("SELECT path FROM item WHERE id = ?1", [id], |r| r.get(0)).optional()?;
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
fn rename_source_in_case(conn: &Store, s: &mut Source, now: PathBuf) -> Result<()> {
    if s.path == now || !same_but_case(&s.path, &now) {
        return Ok(());
    }
    for table in tables::other_paths().chain(tables::by_path()) {
        conn.sql.execute(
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
pub fn add_source(conn: &Store, path: &Path) -> Result<()> {
    add_source_in(conn, path, false)
}

/// Register exactly one public root, without merging other sources or
/// promoting a private session. Check and insert under the same writer lock.
pub fn independent_source(conn: &Store, path: &Path) -> Result<SourceId> {
    let path = path.canonicalize()?;
    anyhow::ensure!(path.is_dir(), "expected a source directory");
    let tx = conn.immediate()?;
    anyhow::ensure!(!excluded(&tx)?.iter().any(|p| path.starts_with(p)), "source root is hidden");
    for source in sources(&tx)? {
        if source.path == path && !private_elsewhere(&tx, &[])?.contains(&path) {
            return Ok(source.id);
        }
        let overlap = source.path.starts_with(&path)
            || path.starts_with(&source.path)
            || (cfg!(any(windows, target_os = "macos")) && near_but_case(&source.path, &path));
        anyhow::ensure!(!overlap, "choose a non-overlapping public source root");
    }
    let id = insert_source(&tx, &path, false)?;
    tx.commit()?;
    Ok(id)
}

/// Puts the folder `path` in with a number no folder had before it (see `last_source_gone`), and
/// returns that.
fn insert_source(conn: &Store, path: &Path, private: bool) -> Result<i64> {
    conn.sql.execute(
        "INSERT INTO source (id, path, added, private)
         VALUES (1 + MAX(IFNULL((SELECT MAX(id) FROM source), 0), IFNULL((SELECT id FROM last_source_gone), 0)),
                 ?1, ?2, ?3)",
        params![path_blob(path), now(), i64::from(private)],
    )?;
    Ok(conn.sql.last_insert_rowid())
}

/// Adds `path` as a source, in private mode or not (see `add_source`).
///
/// A folder new to the library in private mode is marked, so a crash does not
/// leave it in for good (see `forget_private_sources`). One added outside
/// private mode is the library's from then on. The folder and its mark are
/// saved together or not at all.
pub fn add_source_in(conn: &Store, path: &Path, private: bool) -> Result<()> {
    let path = rosier_media::media::canonical_or_original(path);
    let tx = conn.immediate()?;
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
            tx.sql.execute("UPDATE source SET private = 0 WHERE path = ?1", [path_blob(&path)])?;
            // The rest of the private folder still goes (see `forget_private_source`).
            if is_private(&tx, existing[si].id) {
                tx.sql.execute("INSERT OR IGNORE INTO kept_folder (path) VALUES (?1)", [path_blob(&path)])?;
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
        tx.sql.execute("UPDATE item SET source_id = ?1 WHERE source_id = ?2", params![parent, child.id])?;
        // A drive that is out now, with its files kept for when it is back, is
        // known by where it was mounted. The child itself may be such a place.
        tx.sql.execute("UPDATE drive SET source_id = ?1 WHERE source_id = ?2", params![parent, child.id])?;
        tx.sql.execute(
            "INSERT OR IGNORE INTO drive (source_id, path) SELECT ?1, path FROM source WHERE id = ?2 AND mounted != 0",
            params![parent, child.id],
        )?;
        tx.sql.execute("DELETE FROM source WHERE id = ?1", [child.id])?;
    }
    tx.commit()?;
    Ok(())
}

fn is_private(conn: &Store, source: SourceId) -> bool {
    conn.sql
        .query_row("SELECT private FROM source WHERE id = ?1", [source], |r| r.get::<_, i64>(0))
        .is_ok_and(|p| p != 0)
}

/// The folders another rosier on this database added in private mode, which are
/// those marked so and not among `own`.
///
/// They are shown in that one alone. Shown here too, their thumbnails and names
/// were kept.
pub fn private_elsewhere(conn: &Store, own: &[PathBuf]) -> Result<Vec<PathBuf>> {
    // `rosier list` only looks at a database, which an older rosier may have made.
    if !has_column(&conn.sql, "source", "private")? {
        return Ok(Vec::new());
    }
    let mut st = conn.sql.prepare("SELECT path FROM source WHERE private != 0")?;
    let all = st.query_map([], |r| Ok(blob_path(r.get(0)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(all.into_iter().filter(|p| !own.contains(p)).collect())
}

/// The hidden folders, but for those inside `elsewhere`, which another rosier
/// shows in private mode.
pub fn excluded_here(conn: &Store, elsewhere: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut hidden = excluded(conn)?;
    hidden.retain(|x| !elsewhere.iter().any(|d| x.starts_with(d)));
    Ok(hidden)
}

/// Every file that the last scans found, sorted by path.
pub fn present_items(conn: &Store) -> Result<Vec<Entry>> {
    let mut st = conn.sql.prepare("SELECT id, path, kind, size, mtime, mtime_ns FROM item WHERE missing = 0")?;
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
pub fn stamp(conn: &Store) -> Result<Stamp> {
    let sums = "SELECT COUNT(*) * 1.0, TOTAL(id), TOTAL(size), TOTAL(mtime), TOTAL(mtime_ns),
                    (SELECT TOTAL(n) FROM case_renames)
                FROM item WHERE missing = 0";
    Ok(conn
        .sql
        .query_row(sums, [], |r| Ok(Stamp([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?])))?)
}

/// Every file that the last scans found outside the hidden folders.
pub fn visible_items(conn: &Store) -> Result<Vec<Entry>> {
    let hidden = excluded(conn)?;
    let mut items = present_items(conn)?;
    items.retain(|e| !hidden.iter().any(|x| e.path.starts_with(x)));
    Ok(items)
}

/// The file at `path`, if it is in the index, present and not hidden. This is
/// one row of `visible_items`, read without reading the rest.
pub fn visible_item(conn: &Store, path: &Path) -> Result<Option<Entry>> {
    if excluded(conn)?.iter().any(|x| path.starts_with(x)) {
        return Ok(None);
    }
    let mut st =
        conn.sql.prepare("SELECT id, path, kind, size, mtime, mtime_ns FROM item WHERE missing = 0 AND path = ?1")?;
    Ok(st.query_map([path_blob(path)], entry_row)?.next().transpose()?)
}

/// Folders the user hid from the library.
fn excluded(conn: &Store) -> Result<Vec<PathBuf>> {
    let mut st = conn.sql.prepare("SELECT path FROM excluded ORDER BY path")?;
    let rows = st.query_map([], |r| Ok(blob_path(r.get(0)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_excluded(conn: &Store, path: &Path, hidden: bool) -> Result<()> {
    if hidden {
        conn.sql.execute("INSERT OR IGNORE INTO excluded (path) VALUES (?1)", [path_blob(path)])?;
    } else {
        conn.sql.execute("DELETE FROM excluded WHERE path = ?1", [path_blob(path)])?;
    }
    Ok(())
}

/// Holds the database for a look and the write that follows from it, unless the caller does already.
fn alone(conn: &Store) -> Result<Option<Transaction<'_>>> {
    conn.sql.is_autocommit().then(|| conn.immediate()).transpose()
}

/// Runs `f` so that its changes are all saved, or none when it fails. This is a
/// savepoint, which also works inside a caller's transaction.
fn all_or_nothing(conn: &Store, f: impl FnOnce() -> Result<()>) -> Result<()> {
    conn.sql.execute_batch("SAVEPOINT all_or_nothing")?;
    let done = f();
    if done.is_err() {
        conn.sql.execute_batch("ROLLBACK TO all_or_nothing")?;
    }
    conn.sql.execute_batch("RELEASE all_or_nothing")?;
    done
}

/// An existing reader or writer prevented this operation.
pub fn busy(error: &anyhow::Error) -> bool {
    error.chain().any(|e| {
        let code = e.downcast_ref::<rusqlite::Error>().and_then(rusqlite::Error::sqlite_error_code);
        matches!(code, Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked))
    })
}

/// A pending save might succeed after contention ends or the disk becomes available.
pub fn retryable(e: &anyhow::Error) -> bool {
    use rusqlite::ErrorCode::{
        CannotOpen, DatabaseBusy, DatabaseLocked, DiskFull, FileLockingProtocolFailed, ReadOnly, SystemIoFailure,
    };
    e.chain().any(|e| {
        let code = e.downcast_ref::<rusqlite::Error>().and_then(rusqlite::Error::sqlite_error_code);
        let out_of_reach =
            [CannotOpen, DatabaseBusy, DatabaseLocked, DiskFull, FileLockingProtocolFailed, ReadOnly, SystemIoFailure];
        code.is_some_and(|code| out_of_reach.contains(&code)) || e.is::<std::io::Error>()
    })
}

#[cfg(test)]
mod tests;
