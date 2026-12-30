//! Where the panes are in their videos and books, which is kept to go on from there.

use crate::library::Library;
use gpui::Context;

use crate::app::{Rosier, now_secs};
use crate::entries::EntryIx;
use crate::pane::PaneSource;
use crate::render_images::drop_images;

/// The first page of the last spread or page of a book of `n` pages laid
/// out as `l` (with the pages `alone` says stand alone).
fn book_last(l: rosier_media::book::Layout, n: usize, alone: &dyn Fn(usize) -> bool) -> usize {
    l.view_start_in(n.saturating_sub(1), alone)
}

impl super::Viewer {
    /// Has no pane note its place in file `i` until it moved on from there, as the file is on
    /// Continue watching no more. Returns where a book was.
    pub(crate) fn leaves_continue(&mut self, i: EntryIx) -> Option<f64> {
        for p in self.panes.iter_mut().filter(|p| p.current() == Some(i)) {
            p.noted.quiet(p.video.as_ref().map(|v| v.status().0));
        }
        let book = self.panes.iter().find(|p| p.book.as_ref().is_some_and(|b| b.entry == i));
        let at = book.map(|p| p.book_at());
        for aside in self.set_aside.values_mut() {
            aside.dropped(i);
        }
        at
    }

    /// Has the panes with file `i` not mark it finished again until another part of it is seen.
    pub(crate) fn end_of_file_was_seen(&mut self, i: EntryIx) {
        let has = |p: &&mut crate::pane::Pane| p.current() == Some(i) || p.book.as_ref().is_some_and(|b| b.entry == i);
        for p in self.panes.iter_mut().filter(has) {
            p.end_was_seen();
        }
    }
}

impl crate::viewer::Viewer {
    /// Whether the last pages of the book in pane `ix`, which it is at, are on
    /// screen, all of them. One that cannot be read is not.
    pub(crate) fn last_page_shows(&self, lib: &Library, ix: usize) -> bool {
        let p = &self.panes[ix];
        if p.layout.is_some_and(|l| l.vertical) {
            let last = p.book.as_ref().and_then(|b| {
                let page = b.own_pages().get(b.own_page(b.len().checked_sub(1)?))?;
                Some(lib.path(b.entry)?.join(page))
            });
            return last.is_some_and(|last| p.column.pages.iter().any(|s| s.path == last));
        }
        p.on_screen() && p.error.is_none() && !p.page_missing
    }

    /// The file that stars and favorites given in pane `ix` go to, which is the
    /// one on screen.
    ///
    /// None while the item stepped to has not shown yet. A key pressed then
    /// would mark a file not seen.
    pub(crate) fn mark_target(&self, lib: &Library, ix: usize) -> Option<EntryIx> {
        // Of a pair whose first picture cannot be read, only the other shows.
        let seen = |p: &&crate::pane::Pane| p.book.is_some() || !p.first_missing;
        self.mark_ready(lib, ix).then(|| self.panes.get(ix).filter(seen)?.current()).flatten()
    }
}

impl Rosier {
    /// Takes note of where each video is now, as the next tick would. For
    /// leaving the player, quitting or the save on the timer, which cannot wait
    /// for that tick.
    pub(crate) fn note_video_places(&mut self) {
        if self.saver.private() {
            return;
        }
        let now = now_secs();
        for ix in 0..self.viewer.panes.len() {
            self.note_video_place(ix, now);
        }
        self.note_book_pages(now);
    }

    /// Takes note of where the video in pane `ix` is now.
    pub(crate) fn note_video_place(&mut self, ix: usize, now: i64) {
        let Some(p) = self.viewer.panes.get_mut(ix).filter(|_| !self.saver.private()) else { return };
        let Some((pos, dur, _)) = p.video.as_ref().map(|v| v.status()) else { return };
        self.saver.note_video(&mut self.lib, p, (pos, dur), now);
    }

    /// Takes note of the page each open book is at, to open it there next time.
    /// Returns whether anything changed, which the library's tiles may show.
    ///
    /// A book counts only once its remembered page was applied, so that page is
    /// not lost before it shows.
    pub(crate) fn note_book_pages(&mut self, now: i64) -> bool {
        if self.saver.private() {
            return false;
        }
        let mut noted = false;
        for ix in 0..self.viewer.panes.len() {
            let p = &self.viewer.panes[ix];
            let (Some(book), Some(l)) = (&p.book, p.layout) else { continue };
            if !p.resumed || p.opened_private || self.viewer.compared(&self.lib, ix).is_some() {
                continue;
            }
            let (b, n, page) = (book.entry, book.len(), p.page);
            // In vertical scroll a book is read through when its column is
            // scrolled to the end: that can leave a row before the last at
            // the top, and a last page several screens tall at the top is
            // not read yet. In the book's own page numbers (see
            // OpenBook). Otherwise it is decided on the pages shown:
            // on the first half of a wide last page, the book's last page is
            // not read yet though it is the page shown.
            let read = if l.vertical {
                self.strip_at_end(ix)
            } else {
                page >= book_last(l, n, &self.viewer.alone(&self.lib, ix))
            };
            let (page, n, half) = (p.orig_page(page), p.orig_count(), p.book_at());
            if self.saver.still_dropped(self.lib.entries().get(b).map(|e| e.id), half, 0.5) {
                continue;
            }
            let seen = self.viewer.panes[ix].stays_at_end(read);
            // Stepped back into from the next book, or opened there, it was not read to here.
            if read && seen {
                continue;
            }
            let finished = read && self.viewer.last_page_shows(&self.lib, ix);
            if self.viewer.panes[ix].noted.page.replace((page, read, finished)) == Some((page, read, finished)) {
                continue;
            }
            if let Some((id, w)) = self.lib.record_page(b, page, n, read, finished, now) {
                self.saver.note((id, w));
                noted = true;
            }
        }
        noted
    }

    /// Has the panes that go through the favorites take in `joining` and leave out what is none
    /// any more.
    pub(crate) fn panes_take_favorites(&mut self, joining: &[EntryIx], cx: &mut Context<Self>) {
        for &i in joining {
            for aside in self.viewer.set_aside.values_mut().filter(|a| self.lib.fits(i, &a.pane.only)) {
                aside.made_favorite(i);
            }
        }
        for ix in 0..self.viewer.panes.len() {
            if self.viewer.panes[ix].source == Some(PaneSource::Favorites) {
                let cur = self.current_path(&self.viewer.panes[ix]);
                // Opened from the grid, the pane keeps the grid's filter and
                // order: a favorite taken out leaves it, one put back comes
                // last, as it does in the favorites.
                let kept = self.viewer.panes[ix].listed.then(|| {
                    let pane = &self.viewer.panes[ix];
                    let mut keep: Vec<EntryIx> =
                        pane.items.iter().copied().filter(|&k| self.lib.is_favorite(k)).collect();
                    for &i in joining {
                        if self.lib.fits(i, &pane.only) && !keep.contains(&i) {
                            keep.push(i);
                        }
                    }
                    keep
                });
                let pane = &self.viewer.panes[ix];
                let way_back = pane.unshuffled.clone();
                let random = way_back.as_ref().filter(|_| !pane.listed).map(|_| pane.items.clone());
                let same = self.viewer.panes[ix].items.iter().map(|&i| (i, i)).collect();
                let pair = self.viewer.pair_shown(&self.lib, ix);
                if self.viewer.refresh_pane_items(&self.lib, ix, cur, None, kept, &same) {
                    self.viewer.panes[ix].forget_shown();
                    self.load_current(ix, cx);
                } else {
                    self.pair_again(ix, pair, cx);
                }
                // Read as pages in a random order, it keeps that and the way back.
                if let Some(order) = random {
                    self.viewer.panes[ix].queue.keep_order(&order);
                }
                if let Some(mut order) = way_back {
                    order.extend(
                        self.viewer.panes[ix].items.iter().filter(|k| !order.contains(k)).copied().collect::<Vec<_>>(),
                    );
                    self.viewer.panes[ix].queue.set_unshuffled(order);
                }
                // The last favorite taken out: nothing is left to show, and
                // its picture does not stay on as if still listed.
                if self.viewer.panes[ix].items.is_empty() {
                    drop_images(self.viewer.panes[ix].clear(), cx);
                }
            }
        }
    }
}
