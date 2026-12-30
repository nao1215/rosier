//! Where watching and reading stopped, and how each video and book is shown.

use super::{blob_path, path_blob};
use anyhow::Result;
use rusqlite::Connection;
use rusqlite::OptionalExtension as _;
use rusqlite::params;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;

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

/// Length and stopping point of every video and book rosier has seen, by item
/// id.
pub fn watch(conn: &Connection) -> Result<HashMap<i64, Watch>> {
    let mut st = conn.prepare("SELECT item_id, duration, position, at, finished FROM watch")?;
    let rows = st.query_map([], |r| {
        Ok((r.get(0)?, Watch { duration: r.get(1)?, position: r.get(2)?, at: r.get(3)?, finished: r.get(4)? }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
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
