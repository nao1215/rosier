//! Where the panes are in their videos and books, which is kept to go on from there.

use std::collections::HashSet;

use crate::library::Library;
use gpui::Context;

use super::order_of;
use crate::app::{Base, Rosier, now_secs};
use crate::browser::Browser;
use crate::entries::EntryIx;
use crate::pane::{Pane, PaneSource};
use crate::render_images::drop_images;

/// The first page of the last spread or page of a book of `n` pages laid
/// out as `l` (with the pages `alone` says stand alone).
fn book_last(l: rosier_media::book::Layout, n: usize, alone: &dyn Fn(usize) -> bool) -> usize {
    l.view_start_in(n.saturating_sub(1), alone)
}

impl super::Viewer {
    /// Has no pane note its place in file `i` until it moved on from there, as the file is on
    /// Continue watching no more. Returns where a book was.
    pub(crate) fn leaves_continue(&mut self, lib: &Library, i: EntryIx) -> Option<f64> {
        for p in self.panes.iter_mut().filter(|p| p.current() == Some(i)) {
            p.quiet_here();
        }
        let book = self.panes.iter().position(|p| p.book.as_ref().is_some_and(|b| b.entry == i));
        let at = book.map(|ix| self.stands_at(lib, ix));
        for aside in self.set_aside.values_mut() {
            aside.dropped(i);
        }
        at
    }

    /// Where pane `ix` is in its book, to tell whether it moved on. The end of a column is
    /// further than the top of a last page that reaches below the pane.
    fn stands_at(&self, lib: &Library, ix: usize) -> f64 {
        let p = &self.panes[ix];
        let end = p.layout.is_some_and(|l| l.vertical) && self.strip_at_end(lib, ix);
        p.book_at() + if end { 0.5 } else { 0.0 }
    }

    /// Has the panes with file `i` not mark it finished again until another part of it is seen.
    pub(crate) fn end_of_file_was_seen(&mut self, i: EntryIx) {
        for p in self.panes.iter_mut().filter(|p| p.is_of(i)) {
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

impl crate::viewer::Viewer {
    /// Takes note of where each video is now, as the next tick would. For
    /// leaving the player, quitting or the save on the timer, which cannot wait
    /// for that tick.
    pub(crate) fn note_video_places(&mut self, base: &mut crate::app::Base) {
        if base.saver.private() {
            return;
        }
        let now = now_secs();
        for ix in 0..self.panes.len() {
            self.note_video_place(base, ix, now);
        }
        self.note_book_pages(base, now);
    }

    /// Takes note of where the video in pane `ix` is now.
    pub(crate) fn note_video_place(&mut self, base: &mut crate::app::Base, ix: usize, now: i64) {
        let Some(p) = self.panes.get_mut(ix).filter(|_| !base.saver.private()) else { return };
        let Some((pos, dur, _)) = p.video.as_ref().map(|v| v.status()) else { return };
        base.saver.note_video(&mut base.lib, p, (pos, dur), now);
    }

    /// Takes note of the page each open book is at, to open it there next time.
    /// Returns whether anything changed, which the library's tiles may show.
    ///
    /// A book counts only once its remembered page was applied, so that page is
    /// not lost before it shows.
    pub(crate) fn note_book_pages(&mut self, base: &mut crate::app::Base, now: i64) -> bool {
        if base.saver.private() {
            return false;
        }
        let mut noted = false;
        for ix in 0..self.panes.len() {
            let p = &self.panes[ix];
            let (Some(book), Some(l)) = (&p.book, p.layout) else { continue };
            if !p.resumed || p.opened_private || self.compared(&base.lib, ix).is_some() {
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
                self.strip_at_end(&base.lib, ix)
            } else {
                page >= book_last(l, n, &self.alone(&base.lib, ix))
            };
            let (at, n, stands) = (p.book_at(), p.orig_count(), self.stands_at(&base.lib, ix));
            if base.saver.still_dropped(base.lib.entries().get(b).map(|e| e.id), stands, 0.5) {
                continue;
            }
            let seen = self.panes[ix].stays_at_end(read);
            // Stepped back into from the next book, or opened there, it was not read to here.
            if read && seen {
                continue;
            }
            let finished = read && self.last_page_shows(&base.lib, ix);
            if self.panes[ix].noted_mut().page.replace((at, read, finished)) == Some((at, read, finished)) {
                continue;
            }
            if let Some((id, w)) = base.lib.record_in_book(b, at, n, read, finished, now) {
                base.saver.note((id, w));
                noted = true;
            }
        }
        noted
    }
}

/// The files of the library's list that pane `p` was opened from, in its order now.
fn own_list(base: &Base, browser: &Browser, p: &Pane) -> Option<Vec<EntryIx>> {
    p.list().map(|list| browser.files_of_list(&base.lib, &base.settings, list))
}

/// Whether the list of pane `p` lets file `i` through.
fn fits(lib: &Library, p: &Pane, i: EntryIx) -> bool {
    p.list().is_none_or(|list| lib.fits(i, list))
}

impl Rosier {
    /// Has the panes that go through the favorites take in `joining` and leave out what is none
    /// any more.
    pub(crate) fn panes_take_favorites(&mut self, joining: &[EntryIx], cx: &mut Context<Self>) {
        // Its list may be sorted by size, say, which goes before the order they were added in.
        let of_them = |p: &Pane| p.source == Some(PaneSource::Favorites);
        for (key, aside) in self.viewer.set_aside.iter_mut().filter(|(_, a)| of_them(&a.pane)) {
            let was = order_of(&aside.pane);
            for &i in joining {
                if fits(&self.base.lib, &aside.pane, i) {
                    aside.made_favorite(i);
                }
            }
            if let Some(list) = own_list(&self.base, &self.browser, &aside.pane) {
                aside.pane.queue_mut().order_as(&list);
            }
            if let Some(hidden) = &mut self.viewer.just_hidden {
                hidden.took_in(*key, &was, &order_of(&aside.pane));
            }
        }
        for ix in 0..self.viewer.panes.len() {
            if self.viewer.panes[ix].source == Some(PaneSource::Favorites) {
                let cur = self.base.current_path(&self.viewer.panes[ix]);
                let was = order_of(&self.viewer.panes[ix]);
                // Opened from the grid, the pane keeps the grid's filter and
                // order: a favorite taken out leaves it, one put back comes
                // last, as it does in the favorites.
                let kept = self.viewer.panes[ix].listed.then(|| {
                    let pane = &self.viewer.panes[ix];
                    let mut keep: Vec<EntryIx> =
                        pane.items.iter().copied().filter(|&k| self.base.lib.is_favorite(k)).collect();
                    for &i in joining {
                        if fits(&self.base.lib, pane, i) && !keep.contains(&i) {
                            keep.push(i);
                        }
                    }
                    let all: HashSet<EntryIx> = keep.iter().copied().collect();
                    let list = own_list(&self.base, &self.browser, pane).filter(|_| pane.unshuffled.is_none());
                    list.filter(|list| list.len() == keep.len() && list.iter().all(|k| all.contains(k))).unwrap_or(keep)
                });
                let pane = &self.viewer.panes[ix];
                let way_back = pane.unshuffled.clone();
                let random = way_back.as_ref().filter(|_| !pane.listed).map(|_| pane.items.clone());
                let same = self.viewer.panes[ix].items.iter().map(|&i| (i, i)).collect();
                let pair = self.viewer.pair_shown(&self.base.lib, ix);
                if self.viewer.refresh_pane_items(&self.base.lib, ix, cur, None, kept, &same) {
                    self.viewer.panes[ix].forget_shown();
                    self.load_current(ix, cx);
                } else {
                    self.pair_again(ix, pair, cx);
                }
                // Read as pages in a random order, it keeps that and the way back.
                if let Some(order) = random {
                    self.viewer.panes[ix].queue_mut().keep_order(&order);
                }
                if let Some(mut order) = way_back {
                    order.extend(
                        self.viewer.panes[ix].items.iter().filter(|k| !order.contains(k)).copied().collect::<Vec<_>>(),
                    );
                    self.viewer.panes[ix].queue_mut().set_unshuffled(order);
                    if let Some(list) = own_list(&self.base, &self.browser, &self.viewer.panes[ix]) {
                        self.viewer.panes[ix].queue_mut().order_as(&list);
                    }
                }
                let p = &self.viewer.panes[ix];
                if let Some(hidden) = &mut self.viewer.just_hidden {
                    hidden.took_in(p.place, &was, &order_of(p));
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
