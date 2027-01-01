//! What the panes do as time goes on, which is slideshows, the places in videos and the pictures
//! let go of once nobody sees them.

use std::path::PathBuf;
use std::time::Instant;

use gpui::Context;

use crate::app::{FULL_KEPT, Rosier};
use crate::pane::Step;
use crate::saver::noted_for;
use crate::viewer::Viewer;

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

impl Viewer {
    /// Lets go of the pictures the panes have ready to step to once the library has been on
    /// screen for a while, and reads them again back in the viewer. Three photos of 24
    /// megapixels take 288 MB.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn keep_ready_while_seen(
        &mut self,
        lib: &mut crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        away: bool,
        cx: &mut Context<Rosier>,
    ) {
        match self.pip.away_since {
            None if away => self.pip.away_since = Some(Instant::now()),
            Some(since) if away && since.elapsed() >= FULL_KEPT => {
                self.panes.iter_mut().for_each(|p| p.ahead_mut().clear());
            }
            Some(since) if !away => {
                self.pip.away_since = None;
                if since.elapsed() >= FULL_KEPT {
                    for ix in 0..self.panes.len() {
                        if self.panes.in_column(lib, ix) {
                            // It has pages of its own, which are there still.
                        } else if self.panes[ix].reading.reads_pages() {
                            self.reader_of(lib, settings, record, nav, ingest, home, window, tagging, ix)
                                .prefetch_spread(cx);
                        } else {
                            self.stepper_of(lib, settings, record, nav, ingest, home, window, tagging, ix).prefetch(cx);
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
    pub(crate) fn books_on_screen(
        &self,
        lib: &crate::library::Library,
        nav: &crate::navigation::Navigation,
    ) -> Vec<PathBuf> {
        if !nav.in_player() {
            return Vec::new();
        }
        self.list
            .iter()
            .filter_map(|p| p.reading.book.as_ref())
            .filter_map(|b| lib.entries().get(b.entry))
            .map(|e| e.path.clone())
            .collect()
    }

    /// Takes over where the panes' videos are, and what has been watched of them.
    /// Tells whether something plays, and whether something shown changed.
    pub(crate) fn follow_videos(
        &mut self,
        lib: &mut crate::library::Library,
        record: &mut crate::record::Record,
        now: i64,
    ) -> (bool, bool) {
        let mut changed = false;
        // Not one whose last file went.
        let mut runs = self.list.iter().any(|p| p.play.slideshow && !p.play.paused && p.current().is_some());
        for p in &mut self.list {
            let noted = noted_for(lib, p, record.private().on());
            if let Some(v) = &p.play.video {
                if !p.play.paused {
                    v.keep_playing();
                }
                let Some((pos, dur, vol)) = p.video_status() else { continue };
                // Playback since the last tick counts toward the profile;
                // a jump (a seek) does not.
                let last = p.play.time.0;
                // Not one that waits for its file.
                runs |= !p.play.paused && pos != last;
                // The scenes are what is watched most as it is.
                if p.play.reel.is_none()
                    && (0.0..2.0).contains(&(pos - last))
                    && pos > last
                    && let Some(i) = noted
                    && let Some(watched) = lib.add_watched(i, last, dur, pos - last)
                {
                    record.note_watched(watched);
                }
                // Redrawn only when something shown changed: a paused video
                // redrew the whole window five times a second.
                if video_moved(p.play.time, (pos, dur), p.play.volume, vol) {
                    changed = true;
                }
                changed |= p.is_at((pos, dur, vol));
                if record.private().on() {
                    p.reading_mut().video_finished(pos, dur);
                } else {
                    record.note_video(lib, p, (pos, dur), now);
                }
            }
        }
        (runs, changed)
    }
}

impl Viewer {
    /// Goes on in the slideshows whose picture had its time. That of a picture still loading
    /// starts when it shows.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn move_slides_on(
        &mut self,
        lib: &mut crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        cx: &mut Context<Rosier>,
    ) {
        let due: Vec<usize> = (0..self.panes.len())
            .filter(|&i| self.panes[i].slide_due() && self.panes.pages(lib, i).is_some_and(|p| p.mark_ready()))
            .collect();
        for i in due {
            self.stepper_of(lib, settings, record, nav, ingest, home, window, tagging, i).advance(Step::AUTO, cx);
        }
    }
}

impl Viewer {
    /// Has the videos blur the strip under the controls, only while those show.
    pub(crate) fn want_glass(&self, tagging: &crate::tagging::Tagging) {
        for (ix, p) in self.panes.iter().enumerate() {
            if let Some(v) = &p.play.video {
                v.want_glass(self.controls_visible(tagging, ix));
            }
        }
    }
}
