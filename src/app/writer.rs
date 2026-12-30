//! Saves what the user marks and sets to the library's database, one after
//! another in the order it was given.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::Mark;
use crate::db;

/// A mark and the file it is of, for one kept by the file's number.
pub(super) type Given = super::Given;

/// How the boards given to be saved fare.
#[derive(Debug, Default)]
pub(crate) struct Saving {
    waiting: AtomicUsize,
    /// The last one could not be saved, and waits no more.
    failed: AtomicBool,
}

impl Saving {
    pub(super) fn gave(&self) {
        self.waiting.fetch_add(1, Ordering::AcqRel);
    }

    /// One is saved or given up, `all` that lies on the board or only how that is looked at.
    /// The latter does not make up for what was given up before.
    fn done(&self, saved: bool, all: bool) {
        if all || !saved {
            self.failed.store(!saved, Ordering::Release);
        }
        self.waiting.fetch_sub(1, Ordering::AcqRel);
    }

    /// Whether the last one was given up. What is given next has to have all of it.
    pub(super) fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    /// Whether some are still to be saved.
    pub(super) fn owes(&self) -> bool {
        self.waiting.load(Ordering::Acquire) > 0 || self.failed.load(Ordering::Acquire)
    }
}

/// Saves marks in the order given. One that finds the database out of reach
/// waits, with all after it, to be tried again.
pub(super) struct Writer {
    db_path: PathBuf,
    conn: Option<rusqlite::Connection>,
    waiting: VecDeque<Given>,
}

impl Writer {
    pub(super) fn new(db_path: PathBuf) -> Self {
        Self { db_path, conn: None, waiting: VecDeque::new() }
    }

    pub(super) fn give(&mut self, given: Given) {
        // A board is given whole, so that the last of several that wait is all of
        // them. A drive that is away for hours does not have one for every change.
        let place = |m: &Mark| match m {
            Mark::Board(id, ..) => Some((*id, true)),
            Mark::BoardView(id, ..) => Some((*id, false)),
            _ => None,
        };
        if let Some(this) = place(&given.0)
            && let Some(at) = self.waiting.iter().rposition(|(m, _)| place(m) == Some(this))
            && let Some((mark, _)) = self.waiting.remove(at)
        {
            mark.saving().inspect(|(s, all)| s.done(true, *all));
        }
        self.waiting.push_back(given);
    }

    /// Whether some are still to be tried again.
    pub(super) fn owes(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Saves all given, and returns what went wrong. It stops at the first that
    /// may yet be saved.
    pub(super) fn save(&mut self) -> Vec<String> {
        let mut wrong = Vec::new();
        while let Some((mark, file)) = self.waiting.pop_front() {
            let done = self.save_one(&mark, file.as_ref());
            let again = done.as_ref().is_err_and(passes);
            if let Some((saving, all)) = mark.saving().filter(|_| !again) {
                saving.done(done.is_ok(), all);
            }
            let Err(e) = done else { continue };
            wrong.push(format!("{e:#}"));
            // Opened again for the next one: the database may have been busy, or
            // moved.
            self.conn = None;
            if again {
                self.waiting.push_front((mark, file));
                // Those who wait for the saves are not held up by it.
                self.waiting.retain(|(mark, _)| {
                    let Mark::Saved(tell) = mark else { return true };
                    let _ = tell.try_send(());
                    false
                });
                break;
            }
        }
        wrong
    }

    fn save_one(&mut self, mark: &Mark, file: Option<&(PathBuf, rosier_media::media::Version)>) -> anyhow::Result<()> {
        if self.conn.is_none() {
            self.conn = Some(db::open(&self.db_path)?);
        }
        let c = self.conn.as_ref().expect("opened above");
        // Another rosier may have taken the file out of the library, and its number
        // may be another's now.
        // These are of what is in the file.
        let content = matches!(mark.about(), super::About::Content(_));
        // A scan that finds the file written over does so before the look at it here or
        // after the save. A search looks for a free name first.
        let held = (content || matches!(mark, Mark::Search(..)))
            .then(|| rusqlite::Transaction::new_unchecked(c, rusqlite::TransactionBehavior::Immediate))
            .transpose()?;
        if let (Some(id), Some((path, version))) = (mark.id(), file)
            && db::is_another(c, id, path, *version, content)?
        {
            return Ok(());
        }
        let saved = match mark {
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
            Mark::ForgetPrivate(dirs, tags) => {
                dirs.iter().try_for_each(|d| db::forget_private_source(c, d))?;
                tags.iter().try_for_each(|name| db::forget_private_tag(c, name))
            }
            Mark::ForgetPrompts => db::forget_prompts(c),
            Mark::Board(id, board, _) => db::boards::save(c, *id, board),
            Mark::BoardView(id, view, _) => db::boards::save_view(c, *id, *view),
            Mark::BoardName(id, name) => db::boards::rename(c, *id, name),
            Mark::BoardGone(id) => db::boards::delete(c, *id),
            Mark::BoardBack(id, name, board, _) => {
                db::boards::bring_back(c, *id, name, super::now_secs() * 1000, board)
            }
            Mark::Saved(tell) => {
                let _ = tell.try_send(());
                Ok(())
            }
            Mark::Again => Ok(()),
        };
        saved?;
        if let Some(tx) = held {
            tx.commit()?;
        }
        Ok(())
    }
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

    /// A view that is saved does not hide that what lies on the board was not.
    #[test]
    fn a_saved_view_hides_no_lost_board() {
        let saving = Saving::default();
        for (saved, all, owes) in [(false, true, true), (true, false, true), (true, true, false), (true, false, false)]
        {
            saving.gave();
            saving.done(saved, all);
            assert_eq!(saving.owes(), owes, "{saved} {all}");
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
        let book = PathBuf::from("/b.cbz");
        writer.give((Mark::Shift(book.clone(), skipped(&[]), skipped(&[1])), None));
        assert_eq!(writer.save().len(), 1);
        writer.give((Mark::Shift(book.clone(), skipped(&[1]), skipped(&[1, 2])), None));
        let (tell, told) = async_channel::bounded(1);
        writer.give((Mark::Saved(tell), None));
        assert_eq!(writer.save().len(), 1);
        assert!(writer.owes() && told.try_recv().is_ok(), "nobody waits for a database that is gone");

        std::fs::remove_dir(&db_path).unwrap();
        // No file has this number.
        writer.give((Mark::Rating(99, 5), None));
        writer.give((Mark::Turn("/a.jpg".into(), 1), None));
        assert_eq!(writer.save().len(), 1, "the stars alone");
        assert!(!writer.owes());
        let c = db::open(&db_path).unwrap();
        assert_eq!(db::shifts(&c).unwrap()[&book].skipped.iter().copied().collect::<Vec<_>>(), [1, 2]);
        assert_eq!(db::turns(&c).unwrap().len(), 1);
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
        let kept = |c: &rusqlite::Connection| {
            [db::watch(c).unwrap().len(), db::heat(c).unwrap().len(), db::loops(c).unwrap().len()]
        };
        let mut writer = Writer::new(db_path);
        let other = rosier_media::media::Version { size: 99, mtime: 1, mtime_ns: 0 };
        for (version, saved) in [(other, [0; 3]), (e.version(), [1; 3])] {
            marks().into_iter().for_each(|m| writer.give((m, Some((e.path.clone(), version)))));
            assert_eq!(writer.save(), Vec::<String>::new());
            assert_eq!(kept(&c), saved);
        }
    }
}
