//! The pages the user set alone, paired or skipped in a book.

use std::collections::BTreeSet;

use rosier_media::media::Entry;

/// Pages of a book the user set alone in a spread.
///
/// The pairs after each one move by a page, for a book whose pairs came out of
/// step, as after a missing or doubled page. They hold only for the file of
/// this size and modification time, because another file under that name has
/// other pages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookShift {
    pub size: u64,
    pub mtime: u64,
    pub mtime_ns: u32,
    pub pages: BTreeSet<usize>,
    /// Pages the book has alone that the user paired.
    pub paired: BTreeSet<usize>,
    /// Pages left out when turning pages.
    pub skipped: BTreeSet<usize>,
}

impl BookShift {
    /// Whether no page is set apart.
    pub fn is_empty(&self) -> bool {
        [&self.pages, &self.paired, &self.skipped].iter().all(|pages| pages.is_empty())
    }

    /// One for the same file as `other`, with nothing set.
    pub fn with_nothing_of(other: &Self) -> Self {
        Self { size: other.size, mtime: other.mtime, mtime_ns: other.mtime_ns, ..Self::default() }
    }

    /// This one with what changed from `was` to `now`. The rest of what was set here stays, unless
    /// it was for a file that has been written over.
    pub fn changed(self, was: &Self, now: &Self) -> Self {
        let of = |s: &Self| (s.size, s.mtime, s.mtime_ns);
        if of(&self) != of(now) {
            return now.clone();
        }
        let change = |mut kept: BTreeSet<usize>, was: &BTreeSet<usize>, now: &BTreeSet<usize>| {
            kept.retain(|p| now.contains(p) || !was.contains(p));
            kept.extend(now.difference(was));
            kept
        };
        Self {
            pages: change(self.pages, &was.pages, &now.pages),
            paired: change(self.paired, &was.paired, &now.paired),
            skipped: change(self.skipped, &was.skipped, &now.skipped),
            ..self
        }
    }

    /// Starts one for the current file of the book `e`, with nothing set.
    pub fn of(e: &Entry) -> Self {
        Self { size: e.size, mtime: e.mtime, mtime_ns: e.mtime_ns, ..Self::default() }
    }

    /// Whether it was set for the current file of `e`.
    pub fn is_for(&self, e: &Entry) -> bool {
        (self.size, self.mtime, self.mtime_ns) == (e.size, e.mtime, e.mtime_ns)
    }

    /// Skips page `page` of a book of `n` pages, or brings it back. Returns false when no page
    /// would be left.
    pub fn toggle_skip(&mut self, page: usize, n: usize) -> bool {
        if !self.skipped.remove(&page) {
            self.skipped.insert(page);
        }
        self.skipped.iter().filter(|&&k| k < n).count() < n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::tests::entry;
    use rosier_media::media::Kind;

    #[test]
    fn the_last_page_left_is_not_skipped() {
        let mut shift = BookShift::default();
        assert!(shift.toggle_skip(0, 2));
        assert!(!shift.clone().toggle_skip(1, 2), "no page would be left");
        assert!(shift.toggle_skip(0, 2) && shift.skipped.is_empty(), "had back");
    }

    /// A page skipped in an earlier, longer file of this name does not count.
    #[test]
    fn a_page_the_book_does_not_have_does_not_count() {
        let mut shift = BookShift { skipped: BTreeSet::from([7]), ..Default::default() };
        assert!(shift.toggle_skip(0, 2));
        assert!(!shift.toggle_skip(1, 2));
    }

    #[test]
    fn it_is_for_the_file_it_was_set_for() {
        let e = entry(1, "/a.cbz", Kind::Book, 10, 5);
        let shift = BookShift::of(&e);
        assert!(shift.is_for(&e));
        for other in [entry(1, "/a.cbz", Kind::Book, 11, 5), entry(1, "/a.cbz", Kind::Book, 10, 6)] {
            assert!(!shift.is_for(&other));
        }
    }
}
