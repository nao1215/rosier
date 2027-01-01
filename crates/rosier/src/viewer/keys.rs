//! What keys do to the chosen pane.

use crate::library::Library;
use crate::viewer::Viewer;
use crate::viewer::jobs_on_a_pane::{Film, Hand};
use gpui::Context;

use crate::app::Rosier;
use crate::command::Viewing;
use crate::i18n;

/// How far Up and Down move a vertical scroll, as a part of the pane's height.
const ARROW_SCROLL: f32 = 0.15;

impl Viewer {
    /// What the chosen pane has that keys go by.
    pub(crate) fn viewing(&self, lib: &Library) -> Viewing {
        let p = &self.panes[self.panes.focused];
        Viewing {
            video: p.play.video.is_some(),
            scenes: p.play.reel.is_some(),
            column: self.panes.in_column(lib, self.panes.focused),
        }
    }
}

impl Film<'_> {
    /// Goes `delta` chapters on in the video.
    ///
    /// Without chapters it is the next or previous file, as over a picture. Until
    /// mpv has read the file (no duration yet), whether it has chapters is
    /// unknown, and the key does nothing. A lone video stays (see `advance`), and
    /// only the panes in sync with it go on.
    pub(crate) fn step_chapter(&mut self, delta: isize, cx: &mut Context<Rosier>) {
        let p = &self.viewer.panes[self.ix];
        if p.play.reel.is_some() {
            return self
                .viewer
                .stepper_of(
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
                .by_hand(delta, cx);
        }
        let chapters = p.play.video.as_ref().map_or_default(|v| v.chapters());
        match &p.play.video {
            Some(v) if !chapters.is_empty() => {
                // The chapter it goes to: from the one mpv plays now.
                // Guessed from the time shown, a step just before a
                // chapter was taken for one a chapter further.
                let now = v.chapter().unwrap_or(0) as isize;
                // Back from well into a chapter is to its start.
                let into = |start: &f64| v.status().0 - start > rosier_media::video::INTO_CHAPTER;
                let to_start = delta < 0 && usize::try_from(now).is_ok_and(|k| chapters.get(k).is_some_and(into));
                let to = if to_start { now } else { now + delta };
                v.step_chapter(delta as i32);
                if (0..chapters.len() as isize).contains(&to) {
                    let text =
                        i18n::tf("note.chapter", &[("n", (to + 1).to_string()), ("total", chapters.len().to_string())]);
                    self.viewer.panes[self.ix].went_to_chapter(chapters[to as usize]);
                    self.viewer.note_key(self.ix, text, cx);
                }
            }
            Some(_) if p.play.time.1 <= 0.0 => {}
            _ => self
                .viewer
                .stepper_of(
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
                .by_hand(delta, cx),
        }
    }
}

impl Film<'_> {
    /// Says the speed of a video or animation over its pane: "1.5×".
    pub(crate) fn note_speed(&mut self, cx: &mut Context<Rosier>) {
        if self.viewer.panes[self.ix].play.video.is_some() || self.viewer.panes[self.ix].is_animation() {
            let text = i18n::times(self.viewer.panes[self.ix].play.speed);
            self.viewer.note_key(self.ix, text, cx);
        }
    }

    /// Says a video's volume over its pane, or that it is muted.
    pub(crate) fn note_volume(&mut self, cx: &mut Context<Rosier>) {
        let p = &self.viewer.panes[self.ix];
        let text = if p.play.muted {
            i18n::t("note.muted").to_string()
        } else {
            i18n::tf("note.volume", &[("n", format!("{:.0}", p.play.volume))])
        };
        self.viewer.note_key(self.ix, text, cx);
    }
}

impl Hand<'_> {
    /// Moves the column a little.
    pub(crate) fn scroll(&mut self, down: bool, cx: &mut Context<Rosier>) {
        let step = self.viewer.panes[self.ix].view.rect.3 * ARROW_SCROLL;
        let before = self.viewer.panes[self.ix].cursor();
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
            .scroll(if down { step } else { -step }, cx);
        // Scrolled back from the end, a slideshow glides on, as with
        // the wheel. Still at the end, its wait goes on.
        if self.viewer.panes[self.ix].cursor() != before {
            self.viewer.panes[self.ix].reading_mut().column_mut().stopped = false;
        }
    }
}
