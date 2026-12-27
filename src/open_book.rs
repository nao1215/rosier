//! The book a pane shows, with its pages as the book has them and as they are
//! on screen, where wide ones may be cut in two.
//!
//! Bookmarks, the page reading stopped at and pages set alone are kept in the
//! book's own numbers, and `own_page` and `shown_page` go from one to the other.

use std::sync::Arc;

use crate::book::Says;
use crate::contents::Chapter;

#[derive(Clone, Debug)]
pub struct OpenBook {
    /// Its place among the library's files.
    pub entry: usize,
    /// Its own pages, and which of them are wider than tall.
    own: Arc<Vec<String>>,
    own_wide: Arc<Vec<bool>>,
    /// The pages on screen, and which are wide (shown alone in a spread).
    pages: Arc<Vec<String>>,
    wide: Arc<Vec<bool>>,
    /// The own page each page on screen is or is part of. Empty when they are
    /// the same.
    numbers: Vec<usize>,
    /// What the book says of its layout. What the user chose comes first.
    says: Says,
    /// Its table of contents, read once it is open. Empty when it has none.
    contents: Arc<Vec<Chapter>>,
}

impl OpenBook {
    /// The book as it was read, with no page cut.
    pub fn new(entry: usize, pages: Vec<String>, wide: Vec<bool>, says: Says) -> Self {
        let (own, own_wide) = (Arc::new(pages), Arc::new(wide));
        let (pages, wide) = (own.clone(), own_wide.clone());
        let mut book =
            OpenBook { entry, own, own_wide, pages, wide, numbers: Vec::new(), says, contents: Arc::default() };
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
    /// whole.
    pub fn cut(&mut self, halves: bool, rtl: bool) {
        if halves && self.own_wide.contains(&true) {
            let (pages, wide, numbers) = crate::book::split_wide(&self.own, &self.own_wide, rtl);
            (self.pages, self.wide, self.numbers) = (Arc::new(pages), Arc::new(wide), numbers);
        } else {
            (self.pages, self.wide, self.numbers) = (self.own.clone(), self.own_wide.clone(), Vec::new());
        }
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
        crate::book::half_of(self.pages.get(k)?).map(|(right, _)| right)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn book(wide: &[bool]) -> OpenBook {
        let pages = (0..wide.len()).map(|k| format!("{k}.png")).collect();
        OpenBook::new(0, pages, wide.to_vec(), Says::default())
    }

    /// Wide scans split in two make more pages on screen than in the book. Here
    /// the second of three pages is two.
    #[test]
    fn pages_on_screen_and_in_the_book_find_each_other() {
        let mut b = book(&[false, true, false]);
        assert_eq!((b.own_page(2), b.shown_page(2), b.is_wide(1)), (2, 2, true), "nothing split");
        b.cut(true, false);
        assert_eq!((b.len(), b.own_pages().len()), (4, 3));
        assert_eq!([0, 1, 2, 3].map(|k| b.own_page(k)), [0, 1, 1, 2]);
        assert_eq!([0, 1, 2].map(|k| b.shown_page(k)), [0, 1, 3]);
        assert_eq!(b.shown_page(9), 3, "past the end, the last");
        assert_eq!([0, 1, 2, 3].map(|k| b.half(k)), [None, Some(false), Some(true), None]);
        assert!((0..4).all(|k| !b.is_wide(k)), "a half is not");
        b.cut(false, false);
        assert_eq!((b.len(), b.own_page(2), b.half(1)), (3, 2, None));
    }

    /// A page found to be wide later is cut from then on.
    #[test]
    fn a_page_read_later_is_cut_too() {
        let mut b = book(&[false, false]);
        b.cut(true, true);
        assert!(Arc::ptr_eq(b.pages(), b.own_pages()), "nothing to cut");
        b.learn_wide(vec![false, true]);
        b.cut(true, true);
        assert_eq!([1, 2].map(|k| b.half(k)), [Some(true), Some(false)], "the right half first");
    }
}
