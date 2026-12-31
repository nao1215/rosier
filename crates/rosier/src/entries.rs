//! The library's files in one list, and the number each has in it.
//!
//! A number is valid only for the list it came from. When files come or go the others move, and
//! `Library::moved` finds a file's number in the next list. Only the list hands out numbers. In
//! tests each one remembers its list, and using it on another fails the test.

use std::path::Path;
use std::sync::Arc;

use rosier_media::media::{self, Entry};

/// The place of a file in `Entries`.
#[derive(Clone, Copy, Debug)]
pub struct EntryIx {
    at: u32,
    #[cfg(test)]
    list: u32,
}

impl EntryIx {
    /// The place as a plain number, for a table with a row for each file.
    pub fn row(self) -> usize {
        self.at as usize
    }

    /// Checks that `other` is of the same list, in the tests.
    fn meet(self, other: Self) {
        #[cfg(test)]
        assert!(
            self.list == other.list || self.list == 0 || other.list == 0,
            "numbers {} and {} of two lists meet",
            self.at,
            other.at
        );
        let _ = other;
    }
}

/// Number `at` of any list, for the tests.
#[cfg(test)]
pub fn nr(at: usize) -> EntryIx {
    EntryIx { at: at as u32, list: 0 }
}

/// The numbers `at`, as `nr` gives them.
#[cfg(test)]
pub fn nrs(at: std::ops::Range<usize>) -> impl DoubleEndedIterator<Item = EntryIx> {
    at.map(nr)
}

#[cfg(test)]
impl std::ops::Add<usize> for EntryIx {
    type Output = Self;

    fn add(self, on: usize) -> Self {
        Self { at: self.at + on as u32, ..self }
    }
}

/// Compares the place alone, for the tests.
#[cfg(test)]
impl PartialEq<usize> for EntryIx {
    fn eq(&self, at: &usize) -> bool {
        self.row() == *at
    }
}

/// The ids of the tiles are made from it.
impl std::fmt::Display for EntryIx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.at.fmt(f)
    }
}

impl PartialEq for EntryIx {
    fn eq(&self, other: &Self) -> bool {
        self.meet(*other);
        self.at == other.at
    }
}

impl Eq for EntryIx {}

impl std::hash::Hash for EntryIx {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.at.hash(state);
    }
}

impl PartialOrd for EntryIx {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for EntryIx {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.meet(*other);
        self.at.cmp(&other.at)
    }
}

/// Every file in natural path order. Shared with background work.
#[derive(Clone, Default)]
pub struct Entries {
    all: Arc<Vec<Entry>>,
    #[cfg(test)]
    list: u32,
}

impl Entries {
    /// The number of the file at `i`.
    pub fn id(&self, i: EntryIx) -> Option<i64> {
        Some(self.get(i)?.id)
    }

    /// Takes `all`, which are in natural path order.
    pub fn new(all: Vec<Entry>) -> Self {
        #[cfg(test)]
        static LISTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        Self {
            all: Arc::new(all),
            #[cfg(test)]
            list: LISTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    fn number(&self, at: usize) -> EntryIx {
        EntryIx {
            at: at as u32,
            #[cfg(test)]
            list: self.list,
        }
    }

    /// The number of the file at `at`, if there is one.
    #[cfg(test)]
    pub fn nth(&self, at: usize) -> Option<EntryIx> {
        (at < self.all.len()).then(|| self.number(at))
    }

    /// The number of the first file whose path ends with `name`.
    #[cfg(test)]
    pub fn named(&self, name: &str) -> Option<EntryIx> {
        self.numbered().find(|(_, e)| e.path.ends_with(name)).map(|(i, _)| i)
    }

    /// The numbers of the files in `range`, as far as there are any.
    pub fn range(&self, range: std::ops::Range<usize>) -> impl DoubleEndedIterator<Item = EntryIx> + Clone + '_ {
        (range.start..range.end.min(self.all.len())).map(|at| self.number(at))
    }

    /// The number of every file.
    pub fn numbers(&self) -> impl DoubleEndedIterator<Item = EntryIx> + ExactSizeIterator + Clone + '_ {
        (0..self.all.len()).map(|at| self.number(at))
    }

    /// Every file with its number.
    pub fn numbered(&self) -> impl DoubleEndedIterator<Item = (EntryIx, &Entry)> + ExactSizeIterator + Clone {
        self.all.iter().enumerate().map(|(at, e)| (self.number(at), e))
    }

    #[cfg_attr(test, track_caller)]
    pub fn get(&self, i: EntryIx) -> Option<&Entry> {
        #[cfg(test)]
        assert!(i.list == self.list || i.list == 0, "number {} is of another list", i.at);
        self.all.get(i.row())
    }

    /// The number of the file at `path`.
    pub fn find(&self, path: &Path) -> Option<EntryIx> {
        self.all.binary_search_by(|e| media::natural_cmp(&e.path, path)).ok().map(|at| self.number(at))
    }

    /// How many files come before `path`, which need not be in the list.
    pub fn before(&self, path: &Path) -> usize {
        self.all.partition_point(|e| media::natural_cmp(&e.path, path).is_lt())
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Entry> {
        self.all.iter()
    }

    pub fn len(&self) -> usize {
        self.all.len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    #[cfg(test)]
    pub fn to_vec(&self) -> Vec<Entry> {
        self.all.to_vec()
    }

    /// The files themselves, copied when another has them too.
    pub fn into_vec(self) -> Vec<Entry> {
        Arc::unwrap_or_clone(self.all)
    }
}

impl std::ops::Index<EntryIx> for Entries {
    type Output = Entry;

    #[cfg_attr(test, track_caller)]
    #[expect(clippy::expect_used, reason = "as with a slice, a number that is not of this list is a mistake here")]
    fn index(&self, i: EntryIx) -> &Entry {
        self.get(i).expect("a file of this list")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::tests::entry;
    use rosier_media::media::Kind;

    fn list(names: &[&str]) -> Entries {
        Entries::new(names.iter().map(|n| entry(1, n, Kind::Image, 1, 1)).collect())
    }

    #[test]
    fn a_number_finds_its_file() {
        let all = list(&["/a.jpg", "/b.jpg", "/c.jpg"]);
        let b = all.find(Path::new("/b.jpg")).unwrap();
        assert_eq!((b.row(), all[b].path.as_path()), (1, Path::new("/b.jpg")));
        assert_eq!(all.nth(1), Some(b));
        assert_eq!((all.nth(3), all.find(Path::new("/d.jpg"))), (None, None));
        assert_eq!(all.before(Path::new("/b2.jpg")), 2);
        assert!(all.numbers().eq(all.range(0..9)));
    }

    #[test]
    #[should_panic(expected = "of another list")]
    fn a_number_of_another_list_finds_nothing() {
        let i = list(&["/a.jpg"]).nth(0).unwrap();
        let _ = list(&["/a.jpg"]).get(i);
    }

    #[test]
    #[should_panic(expected = "of two lists")]
    fn numbers_of_two_lists_are_not_compared() {
        let _ = list(&["/a.jpg"]).nth(0) == list(&["/a.jpg"]).nth(0);
    }

    #[test]
    fn a_number_is_small() {
        // The list, the panes and the grid each hold one per file.
        assert_eq!(size_of::<EntryIx>(), 4 + 4, "with its list, which it has in the tests alone");
    }
}
