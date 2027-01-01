//! Book view, which shows the pages of a book, or a folder's pictures, one or
//! two at a time, with bookmarks and the pairs the user moved.

use crate::library::Library;
use crate::prefs::Settings;
use crate::viewer::Viewer;
use crate::viewer::jobs_on_a_pane::Reader;
use rosier_media::book::Together;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::Context;

use super::decode::decode_pages;
use super::page_long;
use super::work::{run_for, wait_for};
use crate::app::{PaneMenu, Rosier};
use crate::entries::EntryIx;
use crate::jobs;
use crate::pane::{Pane, PaneError, Round};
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
    /// With shuffle on, it goes to the list's next item. Returns whether the
    /// step went round, where the list order cannot tell.
    pub(super) fn step_book(&mut self, lib: &Library, ix: usize, delta: isize) -> Round {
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
                p.list_mut().go_to(pos);
                Some(round)
            }
            None => {
                p.list_mut().step(delta.signum(), &mut self.rng);
                None
            }
        }
    }
}

/// The view the book at `path` was left in, or else the one it opens in the
/// first time. `says` is what the book says about it.
fn book_layout(
    lib: &Library,
    settings: &Settings,
    path: &std::path::Path,
    says: &rosier_media::book::Says,
) -> rosier_media::book::Layout {
    let chosen = lib.kept.layout_of(path);
    chosen.unwrap_or_else(|| rosier_media::book::Layout::of_book(says, settings.first_book))
}

impl Viewer {
    /// How many of book `i`'s first pages pane `ix` has to know the sizes of
    /// before it shows it (see `book::wide_pages`).
    ///
    /// At its start, that is the first page, or the first two when they make a
    /// pair. Further on, the pairs depend on every page before.
    pub(crate) fn sizes_to_open(
        &self,
        lib: &Library,
        settings: &crate::prefs::Settings,
        ix: usize,
        i: EntryIx,
    ) -> usize {
        let (p, path) = (&self.panes[ix], &lib.entries()[i].path);
        let layout = book_layout(lib, settings, path, &Default::default());
        // An EPUB may yet say that its first page is one of a pair.
        let may_pair =
            lib.kept.layout_of(path).is_none() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("epub"));
        if p.reading.page != 0 || p.reading.back_at.is_some() || lib.resume_book_at(i).is_some() || layout.vertical {
            usize::MAX
        } else if layout.spread && (!layout.cover || may_pair) {
            2
        } else {
            1
        }
    }
}

impl Viewer {
    /// Shows wide pages as their two halves, or whole again, in every pane
    /// ("Split wide pages" in the book menu).
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn toggle_split_wide(
        &mut self,
        lib: &mut Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        cx: &mut Context<Rosier>,
    ) {
        self.books.split_wide = !self.books.split_wide;
        for ix in 0..self.panes.len() {
            // Only a book on screen read a page at a time: vertical scroll
            // shows wide pages whole either way, and a pane that moved on to
            // a video or a picture keeps the last book's pages but shows
            // something else.
            let p = &self.panes[ix];
            let paged =
                p.reading.layout.is_some_and(|l| !l.vertical) && p.play.video.is_none() && p.reading.book.is_some();
            if paged {
                self.reader_of(lib, settings, record, nav, ingest, home, window, tagging, ix).split();
                self.opener_of(lib, settings, record, nav, ingest, home, window, tagging, ix).reload(cx);
            }
        }
        cx.notify();
    }

    /// Crops the margins of the books that have nothing said for them, and of
    /// folders read as books, or keeps them ("Crop margins" in the settings).
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn toggle_crop(
        &mut self,
        lib: &mut Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        cx: &mut Context<Rosier>,
    ) {
        let before: Vec<bool> = (0..self.panes.len()).map(|ix| self.books.crops(lib, &self.panes[ix])).collect();
        self.books.crop_margins = !self.books.crop_margins;
        self.show_cropped(lib, settings, record, nav, ingest, home, window, tagging, &before, cx);
    }

    /// Shows again the panes whose margins changed from `before`.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    fn show_cropped(
        &mut self,
        lib: &mut Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        before: &[bool],
        cx: &mut Context<Rosier>,
    ) {
        // Only pages turned one view at a time: a column in vertical scroll
        // keeps its place, a video plays on.
        for ix in 0..self.panes.len() {
            let p = &self.panes[ix];
            let paged = self.books.crops(lib, &self.panes[ix]) != before[ix]
                && p.reading.layout.is_some_and(|l| !l.vertical)
                && p.play.video.is_none();
            // The same pages again, in private mode or not as they were
            // opened.
            if paged && self.panes[ix].pages(lib).view().is_some() {
                self.opener_of(lib, settings, record, nav, ingest, home, window, tagging, ix).reload(cx);
            }
        }
        cx.notify();
    }

    /// How books open that were never set to another view changed. One on screen goes over to it.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn first_book_changed(
        &mut self,
        lib: &mut Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        cx: &mut Context<Rosier>,
    ) {
        for ix in 0..self.panes.len() {
            let p = &self.panes[ix];
            let Some(book) = p.reading.book.as_ref().filter(|b| p.current() == Some(b.entry)) else { continue };
            let path = &lib.entries()[book.entry].path;
            if lib.kept.layout_of(path).is_none() {
                let layout = book_layout(lib, settings, path, book.says());
                self.panes[ix].reading_mut().read_as(Some(layout));
                self.reader_of(lib, settings, record, nav, ingest, home, window, tagging, ix).split();
                self.opener_of(lib, settings, record, nav, ingest, home, window, tagging, ix).reload(cx);
            }
        }
        cx.notify();
    }
}

impl Reader<'_> {
    /// Puts the pages of the pane's book as they are to be shown, in reading
    /// order. The view stays on the same page of the book, the second half of a wide one too.
    ///
    /// Each wide page is cut in two when "Split wide pages" is on (not in
    /// vertical scroll, where a wide page takes the column's width). Otherwise
    /// they are the book's own.
    pub(super) fn split(&mut self) {
        let Some(p) = self.viewer.panes.get(self.ix) else { return };
        let Some(book) = &p.reading.book else { return };
        let page = book.own_page(p.reading.page.min(book.len().saturating_sub(1)));
        // A book that is to open at its end is at no page yet.
        let at = (p.reading.page < book.len()).then(|| p.reading.book_at());
        let layout = p
            .reading
            .layout
            .unwrap_or_else(|| book_layout(self.lib, self.settings, &self.lib.entries()[book.entry].path, book.says()));
        let halves = self.viewer.books.split_wide && !layout.vertical;
        let skipped = self.pages().shift().map_or_default(|s| s.skipped.clone());
        self.pane().reading_mut().cut_book(halves, layout.rtl, &skipped, page);
        if let Some(at) = at {
            self.pane().reading_mut().turn_back_to(at);
        }
    }

    /// Has the skipped page `page` of the pane's book on screen, or none. What
    /// shows stays.
    pub(super) fn peek(&mut self, page: Option<usize>) {
        let Some(book) = self.viewer.panes.get_mut(self.ix).and_then(|p| p.reading_mut().book_mut()) else { return };
        if book.peeked() != page {
            book.peek(page);
            self.cut_again();
        }
    }

    /// Lists the pane's pages anew after one was skipped or came back. It stays
    /// on its page, the second half of a wide one too, or goes to the next.
    fn cut_again(&mut self) {
        self.split();
        // In a column the pages may pair another way now.
        let laid = self.pages().column().laid_out();
        if let Some(top) = laid.map(|laid| laid.rows.start(laid.row)) {
            self.pane().reading_mut().turn_to(top);
        }
    }

    /// Decodes the next view of the pane's book ahead, so turning the page
    /// shows it at once.
    ///
    /// Going back that is the one before, and the one after as well, for
    /// turning round, as a view that was left is not kept.
    pub(crate) fn prefetch_spread(&mut self, cx: &mut Context<Rosier>) {
        #[cfg(feature = "devtools")]
        if crate::optrace::no_prefetch() {
            return;
        }
        if self.settings.save_memory {
            return;
        }
        if self.viewer.panes[self.ix].went_back {
            self.prefetch_view(-1, cx);
        }
        self.prefetch_view(1, cx);
    }

    /// Decodes the view one step (`delta`) from the one the pane shows.
    fn prefetch_view(&mut self, delta: isize, cx: &mut Context<Rosier>) {
        let p = &self.viewer.panes[self.ix];
        let Some(layout) = p.reading.layout else { return };
        let (start, n) = p.place();
        let Some(next) = layout.step_in(start, delta, n, &self.pages().alone()) else {
            return;
        };
        let Some((pages, rtl)) = self.pages().view_at(next) else { return };
        let long = page_long(p, pages.len());
        let crop = self.viewer.books.crops(self.lib, &self.viewer.panes[self.ix]);
        let key = book_key(&pages, rtl, long, crop);
        if self.viewer.panes[self.ix].ahead_mut().still_wants_book(&key) {
            return;
        }
        let read = pages.clone();
        let turns = |pages: &[Entry]| pages.iter().map(|e| rosier_media::turn::of(&e.path)).collect::<Vec<_>>();
        let turned = turns(&pages);
        let gate = crate::probe::gate("prefetch pages");
        let work = gate.hold(async move { decode_pages(&read, rtl, long, crop) });
        run_for(&self.viewer.panes[self.ix], cx, work, move |this, ix, res, _| {
            if let Ok(r) = res
                && !this.base.settings.save_memory
                && !pages.iter().any(|e| this.base.lib.rewritten(e))
                && turns(&pages) == turned
            {
                let p = &mut this.viewer.panes[ix];
                p.ahead_mut().keep_book(key, r);
            }
        });
    }

    /// Shows the pane's book view, if it is in one, from the views decoded
    /// ahead, or decoded now. Returns whether it was a book view.
    pub(super) fn show(&mut self, cx: &mut Context<Rosier>) -> bool {
        if self.viewer.panes.in_column(self.lib, self.ix) {
            self.pane().screen_mut().forget_shown();
            // Stepping back into a book lands on its last page: keep the
            // column within its end.
            self.viewer
                .strip_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .keep_within(cx);
            return true;
        }
        self.pane().reading_mut().column_mut().pages.clear();
        let Some((pages, rtl)) = self.pages().view() else { return false };
        let long = page_long(&self.viewer.panes[self.ix], pages.len());
        self.pane().screen_mut().forget_shown();
        let crop = self.viewer.books.crops(self.lib, &self.viewer.panes[self.ix]);
        let key = book_key(&pages, rtl, long, crop);
        if let Some(r) = self.viewer.panes[self.ix].ahead_mut().take_book_ready(&key) {
            self.viewer
                .opener_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .show_ready(r, cx);
            self.pane().screen_mut().forget_shown();
            self.prefetch_spread(cx);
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
        wait_for(&self.viewer.panes[self.ix], cx, decoded, |this, ix, res, cx| {
            match res {
                Ok(r) => {
                    this.viewer
                        .opener_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .show_ready(r, cx);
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
            this.viewer
                .reader_of(
                    &mut this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &this.base.nav,
                    &mut this.base.ingest,
                    &this.base.home,
                    &mut this.base.window,
                    &mut this.base.tagging,
                    ix,
                )
                .prefetch_spread(cx);
            cx.notify();
        });
        cx.notify();
        true
    }

    /// Shows the pages of the pane's book without the plain border around them,
    /// or with it again, and remembers it for that book ("Crop margins" in the
    /// book menu). In a folder read as a book it is the setting.
    pub(crate) fn crop(&mut self, cx: &mut Context<Rosier>) {
        let book = self.viewer.panes.get(self.ix).and_then(|p| p.reading.book.as_ref()).map(|b| b.entry);
        let Some(book) = book else {
            return self.viewer.toggle_crop(
                self.lib,
                self.settings,
                self.record,
                self.nav,
                self.ingest,
                self.home,
                self.window,
                self.tagging,
                cx,
            );
        };
        let before: Vec<bool> = self.viewer.panes.iter().map(|p| self.viewer.books.crops(self.lib, p)).collect();
        let crop = !self.viewer.books.crops(self.lib, &self.viewer.panes[self.ix]);
        let marked = self.lib.set_crop(book, crop);
        self.record.keep(self.lib, marked, self.ingest.reads_library());
        self.viewer.show_cropped(
            self.lib,
            self.settings,
            self.record,
            self.nav,
            self.ingest,
            self.home,
            self.window,
            self.tagging,
            &before,
            cx,
        );
    }

    /// Bookmarks the page on screen in the pane's book, or takes away the
    /// bookmark of the pages on screen (D or the ribbon).
    pub(crate) fn toggle_bookmark(&mut self, cx: &mut Context<Rosier>) {
        // As stars: only pages on screen. Right after a jump, the spread
        // before still shows while the one jumped to loads, and D would
        // mark (or unmark) pages not seen.
        if !self.viewer.panes.pages(self.lib, self.ix).is_some_and(|p| p.top_drawn()) {
            return;
        }
        let Some(page) = self.viewer.panes.get(self.ix).and_then(|p| p.reading.bookmark_page()) else { return };
        let Some(book) = &self.viewer.panes[self.ix].reading.book else { return };
        let b = book.entry;
        let shown = match self.viewer.panes[self.ix].reading.layout {
            Some(l) => l.shown_pages(page, book.len(), &self.pages().alone()),
            None => Together::one(page),
        };
        // Kept in the book's own page numbers.
        let page = book.own_page(page);
        let mut shown: Vec<usize> = shown.into_iter().map(|k| book.own_page(k)).collect();
        shown.dedup();
        let marks = self.lib.bookmarks_of(b);
        let on_screen: Vec<usize> =
            shown.into_iter().filter(|k| marks.is_some_and(|marks| marks.contains(k))).collect();
        let changes: Vec<(usize, bool)> =
            if on_screen.is_empty() { vec![(page, true)] } else { on_screen.into_iter().map(|k| (k, false)).collect() };
        // Through the one writer: in order, so a bookmark set and taken
        // away in quick succession does not come back after a restart.
        let marked = self.lib.bookmark(b, changes);
        self.record.keep(self.lib, marked, self.ingest.reads_library());
        cx.notify();
    }

    /// Takes the bookmark off page `page` of the pane's book.
    pub(crate) fn remove_bookmark(&mut self, page: usize, cx: &mut Context<Rosier>) {
        let Some(b) = self.viewer.panes.get(self.ix).and_then(|p| p.reading.book.as_ref()).map(|b| b.entry) else {
            return;
        };
        let marked = self.lib.bookmark(b, vec![(page, false)]);
        self.record.keep(self.lib, marked, self.ingest.reads_library());
        cx.notify();
    }

    /// Goes to the view or row of the pane's book that holds page `page`.
    pub(crate) fn go_to_page(&mut self, page: usize, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get(self.ix) else { return };
        let (Some(book), Some(l)) = (&p.reading.book, p.reading.layout) else { return };
        let n = book.len();
        if page >= n {
            return;
        }
        let start = if l.vertical {
            let rows = l.rows_in(n, &self.pages().alone());
            rows.start(rows.holding(page))
        } else {
            l.view_start_in(page, &self.pages().alone())
        };
        let p = self.pane();
        p.reading_mut().stand_at(start, 0.0);
        // A slideshow stopped at the end of a column glides on from here.
        p.reading_mut().column_mut().stopped = false;
        self.viewer
            .opener_of(
                self.lib,
                self.settings,
                self.record,
                self.nav,
                self.ingest,
                self.home,
                self.window,
                self.tagging,
                self.ix,
            )
            .load(cx);
    }

    /// Goes to page `k` of the pane's filmstrip. A skipped one shows until
    /// another page does.
    pub(crate) fn go_to_place(&mut self, k: usize, cx: &mut Context<Rosier>) {
        let Some(own) = self.viewer.panes.get(self.ix).and_then(|p| p.reading.book.as_ref()).map(|b| b.own_of_all(k))
        else {
            return;
        };
        // Without the one looked at before, or the pairs are those with it.
        let peek = self.pages().skips(own).then_some(own);
        self.peek(peek);
        if let Some(page) = self.viewer.panes[self.ix].reading.book.as_ref().and_then(|b| b.at_place(k)) {
            self.go_to_page(page, cx);
        }
    }

    /// Cuts the pane's book again and reads what is on screen. Says whether that is
    /// the page of before, which then stays scrolled as it was.
    pub(crate) fn cut_again_in_place(&mut self, cx: &mut Context<Rosier>) -> bool {
        let (before, scroll) = (
            self.viewer.panes[self.ix].reading.orig_page(self.viewer.panes[self.ix].reading.page),
            self.viewer.panes[self.ix].reading.column.scroll,
        );
        self.cut_again();
        self.viewer
            .opener_of(
                self.lib,
                self.settings,
                self.record,
                self.nav,
                self.ingest,
                self.home,
                self.window,
                self.tagging,
                self.ix,
            )
            .reload(cx);
        let p = self.pane();
        let same = p.reading.orig_page(p.reading.page) == before;
        if same {
            p.reading_mut().column_mut().scroll = scroll;
            // From further down it shows more than from the top of the page.
            self.viewer
                .strip_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .fill(cx);
        }
        same
    }

    /// Leaves the own page `page` of the pane's book out when pages are turned,
    /// or has it back. The last page left stays. The book's file is not changed.
    pub(crate) fn toggle_skip(&mut self, page: usize, cx: &mut Context<Rosier>) {
        let Some(book) = self.viewer.panes.get(self.ix).and_then(|p| p.reading.book.as_ref()) else { return };
        let (b, n) = (book.entry, book.own_pages().len());
        let new = || crate::library::BookShift::of(&self.lib.entries()[b]);
        let mut shift = self.pages().shift().cloned().unwrap_or_else(new);
        if !shift.toggle_skip(page, n) {
            return;
        }
        let marked = self.lib.set_shift(b, shift);
        // Every pane on this book, each staying at its page or the next.
        for k in 0..self.viewer.panes.len() {
            let Some(book) = self.viewer.panes[k].reading_mut().book_mut().filter(|o| o.entry == b) else { continue };
            book.peek(None);
            if !self
                .viewer
                .reader_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    k,
                )
                .cut_again_in_place(cx)
            {
                // The page that came up instead was seen in this mode.
                self.viewer.panes[k].also_seen_in(self.record.private().on());
            }
        }
        self.record.keep(self.lib, marked, self.ingest.reads_library());
    }

    /// Goes to the book's own page `orig` (a bookmark), whichever way its
    /// wide pages are shown.
    pub(crate) fn go_to_orig_page(&mut self, orig: usize, cx: &mut Context<Rosier>) {
        let place =
            self.viewer.panes.get(self.ix).and_then(|p| p.reading.book.as_ref()).and_then(|b| b.place_of_own(orig));
        if let Some(place) = place {
            self.go_to_place(place, cx);
        }
    }

    /// Moves the pairs of the pane's spread by a page, from the view on screen
    /// on (Shift+B).
    ///
    /// Its first page is set alone, or, already alone (the cover, a wide page),
    /// the page after it. Pressed again on a page set alone, the page pairs
    /// again.
    pub(crate) fn shift_pages(&mut self, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get(self.ix) else { return };
        let (Some(book), Some(layout)) = (&p.reading.book, p.reading.layout) else { return };
        if !layout.spread {
            return;
        }
        let (b, n, start) = (book.entry, book.len(), p.reading.page);
        let new = || crate::library::BookShift::of(&self.lib.entries()[b]);
        let mut shift = self.pages().shift().cloned().unwrap_or_else(new);
        let Some(on) = book.move_pairs(layout, start, &mut shift) else { return };
        self.pane().reading_mut().turn_to(on);
        let marked = self.lib.set_shift(b, shift);
        // Every pane on this book: the view now holding the page it showed.
        let on_book: Vec<usize> = (0..self.viewer.panes.len())
            .filter(|&k| self.viewer.panes[k].reading.book.as_ref().is_some_and(|o| o.entry == b))
            .collect();
        for k in on_book {
            let Some(l) = self.viewer.panes[k].reading.layout else { continue };
            let start = if l.vertical {
                let rows = l.rows_in(n, &self.viewer.panes[k].pages(self.lib).alone());
                rows.start(rows.holding(self.viewer.panes[k].reading.page))
            } else {
                l.view_start_in(self.viewer.panes[k].reading.page, &self.viewer.panes[k].pages(self.lib).alone())
            };
            self.viewer.panes[k].reading_mut().turn_to(start);
            if k != self.ix {
                self.viewer
                    .opener_of(
                        self.lib,
                        self.settings,
                        self.record,
                        self.nav,
                        self.ingest,
                        self.home,
                        self.window,
                        self.tagging,
                        k,
                    )
                    .reload(cx);
            }
        }
        self.record.keep(self.lib, marked, self.ingest.reads_library());
        self.viewer
            .opener_of(
                self.lib,
                self.settings,
                self.record,
                self.nav,
                self.ingest,
                self.home,
                self.window,
                self.tagging,
                self.ix,
            )
            .reload(cx);
    }

    /// Lists the pages before the pane shows item `i`, when it is a book, and
    /// sets the book view the folder or book was left in.
    ///
    /// Returns false while a book's pages still have to be listed.
    pub(super) fn open(&mut self, i: EntryIx) -> bool {
        // A skipped page that was looked at goes once another is on screen.
        let p = self.pane();
        let at = p.reading.orig_page(p.reading.page);
        let leaves = p.reading.book.as_ref().is_some_and(|b| b.entry != i);
        if p.reading.book.as_ref().and_then(|b| b.peeked()).is_some_and(|page| page != at) && !leaves {
            self.peek(None);
        }
        let entry = &self.lib.entries()[i];
        let p = &mut self.viewer.panes[self.ix];
        if entry.kind == Kind::Book {
            let Some(book) = p.reading.book.as_ref().filter(|b| b.entry == i) else {
                // The pages are listed off the UI thread first.
                p.reading_mut().close_book();
                p.reading_mut().read_as(None);
                // Its menus were of the book before.
                self.viewer
                    .controls
                    .close_menu_if(|k, menu| k == self.ix && matches!(menu, PaneMenu::Contents | PaneMenu::Page));
                return false;
            };
            let says = book.says().clone();
            let mut layout = book_layout(self.lib, self.settings, &entry.path, &says);
            let compared = self.viewer.panes.pages(self.lib, self.ix).and_then(|p| p.compared()).cloned();
            if compared.as_ref().is_some_and(|c| c.alone) {
                (layout.spread, layout.vertical) = (false, false);
            }
            // The page asked for, also one that is skipped.
            let asked = compared.and_then(|c| c.page).filter(|_| !self.viewer.panes[self.ix].reading.resumed);
            // Or the one it was left at, which may be that one still.
            let p = &self.viewer.panes[self.ix];
            let left = p
                .reading
                .back_at
                .as_ref()
                .filter(|_| p.reading.compared.is_some() && !p.reading.resumed)
                .map(|b| b.at as usize);
            if let Some(page) = asked.or(left) {
                let peek = self.pages().skips(page).then_some(page);
                self.peek(peek);
            }
            let p = self.pane();
            let was = p.reading_mut().read_as(Some(layout));
            // Chosen in another pane on the book. Wide pages are whole in vertical
            // scroll, and their halves follow the reading direction.
            if was.is_some_and(|was| (was.vertical, was.rtl) != (layout.vertical, layout.rtl)) {
                self.split();
            }
            let p = &mut self.viewer.panes[self.ix];
            let n = p.reading.book.as_ref().map_or(0, |b| b.len());
            // Entered at its start (not stepped back into from its end):
            // where reading stopped last time.
            p.reading_mut().enter_book(asked, || self.lib.resume_book_at(i));
            let page = p.reading.page.min(n.saturating_sub(1));
            let start = layout.view_start_in(page, &self.pages().alone());
            self.viewer.panes[self.ix].reading_mut().turn_to(start);
        } else {
            p.reading_mut().close_book();
            p.reading_mut().turn_to(0);
            // The pane's own book view, kept across folders; else the one
            // remembered for this folder.
            let of_folder = || entry.path.parent().and_then(|d| self.lib.kept.layout_of(d));
            let layout = p.reading.folder_layout.or_else(of_folder);
            p.reading_mut().read_as(layout);
            if self.viewer.panes.pages(self.lib, self.ix).and_then(|p| p.compared()).is_some_and(|c| c.alone) {
                self.pane().reading_mut().read_as(None);
            }
            let p = &mut self.viewer.panes[self.ix];
            // Shuffled and read as pages: in a random order made once.
            let random = p.shuffled() && p.reading.layout.is_some();
            p.list_mut().queue_mut().arrange(random, &mut self.viewer.rng);
            let p = &self.viewer.panes[self.ix];
            if let Some(l) = p.reading.layout {
                let pos = p.pos;
                let start = l.view_start_in(pos, &self.pages().alone());
                self.pane().list_mut().go_to(start);
            }
        }
        true
    }

    /// Turns book view on or off for the folder or book in the pane, or gives
    /// it another layout. It is remembered for that folder or book.
    pub(crate) fn set_layout(&mut self, layout: Option<rosier_media::book::Layout>, cx: &mut Context<Rosier>) {
        if let Some(compared) = self.viewer.panes.get_mut(self.ix).and_then(|p| p.reading_mut().compared_mut()) {
            compared.alone = false;
        }
        let Some(i) = self.viewer.panes.get(self.ix).and_then(|p| p.current()) else { return };
        let entry = &self.lib.entries()[i];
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
        let marked = self.lib.set_layout(i, layout);
        // The pane goes on reading folders this way, across folders too.
        if !in_book {
            self.pane().reading_mut().read_folders_as(layout);
        } else {
            // The halves of wide pages follow the reading direction.
            self.pane().reading_mut().read_as(layout);
            self.split();
        }
        self.record.keep(self.lib, marked, self.ingest.reads_library());
        // A video has no pages, and started again it lost its tracks and its A-B loop.
        let p = &mut self.viewer.panes[self.ix];
        if p.play.video.is_some() && !in_book {
            p.reading_mut().read_as(layout);
            let random = p.shuffled() && layout.is_some();
            p.list_mut().queue_mut().arrange(random, &mut self.viewer.rng);
            return cx.notify();
        }
        // The same item in another view, opened in private mode or not as
        // it was.
        self.viewer
            .opener_of(
                self.lib,
                self.settings,
                self.record,
                self.nav,
                self.ingest,
                self.home,
                self.window,
                self.tagging,
                self.ix,
            )
            .reload(cx);
    }

    /// Turns book view on or off for a folder, or goes between one page and two
    /// for a book (B).
    pub(crate) fn toggle(&mut self, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get(self.ix) else { return };
        let next = match (p.reading.book.is_some(), p.reading.layout) {
            (true, Some(l)) => {
                Some(rosier_media::book::Layout { spread: !l.spread || l.vertical, vertical: false, ..l })
            }
            (_, Some(_)) => None,
            // A folder of pictures: two at a time from the first (a book
            // keeps its cover alone).
            (_, None) => {
                let rtl = self.settings.first_book.rtl;
                Some(rosier_media::book::Layout { cover: false, rtl, ..Default::default() })
            }
        };
        self.set_layout(next, cx);
    }
}

/// Reads, in the background, which pages of the book open in pane `ix` are
/// wide, all of them.
///
/// The first read stopped after 1.5 s (a large RAR or 7z) and took the rest
/// as not wide, so a two-page scan late in the book was paired with the
/// next page. Once read, the pairs and halves are made again, the page on
/// screen staying where it is.
pub(super) fn read_wide_pages(path: PathBuf, pages: Arc<Vec<String>>, known: Vec<bool>, cx: &mut Context<Rosier>) {
    // Read while the book is open: once no pane holds its page list,
    // the rest is not wanted (a large archive read through to the end
    // for a book left long ago slowed the one being read).
    let open = Arc::downgrade(&pages);
    let list = pages.to_vec();
    drop(pages);
    let work = (path.clone(), open.clone());
    let read =
        async move { rosier_media::book::wide_pages_rest(&work.0, &list, &known, &|| work.1.strong_count() > 0) };
    jobs::run(cx, read, move |this: &mut Rosier, wide, cx| {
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
        this.viewer
            .reader_of(
                &mut this.base.lib,
                &this.base.settings,
                &mut this.base.record,
                &this.base.nav,
                &mut this.base.ingest,
                &this.base.home,
                &mut this.base.window,
                &mut this.base.tagging,
                ix,
            )
            .split();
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
            this.viewer
                .opener_of(
                    &mut this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &this.base.nav,
                    &mut this.base.ingest,
                    &this.base.home,
                    &mut this.base.window,
                    &mut this.base.tagging,
                    ix,
                )
                .reload(cx);
        }
        cx.notify();
    });
}

/// Reads the table of contents of the book at `path`, open with its own
/// `pages`, in the background. The first page does not wait for it.
pub(super) fn read_contents(path: PathBuf, pages: Arc<Vec<String>>, cx: &mut Context<Rosier>) {
    jobs::run(cx, async move { rosier_media::book::contents(&path) }, move |this: &mut Rosier, found, cx| {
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
