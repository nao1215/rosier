//! What goes on by itself, which is the clock that moves slideshows on and looks after what plays.

use super::marks::note_place;
use super::marks::plays_listed;
use super::recent::RecentRow;
use super::{FULL_KEPT, Rosier, Screen, controls_idle, no_backdrop, now_secs, place_in, tags};
use crate::media::Kind;
use crate::pane::Pane;
use crate::viewer::loupe::HeldBy;
use gpui::Context;
use gpui::px;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

/// Whether a video's place, length or volume moved since the last tick,
/// so the window has something new to draw.
pub(crate) fn video_moved(was: (f64, f64), now: (f64, f64), was_volume: f64, volume: f64) -> bool {
    was != now || was_volume != volume
}

/// Keeps ROSIER_BUSY_FILE saying "busy" or "idle" for the screenshot tests
/// (tests/screens), so a step can wait until rosier has settled.
#[cfg(feature = "devtools")]
pub fn report_busy(view: &gpui::Entity<Rosier>, cx: &mut gpui::App) {
    let Some(path) = std::env::var_os("ROSIER_BUSY_FILE").map(PathBuf::from) else { return };
    // A note over a pane counts too: a screenshot is taken after it has gone,
    // not as it may or may not still show. (Only here: the latency trace must
    // not wait for it.)
    let busy = |r: &Rosier| {
        let note = r.month_shown.1.is_some() || r.panes.iter().any(|p| p.note.is_some());
        r.busy_reason().or(note.then_some("note"))
    };
    let last = std::rc::Rc::new(std::cell::Cell::new(None));
    // Work that starts is told at once. The timer below can come too late for
    // it on a busy runner: the support page was shot without its pictures.
    let (told, to) = (last.clone(), path.clone());
    cx.observe(view, move |view, cx| {
        if let Some(reason) = busy(view.read(cx))
            && told.get() != Some(Some(reason))
        {
            let _ = std::fs::write(&to, format!("busy: {reason}"));
            told.set(Some(Some(reason)));
        }
    })
    .detach();
    let view = view.downgrade();
    cx.spawn(async move |cx| {
        // A file next to it ending in .quit asks rosier to close as if the
        // user had: a coverage build writes its counts only when the
        // process exits normally, not when the test runner kills it.
        let quit = path.with_extension("quit");
        // And one ending in .rest has the pointer rest at once, so the
        // controls go without a test waiting out controls_idle. The test
        // writes "busy" to the busy file first, and the state is written
        // again after the rest, so a wait for "idle" waits for the rest.
        let rest = path.with_extension("rest");
        // One ending in .magnify, holding a place in the window ("640 400"),
        // puts the magnifier up there as X held does: the test runner
        // presses keys and buttons but cannot hold them.
        let magnify = path.with_extension("magnify");
        loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            if quit.exists() {
                cx.update(|cx| cx.quit());
                return;
            }
            if let Some((x, y)) = std::fs::read_to_string(&magnify).ok().and_then(|at| place_in(&at)) {
                let _ = std::fs::remove_file(&magnify);
                let _ = view.update(cx, |r, cx| r.loupe_at(gpui::point(px(x), px(y)), HeldBy::Key, cx));
                last.set(None);
            }
            if rest.exists() {
                let _ = std::fs::remove_file(&rest);
                let Ok(()) = view.update(cx, |r, cx| r.rest_pointer(cx)) else { return };
                // Written on the next pass, after the frame without them.
                last.set(None);
                continue;
            }
            let Ok(reason) = view.read_with(cx, |r, _| busy(r)) else { return };
            if last.get() != Some(reason) {
                let _ = std::fs::write(&path, reason.map_or("idle".to_string(), |r| format!("busy: {r}")));
                last.set(Some(reason));
            }
        }
    })
    .detach();
}

impl Rosier {
    /// Calls `tick` five times a second, to advance image slideshows and
    /// refresh video position and volume for the controls.
    pub(super) fn spawn_clock(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The books the viewer shows.
    fn books_on_screen(&self) -> Vec<PathBuf> {
        if self.screen != Screen::Split {
            return Vec::new();
        }
        self.panes
            .iter()
            .filter_map(|p| p.book.as_ref())
            .filter_map(|b| self.lib.entries.get(b.entry))
            .map(|e| e.path.clone())
            .collect()
    }

    /// A source that is not watched (a drive not plugged in at start, or
    /// taken out since) and is there now is watched from now on, and
    /// read. In the library too, where the user waits for its files.
    /// This looks at each source off this thread, so a network drive
    /// that does not answer does not hold up the window.
    fn look_for_missed_source(&self, cx: &mut Context<Self>) {
        if let Some(check) = self.watch.as_ref().and_then(crate::watch::Watch::missed_one_is_back) {
            cx.spawn(async move |this, cx| {
                let back = cx.background_executor().spawn(async move { check() }).await;
                let _ = this.update(cx, |this, cx| {
                    if back && this.watch.is_some() {
                        this.watch_again(cx);
                        this.rescan(cx);
                    }
                });
            })
            .detach();
        }
    }

    /// Takes over where the panes' videos are, and what has been watched of them.
    /// Tells whether something plays, and whether something shown changed.
    fn follow_videos(&mut self, now: i64) -> (bool, bool) {
        let mut changed = false;
        // Not one whose last file went.
        let mut runs = self.panes.iter().any(|p| p.slideshow && !p.paused && p.current().is_some());
        for p in &mut self.panes {
            // The file the video was opened from is still the one listed
            // (not written over by a new export since).
            let plays_listed = p.current().is_some_and(|i| plays_listed(&self.lib, p, i));
            if let Some(v) = &p.video {
                if !p.paused {
                    v.keep_playing();
                }
                let (pos, dur, vol) = v.status();
                // Playback since the last tick counts toward the profile;
                // a jump (a seek) does not.
                let last = p.time.0;
                // Not one that waits for its file.
                runs |= !p.paused && pos != last;
                if !self.private
                    && !p.opened_private
                    && plays_listed
                    // The scenes are what is watched most as it is.
                    && p.reel.is_none()
                    && (0.0..2.0).contains(&(pos - last))
                    && pos > last
                    && let Some(i) = p.current()
                    && let Some(id) = self.lib.add_watched(i, last, dur, pos - last)
                {
                    self.unsaved.heat.insert(id);
                }
                // Redrawn only when something shown changed: a paused video
                // redrew the whole window five times a second.
                if video_moved(p.time, (pos, dur), p.volume, vol) {
                    changed = true;
                }
                p.time = (pos, dur);
                if let Some(playing) = &mut p.reel {
                    playing.is_at(pos);
                }
                p.back_at.take_if(|b| b.reached(pos, dur));
                // The video's own size, not the picture's before it.
                if let Some(size) = v.source_size().filter(|&s| s != p.full) {
                    p.full = size;
                    changed = true;
                }
                if let Some(tracks) = v.new_tracks() {
                    p.tracks = tracks;
                    changed = true;
                }
                if p.chapters.is_empty() {
                    p.chapters = v.chapters();
                    changed |= !p.chapters.is_empty();
                }
                p.volume = vol;
                if self.private {
                    p.video_finished(pos, dur);
                } else {
                    let noted = note_place(&mut self.lib, &mut self.unsaved.dropped, p, (pos, dur), now);
                    self.unsaved.note(noted);
                }
            }
        }
        (runs, changed)
    }

    pub(crate) fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks = self.ticks.wrapping_add(1);
        self.lock_when_left(cx);
        self.early.take_if(|e| e.left());
        self.let_boards_go();
        // A page turned or scrolled under the magnifier.
        self.update_loupe(cx);
        if self.ticks.is_multiple_of(5) {
            self.save_session();
            // A book left open keeps its drive from being ejected.
            let shown = self.books_on_screen();
            cx.background_executor().spawn(async move { crate::book::close_unused(Instant::now(), &shown) }).detach();
        }
        if self.ticks.is_multiple_of(150) {
            self.look_for_missed_source(cx);
        }
        self.note_scroll();
        self.turn_tiles(cx);
        let away = self.screen != Screen::Split && self.pip.is_none();
        for p in self.panes.iter().filter(|p| p.paused || away) {
            if let Some(v) = &p.video {
                v.keep_paused();
            }
        }
        if self.boards.playing() {
            self.used(cx);
        }
        for p in self.panes.iter_mut().filter(|p| p.sharp.whole.is_some()) {
            if !away && (p.wants_detail() || p.around.mode.is_some()) {
                p.sharp.wanted_at = Instant::now();
            } else if p.sharp.wanted_at.elapsed() >= FULL_KEPT {
                p.sharp.whole = None;
            }
        }
        self.keep_ready_while_seen(away, cx);
        self.keep_scenes(cx);
        self.settle_scenes(cx);
        self.open_scenes_ahead();
        if away {
            return;
        }
        self.end_fades(cx);
        // Videos blur the strip under the controls only while they show.
        let shown: Vec<bool> = (0..self.panes.len()).map(|ix| self.controls_visible(ix)).collect();
        for (p, on) in self.panes.iter().zip(shown) {
            if let Some(v) = &p.video {
                v.want_glass(on);
            }
        }
        // A tile preview stops once the library is left.
        let on_row = self.recent.as_ref().is_some_and(RecentRow::flipping);
        if self.screen != Screen::Browse && self.pointed.play.is_some() && !on_row {
            self.hover_tile(None, (0, 0), cx);
        }
        let now = now_secs();
        let (runs, mut changed) = self.follow_videos(now);
        if runs {
            self.used(cx);
        }
        changed |= self.note_book_pages(now);
        if self.ticks.is_multiple_of(25) {
            changed |= self.save_watch();
        }
        // What is looked at through the magnifier stays, and has its whole
        // time again once the magnifier is gone.
        if let Some(p) = self.loupe.as_ref().and_then(|l| self.panes.get_mut(l.pane)) {
            p.shown_at = Instant::now();
        }
        // So does the one whose tags are open, which would close with it.
        if let Some(tags::TagsOf::Pane(ix, _)) = &self.tagging.open
            && let Some(p) = self.panes.get_mut(*ix)
        {
            p.shown_at = Instant::now();
        }
        if let Some(generation) = self.tagging.ended.take_if(|_| self.tagging.open.is_none()) {
            self.on_video(generation, crate::video::Msg::Ended, cx);
        }
        // A picture still loading is not skipped: its time starts when it shows.
        let due: Vec<usize> =
            (0..self.panes.len()).filter(|&i| self.panes[i].slide_due() && self.mark_ready(i)).collect();
        for i in due {
            self.panes[i].auto_step_next = true;
            self.advance(i, 1, cx);
        }
        if self.controls.shown && self.controls.moved_at.elapsed() >= controls_idle() {
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// What rosier is still busy with, for the screenshot tests. None once it
    /// has settled.
    #[cfg(feature = "devtools")]
    pub(crate) fn busy_reason(&self) -> Option<&'static str> {
        // A pane still showing the item before (until the new one's picture or
        // first video frame arrives) is waiting too. A column of pages scrolls
        // without a new frame of its own: it waits only while it has none.
        // Only in the player: a pane restored with the library on screen
        // loads its picture when the player opens.
        let waiting_pane = self.screen == Screen::Split
            && self.panes.iter().enumerate().any(|(ix, p)| {
                p.current().is_some() && !p.on_screen() && (p.frame.is_none() || self.strip_at(ix).is_none())
            });
        // The selected tile is on show with its thumbnail, but not yet its
        // backdrop (a selection the filters hide gets none).
        let backdrop = !no_backdrop()
            && self.selected.is_some_and(|i| {
                self.screen == Screen::Browse
                    && !self.has_backdrop_of(i)
                    && !self.thumbs.failed(i)
                    && self.shown.contains(&i)
            });
        // A book tile under the resting pointer, before its first page
        // shows: a shot taken then would have the still cover or the page,
        // depending on the moment. It flips once the pointer has moved.
        let flip_pending = self.pointed.tile.filter(|_| self.pointed.moved).is_some_and(|i| {
            (self.screen == Screen::Browse || self.recent_flips(i)) && {
                self.lib.entries.get(i).is_some_and(|e| e.kind == Kind::Book) && self.tile_frame(i).is_none()
            }
        });
        [
            (self.indexing, "indexing"),
            (self.looks_at_drops(), "what was dropped"),
            (self.reading.lengths, "video lengths"),
            (self.reading.taken, "dates taken"),
            (self.reading.prompts.is_some(), "prompts"),
            (self.reading.shapes, "picture sizes"),
            (self.reading.pages, "book pages"),
            (self.colors_busy(), "folder colors"),
            (self.backdrop.making() || backdrop, "backdrop"),
            (self.thumbs.pending > 0 || self.strip_thumbs.pending > 0, "thumbnails"),
            (self.page_thumbs.busy(), "pages in the filmstrip"),
            (flip_pending, "book flip"),
            (waiting_pane, "pane picture"),
            (self.panes.iter().any(|p| p.sharp.busy || p.sharp.loading.is_some()), "full resolution"),
            // A picture decoded again at a larger size swaps in over the one
            // on screen. A shot taken before it lands has the first decode,
            // whose edges resample differently.
            (self.panes.iter().any(crate::optrace::sharpening), "sharper picture"),
            (self.panes.iter().any(|p| p.around.busy || p.around.again), "sphere view"),
            (self.crisping.is_some(), "sharp enlarging"),
            (self.loupe_busy(), "magnifier"),
            (self.boards.busy(), "board"),
            (self.settings_window.as_ref().is_some_and(|w| w.loading()), "settings"),
        ]
        .into_iter()
        .find_map(|(on, why)| on.then_some(why))
    }

    /// Lets go of the pictures the panes have ready to step to once the library has been on
    /// screen for a while, and reads them again back in the viewer. Three photos of 24
    /// megapixels take 288 MB.
    fn keep_ready_while_seen(&mut self, away: bool, cx: &mut Context<Self>) {
        match self.away_since {
            None if away => self.away_since = Some(Instant::now()),
            Some(since) if away && since.elapsed() >= FULL_KEPT => {
                let ready = self.panes.iter_mut().flat_map(Pane::take_all_ready).collect();
                crate::render_images::drop_images(ready, cx);
            }
            Some(since) if !away => {
                self.away_since = None;
                if since.elapsed() >= FULL_KEPT {
                    for ix in 0..self.panes.len() {
                        if self.reads_pages(ix) {
                            self.prefetch_spread(ix, cx);
                        } else {
                            self.prefetch(ix, cx);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
