//! The clock that moves slideshows on and follows what plays.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::Context;

use super::marks::{note_place, plays_listed};
use super::recent::RecentRow;
use super::{FULL_KEPT, Rosier, Screen, controls_idle, now_secs, tags};
use crate::pane::Pane;

/// Whether a video's place, length or volume moved since the last tick,
/// so the window has something new to draw.
pub(crate) fn video_moved(was: (f64, f64), now: (f64, f64), was_volume: f64, volume: f64) -> bool {
    was != now || was_volume != volume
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
        self.viewer
            .panes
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
        if let Some(check) = self.ingest.watch.as_ref().and_then(crate::watch::Watch::missed_one_is_back) {
            cx.spawn(async move |this, cx| {
                let back = cx.background_executor().spawn(async move { check() }).await;
                let _ = this.update(cx, |this, cx| {
                    if back && this.ingest.watch.is_some() {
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
        let mut runs = self.viewer.panes.iter().any(|p| p.slideshow && !p.paused && p.current().is_some());
        for p in &mut self.viewer.panes {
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
                if !self.saver.private
                    && !p.opened_private
                    && plays_listed
                    // The scenes are what is watched most as it is.
                    && p.reel.is_none()
                    && (0.0..2.0).contains(&(pos - last))
                    && pos > last
                    && let Some(i) = p.current()
                    && let Some(id) = self.lib.add_watched(i, last, dur, pos - last)
                {
                    self.saver.unsaved.heat.insert(id);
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
                if self.saver.private {
                    p.video_finished(pos, dur);
                } else {
                    let noted = note_place(&mut self.lib, &mut self.saver.unsaved.dropped, p, (pos, dur), now);
                    self.saver.unsaved.note(noted);
                }
            }
        }
        (runs, changed)
    }

    pub(crate) fn tick(&mut self, cx: &mut Context<Self>) {
        self.window.ticks = self.window.ticks.wrapping_add(1);
        self.lock_when_left(cx);
        self.viewer.early.take_if(|e| e.left());
        self.let_boards_go();
        // A page turned or scrolled under the magnifier.
        self.update_loupe(cx);
        if self.window.ticks.is_multiple_of(5) {
            self.save_session();
            // A book left open keeps its drive from being ejected.
            let shown = self.books_on_screen();
            cx.background_executor().spawn(async move { crate::book::close_unused(Instant::now(), &shown) }).detach();
        }
        if self.window.ticks.is_multiple_of(150) {
            self.look_for_missed_source(cx);
        }
        self.note_scroll();
        self.turn_tiles(cx);
        let away = self.screen != Screen::Split && self.viewer.pip.is_none();
        for p in self.viewer.panes.iter().filter(|p| p.paused || away) {
            if let Some(v) = &p.video {
                v.keep_paused();
            }
        }
        if self.boards.playing() {
            self.used(cx);
        }
        for p in self.viewer.panes.iter_mut().filter(|p| p.sharp.whole.is_some()) {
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
        let shown: Vec<bool> = (0..self.viewer.panes.len()).map(|ix| self.controls_visible(ix)).collect();
        for (p, on) in self.viewer.panes.iter().zip(shown) {
            if let Some(v) = &p.video {
                v.want_glass(on);
            }
        }
        // A tile preview stops once the library is left.
        let on_row = self.viewer.recent.as_ref().is_some_and(RecentRow::flipping);
        if self.screen != Screen::Browse && self.browser.pointed.play.is_some() && !on_row {
            self.hover_tile(None, (0, 0), cx);
        }
        let now = now_secs();
        let (runs, mut changed) = self.follow_videos(now);
        if runs {
            self.used(cx);
        }
        changed |= self.note_book_pages(now);
        if self.window.ticks.is_multiple_of(25) {
            changed |= self.save_watch();
        }
        // What is looked at through the magnifier stays, and has its whole
        // time again once the magnifier is gone.
        if let Some(p) = self.viewer.loupe.as_ref().and_then(|l| self.viewer.panes.get_mut(l.pane)) {
            p.shown_at = Instant::now();
        }
        // So does the one whose tags are open, which would close with it.
        if let Some(tags::TagsOf::Pane(ix, _)) = &self.browser.tagging.open
            && let Some(p) = self.viewer.panes.get_mut(*ix)
        {
            p.shown_at = Instant::now();
        }
        if let Some(generation) = self.browser.tagging.ended.take_if(|_| self.browser.tagging.open.is_none()) {
            self.on_video(generation, crate::video::Msg::Ended, cx);
        }
        // A picture still loading is not skipped: its time starts when it shows.
        let due: Vec<usize> =
            (0..self.viewer.panes.len()).filter(|&i| self.viewer.panes[i].slide_due() && self.mark_ready(i)).collect();
        for i in due {
            self.viewer.panes[i].auto_step_next = true;
            self.advance(i, 1, cx);
        }
        if self.viewer.controls.shown && self.viewer.controls.moved_at.elapsed() >= controls_idle() {
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// Lets go of the pictures the panes have ready to step to once the library has been on
    /// screen for a while, and reads them again back in the viewer. Three photos of 24
    /// megapixels take 288 MB.
    fn keep_ready_while_seen(&mut self, away: bool, cx: &mut Context<Self>) {
        match self.viewer.away_since {
            None if away => self.viewer.away_since = Some(Instant::now()),
            Some(since) if away && since.elapsed() >= FULL_KEPT => {
                let ready = self.viewer.panes.iter_mut().flat_map(Pane::clear_ready).collect();
                crate::render_images::drop_images(ready, cx);
            }
            Some(since) if !away => {
                self.viewer.away_since = None;
                if since.elapsed() >= FULL_KEPT {
                    for ix in 0..self.viewer.panes.len() {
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
