//! What the panes do as time goes on, which is slideshows, the places in videos and the pictures
//! let go of once nobody sees them.

use std::path::PathBuf;
use std::time::Instant;

use gpui::Context;

use crate::app::marks::plays_listed;
use crate::app::{Base, FULL_KEPT, Rosier, Screen};

/// Whether a video's place, length or volume moved since the last tick,
/// so the window has something new to draw.
pub(crate) fn video_moved(was: (f64, f64), now: (f64, f64), was_volume: f64, volume: f64) -> bool {
    was != now || was_volume != volume
}

impl super::Viewer {
    /// Lets go of the command line's picture once nothing waits for it.
    pub(crate) fn let_go_of_early(&mut self) {
        self.early.take_if(|e| e.left());
    }
}

impl crate::viewer::panes::Panes {
    /// Has the paused videos not start by themselves, and none when the panes are `away`.
    pub(crate) fn keep_videos_paused(&self, away: bool) {
        for p in self.list.iter().filter(|p| p.play.paused || away) {
            if let Some(v) = &p.play.video {
                v.keep_paused();
            }
        }
    }

    /// Lets go of pictures read at their full size that are looked at no more.
    pub(crate) fn let_go_of_full_size(&mut self, away: bool) {
        for p in self.list.iter_mut().filter(|p| p.sharp.whole.is_some()) {
            let wanted = !away && (p.wants_detail() || p.around.mode.is_some());
            p.sharp_mut().age(wanted, FULL_KEPT);
        }
    }
}

impl crate::viewer::Viewer {
    /// Lets go of the pictures the panes have ready to step to once the library has been on
    /// screen for a while, and reads them again back in the viewer. Three photos of 24
    /// megapixels take 288 MB.
    pub(crate) fn keep_ready_while_seen(&mut self, base: &mut crate::app::Base, away: bool, cx: &mut Context<Rosier>) {
        match self.pip.away_since {
            None if away => self.pip.away_since = Some(Instant::now()),
            Some(since) if away && since.elapsed() >= FULL_KEPT => {
                crate::render_images::drop_images(self.panes.clear_ready(), cx);
            }
            Some(since) if !away => {
                self.pip.away_since = None;
                if since.elapsed() >= FULL_KEPT {
                    for ix in 0..self.panes.len() {
                        if self.panes.get(ix).is_some_and(|p| p.reading.reads_pages()) {
                            self.prefetch_spread(base, ix, cx);
                        } else {
                            self.prefetch(base, ix, cx);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl crate::viewer::panes::Panes {
    /// The books the viewer shows.
    pub(crate) fn books_on_screen(&self, base: &Base) -> Vec<PathBuf> {
        if base.screen != Screen::Split {
            return Vec::new();
        }
        self.list
            .iter()
            .filter_map(|p| p.reading.book.as_ref())
            .filter_map(|b| base.lib.entries().get(b.entry))
            .map(|e| e.path.clone())
            .collect()
    }

    /// Takes over where the panes' videos are, and what has been watched of them.
    /// Tells whether something plays, and whether something shown changed.
    pub(crate) fn follow_videos(&mut self, base: &mut crate::app::Base, now: i64) -> (bool, bool) {
        let mut changed = false;
        // Not one whose last file went.
        let mut runs = self.list.iter().any(|p| p.play.slideshow && !p.play.paused && p.current().is_some());
        for p in &mut self.list {
            // The file the video was opened from is still the one listed
            // (not written over by a new export since).
            let plays_listed = p.current().is_some_and(|i| plays_listed(&base.lib, p, i));
            if let Some(v) = &p.play.video {
                if !p.play.paused {
                    v.keep_playing();
                }
                let (pos, dur, vol) = v.status();
                // Playback since the last tick counts toward the profile;
                // a jump (a seek) does not.
                let last = p.play.time.0;
                // Not one that waits for its file.
                runs |= !p.play.paused && pos != last;
                if !base.saver.private()
                    && !p.opened_private
                    && plays_listed
                    // The scenes are what is watched most as it is.
                    && p.play.reel.is_none()
                    && (0.0..2.0).contains(&(pos - last))
                    && pos > last
                    && let Some(i) = p.current()
                    && let Some(id) = base.lib.add_watched(i, last, dur, pos - last)
                {
                    base.saver.note_watched(id);
                }
                // Redrawn only when something shown changed: a paused video
                // redrew the whole window five times a second.
                if video_moved(p.play.time, (pos, dur), p.play.volume, vol) {
                    changed = true;
                }
                changed |= p.is_at((pos, dur, vol));
                if base.saver.private() {
                    p.reading_mut().video_finished(pos, dur);
                } else {
                    base.saver.note_video(&mut base.lib, p, (pos, dur), now);
                }
            }
        }
        (runs, changed)
    }
}

impl Rosier {
    /// Has the videos blur the strip under the controls, only while those show.
    pub(crate) fn want_glass(&self) {
        for (ix, p) in self.viewer.panes.iter().enumerate() {
            if let Some(v) = &p.play.video {
                v.want_glass(self.controls_visible(ix));
            }
        }
    }

    /// Goes on in the slideshows whose picture had its time. That of a picture still loading
    /// starts when it shows.
    pub(crate) fn move_slides_on(&mut self, cx: &mut Context<Self>) {
        let due: Vec<usize> = (0..self.viewer.panes.len())
            .filter(|&i| {
                self.viewer.panes[i].slide_due()
                    && self.viewer.panes.pages(&self.base.lib, i).is_some_and(|p| p.mark_ready())
            })
            .collect();
        for i in due {
            self.viewer.panes[i].reading_mut().next_step_is_auto(true);
            self.advance(i, 1, cx);
        }
    }
}
