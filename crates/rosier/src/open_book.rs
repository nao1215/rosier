//! The book a pane shows, with its pages as the book has them and as they are
//! on screen, where wide ones may be cut in two.
//!
//! Bookmarks, the page reading stopped at and pages set alone are kept in the
//! book's own numbers, and `own_page` and `shown_page` go from one to the other.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::entries::EntryIx;
use crate::page_shift::BookShift;
use rosier_media::book::{Layout, Says, Together};
use rosier_media::contents::Chapter;

#[derive(Clone, Debug)]
pub struct OpenBook {
    /// Its place among the library's files.
    pub entry: EntryIx,
    /// Its own pages, and which of them are wider than tall.
    own: Arc<Vec<String>>,
    own_wide: Arc<Vec<bool>>,
    /// The pages on screen, and which are wide (shown alone in a spread).
    pages: Arc<Vec<String>>,
    wide: Arc<Vec<bool>>,
    /// The own page each page on screen is or is part of. Empty when they are
    /// the same.
    numbers: Vec<usize>,
    /// All pages, cut as those on screen are, with the skipped ones, and the own
    /// page of each as in `numbers`.
    all: Arc<Vec<String>>,
    all_numbers: Vec<usize>,
    /// The place of each page on screen in `all`. Empty when none is skipped.
    places: Vec<usize>,
    /// Its own page that is on screen though it is skipped.
    peeked: Option<usize>,
    /// The pages it was last cut without.
    skipped: BTreeSet<usize>,
    /// What the book says of its layout. What the user chose comes first.
    says: Says,
    /// Its table of contents, read once it is open. Empty when it has none.
    contents: Arc<Vec<Chapter>>,
}

impl OpenBook {
    /// The book as it was read, with no page cut.
    pub fn new(entry: EntryIx, pages: Vec<String>, wide: Vec<bool>, says: Says) -> Self {
        let (own, own_wide) = (Arc::new(pages), Arc::new(wide));
        let (pages, wide, all) = (own.clone(), own_wide.clone(), own.clone());
        let mut book = OpenBook {
            entry,
            own,
            own_wide,
            pages,
            wide,
            numbers: Vec::new(),
            all,
            all_numbers: Vec::new(),
            places: Vec::new(),
            peeked: None,
            skipped: BTreeSet::new(),
            says,
            contents: Arc::default(),
        };
        book.says.settle(&book.own_wide);
        book
    }

    /// Takes which of its own pages are wide, once more of them were read.
    /// `cut` is to follow.
    pub fn learn_wide(&mut self, wide: Vec<bool>) {
        self.own_wide = Arc::new(wide);
        self.says.settle(&self.own_wide);
    }

    /// Takes its table of contents.
    pub fn learn_contents(&mut self, contents: Vec<Chapter>) {
        self.contents = Arc::new(contents);
    }

    pub fn contents(&self) -> &Arc<Vec<Chapter>> {
        &self.contents
    }

    /// The line of its table that its own page `page` is under, the last that
    /// starts there or before.
    pub fn chapter_at(&self, page: usize) -> Option<usize> {
        let before = self.contents.iter().enumerate().filter(|(_, c)| c.page <= page);
        before.max_by_key(|&(k, c)| (c.page, k)).map(|(k, _)| k)
    }

    /// Has each wide page on screen as its two halves in reading order, or
    /// whole. The pages in `skipped`, its own numbers, are left out, but not all
    /// of them.
    pub fn cut(&mut self, halves: bool, rtl: bool, skipped: &BTreeSet<usize>) {
        self.skipped.clone_from(skipped);
        let wide;
        if halves && self.own_wide.contains(&true) {
            let (pages, halved, numbers) = rosier_media::book::split_wide(&self.own, &self.own_wide, rtl);
            (self.all, wide, self.all_numbers) = (Arc::new(pages), Arc::new(halved), numbers);
        } else {
            (self.all, wide, self.all_numbers) = (self.own.clone(), self.own_wide.clone(), Vec::new());
        }
        let peeked = self.peeked;
        let own = |k: usize| self.all_numbers.get(k).copied().unwrap_or(k);
        let stays = |k: &usize| !skipped.contains(&own(*k)) || peeked == Some(own(*k));
        self.places = (0..self.all.len()).filter(stays).collect();
        if self.places.is_empty() || self.places.len() == self.all.len() {
            self.places = Vec::new();
            (self.pages, self.wide, self.numbers) = (self.all.clone(), wide, self.all_numbers.clone());
            return;
        }
        self.pages = Arc::new(self.places.iter().map(|&k| self.all[k].clone()).collect());
        self.wide = Arc::new(self.places.iter().map(|&k| wide.get(k).copied().unwrap_or(false)).collect());
        self.numbers = self.places.iter().map(|&k| own(k)).collect();
    }

    /// Whether it was last cut without the pages in `skipped`, and no others.
    pub fn leaves_out(&self, skipped: Option<&BTreeSet<usize>>) -> bool {
        skipped.map_or(self.skipped.is_empty(), |s| *s == self.skipped)
    }

    /// Has its own page `page` on screen though it is skipped, once it is cut
    /// again, or none.
    pub fn peek(&mut self, page: Option<usize>) {
        self.peeked = page;
    }

    /// The skipped page that is on screen.
    pub fn peeked(&self) -> Option<usize> {
        self.peeked
    }

    /// The pages with those skipped among them, for the filmstrip. Their numbers
    /// are what the user sees, so skipping a page renumbers none.
    pub fn all_pages(&self) -> &Arc<Vec<String>> {
        &self.all
    }

    /// Page `k` on screen, among all of them.
    pub fn place_of(&self, k: usize) -> usize {
        self.places.get(k).copied().unwrap_or(k)
    }

    /// Page `k` of all of them, among those on screen. None when it is skipped.
    pub fn at_place(&self, k: usize) -> Option<usize> {
        if self.places.is_empty() { Some(k) } else { self.places.binary_search(&k).ok() }
    }

    /// The first of all pages that is (or is part of) the book's own `page`.
    pub fn place_of_own(&self, page: usize) -> Option<usize> {
        let place = if self.all_numbers.is_empty() { page } else { self.all_numbers.binary_search(&page).ok()? };
        // Of two halves, the first.
        let place = if place > 0 && self.own_of_all(place - 1) == page { place - 1 } else { place };
        (place < self.all.len()).then_some(place)
    }

    /// Page `k` of all of them, among the book's own.
    pub fn own_of_all(&self, k: usize) -> usize {
        self.all_numbers.get(k).copied().unwrap_or(k)
    }

    /// The names of the pages on screen. Another list is another book, or the
    /// same one read or cut again.
    pub fn pages(&self) -> &Arc<Vec<String>> {
        &self.pages
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn own_pages(&self) -> &Arc<Vec<String>> {
        &self.own
    }

    pub fn own_wide(&self) -> &[bool] {
        &self.own_wide
    }

    pub fn says(&self) -> &Says {
        &self.says
    }

    /// Whether page `k` on screen is wider than tall, as far as is known.
    pub fn is_wide(&self, k: usize) -> bool {
        self.wide.get(k).copied().unwrap_or(false)
    }

    /// Whether page `k` on screen is half of a wide one, and then whether the
    /// right one.
    pub fn half(&self, k: usize) -> Option<bool> {
        rosier_media::book::half_of(self.pages.get(k)?).map(|(right, _)| right)
    }

    /// Page `k` on screen, among the book's own.
    pub fn own_page(&self, k: usize) -> usize {
        self.numbers.get(k).copied().unwrap_or(k)
    }

    /// The first page on screen that is (or is part of) the book's own `page`.
    pub fn shown_page(&self, page: usize) -> usize {
        if self.numbers.is_empty() {
            return page;
        }
        self.numbers.iter().position(|&o| o >= page).unwrap_or(self.numbers.len() - 1)
    }
}

impl OpenBook {
    /// Whether page `k` stands alone because the book says so or the user set it (`shift`).
    fn is_alone(&self, k: usize, shift: Option<&BookShift>) -> bool {
        let page = self.own_page(k);
        let set = |pages: fn(&BookShift) -> &BTreeSet<usize>| shift.is_some_and(|s| pages(s).contains(&page));
        // The halves of a page the book has alone, cut in two, go together.
        set(|s| &s.pages) || self.half(k).is_none() && self.says().alone.contains(&page) && !set(|s| &s.paired)
    }

    /// Whether page `k` stands alone for any reason. A wide page does, and so does a skipped one
    /// that is looked at, as it has no page to pair with.
    pub fn stands_alone(&self, k: usize, shift: Option<&BookShift>) -> bool {
        self.is_wide(k) || self.is_alone(k, shift) || self.peeked() == Some(self.own_page(k))
    }

    /// Moves the pairs by a page in `shift`, from the view at `start` on.
    ///
    /// The first page of that view is set alone. If it is already alone (the cover, a wide page),
    /// the first page of the next pair is. A second call pairs it again. Returns the page to show,
    /// or None, with `shift` as it was, when no pair is left to move.
    pub fn move_pairs(&self, layout: Layout, start: usize, shift: &mut BookShift) -> Option<usize> {
        let n = self.len();
        let before = shift.clone();
        let shown = layout.shown_pages(start, n, &|k| self.stands_alone(k, Some(shift)));
        // On a page alone (the cover, a wide page) the first pair after it
        // is the one that moves.
        let mut page = start;
        if shown.len() == 1 && (self.is_wide(start) || !self.is_alone(start, Some(shift))) {
            let alone = |k: usize| self.stands_alone(k, Some(shift));
            page = start + 1;
            // A page the user set alone is paired again first. A second press used to set the next
            // one alone too.
            let set = |k: usize| shift.pages.contains(&self.own_page(k));
            while page < n && !set(page) && layout.shown_pages(page, n, &alone).len() < 2 {
                page += 1;
            }
        }
        if page >= n {
            return None;
        }
        // Kept in the book's own page numbers.
        let half = |k: usize| self.half(k).is_some();
        let own = |k: usize| self.own_page(k);
        let (at, page) = (page, own(page));
        let says = &self.says().alone;
        // Those of the pair on screen that the book has alone, by their place.
        let pair = if shown.len() == 2 { shown } else { Together::NONE };
        let paired: Vec<usize> = pair.into_iter().filter(|&k| !half(k) && shift.paired.contains(&own(k))).collect();
        let mut on = start;
        if let Some(&first) = paired.first() {
            for k in paired {
                shift.paired.remove(&own(k));
            }
            // Pressed again, it pairs that page once more.
            on = first;
        } else if !half(at) && says.contains(&page) {
            shift.pages.remove(&page);
            shift.paired.insert(page);
            // The next may stand alone too, with none before it to pair with.
            let next = at + 1;
            if next < n && !half(next) && says.contains(&own(next)) && !shift.pages.contains(&own(next)) {
                let rows = layout.rows_in(n, &|k| self.stands_alone(k, Some(shift)));
                if rows.start(rows.holding(at)) == at {
                    shift.paired.insert(own(next));
                }
            }
        } else if !shift.pages.remove(&page) {
            shift.pages.insert(page);
        }
        let rows = |shift: &BookShift| layout.rows_in(n, &|k| self.stands_alone(k, Some(shift)));
        // Nothing moved, as with a page that stands alone between two wide ones.
        if rows(shift) == rows(&before) {
            *shift = before;
            return None;
        }
        Some(on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::nr;

    fn book(wide: &[bool]) -> OpenBook {
        let pages = (0..wide.len()).map(|k| format!("{k}.png")).collect();
        OpenBook::new(nr(0), pages, wide.to_vec(), Says::default())
    }

    /// Wide scans split in two make more pages on screen than in the book. Here
    /// the second of three pages is two.
    #[test]
    fn pages_on_screen_and_in_the_book_find_each_other() {
        let mut b = book(&[false, true, false]);
        assert_eq!((b.own_page(2), b.shown_page(2), b.is_wide(1)), (2, 2, true), "nothing split");
        b.cut(true, false, &BTreeSet::new());
        assert_eq!((b.len(), b.own_pages().len()), (4, 3));
        assert_eq!([0, 1, 2, 3].map(|k| b.own_page(k)), [0, 1, 1, 2]);
        assert_eq!([0, 1, 2].map(|k| b.shown_page(k)), [0, 1, 3]);
        assert_eq!(b.shown_page(9), 3, "past the end, the last");
        assert_eq!([0, 1, 2, 3].map(|k| b.half(k)), [None, Some(false), Some(true), None]);
        assert!((0..4).all(|k| !b.is_wide(k)), "a half is not");
        b.cut(false, false, &BTreeSet::new());
        assert_eq!((b.len(), b.own_page(2), b.half(1)), (3, 2, None));
    }

    /// A page found to be wide later is cut from then on.
    #[test]
    fn a_page_read_later_is_cut_too() {
        let mut b = book(&[false, false]);
        b.cut(true, true, &BTreeSet::new());
        assert!(Arc::ptr_eq(b.pages(), b.own_pages()), "nothing to cut");
        b.learn_wide(vec![false, true]);
        b.cut(true, true, &BTreeSet::new());
        assert_eq!([1, 2].map(|k| b.half(k)), [Some(true), Some(false)], "the right half first");
    }

    /// Skipped pages are gone from the screen, not from the filmstrip, and one
    /// looked at is back among them.
    #[test]
    fn skipped_pages_leave_the_screen_only() {
        let mut b = book(&[false, true, false, false]);
        b.cut(true, false, &[1, 2].into());
        assert_eq!((b.len(), b.all_pages().len()), (2, 5));
        assert_eq!([b.own_page(0), b.own_page(1)], [0, 3]);
        assert_eq!([b.place_of(0), b.place_of(1)], [0, 4]);
        assert_eq!([b.at_place(0), b.at_place(1), b.at_place(4)], [Some(0), None, Some(1)]);
        assert_eq!((b.shown_page(1), b.shown_page(3)), (1, 1), "the next one there");
        b.peek(Some(1));
        b.cut(true, false, &[1, 2].into());
        assert_eq!((b.len(), b.own_page(1), b.own_page(2), b.own_page(3)), (4, 1, 1, 3));
        // Not a book without any.
        b.peek(None);
        b.cut(false, false, &[0, 1, 2, 3].into());
        assert_eq!((b.len(), b.place_of(2)), (4, 2));
    }

    /// Moving the pairs twice puts them back, and every page is shown once. Gone through for every
    /// short book, whichever pages are wide or stand alone by what the book says.
    #[test]
    fn pairs_move_by_a_page_and_back() {
        for n in 1..=6 {
            for bits in 0..1u32 << (2 * n + 2) {
                let bit = |k: usize| bits >> k & 1 == 1;
                let spread = Layout { spread: true, cover: bit(2 * n), vertical: bit(2 * n + 1), rtl: false };
                let wide: Vec<bool> = (0..n).map(bit).collect();
                let mut says = Says::default();
                says.alone = Arc::new((1..n).filter(|k| bit(n + k)).collect());
                let pages = (0..n).map(|k| format!("{k}.png")).collect();
                moves_and_comes_back(&OpenBook::new(nr(0), pages, wide, says), spread);
            }
        }
    }

    fn moves_and_comes_back(book: &OpenBook, spread: Layout) {
        let n = book.len();
        let views = |shift: &BookShift| -> Vec<Vec<usize>> {
            let alone = |k: usize| book.stands_alone(k, Some(shift));
            let mut at = 0;
            std::iter::from_fn(|| {
                let view = (at < n).then(|| spread.shown_pages(at, n, &alone))?;
                at += view.len();
                Some(view.to_vec())
            })
            .collect()
        };
        let before = views(&BookShift::default());
        for start in before.iter().map(|view| view[0]) {
            let mut shift = BookShift::default();
            let Some(on) = book.move_pairs(spread, start, &mut shift) else {
                assert_eq!(shift, BookShift::default());
                continue;
            };
            let what = || format!("{spread:?} wide {:?} alone {:?} from {start}", book.wide, book.says().alone);
            let moved = views(&shift);
            assert_ne!(moved, before, "{}", what());
            assert_eq!(moved.iter().flatten().copied().collect::<Vec<_>>(), (0..n).collect::<Vec<_>>(), "{}", what());
            // The screen goes to the view that holds that page.
            let on = moved.iter().find(|view| view.contains(&on)).unwrap()[0];
            book.move_pairs(spread, on, &mut shift).unwrap_or_else(|| panic!("a page set alone: {}", what()));
            assert_eq!(views(&shift), before, "{}, by way of {moved:?}", what());
        }
    }

    #[test]
    fn no_pair_is_moved_past_the_last_page() {
        let spread = Layout { spread: true, cover: true, ..Default::default() };
        let mut shift = BookShift::default();
        assert_eq!(book(&[false, true]).move_pairs(spread, 1, &mut shift), None);
        assert_eq!(shift, BookShift::default());
    }
}
