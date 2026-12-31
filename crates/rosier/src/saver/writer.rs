//! Saves what the user marks and sets to the library's database, one after
//! another in the order it was given.

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use super::Order;
use super::given::UpTo;
use crate::db;
use crate::library::{Mark, Marked};

/// The part of a board that an order saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    /// What lies on it, with how it is looked at.
    Items,
    View,
    Name,
    /// When it was last on screen. Nobody misses it if it is lost.
    Shown,
    /// All of it, as it is deleted or there again.
    Whole,
}

/// How the boards given to be saved fare.
#[derive(Debug, Default)]
pub(crate) struct Saving {
    waiting: AtomicUsize,
    /// The parts given up, by the board's number.
    failed: Mutex<HashSet<(i64, Part)>>,
}

impl Saving {
    pub(crate) fn gave(&self) {
        self.waiting.fetch_add(1, Ordering::AcqRel);
    }

    /// An order is saved or given up. Saved, it makes up for one of the same part given up before.
    fn done(&self, (id, part): (i64, Part), saved: bool) {
        let mut failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        if saved {
            let has = |other: Part| part == other || part == Part::Whole || (part, other) == (Part::Items, Part::View);
            failed.retain(|(of, other)| *of != id || !has(*other));
        } else if part != Part::Shown {
            failed.insert((id, part));
        }
        self.waiting.fetch_sub(1, Ordering::AcqRel);
    }

    /// An order is dropped, as the next one has all of it.
    fn skip(&self) {
        self.waiting.fetch_sub(1, Ordering::AcqRel);
    }

    /// Whether what lies on board `id` was given up. The next order has to have all of it.
    pub(crate) fn failed(&self, id: i64) -> bool {
        let failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        [Part::Items, Part::Whole].iter().any(|part| failed.contains(&(id, *part)))
    }

    /// Whether some are still to be saved.
    pub(crate) fn owes(&self) -> bool {
        self.waiting.load(Ordering::Acquire) > 0
            || !self.failed.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }
}

/// The databases that refuse saves for now, as if another program held them.
#[cfg(test)]
pub(crate) static BUSY: Mutex<std::collections::BTreeSet<PathBuf>> = Mutex::new(std::collections::BTreeSet::new());

/// Saves marks in the order given. One that finds the database out of reach
/// waits, with all after it, to be tried again.
pub(crate) struct Writer {
    db_path: PathBuf,
    conn: Option<rusqlite::Connection>,
    waiting: VecDeque<Order>,
    saved: Arc<UpTo>,
}

impl Writer {
    pub(crate) fn new(db_path: PathBuf) -> Self {
        Self { db_path, conn: None, waiting: VecDeque::new(), saved: Default::default() }
    }

    pub(crate) fn saved(&self) -> Arc<UpTo> {
        self.saved.clone()
    }

    pub(crate) fn give(&mut self, given: Order) {
        // Nothing to save, one would stay for every try while the database is away.
        if matches!(given, Order::Again) {
            return;
        }
        // A board is given whole, so that the last of several that wait is all of
        // them. A drive that is away for hours does not have one for every change.
        let place = |o: &Order| match o {
            Order::Board(id, ..) => Some((*id, true)),
            Order::BoardView(id, ..) => Some((*id, false)),
            _ => None,
        };
        if let Some(this) = place(&given)
            && let Some(at) = self.waiting.iter().rposition(|o| place(o) == Some(this))
            && let Some(order) = self.waiting.remove(at)
        {
            order.saving().inspect(|(saving, _)| saving.skip());
        }
        self.waiting.push_back(given);
    }

    /// Whether some are still to be tried again.
    pub(crate) fn owes(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Saves all given, and returns what went wrong. It stops at the first that
    /// may yet be saved.
    pub(crate) fn save(&mut self) -> Vec<String> {
        let mut wrong = Vec::new();
        while let Some(order) = self.waiting.pop_front() {
            let (mut done, saved) = (Ok(()), self.saved.clone());
            let mut save = || {
                done = self.save_one(&order);
                !done.as_ref().is_err_and(passes)
            };
            let again = match &order {
                Order::Mark(number, _) => {
                    let mut again = false;
                    saved.save(*number, || {
                        again = !save();
                        !again
                    });
                    again
                }
                _ => !save(),
            };
            if let Some((saving, what)) = order.saving().filter(|_| !again) {
                saving.done(what, done.is_ok());
            }
            let Err(e) = done else { continue };
            wrong.push(format!("{e:#}"));
            // Opened again for the next one: the database may have been busy, or
            // moved.
            self.conn = None;
            if again {
                self.waiting.push_front(order);
                // Those who wait for the saves are not held up by it.
                self.waiting.retain(|order| {
                    let Order::Saved(tell) = order else { return true };
                    let _ = tell.try_send(false);
                    false
                });
                break;
            }
        }
        wrong
    }

    fn save_one(&mut self, order: &Order) -> anyhow::Result<()> {
        // Everything given before it is saved, even if the database cannot be reached now.
        if let Order::Saved(tell) = order {
            let _ = tell.try_send(true);
            return Ok(());
        }
        #[cfg(test)]
        if BUSY.lock().unwrap().contains(&self.db_path) {
            return Err(std::io::Error::other("busy for the test").into());
        }
        let c = match &mut self.conn {
            Some(c) => c,
            none => none.insert(db::open(&self.db_path)?),
        };
        match order {
            Order::Mark(_, marked) => save_mark(c, marked),
            Order::ForgetPrivate(dirs, tags) => {
                dirs.iter().try_for_each(|d| db::forget_private_source(c, d))?;
                tags.iter().try_for_each(|name| db::forget_private_tag(c, name))
            }
            Order::ForgetPrompts => db::forget_prompts(c),
            Order::Board(id, board, _) => db::boards::save(c, *id, board),
            Order::BoardView(id, view, _) => db::boards::save_view(c, *id, *view),
            Order::BoardName(id, name, _) => db::boards::rename(c, *id, name),
            Order::BoardShown(id, at, _) => db::boards::used(c, *id, *at),
            Order::BoardGone(id, _) => db::boards::delete(c, *id),
            Order::BoardBack(id, name, board, _) => {
                db::boards::bring_back(c, *id, name, crate::app::now_secs() * 1000, board)
            }
            Order::Saved(_) | Order::Again => Ok(()),
        }
    }
}

fn save_mark(c: &rusqlite::Connection, marked: &Marked) -> anyhow::Result<()> {
    let mark = marked.mark();
    // A scan that finds the file written over or renamed does so before the look at it here or
    // after the save.
    let held = rusqlite::Transaction::new_unchecked(c, rusqlite::TransactionBehavior::Immediate)?;
    // Nothing is kept of a folder that left the library.
    if let Some(path) = marked.unnumbered()
        && db::source_of(&db::sources(c)?, path).is_none()
    {
        return Ok(());
    }
    // Another rosier may have taken the file out of the library, and its number
    // may be another's now.
    if let Some((id, (path, version), content)) = marked.file()
        && db::is_another(c, id, path, *version, content)?
    {
        return Ok(());
    }
    // Renamed since, it has what is kept by its path under the new name. One that went from the
    // library leaves nothing, as another file may have its name.
    let now = match marked.named() {
        Some(id) => match db::path_of(c, id)? {
            Some(now) => Some(marked.renamed(now)),
            None => return Ok(()),
        },
        None => None,
    };
    match now.as_ref().unwrap_or(mark) {
        Mark::Rating(id, stars) => db::set_rating(c, *id, *stars),
        Mark::Favorite(id, on) => db::set_favorite(c, *id, *on),
        Mark::Hidden(id, on) => db::set_hidden_item(c, *id, *on),
        Mark::Tag(change) => db::change_tags(c, change),
        Mark::Search(change) => db::change_searches(c, change),
        Mark::Watch(id, w) => db::set_position(c, *id, w),
        Mark::Unfinished(id) => db::set_unfinished(c, *id),
        Mark::Heat(id, bins) => db::set_heat(c, *id, bins),
        Mark::Loop(id, ab) => db::set_loop(c, *id, *ab),
        Mark::Turn(path, q) => db::set_turn(c, path, *q),
        Mark::Bookmarks(path, changes) => changes.iter().try_for_each(|(k, on)| db::set_bookmark(c, path, *k, *on)),
        Mark::Shift(path, was, now) => db::change_shift(c, path, was, now),
        Mark::Layout(path, bits) => db::set_layout(c, path, *bits),
        Mark::Crop(path, crop) => db::set_crop(c, path, *crop),
        Mark::Recent(path, at) => db::set_recent(c, path, *at),
    }?;
    held.commit()?;
    Ok(())
}

/// Whether the same save may work later, as the database is only out of reach
/// (busy, on a full or unplugged disk).
fn passes(e: &anyhow::Error) -> bool {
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
mod tests {
    use super::*;
    use crate::page_shift::BookShift;
    use rosier_media::test_dir::TempDir;

    fn mark(m: Mark) -> Order {
        Order::Mark(1, Arc::new(Marked::of_no_library(m, None)))
    }

    /// Only a save that has what was lost makes up for it.
    #[test]
    fn a_board_is_owed_until_the_same_is_saved() {
        let saving = Saving::default();
        for (id, part, saved, owes) in [
            (1, Part::Items, false, true),
            (1, Part::View, true, true),
            (2, Part::Items, true, true),
            (1, Part::Items, true, false),
            (1, Part::Name, false, true),
            (1, Part::Items, true, true),
            (1, Part::Name, true, false),
            (1, Part::Name, false, true),
            (1, Part::Whole, true, false),
        ] {
            saving.gave();
            saving.done((id, part), saved);
            assert_eq!(saving.owes(), owes, "{id} {part:?} {saved}");
        }
    }

    /// What was given while the database could not be opened is saved, in its
    /// order, once it can. One that can never be saved holds nothing up.
    #[test]
    fn marks_are_saved_once_the_database_is_back() {
        let dir = TempDir::new("writer");
        let db_path = dir.0.join("r.db");
        std::fs::create_dir(&db_path).unwrap();
        let mut writer = Writer::new(db_path.clone());
        let skipped = |pages: &[usize]| BookShift { skipped: pages.iter().copied().collect(), ..Default::default() };
        let folder = dir.0.canonicalize().unwrap();
        let book = folder.join("b.cbz");
        writer.give(mark(Mark::Shift(book.clone(), skipped(&[]), skipped(&[1]))));
        assert_eq!(writer.save().len(), 1);
        writer.give(mark(Mark::Shift(book.clone(), skipped(&[1]), skipped(&[1, 2]))));
        let (tell, told) = async_channel::bounded(1);
        writer.give(Order::Saved(tell));
        assert_eq!(writer.save().len(), 1);
        assert_eq!((writer.owes(), told.try_recv()), (true, Ok(false)), "nobody waits for a database that is gone");
        writer.give(Order::Again);
        assert_eq!((writer.save().len(), writer.waiting.len()), (1, 2), "the two shifts");

        std::fs::remove_dir(&db_path).unwrap();
        db::add_source(&db::open(&db_path).unwrap(), &folder).unwrap();
        // No file has this number.
        writer.give(mark(Mark::Rating(99, 5)));
        writer.give(mark(Mark::Turn(folder.join("a.jpg"), 1)));
        assert_eq!(writer.save().len(), 1, "the stars alone");
        assert!(!writer.owes());
        let c = db::open(&db_path).unwrap();
        assert_eq!(db::shifts(&c).unwrap()[&book].skipped.iter().copied().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(db::turns(&c).unwrap().len(), 1);
    }

    /// A bookmark set before its book was renamed is saved after that, under the new name.
    #[test]
    fn a_mark_kept_by_path_goes_along_with_a_rename() {
        let dir = TempDir::new("writer-renamed");
        let media = dir.0.join("media");
        std::fs::create_dir(&media).unwrap();
        let media = media.canonicalize().unwrap();
        let (old, new) = (media.join("old.cbz"), media.join("new.cbz"));
        std::fs::write(&old, "book").unwrap();
        let db_path = dir.0.join("r.db");
        let mut c = db::open(&db_path).unwrap();
        db::add_source(&c, &media).unwrap();
        let src = db::sources(&c).unwrap().remove(0);
        db::sync_source(&mut c, &src).unwrap();
        let mut lib = crate::library::Library::default();
        let index = crate::library::Index::build(std::slice::from_ref(&src), db::present_items(&c).unwrap());
        lib.replace(vec![src.clone()], index, vec![], vec![]);
        let shift = BookShift { pages: [3].into(), ..Default::default() };
        let marks = [
            Mark::Bookmarks(old.clone(), vec![(1, true)]),
            Mark::Crop(old.clone(), true),
            Mark::Layout(old.clone(), Some(1)),
            Mark::Turn(old.clone(), 1),
            Mark::Recent(old.clone(), Some(5)),
        ];
        let mut writer = Writer::new(db_path);
        marks.into_iter().for_each(|m| writer.give(Order::Mark(1, Arc::new(lib.as_marked(m)))));
        std::fs::rename(&old, &new).unwrap();
        db::sync_source(&mut c, &src).unwrap();
        let e = db::present_items(&c).unwrap().remove(0);
        assert_eq!(e.path, new);
        let shift = BookShift { size: e.size, mtime: e.mtime, mtime_ns: e.mtime_ns, ..shift };
        let was = BookShift { pages: Default::default(), ..shift.clone() };
        writer.give(Order::Mark(1, Arc::new(lib.as_marked(Mark::Shift(old, was, shift)))));
        assert_eq!(writer.save(), Vec::<String>::new());
        let kept = [
            db::bookmarks(&c).unwrap().into_keys().collect::<Vec<_>>(),
            db::crops(&c).unwrap().into_keys().collect(),
            db::layouts(&c).unwrap().into_keys().collect(),
            db::turns(&c).unwrap().into_keys().collect(),
            db::recent(&c).unwrap().into_iter().map(|(path, _)| path).collect(),
            db::shifts(&c).unwrap().into_keys().collect(),
        ];
        assert_eq!(kept, [const { Vec::new() }; 6].map(|_: Vec<PathBuf>| vec![new.clone()]));
    }

    /// A bookmark set before its book was deleted does not go to another book that has its name since.
    #[test]
    fn a_mark_kept_by_path_is_not_the_next_files() {
        let dir = TempDir::new("writer-anew");
        let media = dir.0.join("media");
        std::fs::create_dir(&media).unwrap();
        let book = media.canonicalize().unwrap().join("a.cbz");
        std::fs::write(&book, "book").unwrap();
        let db_path = dir.0.join("r.db");
        let mut c = db::open(&db_path).unwrap();
        db::add_source(&c, book.parent().unwrap()).unwrap();
        let src = db::sources(&c).unwrap().remove(0);
        db::sync_source(&mut c, &src).unwrap();
        let mut lib = crate::library::Library::default();
        let index = crate::library::Index::build(std::slice::from_ref(&src), db::present_items(&c).unwrap());
        lib.replace(vec![src.clone()], index, vec![], vec![]);
        let mut writer = Writer::new(db_path);
        let give = |writer: &mut Writer| {
            writer.give(Order::Mark(1, Arc::new(lib.as_marked(Mark::Bookmarks(book.clone(), vec![(1, true)])))));
            assert_eq!(writer.save(), Vec::<String>::new());
        };
        give(&mut writer);
        assert_eq!(db::bookmarks(&c).unwrap().len(), 1);
        std::fs::remove_file(&book).unwrap();
        db::sync_source(&mut c, &src).unwrap();
        std::fs::write(&book, "another book").unwrap();
        db::sync_source(&mut c, &src).unwrap();
        give(&mut writer);
        assert!(db::bookmarks(&c).unwrap().is_empty());
    }

    /// Each kind of mark on what is in a video is saved, but not to another video that
    /// was saved over it.
    #[test]
    fn marks_of_a_video_are_saved_to_that_video() {
        let dir = TempDir::new("writer-video");
        let media = dir.0.join("media");
        std::fs::create_dir(&media).unwrap();
        std::fs::write(media.join("v.mp4"), "video").unwrap();
        let db_path = dir.0.join("r.db");
        let mut c = db::open(&db_path).unwrap();
        db::add_source(&c, &media.canonicalize().unwrap()).unwrap();
        let src = db::sources(&c).unwrap().remove(0);
        db::sync_source(&mut c, &src).unwrap();
        let e = db::present_items(&c).unwrap().remove(0);
        let marks = || {
            let watch = db::Watch { duration: Some(9.0), position: 3.0, at: 1, ..Default::default() };
            [Mark::Watch(e.id, watch), Mark::Heat(e.id, vec![1.0]), Mark::Loop(e.id, Some((1.0, 2.0)))]
        };
        let finished = db::Watch { duration: Some(9.0), position: 9.0, at: 1, finished: true };
        let kept = |c: &rusqlite::Connection| {
            [db::watch(c).unwrap().len(), db::heat(c).unwrap().len(), db::loops(c).unwrap().len()]
        };
        let mut writer = Writer::new(db_path);
        let other = rosier_media::media::Version { size: 99, mtime: 1, mtime_ns: 0 };
        for (version, saved) in [(other, [0; 3]), (e.version(), [1; 3])] {
            marks().into_iter().for_each(|m| {
                writer.give(Order::Mark(1, Arc::new(Marked::of_no_library(m, Some((e.path.clone(), version))))));
            });
            assert_eq!(writer.save(), Vec::<String>::new());
            assert_eq!(kept(&c), saved);
        }
        db::set_position(&c, e.id, &finished).unwrap();
        for (version, still) in [(other, true), (e.version(), false)] {
            let mark = Marked::of_no_library(Mark::Unfinished(e.id), Some((e.path.clone(), version)));
            writer.give(Order::Mark(1, Arc::new(mark)));
            assert_eq!(writer.save(), Vec::<String>::new());
            assert_eq!(db::watch(&c).unwrap()[&e.id].finished, still);
        }
    }
}
