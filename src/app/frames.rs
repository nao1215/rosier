//! What comes from the videos of the panes, which are their frames and how they go.

use super::marks::only_looked_into;
use super::marks::plays_listed;
use super::menus::PaneMenu;
use super::{Rosier, now_secs};
use crate::render_images::swap_image;
use crate::render_images::to_render_image;
use crate::video::Msg;
use gpui::Context;
use std::path::PathBuf;

impl Rosier {
    /// Calls `show_waiting_frame` once the drawing under way is done.
    ///
    /// Both windows that draw panes ask for it: the main one, and PiP while the
    /// main one shows the library.
    pub(crate) fn show_waiting_frame_later(rosier: gpui::WeakEntity<Rosier>, generation: u64, cx: &mut gpui::App) {
        cx.defer(move |cx| {
            let _ = rosier.update(cx, |this, cx| this.show_waiting_frame(generation, cx));
        });
    }

    /// Puts on screen the video frame that waited for the last one to be drawn,
    /// if a pane still shows `generation`'s item.
    pub(crate) fn show_waiting_frame(&mut self, generation: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.pane_of(generation) else { return };
        let pane = &mut self.panes[ix];
        if !pane.next_frame.drawn.get() {
            return;
        }
        let Some((came_for, image)) = pane.next_frame.waiting.take() else { return };
        // A waiting frame was never drawn, so the renderer holds nothing
        // of it: dropped here, not queued like an uploaded image.
        if came_for != generation {
            return;
        }
        swap_image(&mut pane.frame, image, cx);
        pane.next_frame.drawn.set(false);
        cx.notify();
    }

    /// Handles a message from the video of the pane that plays `generation`'s item. Returns whether to keep
    /// listening.
    pub(crate) fn on_video(&mut self, generation: u64, msg: Msg, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.pane_of(generation) else { return false };
        // A scene that is over before anything of it showed is not there.
        let nothing_shown = self.panes[ix].reel.is_some() && !self.panes[ix].on_screen();
        let msg = if nothing_shown && matches!(msg, Msg::Ended) { Msg::Failed } else { msg };
        // Its seek bar and A-B marks are gone with it: one held lets go,
        // as the button let go is never heard there.
        if matches!(msg, Msg::Ended | Msg::Failed) {
            self.let_go_of_seek_bar(ix);
        }
        let tagged = self.pane_tags_open(ix);
        let pane = &mut self.panes[ix];
        if matches!(msg, Msg::Frame { .. }) {
            self.tagging.ended.take_if(|ended| *ended == pane.generation);
        }
        // So are its volume and what the bar's "…" holds.
        if matches!(msg, Msg::Ended | Msg::Failed) {
            let volume = format!("vol-{ix}");
            self.controls.slider.take_if(|h| h.as_ref() == volume);
            self.controls.volume.take_if(|open| *open == ix);
            let of_video = [PaneMenu::More, PaneMenu::Speed, PaneMenu::Tracks];
            self.pane_menu.take_if(|(at, menu)| *at == ix && of_video.contains(menu));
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
                if let Some((mode, degrees)) = pane.around.named.take()
                    && let Some(size) = pane.video.as_ref().and_then(crate::video::Video::decoded_size)
                    && crate::sphere::shape_fits(degrees, size)
                {
                    pane.around.mode = Some(mode);
                    self.apply_sphere(ix, cx);
                    return true;
                }
                // The frame before not drawn yet (no window drawing these
                // panes): this one waits for it, in place of any that
                // waited before. The first frame of an item always comes in.
                // The frame it replaces was never drawn: dropped at once. Put
                // in the release queue it was held 5 s, and a minimized
                // player at 30 frames a second held about 1 GiB at 1080p.
                if pane.shown_gen == pane.generation && pane.frame.is_some() && !pane.next_frame.drawn.get() {
                    if let Some(image) = to_render_image(b) {
                        pane.next_frame.waiting = Some((pane.generation, image));
                    }
                    return true;
                }
                if let Some(image) = to_render_image(b) {
                    pane.next_frame.waiting = None;
                    swap_image(&mut pane.frame, image, cx);
                    pane.next_frame.drawn.set(false);
                    pane.frame_arrived();
                    #[cfg(feature = "devtools")]
                    crate::optrace::video_received(pane, epoch);
                }
                if let Some(s) = s {
                    pane.glass_src = Some(s);
                    self.refresh_glass(ix, cx);
                }
                cx.notify();
                true
            }
            // The next one would close the tags, with what is written in them.
            Msg::Ended if tagged => {
                self.tagging.ended = Some(pane.generation);
                // It may be sought back and play on.
                true
            }
            Msg::Ended => {
                // Played to the end: next time it starts over.
                let seen = pane.end_seen;
                if !self.private
                    && !pane.opened_private
                    && let Some(i) = pane.current()
                    && plays_listed(&self.lib, pane, i)
                    && !only_looked_into(&self.lib, pane, i)
                    && let Some(d) = self.lib.duration(i)
                    && let Some((id, w)) = self.lib.record(i, d, d, !seen, now_secs())
                {
                    self.unsaved.note(Some((id, w)));
                }
                // Not a step by hand: in order, the last one stays at its end.
                self.panes[ix].auto_step_next = true;
                self.advance(ix, 1, cx);
                false
            }
            Msg::Failed => {
                match pane.current().and_then(|i| self.lib.path(i)).map(PathBuf::from) {
                    Some(path) if self.load_failed(ix, &path, crate::viewer::Failure::of(&path), cx) => return false,
                    Some(_) if nothing_shown && self.leave_scene_out(ix, cx) => return false,
                    // It says why.
                    Some(_) => {}
                    None => {
                        self.panes[ix].error =
                            Some(crate::pane::PaneError { reason: "pane.reason_format", name: None });
                    }
                }
                let p = &mut self.panes[ix];
                // The player that failed goes: left in place, it kept a
                // slideshow waiting on a video that never ends. The error
                // shows for the slide's time, then the next item follows.
                p.video = None;
                p.shown_at = std::time::Instant::now();
                cx.notify();
                false
            }
        }
    }

    pub(crate) fn pause_videos(&self) {
        // Picture in picture keeps everything playing.
        if self.pip.is_some() {
            return;
        }
        for p in &self.panes {
            if let Some(v) = &p.video {
                v.set_paused(true);
            }
        }
    }

    pub(super) fn resume_videos(&self) {
        for p in &self.panes {
            if let Some(v) = &p.video {
                v.set_paused(p.paused || self.locked.is_some());
            }
        }
    }
}
