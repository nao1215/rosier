//! Takes in the frames and events of the videos in the panes.

use std::path::PathBuf;

use gpui::Context;

use super::controls::Slider;
use crate::app::PaneMenu;
use crate::app::marks::{only_looked_into, plays_listed};
use crate::app::{Rosier, now_secs};
use crate::pane::Step;
use crate::render_images::to_render_image;
use rosier_media::video::Msg;

impl crate::viewer::panes::Panes {
    /// Puts on screen the video frame that waited for the last one to be drawn,
    /// if a pane still shows `generation`'s item.
    pub(crate) fn show_waiting_frame(&mut self, generation: u64, cx: &mut Context<Rosier>) {
        let Some(ix) = self.pane_of(generation) else { return };
        let pane = &mut self.list[ix];
        if !pane.screen.next_frame.may_show() {
            return;
        }
        let Some((came_for, image)) = pane.screen_mut().next_frame_mut().take() else { return };
        // A waiting frame was never drawn, so the renderer holds nothing
        // of it: dropped here, not queued like an uploaded image.
        if came_for != generation {
            return;
        }
        pane.screen_mut().swap_frame(image, cx);
        pane.screen_mut().next_frame_mut().shown();
        cx.notify();
    }
}

impl Rosier {
    /// Calls `show_waiting_frame` once the drawing under way is done.
    ///
    /// Both windows that draw panes ask for it: the main one, and PiP while the
    /// main one shows the library.
    pub(crate) fn show_waiting_frame_later(rosier: gpui::WeakEntity<Rosier>, generation: u64, cx: &mut gpui::App) {
        cx.defer(move |cx| {
            let _ = rosier.update(cx, |this, cx| this.viewer.panes.show_waiting_frame(generation, cx));
        });
    }

    /// Handles a message from the video of the pane that plays `generation`'s item. Returns whether to keep
    /// listening.
    pub(crate) fn on_video(&mut self, generation: u64, msg: Msg, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.viewer.panes.pane_of(generation) else { return false };
        // A scene that is over before anything of it showed is not there.
        let nothing_shown = self.viewer.panes[ix].play.reel.is_some() && !self.viewer.panes[ix].on_screen();
        let msg = if nothing_shown && matches!(msg, Msg::Ended) { Msg::Failed } else { msg };
        // Its seek bar and A-B marks are gone with it: one held lets go,
        // as the button let go is never heard there.
        if matches!(msg, Msg::Ended | Msg::Failed) {
            self.viewer.controls.let_go_of_seek_bar(ix);
        }
        let tagged = self.browser.tagging.open_for_pane(ix);
        let pane = &mut self.viewer.panes[ix];
        if matches!(msg, Msg::Frame { .. }) {
            self.browser.tagging.plays_on(pane.generation);
        }
        // So are its volume and what the bar's "…" holds.
        if matches!(msg, Msg::Ended | Msg::Failed) {
            self.viewer.controls.slider.take_if(|held| *held == Slider::Volume(ix));
            self.viewer.controls.volume.take_if(|open| *open == ix);
            let of_video = [PaneMenu::More, PaneMenu::Speed, PaneMenu::Tracks];
            self.viewer.controls.close_menu_if(|at, menu| at == ix && of_video.contains(&menu));
        }
        match msg {
            Msg::Frame {
                image: b,
                strip: s,
                #[cfg(feature = "devtools")]
                epoch,
            } => {
                // Named like a VR video, and in the shape of one: this frame
                // is flat still, and the next comes looked around in.
                if pane.look_around_as_named() {
                    self.viewer.sight_of(&mut self.base, ix).apply_sphere(cx);
                    return true;
                }
                // The frame before not drawn yet (no window drawing these
                // panes): this one waits for it, in place of any that
                // waited before. The first frame of an item always comes in.
                // The frame it replaces was never drawn: dropped at once. Put
                // in the release queue it was held 5 s, and a minimized
                // player at 30 frames a second held about 1 GiB at 1080p.
                if pane.screen.shown_gen == pane.generation
                    && pane.screen.frame.is_some()
                    && !pane.screen.next_frame.may_show()
                {
                    if let Some(image) = to_render_image(b) {
                        pane.frame_waits(image);
                    }
                    return true;
                }
                if let Some(image) = to_render_image(b) {
                    pane.screen_mut().swap_frame(image, cx);
                    pane.screen_mut().next_frame_mut().shown();
                    pane.frame_arrived();
                    #[cfg(feature = "devtools")]
                    crate::optrace::video_received(pane, epoch);
                }
                if let Some(s) = s {
                    pane.screen_mut().take_strip(s);
                    self.viewer.refresh_glass(&self.base.settings, ix, cx);
                }
                cx.notify();
                true
            }
            // The next one would close the tags, with what is written in them.
            Msg::Ended if tagged => {
                self.browser.tagging.ended_under(pane.generation);
                // It may be sought back and play on.
                true
            }
            Msg::Ended => {
                // Played to the end: next time it starts over.
                let seen = pane.reading.end_seen;
                if !self.base.saver.private()
                    && !pane.opened_private
                    && let Some(i) = pane.current()
                    && plays_listed(&self.base.lib, pane, i)
                    && !only_looked_into(&self.base.lib, pane, i)
                    && let Some(d) = self.base.lib.duration(i)
                    && let Some((id, w)) = self.base.lib.record(i, d, d, !seen, now_secs())
                {
                    self.base.saver.note((id, w));
                }
                // Not a step by hand: in order, the last one stays at its end.
                self.viewer.stepper_of(&mut self.base, ix).advance(Step::AUTO, cx);
                false
            }
            Msg::Failed => {
                match pane.current().and_then(|i| self.base.lib.path(i)).map(PathBuf::from) {
                    Some(path)
                        if self.viewer.opener_of(&mut self.base, ix).failed(
                            &path,
                            crate::viewer::Failure::of(&path),
                            cx,
                        ) =>
                    {
                        return false;
                    }
                    Some(_) if nothing_shown && self.viewer.stepper_of(&mut self.base, ix).leave_scene_out(cx) => {
                        return false;
                    }
                    // It says why.
                    Some(_) => {}
                    None => {
                        let says = crate::pane::PaneError { reason: "pane.reason_format", name: None };
                        self.viewer.panes[ix].notes_mut().fail(says);
                    }
                }
                let p = &mut self.viewer.panes[ix];
                p.play_mut().end_video();
                cx.notify();
                false
            }
        }
    }
}

impl crate::viewer::Viewer {
    /// Has the videos go on that the user did not pause, unless rosier is `locked`.
    pub(crate) fn resume_videos(&self, locked: bool) {
        for p in self.panes.iter() {
            if let Some(v) = &p.play.video {
                v.set_paused(p.play.paused || locked);
            }
        }
    }

    pub(crate) fn pause_videos(&self) {
        // Picture in picture keeps everything playing.
        if self.pip.window.is_some() {
            return;
        }
        for p in self.panes.iter() {
            if let Some(v) = &p.play.video {
                v.set_paused(true);
            }
        }
    }
}
