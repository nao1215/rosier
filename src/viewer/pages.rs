//! Book view, which shows the pages of a book, or a folder's pictures, one or
//! two at a time, with bookmarks and the pairs the user moved.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{Context, RenderImage};

use super::decode::decode_pages;
use super::page_long;
use crate::app::{PaneMenu, Rosier};
use crate::media::{Entry, Kind};
use crate::open_book::OpenBook;
use crate::pane::{Pane, PaneError};
use crate::render_images::drop_images;

/// What a decoded book view shows, as its pages, direction, size and whether
/// its margins are cut.
pub(crate) fn book_key(pages: &[crate::media::Entry], rtl: bool, long: u32, crop: bool) -> crate::pane::BookKey {
    (pages.iter().map(|e| e.path.clone()).collect(), rtl, long, crop)
}

/// How many small pictures of pages are kept before those of closed books go.
const PAGE_PICTURES: usize = 300;

impl Rosier {
    /// Shows pane `ix`'s book view, if it is in one, from the views decoded
    /// ahead, or decoded now. Returns whether it was a book view.
    pub(crate) fn show_book(&mut self, ix: usize, generation: u64, cx: &mut Context<Self>) -> bool {
        if self.strip_at(ix).is_some() {
            self.panes[ix].shown = None;
            // Stepping back into a book lands on its last page: keep the
            // column within its end.
            self.keep_strip_within(ix, cx);
            return true;
        }
        self.clear_strip(ix, cx);
        let Some((pages, rtl)) = self.book_view(ix) else { return false };
        let long = page_long(&self.panes[ix], pages.len());
        self.panes[ix].shown = None;
        let crop = self.crops(ix);
        let key = book_key(&pages, rtl, long, crop);
        if let Some(r) = self.panes[ix].take_book_ready(&key) {
            self.show_ready(ix, r, cx);
            self.panes[ix].shown = None;
            self.prefetch_spread(ix, cx);
            return true;
        }
        let early = self.early_page.take();
        cx.spawn(async move |this, cx| {
            let early = match early {
                Some(first) => first.take(&pages, long, crop).await,
                None => None,
            };
            let res = match early {
                Some(r) => Ok(r),
                None => cx.background_executor().spawn(async move { decode_pages(&pages, rtl, long, crop) }).await,
            };
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else { return };
                match res {
                    Ok(r) => {
                        this.show_ready(ix, r, cx);
                        this.panes[ix].shown = None;
                    }
                    Err(_) => {
                        let name = this.panes[ix]
                            .current()
                            .and_then(|i| this.lib.path(i))
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned());
                        this.panes[ix].error = Some(PaneError { reason: "pane.reason_format", name });
                    }
                }
                this.prefetch_spread(ix, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        true
    }

    /// Puts the pages of pane `ix`'s book as they are to be shown, in reading
    /// order. The view stays on the same page of the book.
    ///
    /// Each wide page is cut in two when "Split wide pages" is on (not in
    /// vertical scroll, where a wide page takes the column's width). Otherwise
    /// they are the book's own.
    pub(crate) fn split_book(&mut self, ix: usize) {
        let Some(p) = self.panes.get(ix) else { return };
        let Some(book) = &p.book else { return };
        let at = book.own_page(p.page.min(book.len().saturating_sub(1)));
        let layout = p.layout.unwrap_or_else(|| self.book_layout(&self.lib.entries[book.entry].path, book.says()));
        let halves = self.split_wide && !layout.vertical;
        let skipped = self.book_shift(ix).map_or_default(|s| s.skipped.clone());
        let p = &mut self.panes[ix];
        let Some(book) = &mut p.book else { return };
        book.cut(halves, layout.rtl, &skipped);
        // Unless it is to open at its end.
        if p.page != usize::MAX {
            p.page = book.shown_page(at);
        }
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
        cx.spawn(async move |this, cx| {
            let work = (path.clone(), open.clone());
            let wide = cx
                .background_executor()
                .spawn(
                    async move { crate::book::wide_pages_rest(&work.0, &list, &known, &|| work.1.strong_count() > 0) },
                )
                .await;
            let (Some(wide), Some(pages)) = (wide, open.upgrade()) else { return };
            let _ = this.update(cx, |this, cx| {
                // The pane with that book's list: another book, or the same
                // one read again, has its own.
                let same = |p: &Pane| p.book.as_ref().is_some_and(|b| Arc::ptr_eq(b.own_pages(), &pages));
                let Some(ix) = this.panes.iter().position(same) else { return };
                let before = this.shown_original_pages(ix);
                let Some(book) = this.panes[ix].book.as_mut().filter(|b| *b.own_wide() != wide) else { return };
                book.learn_wide(wide);
                this.split_book(ix);
                // Drawn again only when what is on screen changed: a wide
                // page found further on leaves the view, its scroll and zoom
                // as they are. Kept out of the record if it was opened in
                // private mode, as reading on would keep it.
                let showing =
                    this.panes[ix].book.as_ref().is_some_and(|b| this.lib.path(b.entry) == Some(path.as_path()));
                if showing && this.shown_original_pages(ix) != before {
                    this.reload_current(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The book's own page numbers (see `OpenBook`) on screen in pane
    /// `ix`, halves of a wide page each counted with their side.
    pub(super) fn shown_original_pages(&self, ix: usize) -> Vec<(usize, Option<bool>)> {
        let p = &self.panes[ix];
        let Some(book) = &p.book else { return Vec::new() };
        let shown = match p.layout {
            Some(l) => l.shown_pages(p.page.min(book.len().saturating_sub(1)), book.len(), &self.alone(ix)),
            None => vec![p.page],
        };
        shown.into_iter().map(|k| (book.own_page(k), book.half(k))).collect()
    }

    /// Shows wide pages as their two halves, or whole again, in every pane
    /// ("Split wide pages" in the book menu).
    pub(crate) fn toggle_split_wide(&mut self, cx: &mut Context<Self>) {
        self.split_wide = !self.split_wide;
        for ix in 0..self.panes.len() {
            // Only a book on screen read a page at a time: vertical scroll
            // shows wide pages whole either way, and a pane that moved on to
            // a video or a picture keeps the last book's pages but shows
            // something else.
            let p = &self.panes[ix];
            let paged = p.layout.is_some_and(|l| !l.vertical) && p.video.is_none() && p.book.is_some();
            if paged {
                self.split_book(ix);
                self.reload_current(ix, cx);
            }
        }
        cx.notify();
    }

    /// Whether pane `ix` shows pages without the plain border around them, as said
    /// for its book, or for every book that has nothing said for it.
    pub(crate) fn crops(&self, ix: usize) -> bool {
        let book = self.panes[ix].book.as_ref().and_then(|b| self.lib.path(b.entry));
        book.and_then(|path| self.lib.crops.get(path)).copied().unwrap_or(self.crop_margins)
    }

    /// Shows the pages of pane `ix`'s book without the plain border around them,
    /// or with it again, and remembers it for that book ("Crop margins" in the
    /// book menu). In a folder read as a book it is the setting.
    pub(crate) fn crop_book(&mut self, ix: usize, cx: &mut Context<Self>) {
        let book = self.panes.get(ix).and_then(|p| p.book.as_ref()).map(|b| b.entry);
        let Some(path) = book.and_then(|b| self.lib.path(b)).map(PathBuf::from) else {
            self.toggle_crop(cx);
            return;
        };
        let before: Vec<bool> = (0..self.panes.len()).map(|ix| self.crops(ix)).collect();
        let crop = !self.crops(ix);
        self.lib.crops.set(&path, Some(crop));
        self.save(crate::app::Mark::Crop(path, crop));
        self.show_cropped(&before, cx);
    }

    /// Crops the margins of the books that have nothing said for them, and of
    /// folders read as books, or keeps them ("Crop margins" in the settings).
    pub(crate) fn toggle_crop(&mut self, cx: &mut Context<Self>) {
        let before: Vec<bool> = (0..self.panes.len()).map(|ix| self.crops(ix)).collect();
        self.crop_margins = !self.crop_margins;
        self.show_cropped(&before, cx);
    }

    /// Shows again the panes whose margins changed from `before`.
    fn show_cropped(&mut self, before: &[bool], cx: &mut Context<Self>) {
        // Only pages turned one view at a time: a column in vertical scroll
        // keeps its place, a video plays on.
        for ix in 0..self.panes.len() {
            let p = &self.panes[ix];
            let paged = self.crops(ix) != before[ix] && p.layout.is_some_and(|l| !l.vertical) && p.video.is_none();
            // The same pages again, in private mode or not as they were
            // opened.
            if paged && self.book_view(ix).is_some() {
                self.reload_current(ix, cx);
            }
        }
        cx.notify();
    }

    /// Steps past either end of the book in pane `ix`, to the next or previous
    /// volume of its folder by name, whatever order the list is in (see
    /// `pane::book_step`).
    ///
    /// With shuffle on, it goes to the list's next item. It notes on the pane
    /// whether the step went round, as the list order cannot tell.
    pub(super) fn step_book(&mut self, ix: usize, delta: isize) {
        let p = &self.panes[ix];
        let step = (!p.shuffled())
            .then(|| {
                let paths: Option<Vec<&std::path::Path>> = p.items.iter().map(|&i| self.lib.path(i)).collect();
                crate::pane::book_step(p.pos, &paths?, delta > 0)
            })
            .flatten();
        let p = &mut self.panes[ix];
        match step {
            Some((pos, round)) => {
                p.forget_shuffle_history();
                p.go_to(pos);
                p.went_round = Some(round);
            }
            None => p.step(delta.signum(), &mut self.rng),
        }
    }

    /// Which of pane `ix`'s pages stand alone in book view. In a folder that is
    /// anything but a picture (a video plays, a book opens), in a book the wide
    /// pages, those it says stand alone and those the user set alone.
    pub(crate) fn alone(&self, ix: usize) -> impl Fn(usize) -> bool + '_ {
        let p = &self.panes[ix];
        let shift = self.book_shift(ix);
        move |k| match &p.book {
            // One looked at though it is skipped has no page to pair with.
            Some(book) => book.is_wide(k) || set_alone(book, k, shift) || book.peeked() == Some(book.own_page(k)),
            None => p.items.get(k).and_then(|&i| self.lib.entries.get(i)).is_none_or(|e| e.kind != Kind::Image),
        }
    }

    /// The pages set alone in pane `ix`'s book, if set for this very file.
    pub(super) fn book_shift(&self, ix: usize) -> Option<&crate::library::BookShift> {
        let e = self.lib.entries.get(self.panes[ix].book.as_ref()?.entry)?;
        self.lib.shifts.get(&e.path).filter(|s| (s.size, s.mtime, s.mtime_ns) == (e.size, e.mtime, e.mtime_ns))
    }

    /// The page of pane `ix`'s book a bookmark goes on, which is the first page
    /// of the view or row on screen.
    pub(crate) fn bookmark_page(&self, ix: usize) -> Option<usize> {
        let p = self.panes.get(ix)?;
        (p.page < p.book.as_ref()?.len()).then_some(p.page)
    }

    /// The bookmarked pages of pane `ix`'s book.
    pub(crate) fn book_bookmarks(&self, ix: usize) -> Option<&std::collections::BTreeSet<usize>> {
        let book = self.panes.get(ix)?.book.as_ref()?;
        self.lib.bookmarks.get(self.lib.path(book.entry)?)
    }

    /// Whether a page on screen in pane `ix` is bookmarked.
    pub(crate) fn view_bookmarked(&self, ix: usize) -> bool {
        let (Some(marks), Some(p)) = (self.book_bookmarks(ix), self.panes.get(ix)) else { return false };
        let (Some(book), Some(l)) = (&p.book, p.layout) else { return false };
        let alone = self.alone(ix);
        l.shown_pages(p.page, book.len(), &alone).iter().any(|&k| marks.contains(&book.own_page(k)))
    }

    /// Bookmarks the page on screen in pane `ix`'s book, or takes away the
    /// bookmark of the pages on screen (D or the ribbon).
    pub(crate) fn toggle_bookmark(&mut self, ix: usize, cx: &mut Context<Self>) {
        // As stars: only pages on screen. Right after a jump, the spread
        // before still shows while the one jumped to loads, and D would
        // mark (or unmark) pages not seen.
        if !self.mark_ready(ix) {
            return;
        }
        let Some(page) = self.bookmark_page(ix) else { return };
        let Some(book) = &self.panes[ix].book else { return };
        let path = self.lib.entries[book.entry].path.clone();
        let shown: Vec<usize> = match self.panes[ix].layout {
            Some(l) => l.shown_pages(page, book.len(), &self.alone(ix)),
            None => vec![page],
        };
        // Kept in the book's own page numbers.
        let page = book.own_page(page);
        let mut shown: Vec<usize> = shown.into_iter().map(|k| book.own_page(k)).collect();
        shown.dedup();
        let mut marks = self.lib.bookmarks.get(&path).cloned().unwrap_or_default();
        let on_screen: Vec<usize> = shown.into_iter().filter(|k| marks.contains(k)).collect();
        let changes: Vec<(usize, bool)> =
            if on_screen.is_empty() { vec![(page, true)] } else { on_screen.into_iter().map(|k| (k, false)).collect() };
        for &(k, on) in &changes {
            if on {
                marks.insert(k);
            } else {
                marks.remove(&k);
            }
        }
        self.lib.bookmarks.set(&path, (!marks.is_empty()).then_some(marks));
        // Through the one writer: in order, so a bookmark set and taken
        // away in quick succession does not come back after a restart.
        self.save(crate::app::Mark::Bookmarks(path, changes));
        cx.notify();
    }

    /// Takes the bookmark off page `page` of pane `ix`'s book.
    pub(crate) fn remove_bookmark(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(b) = self.panes.get(ix).and_then(|p| p.book.as_ref()).map(|b| b.entry) else { return };
        let path = self.lib.entries[b].path.clone();
        if let Some(mut marks) = self.lib.bookmarks.get(&path).cloned() {
            marks.remove(&page);
            self.lib.bookmarks.set(&path, (!marks.is_empty()).then_some(marks));
        }
        self.save(crate::app::Mark::Bookmarks(path, vec![(page, false)]));
        cx.notify();
    }

    /// Goes to the view or row of pane `ix`'s book that holds page `page`.
    pub(crate) fn go_to_page(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get(ix) else { return };
        let (Some(book), Some(l)) = (&p.book, p.layout) else { return };
        let n = book.len();
        if page >= n {
            return;
        }
        let start = if l.vertical {
            let rows = l.rows_in(n, &self.alone(ix));
            rows.start(rows.holding(page))
        } else {
            l.view_start_in(page, &self.alone(ix))
        };
        let p = &mut self.panes[ix];
        p.page = start;
        p.column.scroll = 0.0;
        // A slideshow stopped at the end of a column glides on from here.
        p.column.stopped = false;
        self.load_current(ix, cx);
    }

    /// Goes to page `k` of pane `ix`'s filmstrip. A skipped one shows until
    /// another page does.
    pub(crate) fn go_to_strip_page(&mut self, ix: usize, k: usize, cx: &mut Context<Self>) {
        let Some(own) = self.panes.get(ix).and_then(|p| p.book.as_ref()).map(|b| b.own_of_all(k)) else { return };
        // Without the one looked at before, or the pairs are those with it.
        self.peek_at(ix, self.skips(ix, own).then_some(own));
        if let Some(page) = self.panes[ix].book.as_ref().and_then(|b| b.at_place(k)) {
            self.go_to_page(ix, page, cx);
        }
    }

    /// Has the skipped page `page` of pane `ix`'s book on screen, or none. What
    /// shows stays.
    pub(super) fn peek_at(&mut self, ix: usize, page: Option<usize>) {
        let Some(book) = self.panes.get_mut(ix).and_then(|p| p.book.as_mut()) else { return };
        if book.peeked() != page {
            book.peek(page);
            self.cut_again(ix);
        }
    }

    /// Lists pane `ix`'s pages anew after one was skipped or came back. It stays
    /// on its page, the second half of a wide one too, or goes to the next.
    pub(crate) fn cut_again(&mut self, ix: usize) {
        let at = self.panes[ix].book_at();
        self.split_book(ix);
        let p = &mut self.panes[ix];
        p.page = p.page_back_at(at);
        // In a column the pages may pair another way now.
        if let Some((rows, row, ..)) = self.strip_rows(ix) {
            self.panes[ix].page = rows.start(row);
        }
    }

    /// Cuts pane `ix`'s book again and reads what is on screen. Says whether that is
    /// the page of before, which then stays scrolled as it was.
    pub(crate) fn cut_again_in_place(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        let (before, scroll) = (self.panes[ix].orig_page(self.panes[ix].page), self.panes[ix].column.scroll);
        self.cut_again(ix);
        self.reload_current(ix, cx);
        let p = &mut self.panes[ix];
        let same = p.orig_page(p.page) == before;
        if same {
            p.column.scroll = scroll;
        }
        same
    }

    /// Whether the pages pane `ix` goes through leave out those skipped in its book
    /// now.
    pub(crate) fn is_cut_as_set(&self, ix: usize) -> bool {
        let skipped = self.book_shift(ix).map(|s| &s.skipped);
        self.panes[ix].book.as_ref().is_none_or(|b| b.leaves_out(skipped))
    }

    /// Whether pane `ix`'s book skips its own page `page`.
    pub(crate) fn skips(&self, ix: usize, page: usize) -> bool {
        self.book_shift(ix).is_some_and(|s| s.skipped.contains(&page))
    }

    /// Leaves the own page `page` of pane `ix`'s book out when pages are turned,
    /// or has it back. The last page left stays. The book's file is not changed.
    pub(crate) fn toggle_skip(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(book) = self.panes.get(ix).and_then(|p| p.book.as_ref()) else { return };
        let (b, n) = (book.entry, book.own_pages().len());
        let e = &self.lib.entries[b];
        let (path, size, mtime, mtime_ns) = (e.path.clone(), e.size, e.mtime, e.mtime_ns);
        let new = crate::library::BookShift { size, mtime, mtime_ns, ..Default::default() };
        let was = self.book_shift(ix).cloned().unwrap_or(new);
        let mut shift = was.clone();
        if !shift.skipped.remove(&page) {
            shift.skipped.insert(page);
        }
        if shift.skipped.iter().filter(|&&k| k < n).count() >= n {
            return;
        }
        self.lib.shifts.set(&path, Some(shift.clone()));
        // Every pane on this book, each staying at its page or the next.
        for k in 0..self.panes.len() {
            let Some(book) = self.panes[k].book.as_mut().filter(|o| o.entry == b) else { continue };
            book.peek(None);
            if !self.cut_again_in_place(k, cx) {
                // The page that came up instead was seen in this mode.
                self.panes[k].opened_private |= self.private;
            }
        }
        self.save(crate::app::Mark::Shift(path, was, shift));
    }

    /// Goes to the book's own page `orig` (a bookmark), whichever way its
    /// wide pages are shown.
    pub(crate) fn go_to_orig_page(&mut self, ix: usize, orig: usize, cx: &mut Context<Self>) {
        let place = self.panes.get(ix).and_then(|p| p.book.as_ref()).and_then(|b| b.place_of_own(orig));
        if let Some(place) = place {
            self.go_to_strip_page(ix, place, cx);
        }
    }

    /// The small picture of the book's own page `page` of pane `ix` in the
    /// bookmark list, once made.
    pub(crate) fn bookmark_thumb(&self, ix: usize, page: usize) -> Option<Arc<RenderImage>> {
        let book = self.panes.get(ix)?.book.as_ref()?;
        let path = self.lib.path(book.entry)?.join(book.own_pages().get(page)?);
        self.bookmark_thumbs.get(&path).cloned().flatten()
    }

    /// Makes the small pictures of pane `ix`'s bookmarked pages for the book
    /// menu, off the UI thread.
    pub(crate) fn make_bookmark_thumbs(&mut self, ix: usize, cx: &mut Context<Self>) {
        let marks: Vec<usize> = self.book_bookmarks(ix).map_or_default(|m| m.iter().copied().collect());
        for page in marks {
            self.make_bookmark_thumb(ix, page, cx);
        }
    }

    pub(super) fn make_bookmark_thumb(&mut self, ix: usize, page: usize, cx: &mut Context<Self>) {
        let Some(book) = self.panes.get(ix).and_then(|p| p.book.as_ref()) else { return };
        let Some(name) = book.own_pages().get(page) else { return };
        let entry = crate::book::page_entry(&self.lib.entries[book.entry], name);
        if !self.wants_page_picture(&entry.path, cx) {
            return;
        }
        // In private mode the picture stays in memory.
        let keep = !self.private && !self.panes[ix].opened_private && !self.in_private_source(&entry.path);
        cx.spawn(async move |this, cx| {
            Self::make_page_picture(&this, entry, keep, cx).await;
        })
        .detach();
    }

    /// Whether the small picture of the page at `path` is still to be made, which it is
    /// from now on. With many, those of the books that no pane has open go.
    fn wants_page_picture(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        if self.bookmark_thumbs.contains_key(path) {
            return false;
        }
        if self.bookmark_thumbs.len() >= PAGE_PICTURES {
            let books = self.panes.iter().filter_map(|p| p.book.as_ref());
            let open: Vec<PathBuf> = books.filter_map(|b| self.lib.path(b.entry)).map(Path::to_path_buf).collect();
            let gone = self.bookmark_thumbs.extract_if(|page, _| !open.iter().any(|b| page.starts_with(b)));
            drop_images(gone.filter_map(|(_, image)| image).collect(), cx);
        }
        self.bookmark_thumbs.insert(path.to_path_buf(), None);
        true
    }

    async fn make_page_picture(this: &gpui::WeakEntity<Self>, page: Entry, keep: bool, cx: &mut gpui::AsyncApp) {
        let work = page.clone();
        let made = async move { crate::thumb::make_kept(&work, 96, keep).ok() };
        let image = cx.background_executor().spawn(made).await.and_then(crate::render_images::to_render_image);
        if let Ok(gate) = this.update(cx, |this, _| this.gate_once("page picture")) {
            gate.pass().await;
        }
        let _ = this.update(cx, |this, cx| {
            // Let go of meanwhile, it is made again when it is asked for. That of a book
            // written over since is not the page's.
            let old = this.lib.rewritten(&page);
            match this.bookmark_thumbs.get_mut(&page.path) {
                Some(place) if place.is_none() && !old => *place = image,
                _ => drop_images(image.into_iter().collect(), cx),
            }
            cx.notify();
        });
    }

    /// Reads the table of contents of the book at `path`, open with its own
    /// `pages`, in the background. The first page does not wait for it.
    pub(super) fn read_contents(&mut self, path: PathBuf, pages: Arc<Vec<String>>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx.background_executor().spawn(async move { crate::book::contents(&path) }).await;
            if found.is_empty() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                // Every pane with this very reading of the book open.
                for p in &mut this.panes {
                    if let Some(book) = p.book.as_mut().filter(|b| Arc::ptr_eq(b.own_pages(), &pages)) {
                        book.learn_contents(found.clone());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether pane `ix` shows a book with a table of contents.
    pub(crate) fn has_contents(&self, ix: usize) -> bool {
        self.panes.get(ix).and_then(|p| p.book.as_ref()).is_some_and(|b| !b.contents().is_empty())
    }

    /// The line of its table of contents that pane `ix`'s book is at, by the last
    /// page on screen.
    pub(crate) fn chapter_shown(&self, ix: usize) -> Option<usize> {
        let p = self.panes.get(ix)?;
        let (book, layout) = (p.book.as_ref()?, p.layout?);
        let shown = layout.shown_pages(p.page, book.len(), &self.alone(ix));
        book.chapter_at(book.own_page(shown.into_iter().max()?))
    }

    /// Has the table of contents of pane `ix`, just opened, show the chapter
    /// being read, and makes the small pictures of its pages, the nearest to it
    /// first, for as long as it is open.
    pub(crate) fn open_contents(&mut self, ix: usize, cx: &mut Context<Self>) {
        let at = self.chapter_shown(ix).unwrap_or(0);
        self.contents_scroll.scroll_to_item(at);
        let Some(book) = self.panes.get(ix).and_then(|p| p.book.as_ref()) else { return };
        let mut near: Vec<usize> = (0..book.contents().len()).collect();
        near.sort_by_key(|k| k.abs_diff(at));
        let contents = book.contents().clone();
        cx.spawn(async move |this, cx| {
            for k in near {
                let next = this.update(cx, |this, cx| {
                    let book = this.panes.get(ix)?.book.as_ref()?;
                    if !this.menu_of(ix, PaneMenu::Contents) || !Arc::ptr_eq(book.contents(), &contents) {
                        return None;
                    }
                    let name = book.own_pages().get(contents[k].page)?;
                    let page = crate::book::page_entry(this.lib.entries.get(book.entry)?, name);
                    Some(this.wants_page_picture(&page.path, cx).then_some(page))
                });
                let page = match next {
                    Ok(Some(Some(page))) => page,
                    Ok(Some(None)) => continue,
                    _ => return,
                };
                // Not kept on disk: there can be hundreds.
                Self::make_page_picture(&this, page, false, cx).await;
            }
        })
        .detach();
    }

    /// Whether pane `ix`'s book has a page set alone.
    pub(crate) fn book_shifted(&self, ix: usize) -> bool {
        self.book_shift(ix).is_some_and(|s| !s.pages.is_empty() || !s.paired.is_empty())
    }

    /// Moves the pairs of pane `ix`'s spread by a page, from the view on screen
    /// on (Shift+B).
    ///
    /// Its first page is set alone, or, already alone (the cover, a wide page),
    /// the page after it. Pressed again on a page set alone, the page pairs
    /// again.
    pub(crate) fn shift_pages(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get(ix) else { return };
        let (Some(book), Some(layout)) = (&p.book, p.layout) else { return };
        if !layout.spread {
            return;
        }
        let (b, n, start) = (book.entry, book.len(), p.page);
        let e = &self.lib.entries[b];
        let (path, size, mtime, mtime_ns) = (e.path.clone(), e.size, e.mtime, e.mtime_ns);
        let new = crate::library::BookShift { size, mtime, mtime_ns, ..Default::default() };
        let was = self.book_shift(ix).cloned().unwrap_or(new);
        let mut shift = was.clone();
        let shown = {
            let alone = self.alone(ix);
            layout.shown_pages(start, n, &alone)
        };
        // On a page alone (the cover, a wide page) the first pair after it
        // is the one that moves.
        let mut page = start;
        if shown.len() == 1 && (book.is_wide(start) || !set_alone(book, start, Some(&shift))) {
            let alone = self.alone(ix);
            page = start + 1;
            while page < n && layout.shown_pages(page, n, &alone).len() < 2 {
                page += 1;
            }
        }
        if page >= n {
            return;
        }
        // Kept in the book's own page numbers.
        let half = |k: usize| book.half(k).is_some();
        let own = |k: usize| book.own_page(k);
        let (at, page) = (page, own(page));
        let says = &book.says().alone;
        // Those of the pair on screen that the book has alone, by their place.
        let pair = if shown.len() == 2 { shown } else { Vec::new() };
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
                let alone = |k: usize| book.is_wide(k) || set_alone(book, k, Some(&shift));
                if layout.view_start_in(at, &alone) == at && layout.view_in(at, n, &alone).len() == 1 {
                    shift.paired.insert(own(next));
                }
            }
        } else if !shift.pages.remove(&page) {
            shift.pages.insert(page);
        }
        self.panes[ix].page = on;
        self.lib.shifts.set(&path, Some(shift.clone()));
        // Every pane on this book: the view now holding the page it showed.
        let on_book: Vec<usize> =
            (0..self.panes.len()).filter(|&k| self.panes[k].book.as_ref().is_some_and(|o| o.entry == b)).collect();
        for k in on_book {
            let Some(l) = self.panes[k].layout else { continue };
            let start = if l.vertical {
                let rows = l.rows_in(n, &self.alone(k));
                rows.start(rows.holding(self.panes[k].page))
            } else {
                l.view_start_in(self.panes[k].page, &self.alone(k))
            };
            self.panes[k].page = start;
            if k != ix {
                self.reload_current(k, cx);
            }
        }
        self.save(crate::app::Mark::Shift(path, was, shift));
        self.reload_current(ix, cx);
    }

    /// How many of book `i`'s first pages pane `ix` has to know the sizes of
    /// before it shows it (see `book::wide_pages`).
    ///
    /// At its start, that is the first page, or the first two when they make a
    /// pair. Further on, the pairs depend on every page before.
    pub(crate) fn sizes_to_open(&self, ix: usize, i: usize) -> usize {
        let (p, path) = (&self.panes[ix], &self.lib.entries[i].path);
        let layout = self.book_layout(path, &Default::default());
        // An EPUB may yet say that its first page is one of a pair.
        let may_pair =
            !self.lib.layouts.contains_key(path) && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("epub"));
        if p.page != 0 || p.back_at.is_some() || self.lib.resume_page(i).is_some() || layout.vertical {
            usize::MAX
        } else if layout.spread && (!layout.cover || may_pair) {
            2
        } else {
            1
        }
    }

    /// The view the book at `path` was left in, or else the one it opens in the
    /// first time. `says` is what the book says about it.
    fn book_layout(&self, path: &std::path::Path, says: &crate::book::Says) -> crate::book::Layout {
        let chosen = self.lib.layouts.get(path).copied();
        chosen.unwrap_or_else(|| crate::book::Layout::of_book(says, self.settings.first_book))
    }

    /// Sets how books open that were never set to another view. One on screen
    /// goes over to it.
    pub(crate) fn set_first_book(&mut self, first: crate::prefs::FirstBook, cx: &mut Context<Self>) {
        self.settings.first_book = first;
        for ix in 0..self.panes.len() {
            let p = &self.panes[ix];
            let Some(book) = p.book.as_ref().filter(|b| p.current() == Some(b.entry)) else { continue };
            let path = &self.lib.entries[book.entry].path;
            if !self.lib.layouts.contains_key(path) {
                self.panes[ix].layout = Some(self.book_layout(path, book.says()));
                self.split_book(ix);
                self.reload_current(ix, cx);
            }
        }
        cx.notify();
    }

    /// Lists the pages before pane `ix` shows item `i`, when it is a book, and
    /// sets the book view the folder or book was left in.
    ///
    /// Returns false while a book's pages still have to be listed.
    pub(crate) fn open_book(&mut self, ix: usize, i: usize) -> bool {
        // A skipped page that was looked at goes once another is on screen.
        let p = &mut self.panes[ix];
        let at = p.orig_page(p.page);
        let leaves = p.book.as_ref().is_some_and(|b| b.entry != i);
        if p.book.as_ref().and_then(|b| b.peeked()).is_some_and(|page| page != at) && !leaves {
            self.peek_at(ix, None);
        }
        let entry = &self.lib.entries[i];
        let p = &mut self.panes[ix];
        if entry.kind == Kind::Book {
            let Some(book) = p.book.as_ref().filter(|b| b.entry == i) else {
                // The pages are listed off the UI thread first.
                p.close_book();
                p.layout = None;
                // Its menus were of the book before.
                self.pane_menu.take_if(|(k, menu)| *k == ix && matches!(menu, PaneMenu::Contents | PaneMenu::Page));
                return false;
            };
            let says = book.says().clone();
            let mut layout = self.book_layout(&entry.path, &says);
            let compared = self.compared(ix).cloned();
            if compared.as_ref().is_some_and(|c| c.alone) {
                (layout.spread, layout.vertical) = (false, false);
            }
            // The page asked for, also one that is skipped.
            let asked = compared.and_then(|c| c.page).filter(|_| !self.panes[ix].resumed);
            // Or the one it was left at, which may be that one still.
            let p = &self.panes[ix];
            let left = p.back_at.as_ref().filter(|_| p.compared.is_some() && !p.resumed).map(|b| b.at as usize);
            if let Some(page) = asked.or(left) {
                self.peek_at(ix, self.skips(ix, page).then_some(page));
            }
            let p = &mut self.panes[ix];
            let was = p.layout.replace(layout);
            // Chosen in another pane on the book. Wide pages are whole in vertical
            // scroll, and their halves follow the reading direction.
            if was.is_some_and(|was| (was.vertical, was.rtl) != (layout.vertical, layout.rtl)) {
                self.split_book(ix);
            }
            let p = &mut self.panes[ix];
            let n = p.book.as_ref().map_or(0, |b| b.len());
            // Entered at its start (not stepped back into from its end):
            // where reading stopped last time.
            if !p.resumed {
                if let Some(page) = asked {
                    p.page = p.shown_page(page);
                    (p.column.scroll, p.end_seen) = (0.0, true);
                    // Once. Opened again, it is where the user went from there.
                    p.compared.iter_mut().for_each(|c| c.page = None);
                } else if let Some(back) = p.back_at.take() {
                    p.page = p.page_back_at(back.at);
                    p.column.scroll = back.scroll;
                    p.end_seen = back.end_seen;
                } else if p.page == 0
                    && let Some(r) = self.lib.resume_page(i).filter(|&r| r < p.orig_count())
                {
                    p.page = p.shown_page(r);
                    p.column.scroll = 0.0;
                    p.end_seen = false;
                } else {
                    p.end_seen = p.page != 0;
                }
                p.resumed = true;
            }
            let page = p.page.min(n.saturating_sub(1));
            let start = layout.view_start_in(page, &self.alone(ix));
            self.panes[ix].page = start;
        } else {
            p.close_book();
            p.page = 0;
            // The pane's own book view, kept across folders; else the one
            // remembered for this folder.
            p.layout = p.folder_layout.or_else(|| entry.path.parent().and_then(|d| self.lib.layouts.get(d)).copied());
            if self.compared(ix).is_some_and(|c| c.alone) {
                self.panes[ix].layout = None;
            }
            let p = &mut self.panes[ix];
            // Shuffled and read as pages: in a random order made once.
            let random = p.shuffled() && p.layout.is_some();
            p.arrange(random, &mut self.rng);
            let p = &self.panes[ix];
            if let Some(l) = p.layout {
                let pos = p.pos;
                let start = l.view_start_in(pos, &self.alone(ix));
                self.panes[ix].go_to(start);
            }
        }
        true
    }

    /// Whether pane `ix` reads right to left, which is a book view of pictures
    /// laid out right to left, not scrolled vertically.
    ///
    /// Left then goes on to the next page and right back, and the bar's buttons
    /// follow.
    pub(crate) fn reads_rtl(&self, ix: usize) -> bool {
        let Some(p) = self.panes.get(ix) else { return false };
        p.layout.is_some_and(|l| l.rtl && !l.vertical)
            && p.video.is_none()
            && (p.book.is_some()
                || p.current().and_then(|i| self.lib.entries.get(i)).is_some_and(|e| e.kind == Kind::Image))
    }

    /// The step that Left (-1) or Right (1) takes in pane `ix`.
    pub(crate) fn screen_step(&self, ix: usize, toward_right: bool) -> isize {
        match (toward_right, self.reads_rtl(ix)) {
            (true, false) | (false, true) => 1,
            _ => -1,
        }
    }

    /// The pictures pane `ix` shows side by side in book view, and whether
    /// right to left. None outside book view (and for a video).
    pub(crate) fn book_view(&self, ix: usize) -> Option<(Vec<Entry>, bool)> {
        let p = &self.panes[ix];
        self.book_view_at(ix, p.place().0)
    }

    /// The pictures of the book view starting at `start` (a page of the
    /// book, or a position in the folder).
    pub(crate) fn book_view_at(&self, ix: usize, start: usize) -> Option<(Vec<Entry>, bool)> {
        let p = &self.panes[ix];
        let layout = p.layout?;
        if let Some(book) = &p.book {
            let entry = &self.lib.entries[book.entry];
            let pics = layout
                .view_in(start, book.len(), &self.alone(ix))
                .into_iter()
                .map(|k| crate::book::page_entry(entry, &book.pages()[k]));
            return Some((pics.collect(), layout.rtl));
        }
        // A shuffled folder still stepping at random (not yet put in a
        // random order, see Pane::unshuffled) shows one picture at a time.
        if p.steps_at_random() {
            return None;
        }
        let first = &self.lib.entries[*p.items.get(start)?];
        if first.kind != Kind::Image {
            return None;
        }
        let pics = layout
            .view_in(start, p.items.len(), &self.alone(ix))
            .into_iter()
            .map(|k| self.lib.entries[p.items[k]].clone());
        Some((pics.collect(), layout.rtl))
    }

    /// Decodes the next view of pane `ix`'s book ahead, so turning the page
    /// shows it at once.
    ///
    /// Going back that is the one before, and the one after as well, for
    /// turning round, as a view that was left is not kept.
    pub(crate) fn prefetch_spread(&mut self, ix: usize, cx: &mut Context<Self>) {
        #[cfg(feature = "devtools")]
        if crate::optrace::no_prefetch() {
            return;
        }
        if self.settings.save_memory {
            return;
        }
        if self.panes[ix].went_back {
            self.prefetch_view(ix, -1, cx);
        }
        self.prefetch_view(ix, 1, cx);
    }

    /// Decodes the view one step (`delta`) from the one pane `ix` shows.
    fn prefetch_view(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        let p = &self.panes[ix];
        let Some(layout) = p.layout else { return };
        let (start, n) = p.place();
        let Some(next) = layout.step_in(start, delta, n, &self.alone(ix)) else { return };
        let Some((pages, rtl)) = self.book_view_at(ix, next) else { return };
        let long = page_long(p, pages.len());
        let crop = self.crops(ix);
        let key = book_key(&pages, rtl, long, crop);
        if self.panes[ix].still_wants_book(&key) {
            return;
        }
        let generation = self.panes[ix].generation;
        let read = pages.clone();
        let turns = |pages: &[Entry]| pages.iter().map(|e| crate::turn::of(&e.path)).collect::<Vec<_>>();
        let turned = turns(&pages);
        let gate = self.gate_once("prefetch pages");
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { decode_pages(&read, rtl, long, crop) }).await;
            let _ = this.update(cx, |this, _| this.came_in("prefetch pages"));
            gate.pass().await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                if let (Ok(r), Some(ix)) = (res, this.pane_of(generation))
                    && !this.settings.save_memory
                    && !pages.iter().any(|e| this.lib.rewritten(e))
                    && turns(&pages) == turned
                {
                    let p = &mut this.panes[ix];
                    let evicted = p.keep_book_ready(key, r);
                    drop_images(evicted, cx);
                }
            });
        })
        .detach();
    }

    /// Turns book view on or off for the folder or book in pane `ix`, or gives
    /// it another layout. It is remembered for that folder or book.
    pub(crate) fn set_layout(&mut self, ix: usize, layout: Option<crate::book::Layout>, cx: &mut Context<Self>) {
        if let Some(compared) = self.panes.get_mut(ix).and_then(|p| p.compared.as_mut()) {
            compared.alone = false;
        }
        let Some(i) = self.panes.get(ix).and_then(|p| p.current()) else { return };
        let entry = &self.lib.entries[i];
        let in_book = entry.kind == Kind::Book;
        let Some(key) = (if in_book { Some(entry.path.clone()) } else { entry.path.parent().map(PathBuf::from) })
        else {
            return;
        };
        // A book is always read as a book: "off" is one page at a time.
        let layout = if in_book {
            Some(layout.unwrap_or(crate::book::Layout { spread: false, rtl: true, vertical: false, cover: true }))
        } else {
            layout
        };
        self.lib.layouts.set(&key, layout);
        // The pane goes on reading folders this way, across folders too.
        if !in_book {
            self.panes[ix].folder_layout = layout;
        } else {
            // The halves of wide pages follow the reading direction.
            self.panes[ix].layout = layout;
            self.split_book(ix);
        }
        let bits = layout.map(crate::book::Layout::to_bits);
        // Not of a folder only looked at, though one of the library's is around
        // it.
        if crate::library::kept(self.lib.entries[i].id) {
            self.save(crate::app::Mark::Layout(key, bits));
        }
        // The same item in another view, opened in private mode or not as
        // it was.
        self.reload_current(ix, cx);
    }

    /// Turns book view on or off for a folder, or goes between one page and two
    /// for a book (B).
    pub(crate) fn toggle_book(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get(ix) else { return };
        let next = match (p.book.is_some(), p.layout) {
            (true, Some(l)) => Some(crate::book::Layout { spread: !l.spread || l.vertical, vertical: false, ..l }),
            (_, Some(_)) => None,
            // A folder of pictures: two at a time from the first (a book
            // keeps its cover alone).
            (_, None) => {
                let rtl = self.settings.first_book.rtl;
                Some(crate::book::Layout { cover: false, rtl, ..Default::default() })
            }
        };
        self.set_layout(ix, next, cx);
    }
}

/// Whether page `k` of `book` stands alone, as the book says or the user set it
/// (`shift`).
fn set_alone(book: &OpenBook, k: usize, shift: Option<&crate::library::BookShift>) -> bool {
    let page = book.own_page(k);
    let set = |pages: fn(&crate::library::BookShift) -> &std::collections::BTreeSet<usize>| {
        shift.is_some_and(|s| pages(s).contains(&page))
    };
    // The halves of a page the book has alone, cut in two, go together.
    set(|s| &s.pages) || book.half(k).is_none() && book.says().alone.contains(&page) && !set(|s| &s.paired)
}
