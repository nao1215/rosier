//! Persisted board rows. Saving borrows paths and text. Loading gives each
//! row to the caller so it can build its own collection in one pass.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use rusqlite::{OptionalExtension as _, params};

use super::{Store, all_or_nothing, blob_path, path_blob};

/// Stored origin and scale, lock flag and ordered rows.
pub struct Rows<I> {
    pub view: (f32, f32, f32),
    pub locked: bool,
    pub items: I,
}

/// What lies on a board, a picture or a sticky note.
#[derive(Clone, Debug, PartialEq)]
pub struct Item<'a> {
    /// Its number on this board. Later ones are higher.
    pub id: u64,
    /// None for a sticky note.
    pub source: Option<(Cow<'a, Path>, Option<usize>)>,
    pub stamp: Option<(u64, u64, u32)>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// What a sticky note says, in as many lines as it has.
    pub note: Cow<'a, str>,
    /// Which of the colors a sticky note has.
    pub color: u8,
    /// How the picture in the file is turned here (see `turn`). The viewer has its own.
    pub turn: u8,
    /// It shows in black and white.
    pub gray: bool,
    /// The picture that a note is stuck on, with which it goes wherever that is put.
    pub on: Option<u64>,
}

/// A board in the list of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: i64,
    pub name: String,
}

/// All boards, the one shown last first.
pub fn list(conn: &Store) -> Result<Vec<Listed>> {
    let mut st = conn.sql.prepare("SELECT id, name FROM board ORDER BY used DESC, id DESC")?;
    let rows = st.query_map([], |r| Ok(Listed { id: r.get(0)?, name: r.get(1)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The time ?2, or one later than any board has. Two may be shown within a millisecond, and
/// the clock may have gone back.
const LATEST: &str = "MAX(?2, (SELECT COALESCE(MAX(used), 0) + 1 FROM board))";

/// Makes a board with `board` on it, shown at `now` (milliseconds), and returns its
/// number. No later board gets the number again. All of it is there, or none.
pub fn create<'a>(
    conn: &Store,
    name: &str,
    now: i64,
    board: Rows<impl Iterator<Item = Item<'a>> + Clone>,
    own: Option<&Path>,
) -> Result<i64> {
    let mut id = 0;
    all_or_nothing(conn, || {
        conn.sql.execute(&format!("INSERT INTO board (name, used) VALUES (?1, {LATEST})"), params![name, now])?;
        id = conn.sql.last_insert_rowid();
        save(conn, id, board, own)
    })?;
    Ok(id)
}

/// Has the board that was number `id` again, with `board` on it. All of it is there, or none.
pub fn bring_back<'a>(
    conn: &Store,
    id: i64,
    name: &str,
    now: i64,
    board: Rows<impl Iterator<Item = Item<'a>> + Clone>,
    own: Option<&Path>,
) -> Result<()> {
    all_or_nothing(conn, || {
        conn.sql.execute(
            &format!("INSERT INTO board (id, name, used) VALUES (?1, ?3, {LATEST})"),
            params![id, now, name],
        )?;
        save(conn, id, board, own)
    })
}

pub fn rename(conn: &Store, id: i64, name: &str) -> Result<()> {
    conn.sql.execute("UPDATE board SET name = ?2 WHERE id = ?1", params![id, name])?;
    Ok(())
}

/// Notes that board `id` was shown at `now` (milliseconds).
pub fn used(conn: &Store, id: i64, now: i64) -> Result<()> {
    conn.sql.execute(&format!("UPDATE board SET used = {LATEST} WHERE id = ?1"), params![id, now])?;
    Ok(())
}

pub fn delete(conn: &Store, id: i64) -> Result<()> {
    conn.sql.execute("DELETE FROM board WHERE id = ?1", [id])?;
    Ok(())
}

/// Keeps how board `id` is looked at.
pub fn save_view(conn: &Store, id: i64, (x, y, zoom): (f32, f32, f32)) -> Result<()> {
    conn.sql.execute("UPDATE board SET x = ?2, y = ?3, zoom = ?4 WHERE id = ?1", params![id, x, y, zoom])?;
    Ok(())
}

/// The names that a scan of another rosier gave pictures of board `id`, where `board` has the ones
/// before. This rosier learns of them later, and may put a picture there by its old name meanwhile.
fn renamed_since<'a>(
    conn: &Store,
    id: i64,
    items: impl Iterator<Item = Item<'a>>,
    own: Option<&Path>,
) -> Result<HashMap<i64, Vec<u8>>> {
    let mut there =
        conn.sql.prepare_cached("SELECT id, path FROM board_item WHERE board_id = ?1 AND path IS NOT NULL")?;
    let there: HashMap<i64, Vec<u8>> =
        there.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut found = conn.sql.prepare_cached("SELECT EXISTS (SELECT 1 FROM item WHERE path = ?1 AND missing = 0)")?;
    // A board of the library takes no name given in private mode.
    let mut stamp_of = conn.sql.prepare_cached(
        "SELECT item.size, item.mtime, item.mtime_ns FROM item JOIN source ON source.id = item.source_id
         WHERE item.path = ?1 AND item.missing = 0 AND source.private = 0",
    )?;
    let mut same = conn.sql.prepare_cached(
        "SELECT item.path FROM item JOIN source ON source.id = item.source_id
         WHERE item.size = ?1 AND item.mtime = ?2 AND item.mtime_ns = ?3 AND item.missing = 0
           AND source.private = 0 LIMIT 2",
    )?;
    // The copies a board keeps of files from elsewhere, beside the database, are no scan's to rename.
    let mut renamed = HashMap::new();
    for i in items {
        let Some((path, _)) = i.source.as_ref() else { continue };
        if own.is_some_and(|own| path.starts_with(own)) {
            continue;
        }
        let before = path_blob(path);
        if found.query_row([&before], |r| r.get(0))? {
            continue;
        }
        let stamp = i.stamp.map(|(size, mtime, ns)| (size as i64, mtime as i64, i64::from(ns)));
        if let Some(now) = there.get(&(i.id as i64)) {
            // The same file under the name the scan gave it, and no other one picked for the
            // picture since, as Find file does. That gives the picture the stamp of its file.
            let then =
                stamp_of.query_row([now], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)));
            if *now != before && then.optional()?.is_some_and(|then| stamp.is_none_or(|s| s == then)) {
                renamed.insert(i.id as i64, now.clone());
            }
            continue;
        }
        // Put on the board after the scan, by the name this rosier knew. It is the one file of its
        // size and time. A time without its nanoseconds, as on FAT or from an archive, is shared
        // by too many: a file deleted would give the picture another.
        let Some((size, mtime, ns)) = i.stamp.filter(|&(_, _, ns)| ns != 0) else { continue };
        let paths: Vec<Vec<u8>> =
            same.query_map(params![size as i64, mtime as i64, ns], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        if let [now] = &paths[..] {
            renamed.insert(i.id as i64, now.clone());
        }
    }
    Ok(renamed)
}

/// Keeps what lies on board `id` and how it is looked at. Stopped halfway, it
/// leaves the board as it was before. A board deleted since stays deleted.
pub fn save<'a>(
    conn: &Store,
    id: i64,
    board: Rows<impl Iterator<Item = Item<'a>> + Clone>,
    own: Option<&Path>,
) -> Result<()> {
    all_or_nothing(conn, || {
        let (x, y, zoom) = board.view;
        let there = conn.sql.execute(
            "UPDATE board SET x = ?2, y = ?3, zoom = ?4, locked = ?5 WHERE id = ?1",
            params![id, x, y, zoom, board.locked],
        )?;
        if there == 0 {
            return Ok(());
        }
        let renamed = renamed_since(conn, id, board.items.clone(), own)?;
        conn.sql.execute("DELETE FROM board_item WHERE board_id = ?1", [id])?;
        let mut st = conn.sql.prepare_cached(
            "INSERT INTO board_item (board_id, id, z, path, page, size, mtime, mtime_ns, x, y, w, h, note, color,
                                     turn, gray, on_item)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        )?;
        for (z, i) in board.items.enumerate() {
            let (path, page) = i.source.as_ref().map_or((None, None), |(p, page)| (Some(path_blob(p)), *page));
            let path = renamed.get(&(i.id as i64)).map(Vec::as_slice).or(path);
            let (size, mtime, ns) =
                i.stamp.map_or((None, None, None), |(s, m, n)| (Some(s as i64), Some(m as i64), Some(n)));
            st.execute(params![
                id,
                i.id as i64,
                z as i64,
                path,
                page.map(|p| p as i64),
                size,
                mtime,
                ns,
                i.x,
                i.y,
                i.w,
                i.h,
                i.note.as_ref(),
                i.color,
                i.turn,
                i.gray,
                i.on.unwrap_or(0) as i64
            ])?;
        }
        Ok(())
    })
}

/// Board `id` as it was kept, or None when there is none.
pub fn load<T>(conn: &Store, id: i64, build: impl Fn(Item<'static>) -> T) -> Result<Option<Rows<Vec<T>>>> {
    let kept = conn
        .sql
        .query_row("SELECT x, y, zoom, locked FROM board WHERE id = ?1", [id], |r| {
            Ok(((r.get(0)?, r.get(1)?, r.get(2)?), r.get(3)?))
        })
        .optional()?;
    let Some((view, locked)) = kept else { return Ok(None) };
    let mut st = conn.sql.prepare(
        "SELECT id, path, page, size, mtime, mtime_ns, x, y, w, h, note, color, turn, gray, on_item FROM board_item WHERE board_id = ?1 ORDER BY z, id",
    )?;
    let items = st
        .query_map([id], |r| {
            let page = r.get::<_, Option<i64>>(2)?.map(|p| p as usize);
            let (size, mtime, ns): (Option<i64>, Option<i64>, Option<u32>) = (r.get(3)?, r.get(4)?, r.get(5)?);
            Ok(build(Item {
                id: r.get::<_, i64>(0)? as u64,
                source: r.get::<_, Option<Vec<u8>>>(1)?.map(|p| (Cow::Owned(blob_path(p)), page)),
                stamp: size.zip(mtime).map(|(s, m)| (s as u64, m as u64, ns.unwrap_or(0))),
                x: r.get(6)?,
                y: r.get(7)?,
                w: r.get(8)?,
                h: r.get(9)?,
                note: Cow::Owned(r.get(10)?),
                color: r.get(11)?,
                turn: r.get::<_, u8>(12)? % rosier_media::turn::ALL,
                gray: r.get(13)?,
                on: Some(r.get::<_, i64>(14)? as u64).filter(|on| *on > 0),
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(Rows { items, view, locked }))
}
