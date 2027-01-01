//! Steps from one file to the next.

use crate::library::Library;
use crate::viewer::jobs_on_a_pane::Stepper;
use std::path::Path;

use gpui::Context;

use super::decode::decode_ready;
use super::view_long;
use super::work::run_for;
use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::pane::{BackAt, Cursor, Round, Step};
use crate::prefs::PlayOrder;
use rosier_media::media::Kind;

impl crate::viewer::Viewer {
    /// Has pane `ix`, played in order and just gone on from `from`, pass over the
    /// books that lead back (see `pane::past_series_behind`). `round` says whether
    /// the step went round so far. Returns whether it did after that.
    fn pass_series_behind(&mut self, lib: &Library, ix: usize, from: usize, round: Round) -> Round {
        let p = &self.panes[ix];
        if !p.reading.auto_step
            || p.order != PlayOrder::InOrder
            || p.went_back
            || p.pos == from
            // Went round already.
            || round.unwrap_or(p.pos < from)
        {
            return round;
        }
        let paths: Option<Vec<&Path>> = p.items.iter().map(|&i| lib.path(i)).collect();
        let Some(paths) = paths else { return round };
        let to = crate::pane::past_series_behind(from, p.pos, &paths);
        self.panes[ix].list_mut().go_to(to.unwrap_or(0));
        if to.is_none() { Some(true) } else { round }
    }
}

impl Stepper<'_> {
    /// Decodes the picture the pane shows next, so another step the same way
    /// (by key, button or slideshow) shows it at once.
    pub(crate) fn prefetch(&mut self, cx: &mut Context<Rosier>) {
        #[cfg(feature = "devtools")]
        if crate::optrace::no_prefetch() {
            return;
        }
        if self.settings.save_memory {
            return;
        }
        let pane = &mut self.viewer.panes[self.ix];
        let Some(next) = pane.list_mut().peek(&mut self.viewer.rng).and_then(|p| pane.items.get(p).copied()) else {
            return;
        };
        let long = view_long(pane);
        let entry = &self.lib.entries()[next];
        if Some(next) == pane.current() || pane.ahead.is_ready(next) || entry.kind != Kind::Image {
            return;
        }
        let current = pane.current().and_then(|i| self.lib.path(i)).map(std::path::Path::to_path_buf);
        let entry = entry.clone();
        let read = entry.clone();
        let turn = rosier_media::turn::of(&entry.path);
        let gate = crate::probe::gate("prefetch");
        let work = gate.hold(async move { decode_ready(&read, long) });
        run_for(&self.viewer.panes[self.ix], cx, work, move |this, ix, res, _| {
            if let Ok(mut r) = res
                    && !this.base.settings.save_memory
                    && rosier_media::turn::of(&entry.path) == turn
                    && this.viewer.panes[ix].current().and_then(|i| this.base.lib.path(i)) == current.as_deref()
                    // Written over meanwhile, it is not what the file holds.
                    && let Some(next) = this.base.lib.unchanged(&entry).filter(|i| this.viewer.panes[ix].items.contains(i))
            {
                r.entry = Some(next);
                this.viewer.panes[ix].ahead_mut().keep(r);
            }
        });
    }

    /// Has the video that came to its end stay there, paused, with its loop and its tracks. A scene
    /// starts over.
    pub(super) fn stay_at_end(&mut self, cx: &mut Context<Rosier>) {
        let p = &self.viewer.panes[self.ix];
        let path = p.current().filter(|_| p.play.reel.is_none()).and_then(|i| self.lib.path(i));
        let back = path.and_then(|path| p.place_in(Some(path.to_path_buf())));
        let (at, item, seen) = (p.cursor(), p.current(), (p.opened_private, p.screen.gray.clone()));
        self.stop_at(at, item, back, seen, cx);
    }

    /// Stops `at` the end of `item`, which was `seen` in private mode or not and in its colors or
    /// not. In a book or a video it goes `back`.
    fn stop_at(
        &mut self,
        at: Cursor,
        item: Option<EntryIx>,
        back: Option<BackAt>,
        (private, gray): (bool, Option<std::path::PathBuf>),
        cx: &mut Context<Rosier>,
    ) {
        self.pane().stop_at_end(at, back);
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
        let p = self.pane();
        if p.current() == item {
            p.look_as_before(private, gray);
        }
        // Loaded again at its end, paused, a video draws no new frame:
        // its last one, still on screen, is this item's.
        if p.screen.frame.is_some() && p.play.video.is_some() {
            p.frame_arrived();
        }
    }

    /// Has the pane take `step` (items, pages, or a screen in vertical scroll). A
    /// step by hand that lands on another item says where it landed, and
    /// whether it went round from the last to the first (or back).
    pub(crate) fn advance(&mut self, step: Step, cx: &mut Context<Rosier>) {
        // A pane just removed (see `set_focus`).
        if self.ix >= self.viewer.panes.len() {
            return;
        }
        if self.viewer.panes[self.ix].play.reel.is_some() {
            return self.step_scene(step, cx);
        }
        let Step { delta, auto } = step;
        let before = self.viewer.panes[self.ix].cursor();
        let item = self.viewer.panes[self.ix].current();
        // To come back to in a column and in a book, if it stops here.
        let read = self.viewer.panes.in_column(self.lib, self.ix) || self.viewer.panes[self.ix].reading.book.is_some();
        let back = self.pages().place_shown().filter(|_| read);
        let (private, gray) =
            (self.viewer.panes[self.ix].opened_private, self.viewer.panes[self.ix].screen.gray.clone());
        // A step from book to book says itself whether it went round:
        // volumes go in name order, not the list's.
        let volume_round = self.step(step, cx);
        // In order: the slideshow, or a video played to its end, stops
        // after the last item instead of going round to the first.
        let p = &self.viewer.panes[self.ix];
        let now = p.cursor();
        // A step forward that ends where it began went round too: the only
        // item of its list (a folder with one video) comes back to itself. One
        // further down the same tall page did not.
        let wrapped = delta > 0 && volume_round.unwrap_or(now <= before);
        if auto && wrapped && p.order == PlayOrder::InOrder {
            // By the item: a shuffled folder read as pages went back to its
            // own order as the next one loaded.
            let at = p.items.iter().position(|&k| Some(k) == item).unwrap_or(before.pos);
            return self.stop_at(Cursor { pos: at, ..before }, item, back, (private, gray), cx);
        }
        // Another item, or another page of a book.
        let ((from, from_page), (pos, page)) = ((before.pos, before.page), (now.pos, now.page));
        if !auto && (pos, page) != (from, from_page) {
            // Went round: to an earlier item going forward, or (a lone
            // book) to an earlier page; and the other way back.
            let round = volume_round.unwrap_or_else(|| {
                let back = (pos, page) < (from, from_page);
                !p.steps_at_random() && delta != 0 && back == (delta > 0)
            });
            if round {
                self.viewer.note(self.ix, Some(delta > 0), cx);
            }
            self.viewer.note_opened(self.lib, self.record, self.ingest, self.ix);
        }
    }

    /// Takes `step` in the pane. Returns whether it went round, where the order of the list
    /// cannot tell.
    fn step(&mut self, step: Step, cx: &mut Context<Rosier>) -> Round {
        let delta = step.delta;
        // The page a book is left at is noted before the step, which can
        // take the pane on to another item before the next tick would.
        self.viewer.panes.note_book_pages(self.lib, self.record, crate::app::now_secs());
        let p = self.pane();
        p.begin_step(step);
        if p.items.is_empty() {
            return None;
        }
        // The only item, by hand: nowhere to go. Loaded again it lost its
        // zoom, and a video its tracks and A-B loop. One that failed to
        // open is tried again, and a slideshow plays its one video again.
        let one_page = p.reading.book.as_ref().is_none_or(|b| b.len() == 1);
        let stays = p.items.len() == 1 && one_page && !p.reading.auto_step && p.notes.error.is_none();
        // A book is entered from its first page, or going back from its last.
        let entered_at = if delta < 0 { usize::MAX } else { 0 };
        // Vertical scroll moves most of a pane down or up; past either end,
        // the next or previous item.
        if let Some((_, n)) = self.viewer.panes.pages(self.lib, self.ix).and_then(|p| p.column().at()) {
            let h = self.viewer.panes[self.ix].view.rect.3;
            let before = self.viewer.panes[self.ix].cursor();
            // Moved, even if only up to the end: stay there; already at the
            // end: on to the next item.
            if !self
                .viewer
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
                .scroll(delta as f32 * h * 0.85, cx)
                || self.viewer.panes[self.ix].cursor() != before
            {
                // On to a book of the same folder, maybe.
                let to = self.viewer.panes[self.ix].pos;
                let round = self.viewer.pass_series_behind(self.lib, self.ix, before.pos, None);
                if self.viewer.panes[self.ix].pos != to {
                    self.pane().reading_mut().turn_to(entered_at);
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
                return round;
            }
            if stays {
                return None;
            }
            let p = self.pane();
            let from = p.pos;
            let round = if p.reading.book.is_some() {
                self.viewer.step_book(self.lib, self.ix, delta)
            } else {
                p.list_mut().go_to(if delta > 0 { 0 } else { n - 1 });
                None
            };
            self.pane().reading_mut().turn_to(entered_at);
            let round = self.viewer.pass_series_behind(self.lib, self.ix, from, round);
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
            return round;
        }
        if stays {
            return None;
        }
        let p = &mut self.viewer.panes[self.ix];
        let from = p.pos;
        let mut round = None;
        // Book view turns pages: one or two at a time, the cover alone.
        if let Some(layout) = p.reading.layout
            && !(p.steps_at_random() && p.reading.book.is_none())
        {
            let in_book = p.reading.book.is_some();
            let (start, n) = p.place();
            let (to, last) = {
                let alone = self.viewer.panes[self.ix].pages(self.lib).alone();
                (layout.step_in(start, delta, n, &alone), layout.view_start_in(n - 1, &alone))
            };
            let p = &mut self.viewer.panes[self.ix];
            match to {
                Some(s) if in_book => p.reading_mut().turn_to(s),
                Some(s) => {
                    p.list_mut().go_to(s);
                    p.reading_mut().turn_to(entered_at);
                }
                // Past either end of a book: the next or previous item.
                None if in_book => {
                    round = self.viewer.step_book(self.lib, self.ix, delta);
                    self.viewer.panes[self.ix].reading_mut().turn_to(entered_at);
                }
                // Past either end of a folder: around to the other end.
                None => {
                    p.list_mut().go_to(if delta > 0 { 0 } else { last });
                    p.reading_mut().turn_to(entered_at);
                }
            }
        } else {
            p.list_mut().step(delta, &mut self.viewer.rng);
            p.reading_mut().turn_to(entered_at);
        }
        let round = self.viewer.pass_series_behind(self.lib, self.ix, from, round);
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
        round
    }

    /// Goes to the first or last item of the pane's folder, or the first or
    /// last page of its book (Home and End). In vertical scroll it goes to the
    /// top or the end of the column.
    pub(crate) fn go_to_end(&mut self, end: bool, cx: &mut Context<Rosier>) {
        self.viewer.panes.note_book_pages(self.lib, self.record, crate::app::now_secs());
        let p = self.pane();
        p.reading_mut().begin_step(false);
        if self.viewer.panes.in_column(self.lib, self.ix) {
            if end {
                let private = self.record.private().on();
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
                    .go_to_end(private, cx);
            } else {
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
                    .scroll(f32::MIN, cx);
            }
            return;
        }
        let p = &self.viewer.panes[self.ix];
        if let Some(playing) = &p.play.reel {
            let last = playing.reel.len() - 1;
            return self.go_scene(if end { last } else { 0 }, None, cx);
        }
        // A skipped page looked at goes first, as the pages pair without it.
        let peeked = p.reading.book.as_ref().is_some_and(|b| b.peeked().is_some());
        self.viewer
            .reader_of(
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
            .peek(None);
        let p = &self.viewer.panes[self.ix];
        let (_, n) = p.place();
        if n == 0 {
            return;
        }
        // Book view shows the last page with the one beside it.
        let to = match (end, p.reading.layout) {
            (false, _) => 0,
            (true, Some(layout)) => layout.view_start_in(n - 1, &self.pages().alone()),
            (true, None) => n - 1,
        };
        let p = self.pane();
        // There already: loaded again, a video lost its tracks and A-B loop.
        let (at, _) = p.place();
        if at != to || peeked || p.notes.error.is_some() {
            p.go_to_place(to);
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
        self.viewer.note_opened(self.lib, self.record, self.ingest, self.ix);
    }

    /// Goes to the next play order for the pane (R), see `Pane::next_mode`.
    ///
    /// A folder in book view or vertical scroll shows its pictures one at a
    /// time while shuffled, and as pages again after, so what it shows is
    /// loaded again at once when shuffle goes on or off. It kept showing the
    /// column's or the spread's picture, stretched over the pane at the
    /// column's lower resolution.
    pub(crate) fn cycle_play_order(&mut self, cx: &mut Context<Rosier>) {
        let video = self.viewer.panes[self.ix]
            .current()
            .and_then(|i| self.lib.entries().get(i))
            .is_some_and(|e| e.kind == Kind::Video);
        let p = self.pane();
        let was = p.shuffled();
        p.next_mode(video);
        if p.shuffled() != was {
            self.order_changed(cx);
        }
        cx.notify();
    }

    /// Shows what the pane has in the order it was just given (see `cycle_play_order`).
    pub(super) fn order_changed(&mut self, cx: &mut Context<Rosier>) {
        let p = &mut self.viewer.panes[self.ix];
        if p.reading.layout.is_none() || p.reading.book.is_some() {
            return;
        }
        if p.play.video.is_some() {
            // It plays on as it is: started again it lost its tracks and
            // its A-B loop.
            let shuffled = p.shuffled();
            p.list_mut().queue_mut().arrange(shuffled, &mut self.viewer.rng);
        } else {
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
    }
}
