//! What keys do to the chosen pane.

use crate::library::Library;
use gpui::Context;

use crate::app::Rosier;
use crate::command::Viewing;
use crate::i18n;

/// How far Up and Down move a vertical scroll, as a part of the pane's height.
const ARROW_SCROLL: f32 = 0.15;

impl crate::viewer::Viewer {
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

impl crate::viewer::Viewer {
    /// Says the speed of a video or animation over its pane: "1.5×".
    pub(crate) fn note_speed(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        if self.panes[ix].play.video.is_some() || self.panes[ix].is_animation() {
            let text = i18n::times(self.panes[ix].play.speed);
            self.note_key(ix, text, cx);
        }
    }

    /// Says a video's volume over its pane, or that it is muted.
    pub(crate) fn note_volume(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        let p = &self.panes[ix];
        let text = if p.play.muted {
            i18n::t("note.muted").to_string()
        } else {
            i18n::tf("note.volume", &[("n", format!("{:.0}", p.play.volume))])
        };
        self.note_key(ix, text, cx);
    }
}

impl crate::viewer::Viewer {
    /// Moves the column of pane `f` a little.
    pub(crate) fn scroll_by_key(
        &mut self,
        base: &mut crate::app::Base,
        f: usize,
        down: bool,
        cx: &mut Context<Rosier>,
    ) {
        let step = self.panes[f].view.rect.3 * ARROW_SCROLL;
        let before = self.panes[f].cursor();
        self.strip_of(base, f).scroll(if down { step } else { -step }, cx);
        // Scrolled back from the end, a slideshow glides on, as with
        // the wheel. Still at the end, its wait goes on.
        if self.panes[f].cursor() != before {
            self.panes[f].reading_mut().column_mut().stopped = false;
        }
    }

    /// Goes `delta` chapters on in the video of pane `f`.
    ///
    /// Without chapters it is the next or previous file, as over a picture. Until
    /// mpv has read the file (no duration yet), whether it has chapters is
    /// unknown, and the key does nothing. A lone video stays (see `advance`), and
    /// only the panes in sync with it go on.
    pub(crate) fn step_chapter(
        &mut self,
        base: &mut crate::app::Base,
        f: usize,
        delta: isize,
        cx: &mut Context<Rosier>,
    ) {
        let p = &self.panes[f];
        if p.play.reel.is_some() {
            return self.stepper_of(base, f).by_hand(delta, cx);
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
                    self.panes[f].went_to_chapter(chapters[to as usize]);
                    self.note_key(f, text, cx);
                }
            }
            Some(_) if p.play.time.1 <= 0.0 => {}
            _ => self.stepper_of(base, f).by_hand(delta, cx),
        }
    }
}
