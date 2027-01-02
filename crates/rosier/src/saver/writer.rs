//! Saves what the user marks and sets to the library's database, one after
//! another in the order it was given.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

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
    conn: Option<crate::db::Store>,
    /// The revision of each mark this writer saved last. A mark whose revision is still that
    /// one was last changed here, so an edit made since follows it. Any other revision is
    /// another program's commit, which an edit from an older read may not overwrite.
    own: HashMap<MarkKey, i64>,
    waiting: VecDeque<Order>,
    saved: Arc<UpTo>,
    /// When rosier quits, by which all is to be saved. A database held by another program is
    /// waited for until then, and no longer.
    until: Option<Instant>,
}

/// How long a writer waits to try again what the database refused as rosier quits.
const AGAIN_AT_QUIT: Duration = Duration::from_millis(50);

impl Writer {
    pub(crate) fn new(db_path: PathBuf) -> Self {
        Self {
            db_path,
            conn: None,
            own: HashMap::new(),
            waiting: VecDeque::new(),
            saved: Default::default(),
            until: None,
        }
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

    /// Saves all that waits as rosier quits, trying again what the database refuses until
    /// `until`. Returns those still not saved then, which are said on stderr, as the window is
    /// gone.
    pub(crate) fn finish(&mut self, until: Instant) -> usize {
        let until = self.quit_by(until);
        loop {
            for wrong in self.save() {
                eprintln!("saving to the library failed: {wrong}");
            }
            let (left, now) = (self.waiting.len(), Instant::now());
            if left == 0 || now >= until {
                if left > 0 {
                    eprintln!("rosier quit with {left} change(s) not saved to the library");
                }
                return left;
            }
            std::thread::sleep(AGAIN_AT_QUIT.min(until - now));
        }
    }

    /// Rosier quits, and all is to be saved by `until`, or by the time given before. Returns
    /// that time.
    pub(crate) fn quit_by(&mut self, until: Instant) -> Instant {
        *self.until.get_or_insert(until)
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
        if let Some(until) = self.until {
            // At least a moment, which SQLite takes as no wait at all at zero.
            c.busy_timeout(until.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)))?;
        }
        match order {
            Order::Mark(_, marked) => {
                let Some((mut expected, edit)) = marked.conditional() else {
                    // One given before the library was read has no revision to check. What it
                    // saves is noted all the same, so the edits after it follow it.
                    if let Some((key, revision)) = save_mark(c, marked)? {
                        self.own.insert(key, revision);
                    }
                    return Ok(());
                };
                let key = (expected.library, expected.item, expected.kind);
                let current = db::mark_version(c, expected.item, expected.kind)?;
                if let Some(now) = current.filter(|now| self.own.get(&key) == Some(&now.revision)) {
                    expected.revision = now.revision;
                } else if let Some(at) = marked.observed {
                    expected = db::position_at(c, expected, at)?;
                }
                let saved = db::update_mark(c, expected, edit)?;
                self.own.insert(key, saved.revision);
                Ok(())
            }
            Order::ForgetPrivate(dirs, tags) => {
                dirs.iter().try_for_each(|d| db::forget_private_source(c, d))?;
                tags.iter().try_for_each(|name| db::forget_private_tag(c, name))?;
                // One that is still read is emptied when the last rosier closes.
                db::empty_log(c).map(|_| ())
            }
            Order::ForgetPrompts => db::forget_prompts(c),
            // Another rosier may hold the database. The next start tries it again.
            Order::Clean => {
                db::clean(c).unwrap_or_else(|e| log::warn!("cleaning the database: {e:#}"));
                Ok(())
            }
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

/// A mark of one file in one library, whose revision the writer follows.
type MarkKey = (rosier_core::LibraryId, i64, rosier_core::MarkKind);

/// Saves `marked` without a revision to check, and returns the revision it left, read before
/// another program can write after it.
fn save_mark(c: &crate::db::Store, marked: &Marked) -> anyhow::Result<Option<(MarkKey, i64)>> {
    // A scan that finds the file written over or renamed does so before the look at it here or
    // after the save.
    let held = c.immediate()?;
    save_in(c, marked)?;
    let left = match (c.library_id(), marked.revised()) {
        (Some(library), Some((item, kind))) => {
            db::mark_version(c, item, kind)?.map(|now| ((library, item, kind), now.revision))
        }
        _ => None,
    };
    held.commit()?;
    Ok(left)
}

/// `save_mark`, with the database held already.
fn save_in(c: &crate::db::Store, marked: &Marked) -> anyhow::Result<()> {
    let mark = marked.mark();
    // Nothing is kept of a folder that left the library.
    if let Some(path) = marked.unnumbered()
        && db::source_of(&db::sources(c)?, path).is_none()
    {
        return Ok(());
    }
    // Another rosier may have taken the file out of the library.
    if let Some(id) = marked.file()
        && !marked.fits(db::version_of(c, id)?)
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
    }
}

/// Whether the same save may work later, as the database is only out of reach
/// (busy, on a full or unplugged disk).
fn passes(e: &anyhow::Error) -> bool {
    rosier_store::retryable(e)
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
        db::add_source(&db::initialize(&db_path).unwrap(), &folder).unwrap();
        // No file has this number.
        writer.give(mark(Mark::Rating(99, 5)));
        writer.give(mark(Mark::Turn(folder.join("a.jpg"), 1)));
        assert_eq!(writer.save().len(), 1, "the stars alone");
        assert!(!writer.owes());
        let c = db::open(&db_path).unwrap();
        assert_eq!(db::shifts(&c).unwrap()[&book].skipped.iter().copied().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(db::turns(&c).unwrap().len(), 1);
    }

    /// Another program that holds the database as rosier quits is waited for, and what waited
    /// is saved once it lets go, the first of them and all after it.
    #[test]
    fn what_waits_as_rosier_quits_is_saved_once_the_database_is_free() {
        let dir = TempDir::new("writer-quit");
        let db_path = dir.0.join("r.db");
        let folder = dir.0.canonicalize().unwrap();
        db::add_source(&db::initialize(&db_path).unwrap(), &folder).unwrap();
        let other = rusqlite::Connection::open(&db_path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let mut writer = Writer::new(db_path.clone());
        writer.give(mark(Mark::Turn(folder.join("a.jpg"), 1)));
        writer.give(mark(Mark::Turn(folder.join("b.jpg"), 2)));
        writer.conn = Some(db::open(&db_path).unwrap());
        writer.conn.as_ref().unwrap().busy_timeout(Duration::ZERO).unwrap();
        assert_eq!(writer.save().len(), 1, "the database is held");
        let held = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            other.execute_batch("COMMIT").unwrap();
        });
        assert_eq!(writer.finish(Instant::now() + Duration::from_secs(4)), 0);
        held.join().unwrap();
        assert_eq!(db::turns(&db::open(&db_path).unwrap()).unwrap().len(), 2);
    }

    /// Quitting gives the time when it begins, and the last saves keep to it.
    #[test]
    fn the_time_quitting_gave_first_is_kept() {
        let dir = TempDir::new("writer-quit-by");
        let db_path = dir.0.join("r.db");
        let folder = dir.0.canonicalize().unwrap();
        db::add_source(&db::initialize(&db_path).unwrap(), &folder).unwrap();
        let other = rusqlite::Connection::open(&db_path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let mut writer = Writer::new(db_path);
        writer.give(mark(Mark::Turn(folder.join("a.jpg"), 1)));
        let start = Instant::now();
        writer.quit_by(start + Duration::from_millis(300));
        assert_eq!(writer.finish(start + Duration::from_secs(10)), 1);
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        other.execute_batch("COMMIT").unwrap();
    }

    /// A database held for longer is waited for until the time given, and no longer.
    #[test]
    fn a_database_held_on_is_waited_for_until_the_time_given() {
        let dir = TempDir::new("writer-held");
        let db_path = dir.0.join("r.db");
        let folder = dir.0.canonicalize().unwrap();
        db::add_source(&db::initialize(&db_path).unwrap(), &folder).unwrap();
        let other = rusqlite::Connection::open(&db_path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let mut writer = Writer::new(db_path);
        writer.give(mark(Mark::Turn(folder.join("a.jpg"), 1)));
        let start = Instant::now();
        assert_eq!(writer.finish(start + Duration::from_millis(400)), 1);
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(400) && took < Duration::from_secs(2), "{took:?}");
        other.execute_batch("COMMIT").unwrap();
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
        let mut c = db::initialize(&db_path).unwrap();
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
        let mut c = db::initialize(&db_path).unwrap();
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
        let mut c = db::initialize(&db_path).unwrap();
        db::add_source(&c, &media.canonicalize().unwrap()).unwrap();
        let src = db::sources(&c).unwrap().remove(0);
        db::sync_source(&mut c, &src).unwrap();
        let e = db::present_items(&c).unwrap().remove(0);
        let marks = || {
            let watch = db::Watch { duration: Some(9.0), position: 3.0, at: 1, ..Default::default() };
            [Mark::Watch(e.id, watch), Mark::Heat(e.id, vec![1.0]), Mark::Loop(e.id, Some((1.0, 2.0)))]
        };
        let finished = db::Watch { duration: Some(9.0), position: 9.0, at: 1, finished: true };
        let kept = |c: &crate::db::Store| {
            [db::watch(c).unwrap().len(), db::heat(c).unwrap().len(), db::loops(c).unwrap().len()]
        };
        let mut writer = Writer::new(db_path);
        let other = rosier_media::media::Version { size: 99, mtime: 1, mtime_ns: 0 };
        for (version, saved) in [(other, [0; 3]), (e.version(), [1; 3])] {
            marks().into_iter().for_each(|m| {
                writer.give(Order::Mark(1, Arc::new(Marked::of_no_library(m, Some(version)))));
            });
            assert_eq!(writer.save(), Vec::<String>::new());
            assert_eq!(kept(&c), saved);
        }
        db::set_position(&c, e.id, &finished).unwrap();
        for (version, still) in [(other, true), (e.version(), false)] {
            let mark = Marked::of_no_library(Mark::Unfinished(e.id), Some(version));
            writer.give(Order::Mark(1, Arc::new(mark)));
            assert_eq!(writer.save(), Vec::<String>::new());
            assert_eq!(db::watch(&c).unwrap()[&e.id].finished, still);
        }
    }

    /// Each kind of mark there is, on file `e`.
    fn all_marks(e: &rosier_media::media::Entry) -> Vec<Mark> {
        use crate::{saved, tags};
        let (id, path) = (e.id, e.path.clone());
        let search = |name: &str, used| saved::Search {
            name: name.into(),
            text: name.into(),
            kind: crate::filters::KindFilter::All,
            orientation: Default::default(),
            used,
        };
        let shift = |pages: &[usize]| BookShift {
            pages: pages.iter().copied().collect(),
            size: e.size,
            mtime: e.mtime,
            mtime_ns: e.mtime_ns,
            ..Default::default()
        };
        let watch = |finished| db::Watch { duration: None, position: 3.0, at: 7, finished };
        let put = |name: &str, on| tags::Change::Put { id, name: name.into(), on };
        vec![
            Mark::Rating(id, 3),
            Mark::Rating(id, 0),
            Mark::Favorite(id, true),
            Mark::Favorite(id, false),
            Mark::Hidden(id, true),
            Mark::Hidden(id, false),
            Mark::Tag(put("owl", true)),
            Mark::Tag(put("owl", false)),
            Mark::Tag(put("new", true)),
            Mark::Tag(tags::Change::New { name: "new".into(), private: false }),
            Mark::Tag(tags::Change::Rename { from: "owl".into(), to: "bear".into() }),
            Mark::Tag(tags::Change::Delete("owl".into())),
            Mark::Search(saved::Change::New(search("new", 9))),
            Mark::Search(saved::Change::Used(search("sea", 1), 9)),
            Mark::Search(saved::Change::Rename { search: search("sea", 1), to: "lake".into() }),
            Mark::Search(saved::Change::Delete(search("sea", 1))),
            Mark::Watch(id, watch(false)),
            Mark::Watch(id, watch(true)),
            Mark::Unfinished(id),
            Mark::Heat(id, vec![1.0, 3.0]),
            Mark::Loop(id, Some((1.0, 2.0))),
            Mark::Loop(id, None),
            Mark::Turn(path.clone(), 1),
            Mark::Turn(path.clone(), 0),
            Mark::Bookmarks(path.clone(), vec![(1, true), (4, false)]),
            Mark::Bookmarks(path.clone(), vec![(4, false)]),
            Mark::Shift(path.clone(), shift(&[]), shift(&[2])),
            Mark::Shift(path.clone(), shift(&[5]), shift(&[])),
            Mark::Layout(path.clone(), Some(1)),
            Mark::Layout(path.clone(), None),
            Mark::Crop(path, true),
            Mark::Watch(id, db::Watch { at: 1, position: 1.0, ..watch(true) }),
        ]
    }

    /// What a mark changes in what was read while it waits to be saved is what the database has once
    /// it is, whatever became of its file meanwhile and whatever was kept before.
    #[test]
    fn a_mark_that_waits_shows_as_it_is_saved() {
        use crate::library::{Index, Library, Snapshot};
        let dir = TempDir::new("writer-waits");
        let media = dir.0.join("media");
        std::fs::create_dir(&media).unwrap();
        let media = media.canonicalize().unwrap();
        std::fs::write(media.join("a.cbz"), "book").unwrap();
        let begin = dir.0.join("begin.db");
        let mut c = db::initialize(&begin).unwrap();
        db::add_source(&c, &media).unwrap();
        let src = db::sources(&c).unwrap().remove(0);
        db::sync_source(&mut c, &src).unwrap();
        let e = db::present_items(&c).unwrap().remove(0);
        let mut lib = Library::default();
        lib.replace(vec![src.clone()], Index::build(std::slice::from_ref(&src), vec![e.clone()]), vec![], vec![]);
        let as_marked = |mark| Arc::new(lib.as_marked(mark));
        // What was kept of it, with a watch profile that is as it should be, of another length,
        // or not of numbers a video has.
        let full = |c: &crate::db::Store, heat: &[f32]| {
            let before = [1, 4, 6, 8, 12, 13, 17, 20, 22, 26, 28];
            let mut marks = all_marks(&e);
            marks.push(Mark::Tag(crate::tags::Change::Put { id: e.id, name: "owl".into(), on: true }));
            let sea = all_marks(&e).into_iter().find_map(|m| match m {
                Mark::Search(crate::saved::Change::Used(search, _)) => Some(search),
                _ => None,
            });
            marks.push(Mark::Search(crate::saved::Change::New(sea.unwrap())));
            marks.push(Mark::Bookmarks(e.path.clone(), vec![(4, true)]));
            let gives = |k: &usize| !before.contains(k);
            for (_, mark) in marks.iter().enumerate().filter(|(k, _)| gives(k)) {
                save_mark(c, &as_marked(mark.clone())).unwrap();
            }
            let heat: Vec<u8> = heat.iter().flat_map(|b| b.to_le_bytes()).collect();
            db::tests::sql(c)
                .execute("INSERT OR REPLACE INTO heat (item_id, bins) VALUES (?1, ?2)", (e.id, heat))
                .unwrap();
        };
        let path = |name: &str| media.join(name).into_os_string().into_encoded_bytes();
        // What another rosier or a scan made of the file since.
        type Change<'a> = &'a dyn Fn(&rusqlite::Connection);
        let since: [(&str, Change); 6] = [
            ("as it was", &|_| {}),
            ("renamed", &|c| _ = c.execute("UPDATE item SET path = ?1", [path("b.cbz")]).unwrap()),
            ("written over", &|c| _ = c.execute("UPDATE item SET size = 99", []).unwrap()),
            ("renamed and written over", &|c| {
                c.execute("UPDATE item SET size = 99, path = ?1", [path("c.cbz")]).unwrap();
            }),
            ("with no exact time", &|c| _ = c.execute("UPDATE item SET mtime_ns = 0", []).unwrap()),
            ("gone", &|c| _ = c.execute("DELETE FROM item", []).unwrap()),
        ];
        let befores: [Option<&[f32]>; 4] = [None, Some(&[2.0, 2.0]), Some(&[5.0]), Some(&[5.0, -1.0])];
        let read = |c: &crate::db::Store| {
            Snapshot::of(c, &[], db::sources(c).unwrap(), db::visible_items(c).unwrap()).unwrap()
        };
        let mut wrong = Vec::new();
        for (before, heat) in befores.iter().enumerate() {
            for (name, change) in since {
                let c = db::initialize(&dir.0.join(format!("{before}-{name}.db"))).unwrap();
                let sql = db::tests::sql(&c);
                sql.execute("ATTACH ?1 AS was", [begin.to_str().unwrap()]).unwrap();
                sql.execute_batch(
                    "INSERT INTO source SELECT * FROM was.source; INSERT INTO item SELECT * FROM was.item",
                )
                .unwrap();
                sql.execute_batch("DETACH was").unwrap();
                if let Some(heat) = heat {
                    full(&c, heat);
                }
                change(&sql);
                for mark in all_marks(&e) {
                    let what = format!("{mark:?} on the file {name}, before {before}");
                    let mark = as_marked(mark);
                    let tx = c.transaction().unwrap();
                    let mut here = read(&c);
                    here.give(&mark);
                    save_in(&c, &mark).unwrap();
                    let mut saved = read(&c);
                    drop(tx);
                    // Listed by when each was used, wherever they are shown.
                    if let Mark::Rating(id, stars @ 1..) = mark.mark()
                        && name != "gone"
                    {
                        assert_eq!(saved.ratings.get(id), Some(stars), "{what}");
                    }
                    here.searches.sort_by_key(|s| s.used);
                    saved.searches.sort_by_key(|s| s.used);
                    let differ = [
                        ("favorites", here.favorites != saved.favorites),
                        ("hidden", here.hidden != saved.hidden),
                        ("watch", here.watch != saved.watch),
                        ("heat", here.heat != saved.heat),
                        ("loops", here.loops != saved.loops),
                        ("ratings", here.ratings != saved.ratings),
                        ("tags", here.tags != saved.tags),
                        ("searches", here.searches != saved.searches),
                        ("layouts", here.layouts != saved.layouts),
                        ("crops", here.crops != saved.crops),
                        ("shifts", here.shifts != saved.shifts),
                        ("bookmarks", here.bookmarks != saved.bookmarks),
                        ("turns", here.turns != saved.turns),
                    ];
                    wrong.extend(differ.iter().filter(|(_, differs)| *differs).map(|(of, _)| format!("{of}: {what}")));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
