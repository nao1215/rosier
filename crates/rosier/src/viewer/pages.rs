//! Book view, which shows the pages of a book, or a folder's pictures, one or
//! two at a time, with bookmarks and the pairs the user moved.

use crate::library::Library;
use crate::viewer::Viewer;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::Context;

use super::decode::decode_pages;
use super::page_long;
use super::work::{run_for, wait_for};
use crate::app::{Base, PaneMenu, Rosier};
use crate::entries::EntryIx;
use crate::jobs;
use crate::pane::{Pane, PaneError};
use crate::render_images::drop_images;
use rosier_media::media::{Entry, Kind};

/// What a decoded book view shows, as its pages, direction, size and whether
/// its margins are cut.
pub(crate) fn book_key(pages: &[rosier_media::media::Entry], rtl: bool, long: u32, crop: bool) -> crate::pane::BookKey {
    (pages.iter().map(|e| e.path.clone()).collect(), rtl, long, crop)
}

impl Viewer {
    /// Steps past either end of the book in pane `ix`, to the next or previous
    /// volume of its folder by name, whatever order the list is in (see
    /// `pane::book_step`).
    ///
    /// With shuffle on, it goes to the list's next item. It notes on the pane
    /// whether the step went round, as the list order cannot tell.
    pub(super) fn step_book(&mut self, lib: &Library, ix: usize, delta: isize) {
        let p = &self.panes[ix];
        let step = (!p.shuffled())
            .then(|| {
                let paths: Option<Vec<&std::path::Path>> = p.items.iter().map(|&i| lib.path(i)).collect();
                crate::pane::book_step(p.pos, &paths?, delta > 0)
            })
            .flatten();
        let p = &mut self.panes[ix];
        match step {
            Some((pos, round)) => {
                p.list_mut().queue_mut().forget_history();
                p.list_mut().go_round_to(pos, round);
            }
            None => p.list_mut().step(delta.signum(), &mut self.rng),
        }
    }
}

impl Base {
    /// The view the book at `path` was left in, or else the one it opens in the
    /// first time. `says` is what the book says about it.
    fn book_layout(&self, path: &std::path::Path, says: &rosier_media::book::Says) -> rosier_media::book::Layout {
        let chosen = self.lib.kept.layout_of(path);
        chosen.unwrap_or_else(|| rosier_media::book::Layout::of_book(says, self.settings.first_book))
    }
}

impl Viewer {
    /// Puts the pages of pane `ix`'s book as they are to be shown, in reading
    /// order. The view stays on the same page of the book, the second half of a wide one too.
    ///
    /// Each wide page is cut in two when "Split wide pages" is on (not in
    /// vertical scroll, where a wide page takes the column's width). Otherwise
    /// they are the book's own.
    pub(super) fn split_book(&mut self, base: &mut Base, ix: usize) {
        let Some(p) = self.panes.get(ix) else { return };
        let Some(book) = &p.reading.book else { return };
        let page = book.own_page(p.reading.page.min(book.len().saturating_sub(1)));
        // A book that is to open at its end is at no page yet.
        let at = (p.reading.page < book.len()).then(|| p.reading.book_at());
        let layout =
            p.reading.layout.unwrap_or_else(|| base.book_layout(&base.lib.entries()[book.entry].path, book.says()));
        let halves = self.books.split_wide && !layout.vertical;
        let skipped = self.panes[ix].pages(&base.lib).shift().map_or_default(|s| s.skipped.clone());
        self.panes[ix].reading_mut().cut_book(halves, layout.rtl, &skipped, page);
        if let Some(at) = at {
            self.panes[ix].reading_mut().turn_back_to(at);
        }
    }

    /// Has the skipped page `page` of pane `ix`'s book on screen, or none. What
    /// shows stays.
    pub(super) fn peek_at(&mut self, base: &mut Base, ix: usize, page: Option<usize>) {
        let Some(book) = self.panes.get_mut(ix).and_then(|p| p.reading_mut().book_mut()) else { return };
        if book.peeked() != page {
            book.peek(page);
            self.cut_again(base, ix);
        }
    }

    /// Lists pane `ix`'s pages anew after one was skipped or came back. It stays
    /// on its page, the second half of a wide one too, or goes to the next.
    fn cut_again(&mut self, base: &mut Base, ix: usize) {
        self.split_book(base, ix);
        // In a column the pages may pair another way now.
        if let Some((rows, row, ..)) = self.panes.pages(&base.lib, ix).and_then(|p| p.column().rows()) {
            self.panes[ix].reading_mut().turn_to(rows.start(row));
        }
    }

    /// How many of book `i`'s first pages pane `ix` has to know the sizes of
    /// before it shows it (see `book::wide_pages`).
    ///
    /// At its start, that is the first page, or the first two when they make a
    /// pair. Further on, the pairs depend on every page before.
    pub(crate) fn sizes_to_open(&self, base: &Base, ix: usize, i: EntryIx) -> usize {
        let (p, path) = (&self.panes[ix], &base.lib.entries()[i].path);
        let layout = base.book_layout(path, &Default::default());
        // An EPUB may yet say that its first page is one of a pair.
        let may_pair =
            base.lib.kept.layout_of(path).is_none() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("epub"));
        if p.reading.page != 0 || p.reading.back_at.is_some() || base.lib.resume_book_at(i).is_some() || layout.vertical
        {
            usize::MAX
        } else if layout.spread && (!layout.cover || may_pair) {
            2
        } else {
            1
        }
    }

    /// Decodes the next view of pane `ix`'s book ahead, so turning the page
    /// shows it at once.
    ///
    /// Going back that is the one before, and the one after as well, for
    /// turning round, as a view that was left is not kept.
    pub(crate) fn prefetch_spread(&mut self, base: &mut Base, ix: usize, cx: &mut Context<Rosier>) {
        #[cfg(feature = "devtools")]
        if crate::optrace::no_prefetch() {
            return;
        }
        if base.settings.save_memory {
            return;
        }
        if self.panes[ix].went_back {
            self.prefetch_view(base, ix, -1, cx);
        }
        self.prefetch_view(base, ix, 1, cx);
    }

    /// Decodes the view one step (`delta`) from the one pane `ix` shows.
    fn prefetch_view(&mut self, base: &mut Base, ix: usize, delta: isize, cx: &mut Context<Rosier>) {
        let p = &self.panes[ix];
        let Some(layout) = p.reading.layout else { return };
        let (start, n) = p.place();
        let Some(next) = layout.step_in(start, delta, n, &self.panes[ix].pages(&base.lib).alone()) else { return };
        let Some((pages, rtl)) = self.panes[ix].pages(&base.lib).view_at(next) else { return };
        let long = page_long(p, pages.len());
        let crop = self.books.crops(&base.lib, &self.panes[ix]);
        let key = book_key(&pages, rtl, long, crop);
        if self.panes[ix].ahead_mut().still_wants_book(&key) {
            return;
        }
        let read = pages.clone();
        let turns = |pages: &[Entry]| pages.iter().map(|e| rosier_media::turn::of(&e.path)).collect::<Vec<_>>();
        let turned = turns(&pages);
        let gate = base.gate("prefetch pages");
        let work = gate.hold(async move { decode_pages(&read, rtl, long, crop) });
        run_for(&self.panes[ix], cx, work, move |this, ix, res, cx| {
            if let Ok(r) = res
                && !this.base.settings.save_memory
                && !pages.iter().any(|e| this.base.lib.rewritten(e))
                && turns(&pages) == turned
            {
                let p = &mut this.viewer.panes[ix];
                let evicted = p.keep_book_ready(key, r);
                drop_images(evicted, cx);
            }
        });
    }
}

impl Rosier {
    /// Shows pane `ix`'s book view, if it is in one, from the views decoded
    /// ahead, or decoded now. Returns whether it was a book view.
    pub(super) fn show_book(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        if self.viewer.panes.in_column(&self.base.lib, ix) {
            self.viewer.panes[ix].screen_mut().forget_shown();
            // Stepping back into a book lands on its last page: keep the
            // column within its end.
            self.keep_strip_within(ix, cx);
            return true;
        }
        self.viewer.clear_strip(ix, cx);
        let Some((pages, rtl)) = self.viewer.panes[ix].pages(&self.base.lib).view() else { return false };
        let long = page_long(&self.viewer.panes[ix], pages.len());
        self.viewer.panes[ix].screen_mut().forget_shown();
        let crop = self.viewer.books.crops(&self.base.lib, &self.viewer.panes[ix]);
        let key = book_key(&pages, rtl, long, crop);
        if let Some(r) = self.viewer.panes[ix].ahead_mut().take_book_ready(&key) {
            self.viewer.show_ready(&mut self.base, ix, r, cx);
            self.viewer.panes[ix].screen_mut().forget_shown();
            self.viewer.prefetch_spread(&mut self.base, ix, cx);
            return true;
        }
        let early = self.viewer.early_page.take();
        let background = cx.background_executor().clone();
        let decoded = async move {
            let early = match early {
                Some(first) => first.take(&pages, long, crop).await,
                None => None,
            };
            match early {
                Some(ready) => Ok(ready),
                None => background.spawn(async move { decode_pages(&pages, rtl, long, crop) }).await,
            }
        };
        wait_for(&self.viewer.panes[ix], cx, decoded, |this, ix, res, cx| {
            match res {
                Ok(r) => {
                    this.viewer.show_ready(&mut this.base, ix, r, cx);
                    this.viewer.panes[ix].screen_mut().forget_shown();
                }
                Err(_) => {
                    let name = this.viewer.panes[ix]
                        .current()
                        .and_then(|i| this.base.lib.path(i))
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned());
                    this.viewer.panes[ix].notes_mut().fail(PaneError { reason: "pane.reason_format", name });
                }
            }
            this.viewer.prefetch_spread(&mut this.base, ix, cx);
            cx.notify();
        });
        cx.notify();
        true
    }

    /// Reads, in the background, which pages of the book open in pane `ix` are
    /// wide, all of them.
    ///
    /// The first read stopped after 1.5 s (a large RAR or 7z) and took the rest
    /// as not wide, so a two-page scan late in the book was paired with the
    /// next page. Once read, the pairs and halves are made again, the page on
    /// screen staying where it is.
    pub(super) fn read_wide_pages(
        &mut self,
        path: PathBuf,
        pages: Arc<Vec<String>>,
        known: Vec<bool>,
        cx: &mut Context<Self>,
    ) {
        // Read while the book is open: once no pane holds its page list,
        // the rest is not wanted (a large archive read through to the end
        // for a book left long ago slowed the one being read).
        let open = Arc::downgrade(&pages);
        let list = pages.to_vec();
        drop(pages);
        let work = (path.clone(), open.clone());
        let read =
            async move { rosier_media::book::wide_pages_rest(&work.0, &list, &known, &|| work.1.strong_count() > 0) };
        jobs::run(cx, read, move |this: &mut Self, wide, cx| {
            let (Some(wide), Some(pages)) = (wide, open.upgrade()) else { return };
            // The pane with that book's list: another book, or the same
            // one read again, has its own.
            let same = |p: &Pane| p.reading.book.as_ref().is_some_and(|b| Arc::ptr_eq(b.own_pages(), &pages));
            let Some(ix) = this.viewer.panes.iter().position(same) else { return };
            let before = this.viewer.panes[ix].pages(&this.base.lib).own_pages_shown();
            let Some(book) = this.viewer.panes[ix].reading_mut().book_mut().filter(|b| *b.own_wide() != wide) else {
                return;
            };
            book.learn_wide(wide);
            this.viewer.split_book(&mut this.base, ix);
            // Drawn again only when what is on screen changed: a wide
            // page found further on leaves the view, its scroll and zoom
            // as they are. Kept out of the record if it was opened in
            // private mode, as reading on would keep it.
            let showing = this.viewer.panes[ix]
                .reading
                .book
                .as_ref()
                .is_some_and(|b| this.base.lib.path(b.entry) == Some(path.as_path()));
            if showing && this.viewer.panes[ix].pages(&this.base.lib).own_pages_shown() != before {
                this.reload_current(ix, cx);
            }
            cx.notify();
        });
    }

    /// Shows wide pages as their two halves, or whole again, in every pane
    /// ("Split wide pages" in the book menu).
    pub(crate) fn toggle_split_wide(&mut self, cx: &mut Context<Self>) {
        self.viewer.books.split_wide = !self.viewer.books.split_wide;
        for ix in 0..self.viewer.panes.len() {
            // Only a book on screen read a page at a time: vertical scroll
            // shows wide pages whole either way, and a pane that moved on to
            // a video or a picture keeps the last book's pages but shows
            // something else.
            let p = &self.viewer.panes[ix];
            let paged =
                p.reading.layout.is_some_and(|l| !l.vertical) && p.play.video.is_none() && p.reading.book.is_some();
            if paged {
                self.viewer.split_book(&mut self.base, ix);
                self.reload_current(ix, cx);
            }
        }
        cx.notify();
    }

    /// Shows the pages of pane `ix`'s book without the plain border around them,
    /// or with it again, and remembers it for that book ("Crop margins" in the
    /// book menu). In a folder read as a book it is the setting.
    pub(crate) fn crop_book(&mut self, ix: usize, cx: &mut Context<Self>) {
        let book = self.viewer.panes.get(ix).and_then(|p| p.reading.book.as_ref()).map(|b| b.entry);
        let Some(book) = book else { return self.toggle_crop(cx) };
        let before: Vec<bool> = (0..self.viewer.panes.len())
            .map(|ix| self.viewer.books.crops(&self.base.lib, &self.viewer.panes[ix]))
            .collect();
        let crop = !self.viewer.books.crops(&self.base.lib, &self.viewer.panes[ix]);
        if let Some(marked) = self.base.lib.set_crop(book, crop) {
            self.marked(marked);
        }
        self.show_cropped(&before, cx);
    }

    /// Crops the margins of the books that have nothing said for them, and of
    /// folders read as books, or keeps them ("Crop margins" in the settings).
    pub(crate) fn toggle_crop(&mut self, cx: &mut Context<Self>) {
        let before: Vec<bool> = (0..self.viewer.panes.len())
            .map(|ix| self.viewer.books.crops(&self.base.lib, &self.viewer.panes[ix]))
            .collect();
        self.viewer.books.crop_margins = !self.viewer.books.crop_margins;
        self.show_cropped(&before, cx);
    }

    /// Shows again the panes whose margins changed from `before`.
    fn show_cropped(&mut self, before: &[bool], cx: &mut Context<Self>) {
        // Only pages turned one view at a time: a column in vertical scroll
        // keeps its place, a video plays on.
        for ix in 0..self.viewer.panes.len() {
            let p = &self.viewer.panes[ix];
            let paged = self.viewer.books.crops(&self.base.lib, &self.viewer.panes[ix]) != before[ix]
                && p.reading.layout.is_some_and(|l| !l.vertical)
                && p.play.video.is_none();
            // The same pages again, in private mode or not as they were
            // opened.
            if paged && self.viewer.panes[ix].pages(&self.base.lib).view().is_some() {
                self.reload_current(ix, cx);
            }
        }
        cx.notify();
    }

    /// Bookmarks the page on screen in pane `ix`'s book, or takes away the
    /// bookmark of the pages on screen (D or the ribbon).
    pub(crate) fn toggle_bookmark(&mut self, ix: usize, cx: &mut Context<Self>) {
        // As stars: only pages on screen. Right after a jump, the spread
        // before still shows while the one jumped to loads, and D would
        // mark (or unmark) pages not seen.
        if !self.viewer.panes.pages(&self.base.lib, ix).is_some_and(|p| p.mark_ready()) {
            return;
        }
        let Some(page) = self.viewer.panes.get(ix).and_then(|p| p.reading.bookmark_page()) else { return };
        let Some(book) = &self.viewer.panes[ix].reading.book else { return };
        let b = book.entry;
        let shown: Vec<usize> = match self.viewer.panes[ix].reading.layout {
            Some(l) => l.shown_pages(page, book.len(), &self.viewer.panes[ix].pages(&self.base.lib).alone()),
            None => vec![page],
        };
        // Kept in the book's own page numbers.
        let page = book.own_page(page);
        let mut shown: Vec<usize> = shown.into_iter().map(|k| book.own_page(k)).collect();
        shown.dedup();
        let marks = self.base.lib.bookmarks_of(b);
        let on_screen: Vec<usize> =
            shown.into_iter().filter(|k| marks.is_some_and(|marks| marks.contains(k))).collect();
        let changes: Vec<(usize, bool)> =
            if on_screen.is_empty() { vec![(page, true)] } else { on_screen.into_iter().map(|k| (k, false)).collect() };
        // Through the one writer: in order, so a bookmark set and taken
        // away in quick succession does not come back after a restart.
        if let Some(marked) = self.base.lib.bookmark(b, changes) {
            self.marked(marked);
        }
        cx.notify();
    }

    /// Takes the bookmark off page `page` of pane `ix`'s book.
    pub(crate) fn remove_bookmark(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(b) = self.viewer.panes.get(ix).and_then(|p| p.reading.book.as_ref()).map(|b| b.entry) else { return };
        if let Some(marked) = self.base.lib.bookmark(b, vec![(page, false)]) {
            self.marked(marked);
        }
        cx.notify();
    }

    /// Goes to the view or row of pane `ix`'s book that holds page `page`.
    pub(crate) fn go_to_page(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let (Some(book), Some(l)) = (&p.reading.book, p.reading.layout) else { return };
        let n = book.len();
        if page >= n {
            return;
        }
        let start = if l.vertical {
            let rows = l.rows_in(n, &self.viewer.panes[ix].pages(&self.base.lib).alone());
            rows.start(rows.holding(page))
        } else {
            l.view_start_in(page, &self.viewer.panes[ix].pages(&self.base.lib).alone())
        };
        let p = &mut self.viewer.panes[ix];
        p.reading_mut().stand_at(start, 0.0);
        // A slideshow stopped at the end of a column glides on from here.
        p.reading_mut().column_mut().stopped = false;
        self.load_current(ix, cx);
    }

    /// Goes to page `k` of pane `ix`'s filmstrip. A skipped one shows until
    /// another page does.
    pub(crate) fn go_to_strip_page(&mut self, ix: usize, k: usize, cx: &mut Context<Self>) {
        let Some(own) = self.viewer.panes.get(ix).and_then(|p| p.reading.book.as_ref()).map(|b| b.own_of_all(k)) else {
            return;
        };
        // Without the one looked at before, or the pairs are those with it.
        let peek = self.viewer.panes[ix].pages(&self.base.lib).skips(own).then_some(own);
        self.viewer.peek_at(&mut self.base, ix, peek);
        if let Some(page) = self.viewer.panes[ix].reading.book.as_ref().and_then(|b| b.at_place(k)) {
            self.go_to_page(ix, page, cx);
        }
    }

    /// Cuts pane `ix`'s book again and reads what is on screen. Says whether that is
    /// the page of before, which then stays scrolled as it was.
    pub(crate) fn cut_again_in_place(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        let (before, scroll) = (
            self.viewer.panes[ix].reading.orig_page(self.viewer.panes[ix].reading.page),
            self.viewer.panes[ix].reading.column.scroll,
        );
        self.viewer.cut_again(&mut self.base, ix);
        self.reload_current(ix, cx);
        let p = &mut self.viewer.panes[ix];
        let same = p.reading.orig_page(p.reading.page) == before;
        if same {
            p.reading_mut().column_mut().scroll = scroll;
        }
        same
    }

    /// Leaves the own page `page` of pane `ix`'s book out when pages are turned,
    /// or has it back. The last page left stays. The book's file is not changed.
    pub(crate) fn toggle_skip(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(book) = self.viewer.panes.get(ix).and_then(|p| p.reading.book.as_ref()) else { return };
        let (b, n) = (book.entry, book.own_pages().len());
        let new = || crate::library::BookShift::of(&self.base.lib.entries()[b]);
        let mut shift = self.viewer.panes[ix].pages(&self.base.lib).shift().cloned().unwrap_or_else(new);
        if !shift.toggle_skip(page, n) {
            return;
        }
        let marked = self.base.lib.set_shift(b, shift);
        // Every pane on this book, each staying at its page or the next.
        for k in 0..self.viewer.panes.len() {
            let Some(book) = self.viewer.panes[k].reading_mut().book_mut().filter(|o| o.entry == b) else { continue };
            book.peek(None);
            if !self.cut_again_in_place(k, cx) {
                // The page that came up instead was seen in this mode.
                self.viewer.panes[k].also_seen_in(self.base.saver.private());
            }
        }
        marked.into_iter().for_each(|m| self.marked(m));
    }

    /// Goes to the book's own page `orig` (a bookmark), whichever way its
    /// wide pages are shown.
    pub(crate) fn go_to_orig_page(&mut self, ix: usize, orig: usize, cx: &mut Context<Self>) {
        let place = self.viewer.panes.get(ix).and_then(|p| p.reading.book.as_ref()).and_then(|b| b.place_of_own(orig));
        if let Some(place) = place {
            self.go_to_strip_page(ix, place, cx);
        }
    }

    /// Reads the table of contents of the book at `path`, open with its own
    /// `pages`, in the background. The first page does not wait for it.
    pub(super) fn read_contents(&mut self, path: PathBuf, pages: Arc<Vec<String>>, cx: &mut Context<Self>) {
        jobs::run(cx, async move { rosier_media::book::contents(&path) }, move |this: &mut Self, found, cx| {
            if found.is_empty() {
                return;
            }
            // Every pane with this very reading of the book open.
            for p in this.viewer.panes.iter_mut() {
                if let Some(book) = p.reading_mut().book_mut().filter(|b| Arc::ptr_eq(b.own_pages(), &pages)) {
                    book.learn_contents(found.clone());
                }
            }
            cx.notify();
        });
    }

    /// Moves the pairs of pane `ix`'s spread by a page, from the view on screen
    /// on (Shift+B).
    ///
    /// Its first page is set alone, or, already alone (the cover, a wide page),
    /// the page after it. Pressed again on a page set alone, the page pairs
    /// again.
    pub(crate) fn shift_pages(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let (Some(book), Some(layout)) = (&p.reading.book, p.reading.layout) else { return };
        if !layout.spread {
            return;
        }
        let (b, n, start) = (book.entry, book.len(), p.reading.page);
        let new = || crate::library::BookShift::of(&self.base.lib.entries()[b]);
        let mut shift = self.viewer.panes[ix].pages(&self.base.lib).shift().cloned().unwrap_or_else(new);
        let Some(on) = book.move_pairs(layout, start, &mut shift) else { return };
        self.viewer.panes[ix].reading_mut().turn_to(on);
        let marked = self.base.lib.set_shift(b, shift);
        // Every pane on this book: the view now holding the page it showed.
        let on_book: Vec<usize> = (0..self.viewer.panes.len())
            .filter(|&k| self.viewer.panes[k].reading.book.as_ref().is_some_and(|o| o.entry == b))
            .collect();
        for k in on_book {
            let Some(l) = self.viewer.panes[k].reading.layout else { continue };
            let start = if l.vertical {
                let rows = l.rows_in(n, &self.viewer.panes[k].pages(&self.base.lib).alone());
                rows.start(rows.holding(self.viewer.panes[k].reading.page))
            } else {
                l.view_start_in(self.viewer.panes[k].reading.page, &self.viewer.panes[k].pages(&self.base.lib).alone())
            };
            self.viewer.panes[k].reading_mut().turn_to(start);
            if k != ix {
                self.reload_current(k, cx);
            }
        }
        marked.into_iter().for_each(|m| self.marked(m));
        self.reload_current(ix, cx);
    }

    /// Sets how books open that were never set to another view. One on screen
    /// goes over to it.
    pub(crate) fn set_first_book(&mut self, first: rosier_media::book::FirstBook, cx: &mut Context<Self>) {
        self.base.settings.first_book = first;
        for ix in 0..self.viewer.panes.len() {
            let p = &self.viewer.panes[ix];
            let Some(book) = p.reading.book.as_ref().filter(|b| p.current() == Some(b.entry)) else { continue };
            let path = &self.base.lib.entries()[book.entry].path;
            if self.base.lib.kept.layout_of(path).is_none() {
                let layout = self.base.book_layout(path, book.says());
                self.viewer.panes[ix].reading_mut().read_as(Some(layout));
                self.viewer.split_book(&mut self.base, ix);
                self.reload_current(ix, cx);
            }
        }
        cx.notify();
    }

    /// Lists the pages before pane `ix` shows item `i`, when it is a book, and
    /// sets the book view the folder or book was left in.
    ///
    /// Returns false while a book's pages still have to be listed.
    pub(super) fn open_book(&mut self, ix: usize, i: EntryIx) -> bool {
        // A skipped page that was looked at goes once another is on screen.
        let p = &mut self.viewer.panes[ix];
        let at = p.reading.orig_page(p.reading.page);
        let leaves = p.reading.book.as_ref().is_some_and(|b| b.entry != i);
        if p.reading.book.as_ref().and_then(|b| b.peeked()).is_some_and(|page| page != at) && !leaves {
            self.viewer.peek_at(&mut self.base, ix, None);
        }
        let entry = &self.base.lib.entries()[i];
        let p = &mut self.viewer.panes[ix];
        if entry.kind == Kind::Book {
            let Some(book) = p.reading.book.as_ref().filter(|b| b.entry == i) else {
                // The pages are listed off the UI thread first.
                p.reading_mut().close_book();
                p.reading_mut().read_as(None);
                // Its menus were of the book before.
                self.shell
                    .menus
                    .close_pane_menu_if(|k, menu| k == ix && matches!(menu, PaneMenu::Contents | PaneMenu::Page));
                return false;
            };
            let says = book.says().clone();
            let mut layout = self.base.book_layout(&entry.path, &says);
            let compared = self.viewer.panes.pages(&self.base.lib, ix).and_then(|p| p.compared()).cloned();
            if compared.as_ref().is_some_and(|c| c.alone) {
                (layout.spread, layout.vertical) = (false, false);
            }
            // The page asked for, also one that is skipped.
            let asked = compared.and_then(|c| c.page).filter(|_| !self.viewer.panes[ix].reading.resumed);
            // Or the one it was left at, which may be that one still.
            let p = &self.viewer.panes[ix];
            let left = p
                .reading
                .back_at
                .as_ref()
                .filter(|_| p.reading.compared.is_some() && !p.reading.resumed)
                .map(|b| b.at as usize);
            if let Some(page) = asked.or(left) {
                let peek = self.viewer.panes[ix].pages(&self.base.lib).skips(page).then_some(page);
                self.viewer.peek_at(&mut self.base, ix, peek);
            }
            let p = &mut self.viewer.panes[ix];
            let was = p.reading_mut().read_as(Some(layout));
            // Chosen in another pane on the book. Wide pages are whole in vertical
            // scroll, and their halves follow the reading direction.
            if was.is_some_and(|was| (was.vertical, was.rtl) != (layout.vertical, layout.rtl)) {
                self.viewer.split_book(&mut self.base, ix);
            }
            let p = &mut self.viewer.panes[ix];
            let n = p.reading.book.as_ref().map_or(0, |b| b.len());
            // Entered at its start (not stepped back into from its end):
            // where reading stopped last time.
            p.reading_mut().enter_book(asked, || self.base.lib.resume_book_at(i));
            let page = p.reading.page.min(n.saturating_sub(1));
            let start = layout.view_start_in(page, &self.viewer.panes[ix].pages(&self.base.lib).alone());
            self.viewer.panes[ix].reading_mut().turn_to(start);
        } else {
            p.reading_mut().close_book();
            p.reading_mut().turn_to(0);
            // The pane's own book view, kept across folders; else the one
            // remembered for this folder.
            let of_folder = || entry.path.parent().and_then(|d| self.base.lib.kept.layout_of(d));
            let layout = p.reading.folder_layout.or_else(of_folder);
            p.reading_mut().read_as(layout);
            if self.viewer.panes.pages(&self.base.lib, ix).and_then(|p| p.compared()).is_some_and(|c| c.alone) {
                self.viewer.panes[ix].reading_mut().read_as(None);
            }
            let p = &mut self.viewer.panes[ix];
            // Shuffled and read as pages: in a random order made once.
            let random = p.shuffled() && p.reading.layout.is_some();
            p.list_mut().queue_mut().arrange(random, &mut self.viewer.rng);
            let p = &self.viewer.panes[ix];
            if let Some(l) = p.reading.layout {
                let pos = p.pos;
                let start = l.view_start_in(pos, &self.viewer.panes[ix].pages(&self.base.lib).alone());
                self.viewer.panes[ix].list_mut().go_to(start);
            }
        }
        true
    }

    /// Turns book view on or off for the folder or book in pane `ix`, or gives
    /// it another layout. It is remembered for that folder or book.
    pub(crate) fn set_layout(&mut self, ix: usize, layout: Option<rosier_media::book::Layout>, cx: &mut Context<Self>) {
        if let Some(compared) = self.viewer.panes.get_mut(ix).and_then(|p| p.reading_mut().compared_mut()) {
            compared.alone = false;
        }
        let Some(i) = self.viewer.panes.get(ix).and_then(|p| p.current()) else { return };
        let entry = &self.base.lib.entries()[i];
        let in_book = entry.kind == Kind::Book;
        if !in_book && entry.path.parent().is_none() {
            return;
        }
        // A book is always read as a book: "off" is one page at a time.
        let layout = if in_book {
            Some(layout.unwrap_or(rosier_media::book::Layout {
                spread: false,
                rtl: true,
                vertical: false,
                cover: true,
            }))
        } else {
            layout
        };
        let marked = self.base.lib.set_layout(i, layout);
        // The pane goes on reading folders this way, across folders too.
        if !in_book {
            self.viewer.panes[ix].reading_mut().read_folders_as(layout);
        } else {
            // The halves of wide pages follow the reading direction.
            self.viewer.panes[ix].reading_mut().read_as(layout);
            self.viewer.split_book(&mut self.base, ix);
        }
        marked.into_iter().for_each(|m| self.marked(m));
        // A video has no pages, and started again it lost its tracks and its A-B loop.
        let p = &mut self.viewer.panes[ix];
        if p.play.video.is_some() && !in_book {
            p.reading_mut().read_as(layout);
            let random = p.shuffled() && layout.is_some();
            p.list_mut().queue_mut().arrange(random, &mut self.viewer.rng);
            return cx.notify();
        }
        // The same item in another view, opened in private mode or not as
        // it was.
        self.reload_current(ix, cx);
    }

    /// Turns book view on or off for a folder, or goes between one page and two
    /// for a book (B).
    pub(crate) fn toggle_book(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let next = match (p.reading.book.is_some(), p.reading.layout) {
            (true, Some(l)) => {
                Some(rosier_media::book::Layout { spread: !l.spread || l.vertical, vertical: false, ..l })
            }
            (_, Some(_)) => None,
            // A folder of pictures: two at a time from the first (a book
            // keeps its cover alone).
            (_, None) => {
                let rtl = self.base.settings.first_book.rtl;
                Some(rosier_media::book::Layout { cover: false, rtl, ..Default::default() })
            }
        };
        self.set_layout(ix, next, cx);
    }
}
