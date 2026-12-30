//! What the user set for a book, a folder or a picture, and the lists of tags, searches and
//! folders opened last.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::index::kept;
use super::{BookShift, Library, Mark, Marked};
use crate::entries::EntryIx;
use crate::tags::Tags;
use rosier_media::book::Layout;
use rosier_media::media::Kind;

impl Library {
    pub fn tags(&self) -> &Tags {
        &self.tags
    }

    /// Makes `change` to the tags. None when it was none.
    #[must_use]
    pub fn change_tags(&mut self, change: crate::tags::Change) -> Option<Marked> {
        self.tags.change(&change).then(|| self.marked(Mark::Tag(change)))
    }

    /// The searches kept under a name.
    pub fn searches(&self) -> &[crate::saved::Search] {
        self.searches.all()
    }

    pub fn change_searches(&mut self, change: crate::saved::Change) -> Marked {
        self.searches.change(change.clone());
        self.marked(Mark::Search(change))
    }

    /// The folders and books opened last, newest first.
    pub fn recent(&self) -> impl Iterator<Item = &Path> {
        self.recent.paths()
    }

    /// Takes note that the file at `i` was opened at `at`, for its folder or the book. None when
    /// that is the newest already.
    #[must_use]
    pub fn opened(&mut self, i: EntryIx, at: i64) -> Option<Marked> {
        let path = self.opened_as(i)?.to_path_buf();
        let at = self.recent.open(&path, at)?;
        Some(self.marked(Mark::Recent(path, Some(at))))
    }

    /// Takes `path` off the folders and books opened last, at the time `at`.
    pub fn forget_opened(&mut self, path: &Path, at: i64) -> Marked {
        self.recent.forget(path, at);
        self.marked(Mark::Recent(path.to_path_buf(), None))
    }

    /// Forgets what was opened in `dir`, which went from the library.
    pub fn forget_opened_under(&mut self, dir: &Path, at: i64) {
        self.recent.forget_under(dir, at);
    }

    /// How the folder or book at `path` is laid out, if the user said so.
    pub fn layout_of(&self, path: &Path) -> Option<Layout> {
        self.layouts.get(path).copied()
    }

    /// Keeps how the book at `i`, or the folder of the file there, is laid out (None: one item at a
    /// time).
    #[must_use]
    pub fn set_layout(&mut self, i: EntryIx, layout: Option<Layout>) -> Option<Marked> {
        let e = self.entries.get(i)?;
        let key = if e.kind == Kind::Book { e.path.clone() } else { e.path.parent().map(PathBuf::from)? };
        // Not of a folder only looked at, though one of the library's is around it.
        let visited = !kept(e.id);
        self.layouts.set(&key, layout);
        let marked = self.marked(Mark::Layout(key, layout.map(Layout::to_bits)));
        Some(if visited { marked.only_here() } else { marked })
    }

    /// Whether the margins of the book at `i` are cropped, if the user said so for it.
    pub fn crop_of(&self, i: EntryIx) -> Option<bool> {
        self.crops.get(self.path(i)?).copied()
    }

    #[must_use]
    pub fn set_crop(&mut self, i: EntryIx, crop: bool) -> Option<Marked> {
        let path = self.path(i)?.to_path_buf();
        self.crops.set(&path, Some(crop));
        Some(self.marked(Mark::Crop(path, crop)))
    }

    /// The bookmarked pages of the book at `i`, in its own page numbers.
    pub fn bookmarks_of(&self, i: EntryIx) -> Option<&BTreeSet<usize>> {
        self.bookmarks.get(self.path(i)?)
    }

    /// Whether the book at `path` has bookmarked pages.
    pub fn has_bookmarks(&self, path: &Path) -> bool {
        self.bookmarks.contains_key(path)
    }

    /// Bookmarks pages of the book at `i` (true), or takes their bookmarks off.
    #[must_use]
    pub fn bookmark(&mut self, i: EntryIx, changes: Vec<(usize, bool)>) -> Option<Marked> {
        let path = self.path(i)?.to_path_buf();
        let before = self.bookmarks.get(&path);
        if before.is_some() || changes.iter().any(|&(_, on)| on) {
            let mut pages = before.cloned().unwrap_or_default();
            for &(page, on) in &changes {
                if on {
                    pages.insert(page);
                } else {
                    pages.remove(&page);
                }
            }
            self.bookmarks.set(&path, (!pages.is_empty()).then_some(pages));
        }
        Some(self.marked(Mark::Bookmarks(path, changes)))
    }

    /// The pages set alone or skipped in the book at `i`, if set for this very file.
    pub fn shift_of(&self, i: EntryIx) -> Option<&BookShift> {
        let e = self.entries.get(i)?;
        self.shifts.get(&e.path).filter(|s| s.is_for(e))
    }

    /// Sets the pages of the book at `i` that stand alone or are skipped.
    #[must_use]
    pub fn set_shift(&mut self, i: EntryIx, shift: BookShift) -> Option<Marked> {
        let e = self.entries.get(i)?;
        let path = e.path.clone();
        let was = self.shift_of(i).cloned().unwrap_or_else(|| BookShift::of(e));
        self.shifts.set(&path, Some(shift.clone()));
        Some(self.marked(Mark::Shift(path, was, shift)))
    }

    /// Turns the picture at `i` by `by`, a number of quarters or `turn::MIRROR`.
    #[must_use]
    pub fn turn(&mut self, i: EntryIx, by: u8) -> Option<Marked> {
        let path = self.path(i)?.to_path_buf();
        let now = rosier_media::turn::turn(&path, by);
        Some(self.marked(Mark::Turn(path, now)))
    }
}
