//! What is done to the file at one place in the list. `Library` finds the file, the part that keeps
//! such things makes the change, and what to save is settled at once.

use std::collections::BTreeSet;
use std::path::Path;

use super::index::kept;
use super::{BookShift, Library, Mark, Marked, Place, SortBy};
use crate::db::Watch;
use crate::entries::EntryIx;
use rosier_media::book::Layout;
use rosier_media::media::Version;

/// The marks of a file.
impl Library {
    /// Hides entry `i` from the library, or shows it again. It stays where
    /// it is (see `Marks::lingering`).
    #[must_use]
    pub fn toggle_hidden(&mut self, i: EntryIx) -> Option<Marked> {
        let id = self.files.entries.id(i)?;
        let on = self.marks.toggle_hidden(id);
        self.files.count(i, !on);
        Some(self.marked(Mark::Hidden(id, on)))
    }

    /// The files hidden just now leave the lists.
    pub fn settle_hidden(&mut self) {
        self.marks.settle_hidden();
    }

    /// The file at `i`, hidden just now, leaves the lists at once.
    pub fn leaves_now(&mut self, i: EntryIx) {
        self.files.entries.id(i).into_iter().for_each(|id| self.marks.leaves_now(id));
    }

    pub fn is_favorite(&self, i: EntryIx) -> bool {
        self.files.entries.id(i).is_some_and(|id| self.marks.is_favorite(id))
    }

    /// Makes entry `i` a favorite, or takes it out. None when it is so already.
    #[must_use]
    pub fn set_favorite(&mut self, i: EntryIx, on: bool) -> Option<Marked> {
        let mark = self.marks.set_favorite(self.files.entries.id(i)?, on)?;
        Some(self.marked(mark))
    }

    /// Entry `i`'s stars, 0 when it has none.
    pub fn rating(&self, i: EntryIx) -> u8 {
        self.files.entries.id(i).map_or(0, |id| self.marks.rating(id))
    }

    /// Gives entry `i` `stars` (0 to 5, where 0 takes the rating away).
    #[must_use]
    pub fn set_rating(&mut self, i: EntryIx, stars: u8) -> Option<Marked> {
        let mark = self.marks.set_rating(self.files.entries.id(i)?, stars);
        Some(self.marked(mark))
    }

    /// The A-B loop kept for the video at entry `i`.
    pub fn loop_of(&self, i: EntryIx) -> Option<(f64, f64)> {
        self.marks.loop_of(self.files.entries.id(i)?)
    }

    /// Keeps the A-B loop of the video at entry `i`, or forgets it (None). None when that changed
    /// nothing.
    #[must_use]
    pub fn set_loop(&mut self, i: EntryIx, ab: Option<(f64, f64)>) -> Option<Marked> {
        let mark = self.marks.set_loop(self.files.entries.id(i)?, ab)?;
        Some(self.marked(mark))
    }

    /// Makes `change` to the tags. None when it was none.
    #[must_use]
    pub fn change_tags(&mut self, change: crate::tags::Change) -> Option<Marked> {
        let mark = self.marks.change_tags(change)?;
        Some(self.marked(mark))
    }
}

/// What is set for books and folders, and the searches.
impl Library {
    pub fn change_searches(&mut self, change: crate::saved::Change) -> Marked {
        let mark = self.kept.change_searches(change);
        self.marked(mark)
    }

    /// Takes note that the file at `i` was opened at `at`, for its folder or the book. None when
    /// that is the newest already.
    #[must_use]
    pub fn opened(&mut self, i: EntryIx, at: i64) -> Option<Marked> {
        let mark = self.kept.opened(self.files.opened_as(i)?, at)?;
        Some(self.marked(mark))
    }

    /// Takes `path` off the folders and books opened last, at the time `at`.
    pub fn forget_opened(&mut self, path: &Path, at: i64) -> Marked {
        let mark = self.kept.forget_opened(path, at);
        self.marked(mark)
    }

    /// Forgets what was opened in `dir`, which went from the library at `at`.
    pub fn forget_opened_under(&mut self, dir: &Path, at: i64) {
        self.kept.forget_opened_under(dir, at);
    }

    /// Keeps how the book at `i`, or the folder of the file there, is laid out (None: one item at a
    /// time).
    #[must_use]
    pub fn set_layout(&mut self, i: EntryIx, layout: Option<Layout>) -> Option<Marked> {
        let e = self.files.entries.get(i)?;
        // Not of a folder only looked at, though one of the library's is around it.
        let visited = !kept(e.id);
        let mark = self.kept.set_layout(e, layout)?;
        let marked = self.marked(mark);
        Some(if visited { marked.only_here() } else { marked })
    }

    /// Whether the margins of the book at `i` are cropped, if the user said so for it.
    pub fn crop_of(&self, i: EntryIx) -> Option<bool> {
        self.kept.crop_of(self.files.path(i)?)
    }

    #[must_use]
    pub fn set_crop(&mut self, i: EntryIx, crop: bool) -> Option<Marked> {
        let mark = self.kept.set_crop(self.files.path(i)?, crop);
        Some(self.marked(mark))
    }

    /// The bookmarked pages of the book at `i`, in its own page numbers.
    pub fn bookmarks_of(&self, i: EntryIx) -> Option<&BTreeSet<usize>> {
        self.kept.bookmarks_of(self.files.path(i)?)
    }

    /// Bookmarks pages of the book at `i` (true), or takes their bookmarks off.
    #[must_use]
    pub fn bookmark(&mut self, i: EntryIx, changes: Vec<(usize, bool)>) -> Option<Marked> {
        let mark = self.kept.bookmark(self.files.path(i)?, changes);
        Some(self.marked(mark))
    }

    /// The pages set alone or skipped in the book at `i`, if set for this very file.
    pub fn shift_of(&self, i: EntryIx) -> Option<&BookShift> {
        self.kept.shift_of(self.files.entries.get(i)?)
    }

    /// Sets the pages of the book at `i` that stand alone or are skipped.
    #[must_use]
    pub fn set_shift(&mut self, i: EntryIx, shift: BookShift) -> Option<Marked> {
        let mark = self.kept.set_shift(self.files.entries.get(i)?, shift);
        Some(self.marked(mark))
    }

    /// Turns the picture at `i` by `by`, a number of quarters or `turn::MIRROR`.
    #[must_use]
    pub fn turn(&mut self, i: EntryIx, by: u8) -> Option<Marked> {
        let path = self.files.path(i)?.to_path_buf();
        let now = rosier_media::turn::turn(&path, by);
        if let Some(e) = self.files.entries.get(i).filter(|e| !kept(e.id)) {
            self.kept.turned.insert(path.clone(), (now, e.clone()));
        }
        Some(self.marked(Mark::Turn(path, now)))
    }
}

/// How far a video or book was seen. A place is noted often and saved later (see `saver::places`).
impl Library {
    /// How far the video or book at entry `i` was seen.
    pub fn watch_of(&self, i: EntryIx) -> Watch {
        self.files.entries.id(i).map_or_default(|id| self.watched.of(id))
    }

    /// The video's length in seconds, or the book's page count, once known.
    pub fn duration(&self, i: EntryIx) -> Option<f64> {
        self.watch_of(i).duration
    }

    /// Notes a video's length or a book's page count read in the background.
    pub fn set_duration(&mut self, id: i64, dur: f64) {
        self.watched.set_duration(id, dur);
    }

    /// Where to start the video at entry `i` (see `Watch::resume_at`).
    pub fn resume_at(&self, i: EntryIx) -> Option<f64> {
        self.watch_of(i).resume_at()
    }

    /// The page to open the book at entry `i` at (see `Watch::resume_page_at`).
    pub fn resume_book_at(&self, i: EntryIx) -> Option<f64> {
        self.watch_of(i).resume_page_at()
    }

    /// How far into entry `i` the user got, 0 to 1, for the tile's bar.
    pub fn progress(&self, i: EntryIx) -> Option<f32> {
        self.watch_of(i).progress()
    }

    /// Whether entry `i` was watched or read to its end.
    pub fn is_finished(&self, i: EntryIx) -> bool {
        self.watch_of(i).finished
    }

    /// Notes where the video at entry `i` is (see `Watched::record`). Returns what to save, when
    /// that changed.
    pub fn record(&mut self, i: EntryIx, pos: f64, dur: f64, finished: bool, now: i64) -> Option<Place> {
        let id = self.files.entries.id(i)?;
        let w = self.watched.record(id, pos, dur, finished, now)?;
        Some(self.place(id, w))
    }

    /// The same for a book (see `Watched::record_in_book`).
    pub fn record_in_book(
        &mut self,
        i: EntryIx,
        at: f64,
        pages: usize,
        last: bool,
        finished: bool,
        now: i64,
    ) -> Option<Place> {
        let id = self.files.entries.id(i)?;
        let w = self.watched.record_in_book(id, at, pages, last, finished, now)?;
        Some(self.place(id, w))
    }

    /// Takes entry `i` off Continue watching (see `Watched::forget_place`). Returns what
    /// to save, or None when it had no place to forget.
    pub fn forget_place(&mut self, i: EntryIx, now: i64) -> Option<Place> {
        let id = self.files.entries.id(i)?;
        let w = self.watched.forget_place(id, now)?;
        Some(self.place(id, w))
    }

    /// Takes the mark of a finished video or book off entry `i`. Gives its place too, or None when
    /// it had no such mark.
    #[must_use]
    pub fn unfinish(&mut self, i: EntryIx) -> Option<(Marked, Place)> {
        let id = self.files.entries.id(i)?;
        let w = self.watched.unfinish(id)?;
        Some((self.marked(Mark::Unfinished(id)), self.place(id, w)))
    }

    /// Adds `secs` of playback at `pos` of `dur` seconds to entry `i`'s
    /// watch profile. Returns the item id, and the version of the file it is about.
    pub fn add_watched(&mut self, i: EntryIx, pos: f64, dur: f64, secs: f64) -> Option<(i64, Version)> {
        let e = self.files.entries.get(i)?;
        self.watched.add(e.id, pos, dur, secs).then(|| (e.id, e.version()))
    }

    /// Entry `i`'s watch profile (see `Watched::heat_profile`).
    pub fn heat_profile(&self, i: EntryIx) -> Option<Vec<f32>> {
        self.watched.heat_profile(self.files.entries.id(i)?)
    }

    /// The watched parts of the video `id`, noted when the file was `of` that version, to be saved.
    #[must_use]
    pub fn heat_to_save(&self, id: i64, of: Version) -> Option<Marked> {
        Some(self.marked(Mark::Heat(id, self.watched.heat_of(id)?.to_vec())).of_version(of))
    }
}

/// What was read of a file.
impl Library {
    /// Entry `i`'s width over height in the justified grid (see `Learned::shape`).
    pub fn shape(&self, i: EntryIx) -> f32 {
        self.files.entries.get(i).map_or(1.0, |e| self.learned.shape(e))
    }

    /// Takes the shape of entry `i` from its whole-picture thumbnail when no
    /// header said it. Returns whether that changed its shape.
    pub fn learn_shape(&mut self, i: EntryIx, wh: (u32, u32)) -> bool {
        self.files.entries.get(i).is_some_and(|e| self.learned.learn_shape(e, wh))
    }

    /// The time entry `i` is sorted by (see `Learned::dated`).
    pub fn dated(&self, i: EntryIx, sort: SortBy) -> Option<i64> {
        self.learned.dated(self.files.entries.get(i)?, sort)
    }

    /// Whether the prompt or the shape of file `i` changed since the lists were last made. It may
    /// belong to others now.
    pub fn learned_of(&self, i: EntryIx) -> bool {
        self.files.entries.id(i).is_some_and(|id| self.learned.changed(id))
    }
}
