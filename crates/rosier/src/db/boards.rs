//! Boards as they are kept in the database.

use std::collections::HashMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension as _, params};

use super::{all_or_nothing, blob_path, path_blob};
use crate::board::{Board, Item, Source, View};

/// The boards, which one rosier at a time works on. It is let go of with the file.
#[derive(Debug)]
pub struct Held {
    file: Option<File>,
    /// No other had it since this process had it last.
    pub same: bool,
}

impl Drop for Held {
    fn drop(&mut self) {
        // As with `cli::Lock`, a child process started just now may have the file open too.
        if let Some(file) = &self.file {
            let _ = file.unlock();
        }
    }
}

/// Takes the boards of the database `db`, or None when another rosier has them. A
/// folder where no file can be locked does not keep anybody from the boards.
pub fn hold(db: &Path) -> Option<Held> {
    use std::io::{Read as _, Seek as _, Write as _};
    // Whoever had it last has its name in it.
    static ME: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        format!("{} {}", std::process::id(), now.as_nanos())
    });
    let open = || -> Result<File> {
        // One database may go by several names.
        let db = std::path::absolute(rosier_media::media::canonical_or_original(db))?;
        let dir = db.parent().context("the database has no folder")?;
        std::fs::create_dir_all(dir)?;
        let path = dir.join("boards.lock");
        Ok(OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?)
    };
    let Ok(mut file) = open() else { return Some(Held { file: None, same: true }) };
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return None,
        Err(TryLockError::Error(_)) => return Some(Held { file: None, same: true }),
    }
    let mut last = String::new();
    let same = file.read_to_string(&mut last).is_ok() && last == *ME;
    if !same {
        let _ = file.set_len(0).and_then(|()| file.rewind()).and_then(|()| file.write_all(ME.as_bytes()));
    }
    Some(Held { file: Some(file), same })
}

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

/// The time ?2, or one later than any board has. Two may be shown within a millisecond, and
/// the clock may have gone back.
const LATEST: &str = "MAX(?2, (SELECT COALESCE(MAX(used), 0) + 1 FROM board))";

/// Makes a board with `board` on it, shown at `now` (milliseconds), and returns its
/// number. No later board gets the number again. All of it is there, or none.
pub fn create(conn: &Connection, name: &str, now: i64, board: &Board) -> Result<i64> {
    let mut id = 0;
    all_or_nothing(conn, || {
        conn.execute(&format!("INSERT INTO board (name, used) VALUES (?1, {LATEST})"), params![name, now])?;
        id = conn.last_insert_rowid();
        save(conn, id, board)
    })?;
    Ok(id)
}

/// Has the board that was number `id` again, with `board` on it. All of it is there, or none.
pub fn bring_back(conn: &Connection, id: i64, name: &str, now: i64, board: &Board) -> Result<()> {
    all_or_nothing(conn, || {
        conn.execute(&format!("INSERT INTO board (id, name, used) VALUES (?1, ?3, {LATEST})"), params![id, now, name])?;
        save(conn, id, board)
    })
}

pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<()> {
    conn.execute("UPDATE board SET name = ?2 WHERE id = ?1", params![id, name])?;
    Ok(())
}

/// Notes that board `id` was shown at `now` (milliseconds).
pub fn used(conn: &Connection, id: i64, now: i64) -> Result<()> {
    conn.execute(&format!("UPDATE board SET used = {LATEST} WHERE id = ?1"), params![id, now])?;
    Ok(())
}

pub fn delete(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM board WHERE id = ?1", [id])?;
    Ok(())
}

/// Keeps how board `id` is looked at.
pub fn save_view(conn: &Connection, id: i64, View { x, y, zoom }: View) -> Result<()> {
    conn.execute("UPDATE board SET x = ?2, y = ?3, zoom = ?4 WHERE id = ?1", params![id, x, y, zoom])?;
    Ok(())
}

/// The names that a scan of another rosier gave pictures of board `id`, where `board` has the ones
/// before. This rosier learns of them later, and may put a picture there by its old name meanwhile.
fn renamed_since(conn: &Connection, id: i64, board: &Board) -> Result<HashMap<i64, Vec<u8>>> {
    let mut there = conn.prepare_cached("SELECT id, path FROM board_item WHERE board_id = ?1 AND path IS NOT NULL")?;
    let there: HashMap<i64, Vec<u8>> =
        there.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut found = conn.prepare_cached("SELECT EXISTS (SELECT 1 FROM item WHERE path = ?1 AND missing = 0)")?;
    // A board of the library takes no name given in private mode.
    let mut stamp_of = conn.prepare_cached(
        "SELECT item.size, item.mtime, item.mtime_ns FROM item JOIN source ON source.id = item.source_id
         WHERE item.path = ?1 AND item.missing = 0 AND source.private = 0",
    )?;
    let mut same = conn.prepare_cached(
        "SELECT item.path FROM item JOIN source ON source.id = item.source_id
         WHERE item.size = ?1 AND item.mtime = ?2 AND item.mtime_ns = ?3 AND item.missing = 0
           AND source.private = 0 LIMIT 2",
    )?;
    // The copies a board keeps of files from elsewhere, beside the database, are no scan's to rename.
    let own = conn
        .path()
        .and_then(|db| Path::new(db).parent())
        .map(|dir| rosier_media::media::canonical_or_original(dir).join("boards"));
    let mut renamed = HashMap::new();
    for i in board.items() {
        let Some(source) = i.source.as_ref() else { continue };
        if own.as_ref().is_some_and(|own| source.path.starts_with(own)) {
            continue;
        }
        let before = path_blob(&source.path);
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
        let renamed = renamed_since(conn, id, board)?;
        conn.execute("DELETE FROM board_item WHERE board_id = ?1", [id])?;
        let mut st = conn.prepare_cached(
            "INSERT INTO board_item (board_id, id, z, path, page, size, mtime, mtime_ns, x, y, w, h, note, color,
                                     turn, gray, on_item)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        )?;
        for (z, i) in board.items().iter().enumerate() {
            let (path, page) = i.source.as_ref().map_or((None, None), |s| (Some(path_blob(&s.path)), s.page));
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
                i.note,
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
pub fn load(conn: &Connection, id: i64) -> Result<Option<Board>> {
    let kept = conn
        .query_row("SELECT x, y, zoom, locked FROM board WHERE id = ?1", [id], |r| {
            Ok((View { x: r.get(0)?, y: r.get(1)?, zoom: r.get(2)? }, r.get(3)?))
        })
        .optional()?;
    let Some((view, locked)) = kept else { return Ok(None) };
    let mut st = conn.prepare(
        "SELECT id, path, page, size, mtime, mtime_ns, x, y, w, h, note, color, turn, gray, on_item FROM board_item WHERE board_id = ?1 ORDER BY z, id",
    )?;
    let items = st
        .query_map([id], |r| {
            let page = r.get::<_, Option<i64>>(2)?.map(|p| p as usize);
            let (size, mtime, ns): (Option<i64>, Option<i64>, Option<u32>) = (r.get(3)?, r.get(4)?, r.get(5)?);
            Ok(Arc::new(Item {
                id: r.get::<_, i64>(0)? as u64,
                source: r.get::<_, Option<Vec<u8>>>(1)?.map(|p| Source { path: blob_path(p), page }),
                stamp: size.zip(mtime).map(|(s, m)| (s as u64, m as u64, ns.unwrap_or(0))),
                x: r.get(6)?,
                y: r.get(7)?,
                w: r.get(8)?,
                h: r.get(9)?,
                note: r.get(10)?,
                color: r.get(11)?,
                turn: r.get::<_, u8>(12)? % rosier_media::turn::ALL,
                gray: r.get(13)?,
                on: Some(r.get::<_, i64>(14)? as u64).filter(|on| *on > 0),
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(Board::with(items, view, locked)))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::board::New;
    use crate::db::tests::tmpdb;

    fn new(path: &str, page: Option<usize>) -> New {
        New { source: Source { path: path.into(), page }, pixels: (400, 300), turn: 0, stamp: None }
    }

    fn filled() -> Board {
        let mut b = Board::default();
        b.add(vec![New { stamp: Some((9, 8, 7)), ..new("/p/a b.jpg", None) }], None, None);
        b.add([12, 13, 27].map(|p| new("/b/夜.cbz", Some(p))).to_vec(), None, None);
        b.add_note("birds", (5.0, 5.0, 60.0, 20.0), 3);
        b.set_note(5, "目の色\n青", 9.0);

        b.restack(&HashSet::from([2]), true);
        b.view = View { x: -12.5, y: 40.0, zoom: 0.62 };
        b
    }

    fn read(c: &Connection, id: i64) -> Board {
        load(c, id).unwrap().unwrap()
    }

    /// Each board comes back with its own pictures, pages, notes, order and view.
    #[test]
    fn a_board_comes_back_as_it_was() {
        let (_d, c) = tmpdb();
        let b = filled();
        let one = create(&c, "ボード 1", 1, &b).unwrap();
        let mut locked = Board::with(Vec::new(), View::default(), true);
        locked.add(vec![new("/x.png", None)], None, None);
        let two = create(&c, "Owls", 2, &locked).unwrap();
        for (id, was) in [(one, &b), (two, &locked)] {
            let now = read(&c, id);
            assert_eq!((now.items(), now.view, now.locked), (was.items(), was.view, was.locked));
        }
        // The next picture does not get a number that is taken.
        assert_eq!(read(&c, one).add(vec![new("/new.png", None)], None, None), vec![6]);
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
        save(&c, one, &b).unwrap();
        assert!(load(&c, one).unwrap().is_none());
    }

    /// The scan of another rosier gave a picture its new name on the board. Saved here with a note
    /// added before that is known, the board keeps the name.
    #[test]
    fn a_name_found_elsewhere_stays_on_the_board() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"x").unwrap();
        crate::db::add_source(&c, &folder).unwrap();
        let src = crate::db::sources(&c).unwrap().remove(0);
        crate::db::sync_source(&mut c, &src).unwrap();
        let (a, b) = (src.path.join("a.jpg"), src.path.join("b.jpg"));
        let mut board = Board::default();
        board.add(vec![new(a.to_str().unwrap(), None)], None, None);
        let id = create(&c, "A", 1, &board).unwrap();
        std::fs::rename(&a, &b).unwrap();
        crate::db::sync_source(&mut c, &src).unwrap();
        board.add_note("birds", (5.0, 5.0, 60.0, 20.0), 3);
        save(&c, id, &board).unwrap();
        let now = read(&c, id);
        assert_eq!((now.items().len(), now.items()[0].source.as_ref().map(|s| &s.path)), (2, Some(&b)));
    }

    /// A picture comes to the board after the scan of another rosier found it renamed. This rosier
    /// puts it there by the name it knows, and the board keeps the new one.
    #[test]
    fn a_picture_put_by_its_old_name_gets_the_new_one() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"x").unwrap();
        crate::db::add_source(&c, &folder).unwrap();
        let src = crate::db::sources(&c).unwrap().remove(0);
        crate::db::sync_source(&mut c, &src).unwrap();
        let e = crate::db::present_items(&c).unwrap().remove(0);
        let (a, b) = (src.path.join("a.jpg"), src.path.join("b.jpg"));
        let id = create(&c, "A", 1, &Board::default()).unwrap();
        std::fs::rename(&a, &b).unwrap();
        crate::db::sync_source(&mut c, &src).unwrap();
        let mut board = Board::default();
        let put = New { stamp: Some((e.size, e.mtime, e.mtime_ns)), ..new(a.to_str().unwrap(), None) };
        board.add(vec![put], None, None);
        save(&c, id, &board).unwrap();
        assert_eq!(read(&c, id).items()[0].source.as_ref().map(|s| &s.path), Some(&b));
    }

    /// A file deleted leaves its picture its name, also where another file has the same size and a
    /// time that says no nanoseconds.
    #[test]
    fn a_picture_of_a_deleted_file_takes_no_other_of_its_size_and_second() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        for name in ["a.jpg", "b.jpg"] {
            std::fs::write(folder.join(name), b"x").unwrap();
            std::fs::File::options().write(true).open(folder.join(name)).unwrap().set_modified(at).unwrap();
        }
        crate::db::add_source(&c, &folder).unwrap();
        let src = crate::db::sources(&c).unwrap().remove(0);
        crate::db::sync_source(&mut c, &src).unwrap();
        let a = src.path.join("a.jpg");
        let e = crate::db::present_items(&c).unwrap().into_iter().find(|e| e.path == a).unwrap();
        assert_eq!(e.mtime_ns, 0);
        let id = create(&c, "A", 1, &Board::default()).unwrap();
        std::fs::remove_file(&a).unwrap();
        crate::db::sync_source(&mut c, &src).unwrap();
        let mut board = Board::default();
        let put = New { stamp: Some((e.size, e.mtime, e.mtime_ns)), ..new(a.to_str().unwrap(), None) };
        board.add(vec![put], None, None);
        save(&c, id, &board).unwrap();
        assert_eq!(read(&c, id).items()[0].source.as_ref().map(|s| &s.path), Some(&a));
    }

    /// A copy the board keeps beside the database stays its picture, also when it has the size and
    /// time of a file of the library that was renamed.
    #[test]
    fn a_copy_of_the_board_keeps_its_name_beside_a_renamed_file_like_it() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"x").unwrap();
        crate::db::add_source(&c, &folder).unwrap();
        let src = crate::db::sources(&c).unwrap().remove(0);
        crate::db::sync_source(&mut c, &src).unwrap();
        let e = crate::db::present_items(&c).unwrap().remove(0);
        let own =
            rosier_media::media::canonical_or_original(Path::new(c.path().unwrap()).parent().unwrap()).join("boards");
        std::fs::create_dir_all(&own).unwrap();
        let copy = own.join("copy.jpg");
        std::fs::write(&copy, b"x").unwrap();
        let at = std::time::UNIX_EPOCH + std::time::Duration::new(e.mtime, e.mtime_ns);
        std::fs::File::options().write(true).open(&copy).unwrap().set_modified(at).unwrap();
        let stamp = rosier_media::media::entry(copy.clone(), || std::fs::metadata(&copy).ok())
            .map(|e| (e.size, e.mtime, e.mtime_ns));
        assert_eq!(stamp, Some((e.size, e.mtime, e.mtime_ns)), "the copy has the size and time of the file");
        let id = create(&c, "A", 1, &Board::default()).unwrap();
        std::fs::rename(src.path.join("a.jpg"), src.path.join("b.jpg")).unwrap();
        crate::db::sync_source(&mut c, &src).unwrap();
        let mut board = Board::default();
        board.add(vec![New { stamp, ..new(copy.to_str().unwrap(), None) }], None, None);
        save(&c, id, &board).unwrap();
        assert_eq!(read(&c, id).items()[0].source.as_ref().map(|s| &s.path), Some(&copy));
    }

    /// A picture that only a folder seen in private mode has under a new name keeps the name the
    /// board knows.
    #[test]
    fn a_picture_put_by_its_old_name_takes_no_private_one() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("hushed");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"x").unwrap();
        crate::db::add_source_in(&c, &folder, true).unwrap();
        let src = crate::db::sources(&c).unwrap().remove(0);
        crate::db::sync_source(&mut c, &src).unwrap();
        let e = crate::db::present_items(&c).unwrap().remove(0);
        let (a, b) = (src.path.join("a.jpg"), src.path.join("secret.jpg"));
        let id = create(&c, "A", 1, &Board::default()).unwrap();
        std::fs::rename(&a, &b).unwrap();
        crate::db::sync_source(&mut c, &src).unwrap();
        let mut board = Board::default();
        let put = New { stamp: Some((e.size, e.mtime, e.mtime_ns)), ..new(a.to_str().unwrap(), None) };
        board.add(vec![put], None, None);
        save(&c, id, &board).unwrap();
        assert_eq!(read(&c, id).items()[0].source.as_ref().map(|s| &s.path), Some(&a));
    }

    /// A save cut off halfway leaves the board as it was before, and the next one
    /// saves all of it.
    #[test]
    fn a_save_that_fails_leaves_the_board_as_it_was() {
        let (_d, c) = tmpdb();
        let b = filled();
        let id = create(&c, "A", 1, &b).unwrap();
        c.execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON board_item WHEN NEW.note = 'changed'
             BEGIN SELECT RAISE(ABORT, 'full'); END",
        )
        .unwrap();
        let mut changed = b.clone();
        changed.take_off(&HashSet::from([1]));
        changed.set_note(5, "changed", 0.0);
        changed.view.zoom = 3.0;
        assert!(save(&c, id, &changed).is_err());
        assert_eq!((read(&c, id).items(), read(&c, id).view), (b.items(), b.view));
        c.execute_batch("DROP TRIGGER full").unwrap();
        save(&c, id, &changed).unwrap();
        assert_eq!(read(&c, id).items(), changed.items());
        // A new board that cannot be filled is not there at all.
        c.execute_batch("CREATE TRIGGER full BEFORE INSERT ON board_item BEGIN SELECT RAISE(ABORT, 'full'); END")
            .unwrap();
        let there = list(&c).unwrap();
        assert!(create(&c, "B", 2, &b).is_err());
        assert_eq!(list(&c).unwrap(), there);
    }
}
