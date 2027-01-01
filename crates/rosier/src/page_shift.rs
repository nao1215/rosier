pub use rosier_store::BookShift;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::tests::entry;
    use rosier_media::media::Kind;
    use std::collections::BTreeSet;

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
