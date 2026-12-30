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
        let p = &self.panes[self.focused];
        Viewing {
            video: p.video.is_some(),
            scenes: p.reel.is_some(),
            column: self.strip_at(lib, self.focused).is_some(),
        }
    }
}

impl crate::viewer::Viewer {
    /// Says the speed of a video or animation over its pane: "1.5×".
    pub(crate) fn note_speed(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        if self.panes[ix].video.is_some() || self.panes[ix].is_animation() {
            let text = i18n::times(self.panes[ix].speed);
            self.note_key(ix, text, cx);
        }
    }

    /// Says a video's volume over its pane, or that it is muted.
    pub(crate) fn note_volume(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        let p = &self.panes[ix];
        let text = if p.muted {
            i18n::t("note.muted").to_string()
        } else {
            i18n::tf("note.volume", &[("n", format!("{:.0}", p.volume))])
        };
        self.note_key(ix, text, cx);
    }
}

impl Rosier {
    /// Moves the column of pane `f` a little.
    pub(crate) fn scroll_by_key(&mut self, f: usize, down: bool, cx: &mut Context<Self>) {
        let step = self.viewer.panes[f].rect.3 * ARROW_SCROLL;
        let at = |p: &crate::pane::Pane| (p.page, p.pos, p.column.scroll);
        let before = at(&self.viewer.panes[f]);
        self.scroll_strip(f, if down { step } else { -step }, cx);
        // Scrolled back from the end, a slideshow glides on, as with
        // the wheel. Still at the end, its wait goes on.
        if at(&self.viewer.panes[f]) != before {
            self.viewer.panes[f].column_mut().go_on();
        }
    }

    /// Goes `delta` chapters on in the video of pane `f`.
    ///
    /// Without chapters it is the next or previous file, as over a picture. Until
    /// mpv has read the file (no duration yet), whether it has chapters is
    /// unknown, and the key does nothing. A lone video stays (see `advance`), and
    /// only the panes in sync with it go on.
    pub(crate) fn step_chapter(&mut self, f: usize, delta: isize, cx: &mut Context<Self>) {
        let p = &self.viewer.panes[f];
        if p.reel.is_some() {
            return self.step_by_hand(f, delta, cx);
        }
        let chapters = p.video.as_ref().map_or_default(|v| v.chapters());
        match &p.video {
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
                    // A chapter past B leaves the A-B loop, as any
                    // seek past it does.
                    self.viewer.panes[f].leave_ab_past(chapters[to as usize]);
                    self.viewer.note_key(f, text, cx);
                }
            }
            Some(_) if p.time.1 <= 0.0 => {}
            _ => self.step_by_hand(f, delta, cx),
        }
    }
}
