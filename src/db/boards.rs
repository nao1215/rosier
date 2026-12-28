//! Boards as they are kept in the database.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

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

/// Makes a board with `board` on it, shown at `now` (milliseconds), and returns its
/// number. No later board gets the number again. All of it is there, or none.
pub fn create(conn: &Connection, name: &str, now: i64, board: &Board, known: &Known) -> Result<i64> {
    let mut id = 0;
    all_or_nothing(conn, || {
        conn.execute("INSERT INTO board (name, used) VALUES (?1, ?2)", params![name, now])?;
        id = conn.last_insert_rowid();
        save(conn, id, board, known)
    })?;
    Ok(id)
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

/// Has pictures of the file at `old` be those of `new`, its new name.
pub(super) fn renamed(conn: &Connection, old: &Path, new: &Path) -> Result<()> {
    let of = "SELECT board_id FROM board_item WHERE path = ?1";
    conn.prepare_cached(&format!("UPDATE board SET rev = rev + 1 WHERE id IN ({of})"))?.execute([path_blob(old)])?;
    conn.prepare_cached("UPDATE board_item SET path = ?2 WHERE path = ?1")?
        .execute(params![path_blob(old), path_blob(new)])?;
    Ok(())
}

/// What the database has of a board, as far as this rosier knows. Only what differs
/// from it is written, so that what another rosier did to the board stays.
#[derive(Debug, Default)]
pub struct Known {
    had: Mutex<Had>,
    /// How many changes were given to be saved and are not yet.
    waiting: AtomicUsize,
}

#[derive(Debug, Default)]
struct Had {
    rev: i64,
    items: Vec<Item>,
    locked: bool,
}

impl Known {
    pub fn gave(&self) {
        self.waiting.fetch_add(1, Ordering::AcqRel);
    }

    pub fn wrote(&self) {
        self.waiting.fetch_sub(1, Ordering::AcqRel);
    }

    pub fn owes(&self) -> bool {
        self.waiting.load(Ordering::Acquire) > 0
    }

    fn had(&self) -> std::sync::MutexGuard<'_, Had> {
        self.had.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Whether another rosier changed board `id` since, or deleted it.
pub fn changed(conn: &Connection, id: i64, known: &Known) -> Result<bool> {
    let rev: Option<i64> = conn.query_row("SELECT rev FROM board WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    Ok(rev != Some(known.had().rev))
}

/// Keeps what lies on board `id` and how it is looked at. Stopped halfway, it
/// leaves the board as it was before. A board deleted since stays deleted.
///
/// What another rosier put there, moved or took off since stays so, unless it was
/// changed here too.
pub fn save(conn: &Connection, id: i64, board: &Board, known: &Known) -> Result<()> {
    let mut had = known.had();
    let rev: Option<i64> = conn.query_row("SELECT rev FROM board WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    let Some(rev) = rev else { return Ok(()) };
    let alone = rev == had.rev;
    let before: HashMap<u64, (usize, &Item)> = had.items.iter().enumerate().map(|(z, i)| (i.id, (z, i))).collect();
    let now: HashSet<u64> = board.items().iter().map(|i| i.id).collect();
    let mut wrote = had.locked != board.locked;
    all_or_nothing(conn, || {
        let View { x, y, zoom } = board.view;
        conn.execute("UPDATE board SET x = ?2, y = ?3, zoom = ?4 WHERE id = ?1", params![id, x, y, zoom])?;
        if wrote {
            conn.execute("UPDATE board SET locked = ?2 WHERE id = ?1", params![id, board.locked])?;
        }
        let mut gone = conn.prepare_cached("DELETE FROM board_item WHERE board_id = ?1 AND id = ?2")?;
        for of in before.keys().filter(|of| !now.contains(of)) {
            gone.execute(params![id, *of as i64])?;
            wrote = true;
        }
        let mut order = conn.prepare_cached("UPDATE board_item SET z = ?3 WHERE board_id = ?1 AND id = ?2")?;
        let mut put = conn.prepare_cached(
            "INSERT OR REPLACE INTO board_item (board_id, id, z, path, page, size, mtime, mtime_ns, x, y, w, h, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )?;
        for (z, i) in board.items().iter().enumerate() {
            let was = before.get(&i.id);
            if was.is_some_and(|(_, was)| *was == i) {
                if was.is_some_and(|(was, _)| *was != z) {
                    order.execute(params![id, i.id as i64, z as i64])?;
                    wrote = true;
                }
                continue;
            }
            // Another rosier may have given the number to a picture of its own.
            let taken = !alone
                && was.is_none()
                && conn.query_row(
                    "SELECT EXISTS (SELECT 1 FROM board_item WHERE board_id = ?1 AND id = ?2)",
                    params![id, i.id as i64],
                    |r| r.get(0),
                )?;
            let number: i64 = if taken {
                conn.query_row("SELECT MAX(id) + 1 FROM board_item WHERE board_id = ?1", [id], |r| r.get(0))?
            } else {
                i.id as i64
            };
            let (path, page) = i.source.as_ref().map_or((None, None), |s| (Some(path_blob(&s.path)), s.page));
            let (size, mtime, ns) =
                i.stamp.map_or((None, None, None), |(s, m, n)| (Some(s as i64), Some(m as i64), Some(n)));
            let page = page.map(|p| p as i64);
            put.execute(params![id, number, z as i64, path, page, size, mtime, ns, i.x, i.y, i.w, i.h, i.note])?;
            wrote = true;
        }
        if wrote {
            conn.execute("UPDATE board SET rev = rev + 1 WHERE id = ?1", [id])?;
        }
        Ok(())
    })?;
    // What another did is still to be read, which its own count stands for.
    let rev = if alone { rev + i64::from(wrote) } else { had.rev };
    *had = Had { rev, items: board.items().to_vec(), locked: board.locked };
    Ok(())
}

/// Board `id` as it was kept and what is known of it from then on, or None when
/// there is none.
pub fn load(conn: &Connection, id: i64) -> Result<Option<(Board, Known)>> {
    let kept = conn
        .query_row("SELECT x, y, zoom, locked, rev FROM board WHERE id = ?1", [id], |r| {
            Ok((View { x: r.get(0)?, y: r.get(1)?, zoom: r.get(2)? }, r.get(3)?, r.get(4)?))
        })
        .optional()?;
    let Some((view, locked, rev)) = kept else { return Ok(None) };
    let mut st = conn.prepare(
        "SELECT id, path, page, size, mtime, mtime_ns, x, y, w, h, note FROM board_item WHERE board_id = ?1 ORDER BY z, id",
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
    let known = Known { had: Mutex::new(Had { rev, items: items.clone(), locked }), ..Known::default() };
    Ok(Some((Board::with(items, view, locked), known)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::New;
    use crate::db::tests::tmpdb;

    fn new(path: &str, page: Option<usize>) -> New {
        New { source: Source { path: path.into(), page }, pixels: (400, 300), stamp: None }
    }

    fn filled() -> Board {
        let mut b = Board::default();
        b.add(vec![New { stamp: Some((9, 8, 7)), ..new("/p/a b.jpg", None) }], None, 1);
        b.add([12, 13, 27].map(|p| new("/b/夜.cbz", Some(p))).to_vec(), None, 2);
        b.set_note(1, "目の色", 0.0);
        b.add_heading("birds", (5.0, 5.0), (60.0, 20.0));
        b.restack(&HashSet::from([2]), true);
        b.view = View { x: -12.5, y: 40.0, zoom: 0.62 };
        b
    }

    fn read(c: &Connection, id: i64) -> Board {
        load(c, id).unwrap().unwrap().0
    }

    /// Each board comes back with its own pictures, pages, notes, order and view.
    #[test]
    fn a_board_comes_back_as_it_was() {
        let (_d, c) = tmpdb();
        let (known, of_two) = (Known::default(), Known::default());
        let b = filled();
        let one = create(&c, "ボード 1", 1, &b, &known).unwrap();
        let mut locked = Board::with(Vec::new(), View::default(), true);
        locked.add(vec![new("/x.png", None)], None, 1);
        let two = create(&c, "Owls", 2, &locked, &of_two).unwrap();
        for (id, was) in [(one, &b), (two, &locked)] {
            let now = read(&c, id);
            assert_eq!((now.items(), now.view, now.locked), (was.items(), was.view, was.locked));
        }
        // The next picture does not get a number that is taken.
        assert_eq!(read(&c, one).add(vec![new("/new.png", None)], None, 1), vec![6]);
        // The list has the one shown last first.
        assert_eq!(list(&c).unwrap().iter().map(|b| b.id).collect::<Vec<_>>(), [two, one]);
        used(&c, one, 3).unwrap();
        rename(&c, one, "Faces").unwrap();
        assert_eq!(list(&c).unwrap()[0], Listed { id: one, name: "Faces".into() });
        delete(&c, one).unwrap();
        assert!(load(&c, one).unwrap().is_none());
        let left: i64 = c.query_row("SELECT COUNT(*) FROM board_item", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 1);
        // A save that was still to come does not bring it back.
        save(&c, one, &b, &known).unwrap();
        assert!(load(&c, one).unwrap().is_none());
    }

    /// Any run of changes, each saved as what it changed, leaves the database with
    /// the board as it is.
    #[test]
    fn saving_what_changed_keeps_all_of_it() {
        let (_d, c) = tmpdb();
        for seed in 0..15u64 {
            let mut n = seed * 7919 + 3;
            let mut next = |m: u64| {
                n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (n >> 33) % m
            };
            let known = Known::default();
            let mut b = filled();
            let id = create(&c, "A", 1, &b, &known).unwrap();
            for step in 0..40 {
                let one = HashSet::from([next(12) + 1]);
                match next(9) {
                    0 => _ = b.add(vec![new(&format!("/{step}.png"), None)], None, step + 10),
                    1 => _ = b.take_off(&one),
                    2 => _ = b.restack(&one, next(2) == 0),
                    3 => _ = b.set_note(next(12) + 1, ["", "a", "b"][next(3) as usize], 9.0),
                    4 => _ = b.undo(),
                    5 => _ = b.redo(),
                    6 => _ = b.tidy(None),
                    7 => b.locked = !b.locked,
                    _ => b.view.x += 1.0,
                }
                if next(3) > 0 {
                    save(&c, id, &b, &known).unwrap();
                    let now = read(&c, id);
                    assert_eq!((now.items(), now.view, now.locked), (b.items(), b.view, b.locked), "{seed} {step}");
                    assert!(!changed(&c, id, &known).unwrap());
                }
            }
        }
    }

    /// Two rosiers have one board open. What each does to it stays, and the one that
    /// only looks around takes nothing from the other.
    #[test]
    fn what_another_rosier_did_stays() {
        let (_d, c) = tmpdb();
        let id = create(&c, "A", 1, &filled(), &Known::default()).unwrap();
        let (mut a, of_a) = load(&c, id).unwrap().unwrap();
        let (mut b, of_b) = load(&c, id).unwrap().unwrap();
        a.set_note(3, "from A", 0.0);
        a.add(vec![new("/a.png", None)], None, 7);
        a.take_off(&HashSet::from([4]));
        a.locked = true;
        save(&c, id, &a, &of_a).unwrap();
        b.view.zoom = 2.0;
        save(&c, id, &b, &of_b).unwrap();
        assert_eq!((read(&c, id).items(), read(&c, id).locked), (a.items(), true), "it only looked around");
        assert!(changed(&c, id, &of_b).unwrap());
        // Both added a picture, which have one number.
        b.add(vec![new("/b.png", None)], None, 7);
        b.set_note(1, "from B", 0.0);
        save(&c, id, &b, &of_b).unwrap();
        let now = read(&c, id);
        let has = |p: &str| now.find(&Source { path: p.into(), page: None }).is_some();
        assert!(has("/a.png") && has("/b.png") && now.item(4).is_none() && now.locked);
        assert_eq!((now.item(1).unwrap().note.as_str(), now.item(3).unwrap().note.as_str()), ("from B", "from A"));
        // Each reads what the other did.
        assert!(changed(&c, id, &of_a).unwrap() && changed(&c, id, &of_b).unwrap());
        // A file renamed in case only is another change for both.
        let (_, known) = load(&c, id).unwrap().unwrap();
        renamed(&c, Path::new("/a.png"), Path::new("/A.png")).unwrap();
        assert!(changed(&c, id, &known).unwrap());
    }

    /// A save cut off halfway leaves the board as it was before, and the next one
    /// saves all of it.
    #[test]
    fn a_save_that_fails_leaves_the_board_as_it_was() {
        let (_d, c) = tmpdb();
        let (b, known) = (filled(), Known::default());
        let id = create(&c, "A", 1, &b, &known).unwrap();
        c.execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON board_item WHEN NEW.note = 'changed'
             BEGIN SELECT RAISE(ABORT, 'full'); END",
        )
        .unwrap();
        let mut changed = b.clone();
        changed.take_off(&HashSet::from([1]));
        changed.set_note(3, "changed", 0.0);
        changed.view.zoom = 3.0;
        assert!(save(&c, id, &changed, &known).is_err());
        assert_eq!((read(&c, id).items(), read(&c, id).view), (b.items(), b.view));
        c.execute_batch("DROP TRIGGER full").unwrap();
        save(&c, id, &changed, &known).unwrap();
        assert_eq!(read(&c, id).items(), changed.items());
        // A new board that cannot be filled is not there at all.
        c.execute_batch("CREATE TRIGGER full BEFORE INSERT ON board_item BEGIN SELECT RAISE(ABORT, 'full'); END")
            .unwrap();
        let there = list(&c).unwrap();
        assert!(create(&c, "B", 2, &b, &Known::default()).is_err());
        assert_eq!(list(&c).unwrap(), there);
    }
}
