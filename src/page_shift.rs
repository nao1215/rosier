//! Pages of a book the user set alone, paired or left out.

use std::collections::BTreeSet;

use crate::media::Entry;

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
    /// One that sets nothing yet, for the book `e` as its file is now.
    pub fn of(e: &Entry) -> Self {
        Self { size: e.size, mtime: e.mtime, mtime_ns: e.mtime_ns, ..Self::default() }
    }

    /// Whether it was set for the file of `e` as that is now.
    pub fn is_for(&self, e: &Entry) -> bool {
        (self.size, self.mtime, self.mtime_ns) == (e.size, e.mtime, e.mtime_ns)
    }

    /// Leaves out the book's own page `page` of its `n`, or has it back. False when no page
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
    use crate::media::Kind;

    #[test]
    fn the_last_page_left_is_not_skipped() {
        let mut shift = BookShift::default();
        assert!(shift.toggle_skip(0, 2));
        assert!(!shift.clone().toggle_skip(1, 2), "no page would be left");
        assert!(shift.toggle_skip(0, 2) && shift.skipped.is_empty(), "had back");
    }

    /// One left out of a longer file that had this name before is not among the pages left.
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
