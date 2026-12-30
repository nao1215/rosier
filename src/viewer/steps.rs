//! Steps from one file to the next.

use std::path::Path;

use gpui::Context;

use super::decode::decode_ready;
use super::view_long;
use crate::app::Rosier;
use crate::media::Kind;
use crate::pane::Pane;
use crate::prefs::PlayOrder;
use crate::render_images::drop_images;

impl Rosier {
    /// Steps pane `ix` `delta` items (pages, a screen in vertical scroll). A
    /// step by hand that lands on another item says where it landed, and
    /// whether it went round from the last to the first (or back).
    pub(crate) fn advance(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        // A pane just removed (see `set_focus`).
        if ix >= self.viewer.panes.len() {
            return;
        }
        let by_hand = !self.viewer.panes[ix].auto_step_next;
        if self.viewer.panes[ix].reel.is_some() {
            self.viewer.panes[ix].auto_step_next = false;
            return self.step_scene(ix, delta, by_hand, cx);
        }
        let (before, before_page, before_scroll) =
            (self.viewer.panes[ix].pos, self.viewer.panes[ix].page, self.viewer.panes[ix].column.scroll);
        let item = self.viewer.panes[ix].current();
        // To come back to in a column and in a book, if it stops here.
        let read = self.strip_at(ix).is_some() || self.viewer.panes[ix].book.is_some();
        let back = self.place_shown(ix).filter(|_| read);
        let (private, gray) = (self.viewer.panes[ix].opened_private, self.viewer.panes[ix].gray.clone());
        self.step_pane(ix, delta, cx);
        // In order: the slideshow, or a video played to its end, stops
        // after the last item instead of going round to the first.
        // A step from book to book says itself whether it went round:
        // volumes go in name order, not the list's.
        let volume_round = self.viewer.panes[ix].went_round.take();
        let p = &self.viewer.panes[ix];
        // A step forward that ends where it began went round too: the only
        // item of its list (a folder with one video) comes back to itself. One
        // further down the same tall page did not.
        let wrapped = volume_round.map_or(
            delta > 0
                && (p.pos < before || (p.pos == before && (p.page, p.column.scroll) <= (before_page, before_scroll))),
            |r| r && delta > 0,
        );
        if !by_hand && wrapped && p.order == PlayOrder::InOrder {
            let p = &mut self.viewer.panes[ix];
            // By the item: a shuffled folder read as pages went back to its
            // own order as the next one loaded.
            p.go_to(p.items.iter().position(|&k| Some(k) == item).unwrap_or(before));
            (p.page, p.column.scroll) = (before_page, before_scroll);
            p.paused = true;
            if back.is_some() {
                p.back_at = back;
                p.resumed = false;
            }
            self.load_current(ix, cx);
            // The same item, seen in the mode it was, and in its colors or not.
            if self.viewer.panes[ix].current() == item {
                (self.viewer.panes[ix].opened_private, self.viewer.panes[ix].gray) = (private, gray);
            }
            // Loaded again at its end, paused, a video draws no new frame:
            // its last one, still on screen, is this item's.
            let p = &mut self.viewer.panes[ix];
            if p.frame.is_some() && p.video.is_some() {
                p.frame_arrived();
            }
            return;
        }
        let p = &self.viewer.panes[ix];
        // Another item, or another page of a book.
        if by_hand && (p.pos != before || p.page != before_page) {
            // Went round: to an earlier item going forward, or (a lone
            // book) to an earlier page; and the other way back.
            let (pos, page) = (p.pos, p.page);
            let round = volume_round.unwrap_or_else(|| {
                !p.steps_at_random()
                    && ((delta > 0 && (pos < before || (pos == before && page < before_page)))
                        || (delta < 0 && (pos > before || (pos == before && page > before_page))))
            });
            if round {
                self.note(ix, Some(delta > 0), cx);
            }
            self.note_opened(ix);
        }
    }

    fn step_pane(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        // The page a book is left at is noted before the step, which can
        // take the pane on to another item before the next tick would.
        self.note_book_pages(crate::app::now_secs());
        let p = &mut self.viewer.panes[ix];
        // Set by the slideshow just before; any other step is the user's.
        p.auto_step = std::mem::take(&mut p.auto_step_next);
        p.went_back = delta < 0;
        p.column.stopped = false;
        if p.items.is_empty() {
            return;
        }
        // The only item, by hand: nowhere to go. Loaded again it lost its
        // zoom, and a video its tracks and A-B loop. One that failed to
        // open is tried again, and a slideshow plays its one video again.
        let one_page = p.book.as_ref().is_none_or(|b| b.len() == 1);
        let stays = p.items.len() == 1 && one_page && !p.auto_step && p.error.is_none();
        // A book is entered from its first page, or going back from its last.
        let entered_at = if delta < 0 { usize::MAX } else { 0 };
        // Vertical scroll moves most of a pane down or up; past either end,
        // the next or previous item.
        if let Some((_, n)) = self.strip_at(ix) {
            let h = self.viewer.panes[ix].rect.3;
            let at = |p: &Pane| (p.page, p.pos, p.column.scroll);
            let before = at(&self.viewer.panes[ix]);
            // Moved, even if only up to the end: stay there; already at the
            // end: on to the next item.
            if !self.scroll_strip(ix, delta as f32 * h * 0.85, cx) || at(&self.viewer.panes[ix]) != before {
                // On to a book of the same folder, maybe.
                let to = self.viewer.panes[ix].pos;
                self.pass_series_behind(ix, before.1);
                if self.viewer.panes[ix].pos != to {
                    self.viewer.panes[ix].page = entered_at;
                    self.load_current(ix, cx);
                }
                return;
            }
            if stays {
                return;
            }
            let p = &mut self.viewer.panes[ix];
            let from = p.pos;
            match (p.book.is_some(), delta > 0) {
                (true, _) => self.step_book(ix, delta),
                (false, true) => p.go_to(0),
                (false, false) => p.go_to(n - 1),
            }
            self.viewer.panes[ix].page = entered_at;
            self.pass_series_behind(ix, from);
            self.load_current(ix, cx);
            return;
        }
        if stays {
            return;
        }
        let p = &mut self.viewer.panes[ix];
        let from = p.pos;
        // Book view turns pages: one or two at a time, the cover alone.
        if let Some(layout) = p.layout
            && !(p.steps_at_random() && p.book.is_none())
        {
            let in_book = p.book.is_some();
            let (start, n) = p.place();
            let (to, last) = {
                let alone = self.alone(ix);
                (layout.step_in(start, delta, n, &alone), layout.view_start_in(n - 1, &alone))
            };
            let p = &mut self.viewer.panes[ix];
            match to {
                Some(s) if in_book => p.page = s,
                Some(s) => {
                    p.go_to(s);
                    p.page = entered_at;
                }
                // Past either end of a book: the next or previous item.
                None if in_book => {
                    self.step_book(ix, delta);
                    self.viewer.panes[ix].page = entered_at;
                }
                // Past either end of a folder: around to the other end.
                None => {
                    p.go_to(if delta > 0 { 0 } else { last });
                    p.page = entered_at;
                }
            }
        } else {
            p.step(delta, &mut self.viewer.rng);
            p.page = entered_at;
        }
        self.pass_series_behind(ix, from);
        self.load_current(ix, cx);
    }

    /// Has pane `ix`, played in order and just gone on from `from`, pass over the
    /// books that lead back (see `pane::past_series_behind`).
    fn pass_series_behind(&mut self, ix: usize, from: usize) {
        let p = &self.viewer.panes[ix];
        if !p.auto_step || p.order != PlayOrder::InOrder || p.went_back || p.pos == from || p.went_round == Some(true) {
            return;
        }
        // Went round already.
        if p.went_round.is_none() && p.pos < from {
            return;
        }
        let paths: Option<Vec<&Path>> = p.items.iter().map(|&i| self.lib.path(i)).collect();
        let Some(paths) = paths else { return };
        let to = crate::pane::past_series_behind(from, p.pos, &paths);
        let p = &mut self.viewer.panes[ix];
        match to {
            Some(to) if to == p.pos => {}
            Some(to) => p.go_to(to),
            None => {
                p.go_to(0);
                p.went_round = Some(true);
            }
        }
    }

    /// Goes to the first or last item of pane `ix`'s folder, or the first or
    /// last page of its book (Home and End). In vertical scroll it goes to the
    /// top or the end of the column.
    pub(crate) fn go_to_end(&mut self, ix: usize, end: bool, cx: &mut Context<Self>) {
        self.note_book_pages(crate::app::now_secs());
        let p = &mut self.viewer.panes[ix];
        p.auto_step = std::mem::take(&mut p.auto_step_next);
        p.column.stopped = false;
        if self.strip_at(ix).is_some() {
            if end {
                self.strip_to_end(ix, self.saver.private, cx);
            } else {
                self.scroll_strip(ix, f32::MIN, cx);
            }
            return;
        }
        let p = &self.viewer.panes[ix];
        if let Some(playing) = &p.reel {
            let last = playing.reel.len() - 1;
            return self.go_scene(ix, if end { last } else { 0 }, None, cx);
        }
        // A skipped page looked at goes first, as the pages pair without it.
        let peeked = p.book.as_ref().is_some_and(|b| b.peeked().is_some());
        self.peek_at(ix, None);
        let p = &self.viewer.panes[ix];
        let (_, n) = p.place();
        if n == 0 {
            return;
        }
        // Book view shows the last page with the one beside it.
        let to = match (end, p.layout) {
            (false, _) => 0,
            (true, Some(layout)) => layout.view_start_in(n - 1, &self.alone(ix)),
            (true, None) => n - 1,
        };
        let p = &mut self.viewer.panes[ix];
        // There already: loaded again, a video lost its tracks and A-B loop.
        let (at, _) = p.place();
        if at != to || peeked || p.error.is_some() {
            if p.book.is_some() {
                p.page = to;
            } else {
                p.go_to(to);
                p.page = 0;
            }
            self.load_current(ix, cx);
        }
        self.note_opened(ix);
    }

    /// Where pane `ix` is in its folder ("5 / 15"), or in book view which pages
    /// are shown ("12-13 / 120"). In vertical scroll they are the top row's.
    pub(crate) fn counter(&self, ix: usize) -> String {
        let pane = &self.viewer.panes[ix];
        if let Some(playing) = &pane.reel {
            return format!("{} / {}", playing.reel.at() + 1, playing.reel.len());
        }
        let (start, n) = pane.place();
        let alone = self.alone(ix);
        let shown = pane.layout.map(|l| {
            let mut v = l.shown_pages(start, n, &alone);
            v.sort_unstable();
            v
        });
        // Skipped pages keep their numbers.
        let number = |k: usize| pane.book.as_ref().map_or(k, |b| b.place_of(k)) + 1;
        let n = pane.book.as_ref().map_or(n, |b| b.all_pages().len());
        match shown {
            Some(v) if v.len() == 2 => format!("{}-{} / {n}", number(v[0]), number(v[1])),
            _ => format!("{} / {n}", number(start)),
        }
    }

    /// Goes to the next play order for pane `ix` (R), see `Pane::next_mode`.
    ///
    /// A folder in book view or vertical scroll shows its pictures one at a
    /// time while shuffled, and as pages again after, so what it shows is
    /// loaded again at once when shuffle goes on or off. It kept showing the
    /// column's or the spread's picture, stretched over the pane at the
    /// column's lower resolution.
    pub(crate) fn cycle_play_order(&mut self, ix: usize, cx: &mut Context<Self>) {
        let video = self.viewer.panes[ix]
            .current()
            .and_then(|i| self.lib.entries.get(i))
            .is_some_and(|e| e.kind == Kind::Video);
        let p = &mut self.viewer.panes[ix];
        let was = p.shuffled();
        p.next_mode(video);
        if p.shuffled() != was {
            self.order_changed(ix, cx);
        }
        cx.notify();
    }

    /// Shows what pane `ix` has in the order it was just given (see `cycle_play_order`).
    pub(super) fn order_changed(&mut self, ix: usize, cx: &mut Context<Self>) {
        let p = &mut self.viewer.panes[ix];
        if p.layout.is_none() || p.book.is_some() {
            return;
        }
        if p.video.is_some() {
            // It plays on as it is: started again it lost its tracks and
            // its A-B loop.
            p.queue.arrange(p.shuffled(), &mut self.viewer.rng);
        } else {
            self.reload_current(ix, cx);
        }
    }

    /// Decodes the picture pane `ix` shows next, so another step the same way
    /// (by key, button or slideshow) shows it at once.
    pub(crate) fn prefetch(&mut self, ix: usize, cx: &mut Context<Self>) {
        #[cfg(feature = "devtools")]
        if crate::optrace::no_prefetch() {
            return;
        }
        if self.settings.save_memory {
            return;
        }
        let pane = &mut self.viewer.panes[ix];
        let Some(next) = pane.peek(&mut self.viewer.rng).and_then(|p| pane.items.get(p).copied()) else { return };
        let long = view_long(pane);
        let entry = &self.lib.entries[next];
        if Some(next) == pane.current() || pane.is_ready(next) || entry.kind != Kind::Image {
            return;
        }
        let generation = pane.generation;
        let current = pane.current().and_then(|i| self.lib.path(i)).map(std::path::Path::to_path_buf);
        let entry = entry.clone();
        let read = entry.clone();
        let turn = crate::turn::of(&entry.path);
        let gate = self.gate_once("prefetch");
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { decode_ready(&read, long) }).await;
            gate.pass().await;
            let _ = this.update(cx, |this, cx| {
                this.came_in("prefetch");
                // The pane may have moved (1 pane kept from a split): found by generation.
                if let (Ok(mut r), Some(ix)) = (res, this.pane_of(generation))
                    && !this.settings.save_memory
                    && crate::turn::of(&entry.path) == turn
                    && this.viewer.panes[ix].current().and_then(|i| this.lib.path(i)) == current.as_deref()
                    // Written over meanwhile, it is not what the file holds.
                    && let Some(next) = this.lib.unchanged(&entry).filter(|i| this.viewer.panes[ix].items.contains(i))
                {
                    r.entry = Some(next);
                    let evicted = this.viewer.panes[ix].keep(r);
                    drop_images(evicted, cx);
                }
            });
        })
        .detach();
    }
}
