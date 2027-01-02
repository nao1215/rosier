//! The book or the pages a pane reads, and where it is in them.

use rosier_media::media::{Entry, Kind};
use std::collections::BTreeSet;
use std::path::Path;

use super::parts::{Column, Noted, read_through};
use super::{BackAt, Compared};
use crate::open_book::OpenBook;
use rosier_media::book::Layout;

/// What the pane reads as pages and where it is there, with the places it was at and comes back to.
pub struct Reading {
    pub(super) s: ReadingState,
}

pub struct ReadingState {
    /// The book on screen.
    pub book: Option<crate::open_book::OpenBook>,
    /// First page of the view on screen, in `book`. `usize::MAX` asks for the
    /// last view (stepping back into a book).
    pub page: usize,
    /// The book view, with pages one or two at a time. None shows one item
    /// at a time, as usual. It is always on for a book, and the user turns
    /// it on for a folder.
    pub layout: Option<rosier_media::book::Layout>,
    /// The book view this pane reads folders of pictures in, kept while it
    /// steps on across folders (None: the folder's own, if it has one).
    pub folder_layout: Option<rosier_media::book::Layout>,
    /// The pages in vertical scroll.
    pub column: Column,
    /// What was opened here from the board, to compare it with others.
    pub compared: Option<Compared>,
    /// Where the pane was in its book or video before it was set aside (see
    /// `viewer::split`), for when that opens again.
    ///
    /// The place the library notes will not do, as it is none near an end, and
    /// none in private mode.
    pub back_at: Option<BackAt>,
    /// Whether the open book's remembered page has been applied since it was
    /// entered, so that turning pages in it (Home too) is not taken back there.
    /// A flag, not the book's entry index, which a rescan can move.
    pub resumed: bool,
    /// Set while standing at the end of the book does not make it a finished
    /// one.
    ///
    /// That is so when it was stepped back into from the next book, or its mark
    /// was taken off here. It lasts until another page is seen or the book is
    /// opened again.
    pub end_seen: bool,
    /// Where the item on screen was last noted to be.
    pub noted: Noted,
    /// The item loaded last, as it was then.
    pub begun: Option<rosier_media::media::Entry>,
    /// Whether the item on screen came from the slideshow, and so fades in. One
    /// the user stepped to shows at once.
    pub auto_step: bool,
    /// Whether a step (to the next or the one before, Home or End) is under way. A video it lands
    /// on starts from its beginning: only one chosen in the library goes on where it was left.
    pub stepped: bool,
}

read_through!(Reading, ReadingState);

impl Default for Reading {
    fn default() -> Self {
        let s = ReadingState {
            book: None,
            page: 0,
            layout: None,
            folder_layout: None,
            column: Column::default(),
            compared: None,
            back_at: None,
            resumed: false,
            end_seen: false,
            noted: Noted::default(),
            begun: None,
            auto_step: false,
            stepped: false,
        };
        Self { s }
    }
}

impl Reading {
    /// Follows the file the pane comes back to, which has the name `path` now.
    pub fn place_is_in(&mut self, path: &Path) {
        if let Some(back) = &mut self.s.back_at {
            back.path = path.to_path_buf();
        }
    }

    /// Has the place in a video or book noted from where the pane comes back to, once it moved on.
    pub fn quiet_at_place(&mut self) {
        let at = self.s.back_at.as_ref().map(|b| b.at);
        self.s.noted.quiet_at = at;
    }

    /// Reads its files in `layout`, or one at a time, and returns how it did before.
    pub fn read_as(&mut self, layout: Option<Layout>) -> Option<Layout> {
        std::mem::replace(&mut self.s.layout, layout)
    }

    /// Sets how it reads folders, across folders too.
    pub fn read_folders_as(&mut self, layout: Option<Layout>) {
        self.s.folder_layout = layout;
    }

    /// Whether it shows the pages of a book, or a folder in book view.
    /// Any other picture counts as a photo.
    pub fn reads_pages(&self) -> bool {
        self.book.is_some() || self.layout.is_some()
    }

    /// The page of the book a bookmark goes on, which is the first page
    /// of the view or row on screen.
    pub fn bookmark_page(&self) -> Option<usize> {
        (self.page < self.book.as_ref()?.len()).then_some(self.page)
    }

    /// Whether it is in a book with a table of contents.
    pub fn has_contents(&self) -> bool {
        self.book.as_ref().is_some_and(|b| !b.contents().is_empty())
    }

    pub fn show_pages_of(&mut self, book: OpenBook) {
        self.s.book = Some(book);
    }

    /// See `OpenBook::cut`. It stays on the book's own page `at`, unless it is to open at
    /// its end.
    pub fn cut_book(&mut self, halves: bool, rtl: bool, skipped: &BTreeSet<usize>, at: usize) {
        let Some(book) = &mut self.s.book else { return };
        book.cut(halves, rtl, skipped);
        if self.s.page != usize::MAX {
            self.s.page = book.shown_page(at);
        }
    }

    /// Goes to where the book just entered is to open, once.
    ///
    /// That is the page `asked` for, or where the pane was in it, or for one entered at its
    /// start the place `left` says that reading stopped at.
    pub fn enter_book(&mut self, asked: Option<usize>, left: impl FnOnce() -> Option<f64>) {
        if self.resumed {
            return;
        }
        if let Some(page) = asked {
            self.stand_at(self.shown_page(page), 0.0);
            self.s.end_seen = true;
            // Opened again, it is where the user went from there.
            self.s.compared.iter_mut().for_each(|c| c.page = None);
        } else if let Some(back) = self.s.back_at.take() {
            self.stand_at(self.page_back_at(back.at), back.scroll);
            self.s.end_seen = back.end_seen;
        } else if self.page == 0
            && let Some(at) = left().filter(|&at| at < self.orig_count() as f64)
        {
            self.stand_at(self.page_back_at(at), 0.0);
            self.s.end_seen = false;
        } else {
            self.s.end_seen = self.page != 0;
        }
        self.s.resumed = true;
    }

    /// Closes the book, to have it opened again at `place` if there is one.
    pub fn open_book_again(&mut self, place: Option<BackAt>) {
        self.close_book();
        if place.is_some() {
            self.s.back_at = place;
            self.s.page = 0;
        }
    }

    /// Sets where it goes once its file is open.
    pub fn come_back_to(&mut self, place: Option<BackAt>) {
        self.s.back_at = place;
    }

    pub fn turn_to(&mut self, page: usize) {
        self.s.page = page;
    }

    /// `turn_to` for a place noted in the book (see `BackAt`).
    pub fn turn_back_to(&mut self, at: f64) {
        self.s.page = self.page_back_at(at);
    }

    /// `turn_to`, `scroll` into the page in a column.
    pub fn stand_at(&mut self, page: usize, scroll: f32) {
        (self.s.page, self.s.column.scroll) = (page, scroll);
    }

    /// Begins a step, which the user asked for unless it is `auto`.
    pub fn begin_step(&mut self, auto: bool) {
        self.s.auto_step = auto;
        self.s.stepped = true;
        self.s.column.stopped = false;
    }

    /// Marks the item that loads next as stepped to, without the rest of a step (see `begin_step`).
    pub fn note_stepped(&mut self) {
        self.s.stepped = true;
    }

    /// Whether a step led to the item that loads now, which it forgets.
    pub fn take_step(&mut self) -> bool {
        std::mem::take(&mut self.s.stepped)
    }

    /// Standing at the end of the book does not make it a finished one.
    pub fn end_was_seen(&mut self) {
        self.s.end_seen = true;
    }

    /// Notes whether it is still at the end. Returns whether that end was seen before.
    pub fn stays_at_end(&mut self, at_end: bool) -> bool {
        self.s.end_seen &= at_end;
        self.end_seen
    }

    pub fn column_mut(&mut self) -> &mut Column {
        &mut self.s.column
    }

    pub fn noted_mut(&mut self) -> &mut Noted {
        &mut self.s.noted
    }

    pub fn book_mut(&mut self) -> Option<&mut crate::open_book::OpenBook> {
        self.s.book.as_mut()
    }

    pub fn compared_mut(&mut self) -> Option<&mut super::Compared> {
        self.s.compared.as_mut()
    }

    /// Lets go of the book and all that is known of its pages.
    pub fn close_book(&mut self) {
        self.s.book = None;
        self.s.resumed = false;
    }

    /// Forgets the place noted, as another file took the place of the one put
    /// away.
    pub fn forget_place(&mut self) {
        self.s.back_at = None;
        (self.s.page, self.s.column.scroll, self.s.resumed, self.s.end_seen) = (0, 0.0, false, false);
    }

    /// Takes note that `item` loads now. Where the one before stood is no longer
    /// known then, but is as the same one loads again (cropped, back from being set
    /// aside).
    pub(super) fn begin_with(&mut self, item: Option<&Entry>) {
        let same = self.begun.as_ref().zip(item).is_some_and(|(a, b)| {
            // Renamed in case only it is the same file.
            (a.path == b.path || (a.id == b.id && crate::library::kept(a.id))) && a.same_version(b)
        });
        if !same {
            self.forget_begun();
            self.s.begun = item.cloned();
        }
    }

    /// Has the next item loaded be one opened anew.
    pub fn forget_begun(&mut self) {
        self.s.begun = None;
        self.s.noted = Noted::default();
    }

    /// Page `k` of the book on screen, among the book's own pages.
    pub fn orig_page(&self, k: usize) -> usize {
        self.book.as_ref().map_or(k, |b| b.own_page(k))
    }

    /// The first page of the book on screen that is (or is part of) the
    /// book's own page `orig`.
    pub fn shown_page(&self, orig: usize) -> usize {
        self.book.as_ref().map_or(orig, |b| b.shown_page(orig))
    }

    /// The page on screen as a place in the book (see `BackAt`).
    pub fn book_at(&self) -> f64 {
        let orig = self.orig_page(self.page);
        let second = self.page > 0 && self.orig_page(self.page - 1) == orig;
        orig as f64 + if second { 0.5 } else { 0.0 }
    }

    /// The number the counter gives the book's own `page`, where the halves of a wide one count
    /// as two and skipped ones count too.
    pub fn number_of(&self, page: usize) -> usize {
        self.book.as_ref().and_then(|b| b.place_of_own(page)).unwrap_or(page) + 1
    }

    /// The page on screen for `at`, a place noted in a book (see `BackAt`).
    pub fn page_back_at(&self, at: f64) -> usize {
        let page = self.shown_page(at as usize);
        let halves = self.book.as_ref().is_some_and(|b| b.half(page).is_some());
        let second = at.fract() > 0.0 && halves && self.orig_page(page + 1) == at as usize;
        page + usize::from(second)
    }

    /// How many pages the book itself has.
    pub fn orig_count(&self) -> usize {
        self.book.as_ref().map_or(0, |b| b.own_pages().len())
    }

    /// Whether the video, `pos` seconds into its `dur`, is watched to its end
    /// here. It is not while it stands at an end whose mark was taken off.
    pub fn video_finished(&mut self, pos: f64, dur: f64) -> bool {
        let end = crate::library::at_video_end(pos, dur);
        // A video opening again where it was says 0 until it is there: it
        // has not left the end.
        self.s.end_seen &= end || pos <= 0.5 || dur <= 0.0;
        end && !self.end_seen
    }
}

/// What becomes of each field as the pane goes on, which is settled for all of them here.
impl Reading {
    /// Nothing here but the book holds the number of a file, which the caller has follow.
    pub(super) fn follow(&self) {
        let ReadingState {
            book: _,
            page: _,
            layout: _,
            folder_layout: _,
            column: _,
            compared: _,
            back_at: _,
            resumed: _,
            end_seen: _,
            noted: _,
            begun: _,
            auto_step: _,
            stepped: _,
        } = &self.s;
    }

    /// Lets go of what belongs to the file on screen.
    pub(super) fn forget_item(&mut self) {
        let ReadingState {
            book,
            page: _,
            layout: _,
            folder_layout: _,
            column: _,
            compared: _,
            back_at: _,
            resumed: _,
            end_seen: _,
            noted: _,
            begun: _,
            auto_step: _,
            stepped: _,
        } = &mut self.s;
        *book = None;
    }

    /// Begins with the item that loads now.
    pub(super) fn begin_item(&mut self, item: Option<&Entry>) {
        let ReadingState {
            book: _,
            page: _,
            layout: _,
            folder_layout: _,
            column,
            compared: _,
            back_at,
            resumed: _,
            end_seen: _,
            noted,
            begun: _,
            auto_step: _,
            stepped: _,
        } = &mut self.s;
        noted.sought_start = false;
        noted.keeps_left = false;
        column.begin();
        // Back from being set aside, in a column of pictures: scrolled as it
        // was. A place in another file is not this one's.
        back_at.take_if(|back| item.is_none_or(|e| e.path != back.path));
        if item.is_some_and(|e| e.kind == Kind::Image)
            && let Some(back) = back_at.take()
        {
            column.scroll = back.scroll;
        }
    }
}
