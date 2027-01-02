//! Where the user stopped watching or reading, and how each video and book is shown.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::Store;
use anyhow::Result;
use rusqlite::{OptionalExtension as _, params};

use super::{blob_path, path_blob};
use crate::BookShift;
use rosier_core::{ItemId, RECENT_LIMIT, Watch};

/// Length and stopping point of every video and book rosier has seen, by item
/// id.
pub fn watch(conn: &Store) -> Result<HashMap<ItemId, Watch>> {
    let mut st = conn.sql.prepare("SELECT item_id, duration, position, at, finished FROM watch")?;
    let rows = st.query_map([], |r| {
        Ok((r.get(0)?, Watch { duration: r.get(1)?, position: r.get(2)?, at: r.get(3)?, finished: r.get(4)? }))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Saves where the user is in a video or a book (0 at its end), and whether it
/// was watched or read to its end. One finished in another rosier stays so (see
/// [`set_unfinished`]), and so does a place that was reached there later.
pub fn set_position(conn: &Store, item_id: ItemId, w: &Watch) -> Result<()> {
    save_position(conn, item_id, w, false)
}

// A successful comparison of the observed revision orders an intentional
// rewind even when the wall clock moved backwards.
pub(super) fn save_position(conn: &Store, item_id: ItemId, w: &Watch, checked: bool) -> Result<()> {
    super::revisions::change(conn, item_id, rosier_core::MarkKind::Position, || {
        conn.sql.execute(
            "INSERT INTO watch (item_id, duration, position, at, finished) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(item_id) DO UPDATE SET
             duration = COALESCE(excluded.duration, watch.duration),
             position = IIF(?6 OR excluded.at >= watch.at, excluded.position, watch.position),
             at = MAX(excluded.at, watch.at),
             finished = MAX(excluded.finished, watch.finished)",
            params![item_id, w.duration, w.position, w.at, w.finished, checked],
        )?;
        Ok(())
    })
}

/// Takes the mark of a finished video or book off.
pub fn set_unfinished(conn: &Store, item_id: ItemId) -> Result<()> {
    super::revisions::change(conn, item_id, rosier_core::MarkKind::Position, || {
        conn.sql.execute("UPDATE watch SET finished = 0 WHERE item_id = ?1", [item_id])?;
        Ok(())
    })
}

/// Watch profiles of the videos, by item id.
pub fn heat(conn: &Store) -> Result<HashMap<ItemId, Vec<f32>>> {
    let mut st = conn.sql.prepare("SELECT item_id, bins FROM heat")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, bins_of(&r.get::<_, Vec<u8>>(1)?))))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn bins_of(blob: &[u8]) -> Vec<f32> {
    blob.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

/// The watch profile `now`, with the value of `kept` in each part where that is larger. A `kept` of
/// another length, or with a value that is negative or not a number, is ignored.
pub fn most_watched(kept: Option<&[f32]>, now: &[f32]) -> Vec<f32> {
    let sound = |k: &&[f32]| k.len() == now.len() && k.iter().all(|b| b.is_finite() && *b >= 0.0);
    match kept.filter(sound) {
        Some(kept) => now.iter().zip(kept).map(|(now, kept)| now.max(*kept)).collect(),
        None => now.to_vec(),
    }
}

/// Saves the watch profile of a video. What was watched of it in another rosier
/// since stays.
pub fn set_heat(conn: &Store, item_id: ItemId, bins: &[f32]) -> Result<()> {
    let tx = super::alone(conn)?;
    let kept = conn
        .sql
        .query_row("SELECT bins FROM heat WHERE item_id = ?1", [item_id], |r| r.get::<_, Vec<u8>>(0))
        .optional()?;
    let most = most_watched(kept.map(|b| bins_of(&b)).as_deref(), bins);
    let b: Vec<u8> = most.into_iter().flat_map(f32::to_le_bytes).collect();
    conn.sql.execute("INSERT OR REPLACE INTO heat (item_id, bins) VALUES (?1, ?2)", params![item_id, b])?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}

/// A-B loops of the videos, by item id.
pub fn loops(conn: &Store) -> Result<HashMap<ItemId, (f64, f64)>> {
    let mut st = conn.sql.prepare("SELECT item_id, a, b FROM ab_loop")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Keeps the A-B loop of a video, or forgets it (None).
pub fn set_loop(conn: &Store, item_id: ItemId, ab: Option<(f64, f64)>) -> Result<()> {
    match ab {
        Some((a, b)) => conn
            .sql
            .execute("INSERT OR REPLACE INTO ab_loop (item_id, a, b) VALUES (?1, ?2, ?3)", params![item_id, a, b])?,
        None => conn.sql.execute("DELETE FROM ab_loop WHERE item_id = ?1", [item_id])?,
    };
    Ok(())
}

/// Book view of each folder or book that has one.
pub fn layouts(conn: &Store) -> Result<HashMap<PathBuf, i64>> {
    let mut st = conn.sql.prepare("SELECT path, bits FROM book_layout")?;
    let rows = st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Remembers the book view of `path`. None forgets it.
pub fn set_layout(conn: &Store, path: &Path, bits: Option<i64>) -> Result<()> {
    match bits {
        Some(b) => conn.sql.execute(
            "INSERT INTO book_layout (path, bits) VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET bits = excluded.bits",
            params![path_blob(path), b],
        )?,
        None => conn.sql.execute("DELETE FROM book_layout WHERE path = ?1", [path_blob(path)])?,
    };
    Ok(())
}

/// The books whose margins the user had cropped (true) or kept, each for
/// itself.
pub fn crops(conn: &Store) -> Result<HashMap<PathBuf, bool>> {
    let mut st = conn.sql.prepare("SELECT path, crop FROM book_crop")?;
    let rows = st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get::<_, i64>(1)? != 0)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_crop(conn: &Store, path: &Path, crop: bool) -> Result<()> {
    conn.sql.execute(
        "INSERT INTO book_crop (path, crop) VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET crop = excluded.crop",
        params![path_blob(path), i64::from(crop)],
    )?;
    Ok(())
}

/// The folders and books opened last, and when.
pub fn recent(conn: &Store) -> Result<Vec<(PathBuf, i64)>> {
    let mut st = conn.sql.prepare("SELECT path, at FROM recent ORDER BY at DESC")?;
    let rows = st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Remembers that `path` was opened at `at`. None forgets it. Only the last
/// `recent::KEPT` are kept.
pub fn set_recent(conn: &Store, path: &Path, at: Option<i64>) -> Result<()> {
    let Some(at) = at else {
        conn.sql.execute("DELETE FROM recent WHERE path = ?1", [path_blob(path)])?;
        return Ok(());
    };
    conn.sql.execute(
        "INSERT INTO recent (path, at) VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET at = max(at, excluded.at)",
        params![path_blob(path), at],
    )?;
    conn.sql.execute(
        "DELETE FROM recent WHERE path NOT IN (SELECT path FROM recent ORDER BY at DESC LIMIT ?1)",
        [RECENT_LIMIT as i64],
    )?;
    Ok(())
}

/// The pictures the user turned, as `turn` counts them.
pub fn turns(conn: &Store) -> Result<HashMap<PathBuf, u8>> {
    let mut st = conn.sql.prepare("SELECT path, quarter FROM turn")?;
    let mut out = HashMap::new();
    for row in st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get::<_, i64>(1)?)))? {
        let (path, q) = row?;
        out.insert(path, (q.rem_euclid(i64::from(rosier_media::turn::ALL))) as u8);
    }
    Ok(out)
}

/// Keeps the picture at `path` with the turn `quarter`. 0 is as the file has it.
pub fn set_turn(conn: &Store, path: &Path, quarter: u8) -> Result<()> {
    if quarter == 0 {
        conn.sql.execute("DELETE FROM turn WHERE path = ?1", params![path_blob(path)])?;
    } else {
        conn.sql.execute(
            "INSERT OR REPLACE INTO turn (path, quarter) VALUES (?1, ?2)",
            params![path_blob(path), i64::from(quarter)],
        )?;
    }
    Ok(())
}

/// The bookmarked pages of each book.
pub fn bookmarks(conn: &Store) -> Result<HashMap<PathBuf, std::collections::BTreeSet<usize>>> {
    let mut st = conn.sql.prepare("SELECT path, page FROM bookmark")?;
    let mut out: HashMap<PathBuf, std::collections::BTreeSet<usize>> = HashMap::new();
    for row in st.query_map([], |r| Ok((blob_path(r.get(0)?), r.get::<_, i64>(1)?)))? {
        let (path, page) = row?;
        out.entry(path).or_default().insert(page as usize);
    }
    Ok(out)
}

/// Bookmarks page `page` of the book at `path`, or takes the bookmark away with
/// `on` false.
pub fn set_bookmark(conn: &Store, path: &Path, page: usize, on: bool) -> Result<()> {
    if on {
        conn.sql.execute(
            "INSERT OR IGNORE INTO bookmark (path, page) VALUES (?1, ?2)",
            params![path_blob(path), page as i64],
        )?;
    } else {
        conn.sql
            .execute("DELETE FROM bookmark WHERE path = ?1 AND page = ?2", params![path_blob(path), page as i64])?;
    }
    Ok(())
}

/// The pages each book has set alone, with the size and modification time
/// of the file they were set for.
pub fn shifts(conn: &Store) -> Result<HashMap<PathBuf, BookShift>> {
    let mut st = conn.sql.prepare("SELECT path, size, mtime, mtime_ns, pages FROM book_shift")?;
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
pub fn set_shift(conn: &Store, path: &Path, shift: &BookShift) -> Result<()> {
    if shift.is_empty() {
        conn.sql.execute("DELETE FROM book_shift WHERE path = ?1", [path_blob(path)])?;
        return Ok(());
    }
    let paired = shift.paired.iter().map(|p| format!("p{p}"));
    let skipped = shift.skipped.iter().map(|p| format!("s{p}"));
    let pages = shift.pages.iter().map(usize::to_string).chain(paired).chain(skipped).collect::<Vec<_>>().join(",");
    conn.sql.execute(
        "INSERT INTO book_shift (path, size, mtime, mtime_ns, pages) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime,
         mtime_ns = excluded.mtime_ns, pages = excluded.pages",
        params![path_blob(path), shift.size as i64, shift.mtime as i64, i64::from(shift.mtime_ns), pages],
    )?;
    Ok(())
}

/// Saves what the user changed in the pages of the book at `path`, from `was` to
/// `now`. What another rosier changed in them since stays.
pub fn change_shift(conn: &Store, path: &Path, was: &BookShift, now: &BookShift) -> Result<()> {
    let of = |s: &BookShift| (s.size, s.mtime, s.mtime_ns);
    let tx = super::alone(conn)?;
    // Another file is under the name by now, and has pages of its own.
    let there = conn
        .sql
        .query_row("SELECT size, mtime, mtime_ns FROM item WHERE path = ?1", [path_blob(path)], |r| {
            Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64, r.get::<_, u32>(2)?))
        })
        .optional()?;
    if there.is_some_and(|there| there != of(now)) {
        return Ok(());
    }
    let kept = conn
        .sql
        .query_row(
            "SELECT path, size, mtime, mtime_ns, pages FROM book_shift WHERE path = ?1",
            [path_blob(path)],
            shift_row,
        )
        .optional()?;
    let kept = kept.map_or_else(|| BookShift::with_nothing_of(now), |(_, shift)| shift).changed(was, now);
    set_shift(conn, path, &kept)?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}
