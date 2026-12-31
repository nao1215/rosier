//! What the user set for a book, a folder or a picture, and the lists of tags, searches and
//! folders opened last.

use std::collections::BTreeSet;
use std::path::Path;

use super::{BookShift, Mark};
use crate::recent::Recent;
use rosier_media::book::Layout;
use rosier_media::by_path::ByPath;
use rosier_media::media::{Entry, Kind};

/// What is kept for folders and books by their paths, and the searches kept.
#[derive(Default)]
pub struct Kept {
    /// Book view per folder or book, as the user left it. A folder with no
    /// entry is shown one item at a time, and a book with none as a spread,
    /// read right to left unless it says otherwise.
    pub(super) layouts: ByPath<rosier_media::book::Layout>,
    /// Whether a book's margins are cropped, where the user said so for that
    /// book.
    pub(super) crops: ByPath<bool>,
    /// Bookmarked pages, by book.
    pub(super) bookmarks: ByPath<std::collections::BTreeSet<usize>>,
    /// Pages set alone in a spread, by book.
    pub(super) shifts: ByPath<BookShift>,
    /// The folders and books opened last.
    pub(super) recent: Recent,
    /// The searches kept under a name.
    pub(super) searches: crate::saved::Searches,
    /// Pictures only looked at that were turned here, with the turn they were given. A read
    /// may give them another meanwhile. Their turns go into the library with
    /// their folders, as they are shown then, upright too; the others' stay as the library has
    /// them.
    pub(super) turned: std::collections::HashMap<std::path::PathBuf, (u8, Entry)>,
}

impl Kept {
    /// The searches kept under a name.
    pub fn searches(&self) -> &[crate::saved::Search] {
        self.searches.all()
    }

    /// Lets the next read of the database replace what is here.
    pub(super) fn read_began(&mut self) {
        self.bookmarks.read_began();
        self.layouts.read_began();
        self.crops.read_began();
        self.shifts.read_began();
        rosier_media::turn::read_began();
    }

    /// When a kept search used at `now` is said to be (see `Searches::used_at`).
    pub fn search_used_at(&self, now: i64) -> i64 {
        self.searches.used_at(now)
    }

    /// The folders and books opened last, newest first.
    pub fn recent(&self) -> impl Iterator<Item = &Path> {
        self.recent.paths()
    }

    /// Forgets what was opened in `dir`, which went from the library.
    pub(super) fn forget_opened_under(&mut self, dir: &Path, at: i64) {
        self.recent.forget_under(dir, at);
    }

    /// How the folder or book at `path` is laid out, if the user said so.
    pub fn layout_of(&self, path: &Path) -> Option<Layout> {
        self.layouts.get(path).copied()
    }

    /// Whether the book at `path` has bookmarked pages.
    pub fn has_bookmarks(&self, path: &Path) -> bool {
        self.bookmarks.contains_key(path)
    }

    pub(super) fn change_searches(&mut self, change: crate::saved::Change) -> Mark {
        self.searches.change(&change);
        Mark::Search(change)
    }

    /// Takes note that the folder or book at `path` was opened at `at`. None when
    /// that is the newest already.
    pub(super) fn opened(&mut self, path: &Path, at: i64) -> Option<Mark> {
        let at = self.recent.open(path, at)?;
        Some(Mark::Recent(path.to_path_buf(), Some(at)))
    }

    /// Takes `path` off the folders and books opened last, at the time `at`.
    pub(super) fn forget_opened(&mut self, path: &Path, at: i64) -> Mark {
        self.recent.forget(path, at);
        Mark::Recent(path.to_path_buf(), None)
    }

    /// Keeps how the book `e`, or the folder of that file, is laid out (None: one item at a
    /// time).
    pub(super) fn set_layout(&mut self, e: &Entry, layout: Option<Layout>) -> Option<Mark> {
        let key = if e.kind == Kind::Book { &e.path } else { e.path.parent()? };
        self.layouts.set(key, layout);
        Some(Mark::Layout(key.to_path_buf(), layout.map(Layout::to_bits)))
    }

    /// Whether the margins of the book at `path` are cropped, if the user said so for it.
    pub(super) fn crop_of(&self, path: &Path) -> Option<bool> {
        self.crops.get(path).copied()
    }

    pub(super) fn set_crop(&mut self, path: &Path, crop: bool) -> Mark {
        self.crops.set(path, Some(crop));
        Mark::Crop(path.to_path_buf(), crop)
    }

    /// The bookmarked pages of the book at `path`, in its own page numbers.
    pub(super) fn bookmarks_of(&self, path: &Path) -> Option<&BTreeSet<usize>> {
        self.bookmarks.get(path)
    }

    /// Bookmarks pages of the book at `path` (true), or takes their bookmarks off.
    pub(super) fn bookmark(&mut self, path: &Path, changes: Vec<(usize, bool)>) -> Mark {
        let before = self.bookmarks.get(path);
        if before.is_some() || changes.iter().any(|&(_, on)| on) {
            let mut pages = before.cloned().unwrap_or_default();
            for &(page, on) in &changes {
                if on {
                    pages.insert(page);
                } else {
                    pages.remove(&page);
                }
            }
            self.bookmarks.set(path, (!pages.is_empty()).then_some(pages));
        }
        Mark::Bookmarks(path.to_path_buf(), changes)
    }

    /// The pages set alone or skipped in the book `e`, if set for this very file.
    pub(super) fn shift_of(&self, e: &Entry) -> Option<&BookShift> {
        self.shifts.get(&e.path).filter(|s| s.is_for(e))
    }

    /// Sets the pages of the book `e` that stand alone or are skipped.
    pub(super) fn set_shift(&mut self, e: &Entry, shift: BookShift) -> Mark {
        let was = self.shift_of(e).cloned().unwrap_or_else(|| BookShift::of(e));
        self.shifts.set(&e.path, (!shift.is_empty()).then(|| shift.clone()));
        Mark::Shift(e.path.clone(), was, shift)
    }
}
