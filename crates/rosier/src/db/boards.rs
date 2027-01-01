//! Boards as they are kept in the database.

use std::borrow::Cow;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
pub use rosier_store::boards::{Listed, delete, list, rename, used};
use rosier_store::{Store, boards};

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
        std::fs::create_dir_all(db.parent().context("the database has no folder")?)?;
        let path = crate::home::Home::at(db).boards_lock();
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

fn rows(board: &Board) -> boards::Rows<impl Iterator<Item = boards::Item<'_>> + Clone> {
    let View { x, y, zoom } = board.view;
    let items = board.items().iter().map(|i| boards::Item {
        id: i.id,
        source: i.source.as_ref().map(|s| (Cow::Borrowed(s.path.as_path()), s.page)),
        stamp: i.stamp,
        x: i.x,
        y: i.y,
        w: i.w,
        h: i.h,
        note: Cow::Borrowed(&i.note),
        color: i.color,
        turn: i.turn,
        gray: i.gray,
        on: i.on,
    });
    boards::Rows { view: (x, y, zoom), locked: board.locked, items }
}

fn own(conn: &Store) -> Option<std::path::PathBuf> {
    crate::home::Home::at(conn.database_path()).boards()
}

pub fn create(conn: &Store, name: &str, now: i64, board: &Board) -> Result<i64> {
    boards::create(conn, name, now, rows(board), own(conn).as_deref())
}

pub fn bring_back(conn: &Store, id: i64, name: &str, now: i64, board: &Board) -> Result<()> {
    boards::bring_back(conn, id, name, now, rows(board), own(conn).as_deref())
}

pub fn save_view(conn: &Store, id: i64, View { x, y, zoom }: View) -> Result<()> {
    boards::save_view(conn, id, (x, y, zoom))
}

pub fn save(conn: &Store, id: i64, board: &Board) -> Result<()> {
    boards::save(conn, id, rows(board), own(conn).as_deref())
}

pub fn load(conn: &Store, id: i64) -> Result<Option<Board>> {
    let rows = boards::load(conn, id, |i| {
        Arc::new(Item {
            id: i.id,
            source: i.source.map(|(path, page)| Source { path: path.into_owned(), page }),
            stamp: i.stamp,
            x: i.x,
            y: i.y,
            w: i.w,
            h: i.h,
            note: i.note.into_owned(),
            color: i.color,
            turn: i.turn,
            gray: i.gray,
            on: i.on,
        })
    })?;
    Ok(rows.map(|r| {
        let (x, y, zoom) = r.view;
        Board::with(r.items, View { x, y, zoom }, r.locked)
    }))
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

    fn read(c: &Store, id: i64) -> Board {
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
        let left: i64 =
            crate::db::tests::sql(&c).query_row("SELECT COUNT(*) FROM board_item", [], |r| r.get(0)).unwrap();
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
        let own = crate::home::Home::at(c.database_path()).boards().unwrap();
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
        crate::db::tests::sql(&c)
            .execute_batch(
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
        crate::db::tests::sql(&c).execute_batch("DROP TRIGGER full").unwrap();
        save(&c, id, &changed).unwrap();
        assert_eq!(read(&c, id).items(), changed.items());
        // A new board that cannot be filled is not there at all.
        crate::db::tests::sql(&c)
            .execute_batch("CREATE TRIGGER full BEFORE INSERT ON board_item BEGIN SELECT RAISE(ABORT, 'full'); END")
            .unwrap();
        let there = list(&c).unwrap();
        assert!(create(&c, "B", 2, &b).is_err());
        assert_eq!(list(&c).unwrap(), there);
    }
}
