//! Boards as they are kept in the database.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};

use super::{all_or_nothing, blob_path, path_blob};
use crate::board::{Board, Item, Source, View};

/// A board in the list of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: i64,
    pub name: String,
}

/// All boards, the one shown last first.
pub fn list(conn: &Connection) -> Result<Vec<Listed>> {
    let mut st = conn.prepare("SELECT id, name FROM board ORDER BY used DESC, id DESC")?;
    let rows = st.query_map([], |r| Ok(Listed { id: r.get(0)?, name: r.get(1)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Makes an empty board, shown at `now` (milliseconds), and returns its number. No
/// later board gets the number again.
pub fn create(conn: &Connection, name: &str, now: i64) -> Result<i64> {
    conn.execute("INSERT INTO board (name, used) VALUES (?1, ?2)", params![name, now])?;
    Ok(conn.last_insert_rowid())
}

pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<()> {
    conn.execute("UPDATE board SET name = ?2 WHERE id = ?1", params![id, name])?;
    Ok(())
}

/// Notes that board `id` was shown at `now` (milliseconds).
pub fn used(conn: &Connection, id: i64, now: i64) -> Result<()> {
    conn.execute("UPDATE board SET used = ?2 WHERE id = ?1", params![id, now])?;
    Ok(())
}

pub fn delete(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM board WHERE id = ?1", [id])?;
    Ok(())
}

/// Keeps what lies on board `id` and how it is looked at. Stopped halfway, it
/// leaves the board as it was before. A board deleted since stays deleted.
pub fn save(conn: &Connection, id: i64, board: &Board) -> Result<()> {
    all_or_nothing(conn, || {
        let View { x, y, zoom } = board.view;
        let there = conn.execute(
            "UPDATE board SET x = ?2, y = ?3, zoom = ?4, locked = ?5 WHERE id = ?1",
            params![id, x, y, zoom, board.locked],
        )?;
        if there == 0 {
            return Ok(());
        }
        conn.execute("DELETE FROM board_item WHERE board_id = ?1", [id])?;
        let mut st = conn.prepare_cached(
            "INSERT INTO board_item (board_id, id, z, path, page, size, mtime, mtime_ns, x, y, w, h, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )?;
        for (z, i) in board.items().iter().enumerate() {
            let (path, page) = i.source.as_ref().map_or((None, None), |s| (Some(path_blob(&s.path)), s.page));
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
                i.note
            ])?;
        }
        Ok(())
    })
}

/// Board `id` as it was kept, or None when there is none.
pub fn load(conn: &Connection, id: i64) -> Result<Option<Board>> {
    let kept = conn
        .query_row("SELECT x, y, zoom, locked FROM board WHERE id = ?1", [id], |r| {
            Ok((View { x: r.get(0)?, y: r.get(1)?, zoom: r.get(2)? }, r.get(3)?))
        })
        .optional()?;
    let Some((view, locked)) = kept else { return Ok(None) };
    let mut st = conn.prepare(
        "SELECT id, path, page, size, mtime, mtime_ns, x, y, w, h, note FROM board_item WHERE board_id = ?1 ORDER BY z",
    )?;
    let items = st
        .query_map([id], |r| {
            let page = r.get::<_, Option<i64>>(2)?.map(|p| p as usize);
            let (size, mtime, ns): (Option<i64>, Option<i64>, Option<u32>) = (r.get(3)?, r.get(4)?, r.get(5)?);
            Ok(Item {
                id: r.get::<_, i64>(0)? as u64,
                source: r.get::<_, Option<Vec<u8>>>(1)?.map(|p| Source { path: blob_path(p), page }),
                stamp: size.zip(mtime).map(|(s, m)| (s as u64, m as u64, ns.unwrap_or(0))),
                x: r.get(6)?,
                y: r.get(7)?,
                w: r.get(8)?,
                h: r.get(9)?,
                note: r.get(10)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(Board::with(items, view, locked)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::New;
    use crate::db::tests::tmpdb;

    fn filled() -> Board {
        let mut b = Board::default();
        let new =
            |path: &str, page, stamp| New { source: Source { path: path.into(), page }, pixels: (400, 300), stamp };
        let pages = [12, 13, 27].map(|p| new("/b/夜.cbz", Some(p), None));
        b.add(vec![new("/p/a b.jpg", None, Some((9, 8, 7)))], None);
        b.add(pages.to_vec(), None);
        b.set_note(1, "目の色");
        b.add_heading("birds", (5.0, 5.0), (60.0, 20.0));
        b.restack(&std::collections::HashSet::from([2]), true);
        b.view = View { x: -12.5, y: 40.0, zoom: 0.62 };
        b
    }

    /// Each board comes back with its own pictures, pages, notes, order and view.
    #[test]
    fn a_board_comes_back_as_it_was() {
        let (_d, c) = tmpdb();
        let (one, two) = (create(&c, "ボード 1", 1).unwrap(), create(&c, "Owls", 2).unwrap());
        let b = filled();
        save(&c, one, &b).unwrap();
        let mut locked = Board::with(Vec::new(), View::default(), true);
        locked
            .add(vec![New { source: Source { path: "/x.png".into(), page: None }, pixels: (1, 1), stamp: None }], None);
        save(&c, two, &locked).unwrap();
        for (id, was) in [(one, &b), (two, &locked)] {
            let now = load(&c, id).unwrap().unwrap();
            assert_eq!((now.items(), now.view, now.locked), (was.items(), was.view, was.locked));
        }
        // The next picture does not get a number that is taken.
        let mut now = load(&c, one).unwrap().unwrap();
        let new = New { source: Source { path: "/new.png".into(), page: None }, pixels: (1, 1), stamp: None };
        assert_eq!(now.add(vec![new], None), vec![6]);
        // The list has the one shown last first.
        assert_eq!(list(&c).unwrap().iter().map(|b| b.id).collect::<Vec<_>>(), [two, one]);
        used(&c, one, 3).unwrap();
        rename(&c, one, "Faces").unwrap();
        assert_eq!(list(&c).unwrap()[0], Listed { id: one, name: "Faces".into() });
        delete(&c, one).unwrap();
        assert_eq!(load(&c, one).unwrap().map(|b| b.items().len()), None);
        let left: i64 = c.query_row("SELECT COUNT(*) FROM board_item", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 1);
        // A save that was still to come does not bring it back.
        save(&c, one, &b).unwrap();
        assert!(load(&c, one).unwrap().is_none());
    }

    /// A save cut off halfway leaves the board as it was before.
    #[test]
    fn a_save_that_fails_leaves_the_board_as_it_was() {
        let (_d, c) = tmpdb();
        let id = create(&c, "A", 1).unwrap();
        let b = filled();
        save(&c, id, &b).unwrap();
        c.execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON board_item WHEN NEW.z = 3 BEGIN SELECT RAISE(ABORT, 'full'); END",
        )
        .unwrap();
        let mut changed = b.clone();
        changed.set_note(3, "changed");
        changed.view.zoom = 3.0;
        assert!(save(&c, id, &changed).is_err());
        let now = load(&c, id).unwrap().unwrap();
        assert_eq!((now.items(), now.view), (b.items(), b.view));
    }
}
