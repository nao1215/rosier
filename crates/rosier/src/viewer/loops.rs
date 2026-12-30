//! The A-B loop of a video.

use gpui::Context;

use crate::app::Rosier;
use crate::i18n;

impl crate::viewer::Viewer {
    /// Handles the A-B button of video pane `ix`. It starts a loop between the
    /// A and B marks on the seek bar. Without marks they go to the ends of the
    /// video, to be dragged in. Pressed again, no loop. Each press says what it
    /// did in a note.
    pub(crate) fn toggle_ab(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let dur = p.video_length();
        if p.video.is_none() || dur <= 0.0 || p.reel.is_some() {
            return;
        }
        if p.ab.is_some() {
            p.end_ab();
            self.note_key(ix, i18n::t("note.ab_off").to_string(), cx);
        } else if let Some(ab) = p.take_loop(|(a, b)| a < b && b <= dur + 0.5) {
            p.start_ab(ab);
            self.enter_loop(ix, cx);
        } else {
            p.start_ab((0.0, dur));
            self.note_key(ix, i18n::t("note.ab_start").to_string(), cx);
        }
        cx.notify();
    }

    /// Says the span of the A-B loop of pane `ix`, if it is on, and takes a
    /// playhead outside it back to A.
    ///
    /// mpv loops only when playback crosses B, so from past it the video played
    /// on to its end.
    fn enter_loop(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        let Some((a, b)) = self.panes.get(ix).and_then(|p| p.ab) else { return };
        if let Some(video) = &self.panes[ix].video {
            let t = video.status().0;
            if t < a || t > b {
                video.seek_to(a);
            }
        }
        let text = i18n::tf("note.ab_loop", &[("a", i18n::clock(a)), ("b", i18n::clock(b))]);
        self.note_key(ix, text, cx);
    }
}

impl crate::viewer::Viewer {
    /// Drags mark B (or A, `b` false) of video pane `ix`'s A-B loop to fraction
    /// `f` of the video. The seek bar's preview shows the frame there.
    pub(crate) fn drag_ab(
        &mut self,
        base: &mut crate::app::Base,
        ix: usize,
        b: bool,
        f: f64,
        cx: &mut Context<Rosier>,
    ) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let Some(marks) = p.ab_marks().filter(|_| p.video.is_some()) else { return };
        let dur = p.video_length();
        let Some((a, b_)) = crate::pane::drag_ab(marks, b, f * dur, dur) else { return };
        p.move_ab((a, b_));
        let shown = if b { b_ } else { a } / dur;
        self.hover_seek(base, ix, Some(shown as f32), cx);
    }
}

impl Rosier {
    /// Ends the drag of an A-B mark of pane `ix`, and keeps the loop with the
    /// video.
    pub(crate) fn ab_dropped(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.viewer.hover_seek(&mut self.base, ix, None, cx);
        self.viewer.enter_loop(ix, cx);
        self.keep_loop(ix);
    }
}
