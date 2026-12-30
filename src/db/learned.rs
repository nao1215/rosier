//! What was read from the files once, which is dates, shapes, lengths and prompts.

use super::path_blob;
use crate::media::Entry;
use crate::media::Version;
use anyhow::Result;
use rusqlite::Connection;
#[cfg(test)]
use rusqlite::params;
use std::collections::HashMap;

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

#[cfg(test)]
pub fn set_duration(conn: &Connection, item_id: i64, duration: f64) -> Result<()> {
    conn.execute(
        "INSERT INTO watch (item_id, duration) VALUES (?1, ?2)
         ON CONFLICT(item_id) DO UPDATE SET duration = excluded.duration",
        params![item_id, duration],
    )?;
    Ok(())
}
