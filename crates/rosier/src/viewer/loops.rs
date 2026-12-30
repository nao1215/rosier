//! The A-B loop of a video.

use gpui::Context;

use crate::app::Rosier;
use crate::app::marks::plays_listed;
use crate::i18n;
use crate::viewer::jobs_on_a_pane::Film;

impl Film<'_> {
    /// Handles the A-B button. It starts a loop between the
    /// A and B marks on the seek bar. Without marks they go to the ends of the
    /// video, to be dragged in. Pressed again, no loop. Each press says what it
    /// did in a note.
    pub(crate) fn toggle_ab(&mut self, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        let dur = p.play.video_length();
        if p.play.video.is_none() || dur <= 0.0 || p.play.reel.is_some() {
            return;
        }
        if p.play.ab.is_some() {
            p.play_mut().end_ab();
            self.viewer.note_key(self.ix, i18n::t("note.ab_off").to_string(), cx);
        } else if let Some(ab) = p.play_mut().take_loop(|(a, b)| a < b && b <= dur + 0.5) {
            p.play_mut().start_ab(ab);
            self.enter_loop(cx);
        } else {
            p.play_mut().start_ab((0.0, dur));
            self.viewer.note_key(self.ix, i18n::t("note.ab_start").to_string(), cx);
        }
        cx.notify();
    }

    /// Says the span of the A-B loop, if it is on, and takes a
    /// playhead outside it back to A.
    ///
    /// mpv loops only when playback crosses B, so from past it the video played
    /// on to its end.
    fn enter_loop(&mut self, cx: &mut Context<Rosier>) {
        let Some((a, b)) = self.viewer.panes.get(self.ix).and_then(|p| p.play.ab) else { return };
        let now = self.viewer.panes[self.ix].play.video.as_ref().map(|v| v.status().0);
        if now.is_some_and(|t| t < a || t > b) {
            self.viewer.panes[self.ix].go_to_loop(a);
        }
        let text = i18n::tf("note.ab_loop", &[("a", i18n::clock(a)), ("b", i18n::clock(b))]);
        self.viewer.note_key(self.ix, text, cx);
    }

    /// Drags mark B (or A, `b` false) of the A-B loop to fraction
    /// `f` of the video. The seek bar's preview shows the frame there.
    pub(crate) fn drag_ab(&mut self, b: bool, f: f64, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        let Some(marks) = p.play.ab_marks().filter(|_| p.play.video.is_some()) else { return };
        let dur = p.play.video_length();
        let Some((a, b_)) = crate::pane::drag_ab(marks, b, f * dur, dur) else { return };
        p.play_mut().move_ab((a, b_));
        let shown = if b { b_ } else { a } / dur;
        self.hover_seek(Some(shown as f32), cx);
    }

    /// Ends the drag of an A-B mark, and keeps the loop with the
    /// video.
    pub(crate) fn ab_dropped(&mut self, cx: &mut Context<Rosier>) {
        self.hover_seek(None, cx);
        self.enter_loop(cx);
        self.keep_loop();
    }

    /// Keeps the A-B loop of the video with its file, as its marks
    /// are now. One over the whole video is none. Nothing is kept in private
    /// mode.
    pub(crate) fn keep_loop(&mut self) {
        let Some(p) = self.viewer.panes.get(self.ix) else { return };
        let Some(i) = p
            .current()
            .filter(|&i| !self.base.saver.private() && !p.opened_private && plays_listed(&self.base.lib, p, i))
        else {
            return;
        };
        // Nothing was dragged yet, and any loop looks like the whole of it.
        if p.play.video_length() <= 0.0 {
            return;
        }
        let ab = p.play.ab_marks().filter(|&ab| !p.play.is_whole(ab));
        let marked = self.base.lib.set_loop(i, ab);
        self.base.keep(marked);
    }
}
