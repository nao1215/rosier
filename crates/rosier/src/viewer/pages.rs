//! Book view, which shows the pages of a book, or a folder's pictures, one or
//! two at a time, with bookmarks and the pairs the user moved.

use crate::library::Library;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{Context, RenderImage};

use super::decode::decode_pages;
use super::page_long;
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

/// How many small pictures of pages are kept before those of closed books go.
const PAGE_PICTURES: usize = 300;

impl crate::viewer::Viewer {
    /// The book's own page numbers (see `OpenBook`) on screen in pane
    /// `ix`, halves of a wide page each counted with their side.
    fn shown_original_pages(&self, lib: &Library, ix: usize) -> Vec<(usize, Option<bool>)> {
        let p = &self.panes[ix];
        let Some(book) = &p.book else { return Vec::new() };
        let shown = match p.layout {
            Some(l) => l.shown_pages(p.page.min(book.len().saturating_sub(1)), book.len(), &self.alone(lib, ix)),
            None => vec![p.page],
        };
        shown.into_iter().map(|k| (book.own_page(k), book.half(k))).collect()
    }

    /// Whether pane `ix` shows pages without the plain border around them, as said
    /// for its book, or for every book that has nothing said for it.
    pub(crate) fn crops(&self, lib: &Library, ix: usize) -> bool {
        let book = self.panes[ix].book.as_ref();
        book.and_then(|b| lib.crop_of(b.entry)).unwrap_or(self.crop_margins)
    }

    /// Which of pane `ix`'s pages stand alone in book view. In a folder that is
    /// anything but a picture (a video plays, a book opens), in a book the wide
    /// pages, those it says stand alone and those the user set alone.
    pub(crate) fn alone<'a>(&'a self, lib: &'a Library, ix: usize) -> impl Fn(usize) -> bool + 'a {
        let p = &self.panes[ix];
        let shift = self.book_shift(lib, ix);
        move |k| match &p.book {
            // One looked at though it is skipped has no page to pair with.
            Some(book) => book.stands_alone(k, shift),
            None => p.items.get(k).and_then(|&i| lib.entries().get(i)).is_none_or(|e| e.kind != Kind::Image),
        }
    }

    /// The pages set alone in pane `ix`'s book, if set for this very file.
    fn book_shift<'a>(&self, lib: &'a Library, ix: usize) -> Option<&'a crate::library::BookShift> {
        lib.shift_of(self.panes[ix].book.as_ref()?.entry)
    }

    /// The bookmarked pages of pane `ix`'s book.
    pub(crate) fn book_bookmarks<'a>(
        &self,
        lib: &'a Library,
        ix: usize,
    ) -> Option<&'a std::collections::BTreeSet<usize>> {
        let book = self.panes.get(ix)?.book.as_ref()?;
        lib.bookmarks_of(book.entry)
    }

    /// Whether a page on screen in pane `ix` is bookmarked.
    pub(crate) fn view_bookmarked(&self, lib: &Library, ix: usize) -> bool {
        let (Some(marks), Some(p)) = (self.book_bookmarks(lib, ix), self.panes.get(ix)) else { return false };
        let (Some(book), Some(l)) = (&p.book, p.layout) else { return false };
        let alone = self.alone(lib, ix);
        l.shown_pages(p.page, book.len(), &alone).iter().any(|&k| marks.contains(&book.own_page(k)))
    }

    /// Whether the pages pane `ix` goes through leave out those skipped in its book
    /// now.
    pub(crate) fn is_cut_as_set(&self, lib: &Library, ix: usize) -> bool {
        let skipped = self.book_shift(lib, ix).map(|s| &s.skipped);
        self.panes[ix].book.as_ref().is_none_or(|b| b.leaves_out(skipped))
    }

    /// Whether pane `ix`'s book skips its own page `page`.
    pub(crate) fn skips(&self, lib: &Library, ix: usize, page: usize) -> bool {
        self.book_shift(lib, ix).is_some_and(|s| s.skipped.contains(&page))
    }

    /// The small picture of the book's own page `page` of pane `ix` in the
    /// bookmark list, once made.
    pub(crate) fn bookmark_thumb(&self, lib: &Library, ix: usize, page: usize) -> Option<Arc<RenderImage>> {
        let book = self.panes.get(ix)?.book.as_ref()?;
        let path = lib.path(book.entry)?.join(book.own_pages().get(page)?);
        self.bookmark_thumbs.get(&path).cloned().flatten()
    }

    /// The line of its table of contents that pane `ix`'s book is at, by the last
    /// page on screen.
    pub(crate) fn chapter_shown(&self, lib: &Library, ix: usize) -> Option<usize> {
        let p = self.panes.get(ix)?;
        let (book, layout) = (p.book.as_ref()?, p.layout?);
        let shown = layout.shown_pages(p.page, book.len(), &self.alone(lib, ix));
        book.chapter_at(book.own_page(shown.into_iter().max()?))
    }

    /// Whether pane `ix`'s book has a page set alone.
    pub(crate) fn book_shifted(&self, lib: &Library, ix: usize) -> bool {
        self.book_shift(lib, ix).is_some_and(|s| !s.pages.is_empty() || !s.paired.is_empty())
    }

    /// Whether pane `ix` reads right to left, which is a book view of pictures
    /// laid out right to left, not scrolled vertically.
    ///
    /// Left then goes on to the next page and right back, and the bar's buttons
    /// follow.
    pub(crate) fn reads_rtl(&self, lib: &Library, ix: usize) -> bool {
        let Some(p) = self.panes.get(ix) else { return false };
        p.layout.is_some_and(|l| l.rtl && !l.vertical)
            && p.video.is_none()
            && (p.book.is_some()
                || p.current().and_then(|i| lib.entries().get(i)).is_some_and(|e| e.kind == Kind::Image))
    }

    /// The step that Left (-1) or Right (1) takes in pane `ix`.
    pub(crate) fn screen_step(&self, lib: &Library, ix: usize, toward_right: bool) -> isize {
        match (toward_right, self.reads_rtl(lib, ix)) {
            (true, false) | (false, true) => 1,
            _ => -1,
        }
    }

    /// The pictures pane `ix` shows side by side in book view, and whether
    /// right to left. None outside book view (and for a video).
    pub(crate) fn book_view(&self, lib: &Library, ix: usize) -> Option<(Vec<Entry>, bool)> {
        let p = &self.panes[ix];
        self.book_view_at(lib, ix, p.place().0)
    }

    /// The pictures of the book view starting at `start` (a page of the
    /// book, or a position in the folder).
    fn book_view_at(&self, lib: &Library, ix: usize, start: usize) -> Option<(Vec<Entry>, bool)> {
        let p = &self.panes[ix];
        let layout = p.layout?;
        if let Some(book) = &p.book {
            let entry = &lib.entries()[book.entry];
            let pics = layout
                .view_in(start, book.len(), &self.alone(lib, ix))
                .into_iter()
                .map(|k| rosier_media::book::page_entry(entry, &book.pages()[k]));
            return Some((pics.collect(), layout.rtl));
        }
        // A shuffled folder still stepping at random (not yet put in a
        // random order, see Pane::unshuffled) shows one picture at a time.
        if p.steps_at_random() {
            return None;
        }
        let first = &lib.entries()[*p.items.get(start)?];
        if first.kind != Kind::Image {
            return None;
        }
        let pics = layout
            .view_in(start, p.items.len(), &self.alone(lib, ix))
            .into_iter()
            .map(|k| lib.entries()[p.items[k]].clone());
        Some((pics.collect(), layout.rtl))
    }
}

impl crate::viewer::Viewer {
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
                p.queue_mut().forget_history();
                p.go_round_to(pos, round);
            }
            None => p.step(delta.signum(), &mut self.rng),
        }
    }

    /// Whether the small picture of the page at `path` is still to be made, which it is
    /// from now on. With many, those of the books that no pane has open go.
    fn wants_page_picture(&mut self, lib: &Library, path: &Path, cx: &mut Context<Rosier>) -> bool {
        if self.bookmark_thumbs.contains_key(path) {
            return false;
        }
        if self.bookmark_thumbs.len() >= PAGE_PICTURES {
            let books = self.panes.iter().filter_map(|p| p.book.as_ref());
            let open: Vec<PathBuf> = books.filter_map(|b| lib.path(b.entry)).map(Path::to_path_buf).collect();
            let gone = self.bookmark_thumbs.extract_if(|page, _| !open.iter().any(|b| page.starts_with(b)));
            drop_images(gone.filter_map(|(_, image)| image).collect(), cx);
        }
        self.bookmark_thumbs.insert(path.to_path_buf(), None);
        true
    }
}

impl crate::app::Base {
    /// The view the book at `path` was left in, or else the one it opens in the
    /// first time. `says` is what the book says about it.
    fn book_layout(&self, path: &std::path::Path, says: &rosier_media::book::Says) -> rosier_media::book::Layout {
        let chosen = self.lib.layout_of(path);
        chosen.unwrap_or_else(|| rosier_media::book::Layout::of_book(says, self.settings.first_book))
    }
}

impl crate::viewer::Viewer {
    /// Puts the pages of pane `ix`'s book as they are to be shown, in reading
    /// order. The view stays on the same page of the book, the second half of a wide one too.
    ///
    /// Each wide page is cut in two when "Split wide pages" is on (not in
    /// vertical scroll, where a wide page takes the column's width). Otherwise
    /// they are the book's own.
    pub(super) fn split_book(&mut self, base: &mut crate::app::Base, ix: usize) {
        let Some(p) = self.panes.get(ix) else { return };
        let Some(book) = &p.book else { return };
        let page = book.own_page(p.page.min(book.len().saturating_sub(1)));
        // A book that is to open at its end is at no page yet.
        let at = (p.page < book.len()).then(|| p.book_at());
        let layout = p.layout.unwrap_or_else(|| base.book_layout(&base.lib.entries()[book.entry].path, book.says()));
        let halves = self.split_wide && !layout.vertical;
        let skipped = self.book_shift(&base.lib, ix).map_or_default(|s| s.skipped.clone());
        self.panes[ix].cut_book(halves, layout.rtl, &skipped, page);
        if let Some(at) = at {
            self.panes[ix].turn_back_to(at);
        }
    }

    /// Has the skipped page `page` of pane `ix`'s book on screen, or none. What
    /// shows stays.
    pub(super) fn peek_at(&mut self, base: &mut crate::app::Base, ix: usize, page: Option<usize>) {
        let Some(book) = self.panes.get_mut(ix).and_then(|p| p.book_mut()) else { return };
        if book.peeked() != page {
            book.peek(page);
            self.cut_again(base, ix);
        }
    }

    /// Lists pane `ix`'s pages anew after one was skipped or came back. It stays
    /// on its page, the second half of a wide one too, or goes to the next.
    fn cut_again(&mut self, base: &mut crate::app::Base, ix: usize) {
        self.split_book(base, ix);
        // In a column the pages may pair another way now.
        if let Some((rows, row, ..)) = self.strip_rows(&base.lib, ix) {
            self.panes[ix].turn_to(rows.start(row));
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
            base.lib.layout_of(path).is_none() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("epub"));
        if p.page != 0 || p.back_at.is_some() || base.lib.resume_book_at(i).is_some() || layout.vertical {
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
    pub(crate) fn prefetch_spread(&mut self, base: &mut crate::app::Base, ix: usize, cx: &mut Context<Rosier>) {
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
    fn prefetch_view(&mut self, base: &mut crate::app::Base, ix: usize, delta: isize, cx: &mut Context<Rosier>) {
        let p = &self.panes[ix];
        let Some(layout) = p.layout else { return };
        let (start, n) = p.place();
        let Some(next) = layout.step_in(start, delta, n, &self.alone(&base.lib, ix)) else { return };
        let Some((pages, rtl)) = self.book_view_at(&base.lib, ix, next) else { return };
        let long = page_long(p, pages.len());
        let crop = self.crops(&base.lib, ix);
        let key = book_key(&pages, rtl, long, crop);
        if self.panes[ix].still_wants_book(&key) {
            return;
        }
        let read = pages.clone();
        let turns = |pages: &[Entry]| pages.iter().map(|e| rosier_media::turn::of(&e.path)).collect::<Vec<_>>();
        let turned = turns(&pages);
        let gate = base.gate_once("prefetch pages");
        let work = gate.hold(async move { decode_pages(&read, rtl, long, crop) });
        self.run_for_pane(ix, cx, work, move |this, ix, res, cx| {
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
        if self.viewer.strip_at(&self.base.lib, ix).is_some() {
            self.viewer.panes[ix].forget_shown();
            // Stepping back into a book lands on its last page: keep the
            // column within its end.
            self.keep_strip_within(ix, cx);
            return true;
        }
        self.viewer.clear_strip(ix, cx);
        let Some((pages, rtl)) = self.viewer.book_view(&self.base.lib, ix) else { return false };
        let long = page_long(&self.viewer.panes[ix], pages.len());
        self.viewer.panes[ix].forget_shown();
        let crop = self.viewer.crops(&self.base.lib, ix);
        let key = book_key(&pages, rtl, long, crop);
        if let Some(r) = self.viewer.panes[ix].take_book_ready(&key) {
            self.show_ready(ix, r, cx);
            self.viewer.panes[ix].forget_shown();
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
        self.viewer.wait_for_pane(ix, cx, decoded, |this, ix, res, cx| {
            match res {
                Ok(r) => {
                    this.show_ready(ix, r, cx);
                    this.viewer.panes[ix].forget_shown();
                }
                Err(_) => {
                    let name = this.viewer.panes[ix]
                        .current()
                        .and_then(|i| this.base.lib.path(i))
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned());
                    this.viewer.panes[ix].fail(PaneError { reason: "pane.reason_format", name });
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
            let same = |p: &Pane| p.book.as_ref().is_some_and(|b| Arc::ptr_eq(b.own_pages(), &pages));
            let Some(ix) = this.viewer.panes.iter().position(same) else { return };
            let before = this.viewer.shown_original_pages(&this.base.lib, ix);
            let Some(book) = this.viewer.panes[ix].book_mut().filter(|b| *b.own_wide() != wide) else { return };
            book.learn_wide(wide);
            this.viewer.split_book(&mut this.base, ix);
            // Drawn again only when what is on screen changed: a wide
            // page found further on leaves the view, its scroll and zoom
            // as they are. Kept out of the record if it was opened in
            // private mode, as reading on would keep it.
            let showing = this.viewer.panes[ix]
                .book
                .as_ref()
                .is_some_and(|b| this.base.lib.path(b.entry) == Some(path.as_path()));
            if showing && this.viewer.shown_original_pages(&this.base.lib, ix) != before {
                this.reload_current(ix, cx);
            }
            cx.notify();
        });
    }

    /// Shows wide pages as their two halves, or whole again, in every pane
    /// ("Split wide pages" in the book menu).
    pub(crate) fn toggle_split_wide(&mut self, cx: &mut Context<Self>) {
        self.viewer.split_wide = !self.viewer.split_wide;
        for ix in 0..self.viewer.panes.len() {
            // Only a book on screen read a page at a time: vertical scroll
            // shows wide pages whole either way, and a pane that moved on to
            // a video or a picture keeps the last book's pages but shows
            // something else.
            let p = &self.viewer.panes[ix];
            let paged = p.layout.is_some_and(|l| !l.vertical) && p.video.is_none() && p.book.is_some();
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
        let book = self.viewer.panes.get(ix).and_then(|p| p.book.as_ref()).map(|b| b.entry);
        let Some(book) = book else { return self.toggle_crop(cx) };
        let before: Vec<bool> = (0..self.viewer.panes.len()).map(|ix| self.viewer.crops(&self.base.lib, ix)).collect();
        let crop = !self.viewer.crops(&self.base.lib, ix);
        if let Some(marked) = self.base.lib.set_crop(book, crop) {
            self.marked(marked);
        }
        self.show_cropped(&before, cx);
    }

    /// Crops the margins of the books that have nothing said for them, and of
    /// folders read as books, or keeps them ("Crop margins" in the settings).
    pub(crate) fn toggle_crop(&mut self, cx: &mut Context<Self>) {
        let before: Vec<bool> = (0..self.viewer.panes.len()).map(|ix| self.viewer.crops(&self.base.lib, ix)).collect();
        self.viewer.crop_margins = !self.viewer.crop_margins;
        self.show_cropped(&before, cx);
    }

    /// Shows again the panes whose margins changed from `before`.
    fn show_cropped(&mut self, before: &[bool], cx: &mut Context<Self>) {
        // Only pages turned one view at a time: a column in vertical scroll
        // keeps its place, a video plays on.
        for ix in 0..self.viewer.panes.len() {
            let p = &self.viewer.panes[ix];
            let paged = self.viewer.crops(&self.base.lib, ix) != before[ix]
                && p.layout.is_some_and(|l| !l.vertical)
                && p.video.is_none();
            // The same pages again, in private mode or not as they were
            // opened.
            if paged && self.viewer.book_view(&self.base.lib, ix).is_some() {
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
        if !self.viewer.mark_ready(&self.base.lib, ix) {
            return;
        }
        let Some(page) = self.viewer.bookmark_page(ix) else { return };
        let Some(book) = &self.viewer.panes[ix].book else { return };
        let b = book.entry;
        let shown: Vec<usize> = match self.viewer.panes[ix].layout {
            Some(l) => l.shown_pages(page, book.len(), &self.viewer.alone(&self.base.lib, ix)),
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
        let Some(b) = self.viewer.panes.get(ix).and_then(|p| p.book.as_ref()).map(|b| b.entry) else { return };
        if let Some(marked) = self.base.lib.bookmark(b, vec![(page, false)]) {
            self.marked(marked);
        }
        cx.notify();
    }

    /// Goes to the view or row of pane `ix`'s book that holds page `page`.
    pub(crate) fn go_to_page(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let (Some(book), Some(l)) = (&p.book, p.layout) else { return };
        let n = book.len();
        if page >= n {
            return;
        }
        let start = if l.vertical {
            let rows = l.rows_in(n, &self.viewer.alone(&self.base.lib, ix));
            rows.start(rows.holding(page))
        } else {
            l.view_start_in(page, &self.viewer.alone(&self.base.lib, ix))
        };
        let p = &mut self.viewer.panes[ix];
        p.stand_at(start, 0.0);
        // A slideshow stopped at the end of a column glides on from here.
        p.column_mut().go_on();
        self.load_current(ix, cx);
    }

    /// Goes to page `k` of pane `ix`'s filmstrip. A skipped one shows until
    /// another page does.
    pub(crate) fn go_to_strip_page(&mut self, ix: usize, k: usize, cx: &mut Context<Self>) {
        let Some(own) = self.viewer.panes.get(ix).and_then(|p| p.book.as_ref()).map(|b| b.own_of_all(k)) else {
            return;
        };
        // Without the one looked at before, or the pairs are those with it.
        let peek = self.viewer.skips(&self.base.lib, ix, own).then_some(own);
        self.viewer.peek_at(&mut self.base, ix, peek);
        if let Some(page) = self.viewer.panes[ix].book.as_ref().and_then(|b| b.at_place(k)) {
            self.go_to_page(ix, page, cx);
        }
    }

    /// Cuts pane `ix`'s book again and reads what is on screen. Says whether that is
    /// the page of before, which then stays scrolled as it was.
    pub(crate) fn cut_again_in_place(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        let (before, scroll) =
            (self.viewer.panes[ix].orig_page(self.viewer.panes[ix].page), self.viewer.panes[ix].column.scroll);
        self.viewer.cut_again(&mut self.base, ix);
        self.reload_current(ix, cx);
        let p = &mut self.viewer.panes[ix];
        let same = p.orig_page(p.page) == before;
        if same {
            p.column_mut().scroll_to(scroll);
        }
        same
    }

    /// Leaves the own page `page` of pane `ix`'s book out when pages are turned,
    /// or has it back. The last page left stays. The book's file is not changed.
    pub(crate) fn toggle_skip(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(book) = self.viewer.panes.get(ix).and_then(|p| p.book.as_ref()) else { return };
        let (b, n) = (book.entry, book.own_pages().len());
        let new = || crate::library::BookShift::of(&self.base.lib.entries()[b]);
        let mut shift = self.viewer.book_shift(&self.base.lib, ix).cloned().unwrap_or_else(new);
        if !shift.toggle_skip(page, n) {
            return;
        }
        let marked = self.base.lib.set_shift(b, shift);
        // Every pane on this book, each staying at its page or the next.
        for k in 0..self.viewer.panes.len() {
            let Some(book) = self.viewer.panes[k].book_mut().filter(|o| o.entry == b) else { continue };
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
        let place = self.viewer.panes.get(ix).and_then(|p| p.book.as_ref()).and_then(|b| b.place_of_own(orig));
        if let Some(place) = place {
            self.go_to_strip_page(ix, place, cx);
        }
    }

    /// Makes the small pictures of pane `ix`'s bookmarked pages for the book
    /// menu, off the UI thread.
    pub(crate) fn make_bookmark_thumbs(&mut self, ix: usize, cx: &mut Context<Self>) {
        let marks: Vec<usize> =
            self.viewer.book_bookmarks(&self.base.lib, ix).map_or_default(|m| m.iter().copied().collect());
        for page in marks {
            self.make_bookmark_thumb(ix, page, cx);
        }
    }

    fn make_bookmark_thumb(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(book) = self.viewer.panes.get(ix).and_then(|p| p.book.as_ref()) else { return };
        let Some(name) = book.own_pages().get(page) else { return };
        let entry = rosier_media::book::page_entry(&self.base.lib.entries()[book.entry], name);
        if !self.viewer.wants_page_picture(&self.base.lib, &entry.path, cx) {
            return;
        }
        // In private mode the picture stays in memory.
        let keep = !self.base.saver.private()
            && !self.viewer.panes[ix].opened_private
            && !self.base.ingest.in_private_source(&self.base.lib, &entry.path);
        jobs::steps(cx, async move |this, cx| Self::make_page_picture(&this, entry, keep, cx).await);
    }

    async fn make_page_picture(this: &gpui::WeakEntity<Self>, page: Entry, keep: bool, cx: &mut gpui::AsyncApp) {
        let work = page.clone();
        let made = async move { crate::thumb::make_kept(&work, 96, keep).ok() };
        let image = cx.background_executor().spawn(made).await.and_then(crate::render_images::to_render_image);
        if let Ok(gate) = this.update(cx, |this, _| this.base.gate_once("page picture")) {
            gate.pass().await;
        }
        let _ = this.update(cx, |this, cx| {
            // Let go of meanwhile, it is made again when it is asked for. That of a book
            // written over since is not the page's.
            let old = this.base.lib.rewritten(&page);
            match this.viewer.bookmark_thumbs.get_mut(&page.path) {
                Some(place) if place.is_none() && !old => *place = image,
                _ => drop_images(image.into_iter().collect(), cx),
            }
            cx.notify();
        });
    }

    /// Reads the table of contents of the book at `path`, open with its own
    /// `pages`, in the background. The first page does not wait for it.
    pub(super) fn read_contents(&mut self, path: PathBuf, pages: Arc<Vec<String>>, cx: &mut Context<Self>) {
        jobs::run(cx, async move { rosier_media::book::contents(&path) }, move |this: &mut Self, found, cx| {
            if found.is_empty() {
                return;
            }
            // Every pane with this very reading of the book open.
            for p in &mut this.viewer.panes {
                if let Some(book) = p.book_mut().filter(|b| Arc::ptr_eq(b.own_pages(), &pages)) {
                    book.learn_contents(found.clone());
                }
            }
            cx.notify();
        });
    }

    /// Has the table of contents of pane `ix`, just opened, show the chapter
    /// being read, and makes the small pictures of its pages, the nearest to it
    /// first, for as long as it is open.
    pub(crate) fn open_contents(&mut self, ix: usize, cx: &mut Context<Self>) {
        let at = self.viewer.chapter_shown(&self.base.lib, ix).unwrap_or(0);
        self.viewer.contents_scroll.scroll_to_item(at);
        let Some(book) = self.viewer.panes.get(ix).and_then(|p| p.book.as_ref()) else { return };
        let mut near: Vec<usize> = (0..book.contents().len()).collect();
        near.sort_by_key(|k| k.abs_diff(at));
        let contents = book.contents().clone();
        jobs::steps(cx, async move |this, cx| {
            for k in near {
                let next = this.update(cx, |this, cx| {
                    let book = this.viewer.panes.get(ix)?.book.as_ref()?;
                    if !this.shell.menus.menu_of(ix, PaneMenu::Contents) || !Arc::ptr_eq(book.contents(), &contents) {
                        return None;
                    }
                    let name = book.own_pages().get(contents[k].page)?;
                    let page = rosier_media::book::page_entry(this.base.lib.entries().get(book.entry)?, name);
                    Some(this.viewer.wants_page_picture(&this.base.lib, &page.path, cx).then_some(page))
                });
                let page = match next {
                    Ok(Some(Some(page))) => page,
                    Ok(Some(None)) => continue,
                    _ => return,
                };
                // Not kept on disk: there can be hundreds.
                Self::make_page_picture(&this, page, false, cx).await;
            }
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
        let (Some(book), Some(layout)) = (&p.book, p.layout) else { return };
        if !layout.spread {
            return;
        }
        let (b, n, start) = (book.entry, book.len(), p.page);
        let new = || crate::library::BookShift::of(&self.base.lib.entries()[b]);
        let mut shift = self.viewer.book_shift(&self.base.lib, ix).cloned().unwrap_or_else(new);
        let Some(on) = book.move_pairs(layout, start, &mut shift) else { return };
        self.viewer.panes[ix].turn_to(on);
        let marked = self.base.lib.set_shift(b, shift);
        // Every pane on this book: the view now holding the page it showed.
        let on_book: Vec<usize> = (0..self.viewer.panes.len())
            .filter(|&k| self.viewer.panes[k].book.as_ref().is_some_and(|o| o.entry == b))
            .collect();
        for k in on_book {
            let Some(l) = self.viewer.panes[k].layout else { continue };
            let start = if l.vertical {
                let rows = l.rows_in(n, &self.viewer.alone(&self.base.lib, k));
                rows.start(rows.holding(self.viewer.panes[k].page))
            } else {
                l.view_start_in(self.viewer.panes[k].page, &self.viewer.alone(&self.base.lib, k))
            };
            self.viewer.panes[k].turn_to(start);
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
            let Some(book) = p.book.as_ref().filter(|b| p.current() == Some(b.entry)) else { continue };
            let path = &self.base.lib.entries()[book.entry].path;
            if self.base.lib.layout_of(path).is_none() {
                let layout = self.base.book_layout(path, book.says());
                self.viewer.panes[ix].read_as(Some(layout));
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
        let at = p.orig_page(p.page);
        let leaves = p.book.as_ref().is_some_and(|b| b.entry != i);
        if p.book.as_ref().and_then(|b| b.peeked()).is_some_and(|page| page != at) && !leaves {
            self.viewer.peek_at(&mut self.base, ix, None);
        }
        let entry = &self.base.lib.entries()[i];
        let p = &mut self.viewer.panes[ix];
        if entry.kind == Kind::Book {
            let Some(book) = p.book.as_ref().filter(|b| b.entry == i) else {
                // The pages are listed off the UI thread first.
                p.close_book();
                p.read_as(None);
                // Its menus were of the book before.
                self.shell
                    .menus
                    .close_pane_menu_if(|k, menu| k == ix && matches!(menu, PaneMenu::Contents | PaneMenu::Page));
                return false;
            };
            let says = book.says().clone();
            let mut layout = self.base.book_layout(&entry.path, &says);
            let compared = self.viewer.compared(&self.base.lib, ix).cloned();
            if compared.as_ref().is_some_and(|c| c.alone) {
                (layout.spread, layout.vertical) = (false, false);
            }
            // The page asked for, also one that is skipped.
            let asked = compared.and_then(|c| c.page).filter(|_| !self.viewer.panes[ix].resumed);
            // Or the one it was left at, which may be that one still.
            let p = &self.viewer.panes[ix];
            let left = p.back_at.as_ref().filter(|_| p.compared.is_some() && !p.resumed).map(|b| b.at as usize);
            if let Some(page) = asked.or(left) {
                let peek = self.viewer.skips(&self.base.lib, ix, page).then_some(page);
                self.viewer.peek_at(&mut self.base, ix, peek);
            }
            let p = &mut self.viewer.panes[ix];
            let was = p.read_in(layout);
            // Chosen in another pane on the book. Wide pages are whole in vertical
            // scroll, and their halves follow the reading direction.
            if was.is_some_and(|was| (was.vertical, was.rtl) != (layout.vertical, layout.rtl)) {
                self.viewer.split_book(&mut self.base, ix);
            }
            let p = &mut self.viewer.panes[ix];
            let n = p.book.as_ref().map_or(0, |b| b.len());
            // Entered at its start (not stepped back into from its end):
            // where reading stopped last time.
            p.enter_book(asked, || self.base.lib.resume_book_at(i));
            let page = p.page.min(n.saturating_sub(1));
            let start = layout.view_start_in(page, &self.viewer.alone(&self.base.lib, ix));
            self.viewer.panes[ix].turn_to(start);
        } else {
            p.close_book();
            p.turn_to(0);
            // The pane's own book view, kept across folders; else the one
            // remembered for this folder.
            let of_folder = || entry.path.parent().and_then(|d| self.base.lib.layout_of(d));
            p.read_as(p.folder_layout.or_else(of_folder));
            if self.viewer.compared(&self.base.lib, ix).is_some_and(|c| c.alone) {
                self.viewer.panes[ix].read_as(None);
            }
            let p = &mut self.viewer.panes[ix];
            // Shuffled and read as pages: in a random order made once.
            let random = p.shuffled() && p.layout.is_some();
            p.queue_mut().arrange(random, &mut self.viewer.rng);
            let p = &self.viewer.panes[ix];
            if let Some(l) = p.layout {
                let pos = p.pos;
                let start = l.view_start_in(pos, &self.viewer.alone(&self.base.lib, ix));
                self.viewer.panes[ix].go_to(start);
            }
        }
        true
    }

    /// Turns book view on or off for the folder or book in pane `ix`, or gives
    /// it another layout. It is remembered for that folder or book.
    pub(crate) fn set_layout(&mut self, ix: usize, layout: Option<rosier_media::book::Layout>, cx: &mut Context<Self>) {
        if let Some(compared) = self.viewer.panes.get_mut(ix).and_then(|p| p.compared_mut()) {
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
            self.viewer.panes[ix].read_folders_as(layout);
        } else {
            // The halves of wide pages follow the reading direction.
            self.viewer.panes[ix].read_as(layout);
            self.viewer.split_book(&mut self.base, ix);
        }
        marked.into_iter().for_each(|m| self.marked(m));
        // A video has no pages, and started again it lost its tracks and its A-B loop.
        let p = &mut self.viewer.panes[ix];
        if p.video.is_some() && !in_book {
            p.read_as(layout);
            let random = p.shuffled() && layout.is_some();
            p.queue_mut().arrange(random, &mut self.viewer.rng);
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
        let next = match (p.book.is_some(), p.layout) {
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

impl crate::viewer::Viewer {
    /// The page of pane `ix`'s book a bookmark goes on, which is the first page
    /// of the view or row on screen.
    fn bookmark_page(&self, ix: usize) -> Option<usize> {
        let p = self.panes.get(ix)?;
        (p.page < p.book.as_ref()?.len()).then_some(p.page)
    }

    /// Whether pane `ix` shows a book with a table of contents.
    pub(crate) fn has_contents(&self, ix: usize) -> bool {
        self.panes.get(ix).and_then(|p| p.book.as_ref()).is_some_and(|b| !b.contents().is_empty())
    }
}
