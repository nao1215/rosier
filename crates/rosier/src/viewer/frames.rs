//! Takes in the frames and events of the videos in the panes.

use gpui::Context;

use super::controls::Slider;
use super::load::Failure;
use super::work::wait_for_file;
use crate::app::PaneMenu;
use crate::app::marks::{only_looked_into, plays_listed};
use crate::app::{Base, Rosier, now_secs};
use crate::pane::Step;
use crate::render_images::to_render_image;
use crate::viewer::Viewer;
use crate::viewer::jobs_on_a_pane::Film;
use rosier_media::pixels::Bgra;
use rosier_media::video::Msg;

impl crate::viewer::panes::Panes {
    /// Puts on screen the video frame that waited for the last one to be drawn,
    /// if a pane still shows `generation`'s item.
    pub(crate) fn show_waiting_frame(&mut self, generation: u64, cx: &mut Context<Rosier>) {
        let Some(ix) = self.pane_of(generation) else { return };
        if self.list[ix].put_waiting_up() {
            cx.notify();
        }
    }
}

impl Viewer {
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

impl Viewer {
    /// Handles a message from the video of the pane that plays `generation`'s item. Returns whether to keep
    /// listening.
    pub(crate) fn on_video(&mut self, base: &mut Base, generation: u64, msg: Msg, cx: &mut Context<Rosier>) -> bool {
        self.panes.pane_of(generation).is_some_and(|ix| self.film_of(base, ix).hear(msg, cx))
    }
}

impl Film<'_> {
    fn hear(&mut self, msg: Msg, cx: &mut Context<Rosier>) -> bool {
        // A scene that is over before anything of it showed is not there.
        let nothing_shown = self.pane().play.reel.is_some() && !self.pane().on_screen();
        match msg {
            Msg::Frame {
                image,
                strip,
                #[cfg(feature = "devtools")]
                epoch,
            } => {
                self.show(
                    image,
                    strip,
                    #[cfg(feature = "devtools")]
                    epoch,
                    cx,
                );
                true
            }
            Msg::Ended if !nothing_shown => self.ended(cx),
            Msg::Ended | Msg::Failed => {
                self.failed(nothing_shown, cx);
                false
            }
        }
    }

    /// Shows a frame that came, or has it wait for the one before.
    fn show(
        &mut self,
        image: Bgra,
        strip: Option<Bgra>,
        #[cfg(feature = "devtools")] epoch: u64,
        cx: &mut Context<Rosier>,
    ) {
        let pane = &mut self.viewer.panes[self.ix];
        self.base.tagging.plays_on(pane.generation);
        // Named like a VR video, and in the shape of one: this frame
        // is flat still, and the next comes looked around in.
        if pane.look_around_as_named() {
            self.viewer.sight_of(self.base, self.ix).apply_sphere(cx);
            return;
        }
        let Some(image) = to_render_image(image) else { return };
        let shows = pane.take_frame(image);
        let strip = strip.map(|strip| pane.screen_mut().take_strip(strip));
        // One that waits brings its strip along when it goes up.
        if !shows {
            return;
        }
        #[cfg(feature = "devtools")]
        crate::optrace::video_received(pane, epoch);
        if strip.is_some() {
            self.viewer.refresh_glass(&self.base.settings, self.ix, cx);
        }
        cx.notify();
    }

    /// Goes on to the next item at the end of the video. Returns whether to keep listening.
    fn ended(&mut self, cx: &mut Context<Rosier>) -> bool {
        self.close_its_controls();
        let pane = &self.viewer.panes[self.ix];
        // The next one would close the tags, with what is written in them.
        if self.base.tagging.open_for_pane(self.ix) {
            self.base.tagging.ended_under(pane.generation);
            // It may be sought back and play on.
            return true;
        }
        // Played to the end: next time it starts over.
        let lib = &mut self.base.lib;
        if !self.base.saver.private()
            && !pane.opened_private
            && let Some(i) = pane.current()
            && plays_listed(lib, pane, i)
            && !only_looked_into(lib, pane, i)
            && let Some(d) = lib.duration(i)
            && let Some((id, w)) = lib.record(i, d, d, !pane.reading.end_seen, now_secs())
        {
            self.base.saver.note(&self.base.lib, (id, w));
        }
        // Not a step by hand: in order, the last one stays at its end.
        self.viewer.stepper_of(self.base, self.ix).advance(Step::AUTO, cx);
        false
    }

    /// Leaves out what cannot play, or says why it does not.
    fn failed(&mut self, nothing_shown: bool, cx: &mut Context<Rosier>) {
        self.close_its_controls();
        let entry = self.pane().current().and_then(|i| self.base.lib.entries().get(i)).cloned();
        let Some(entry) = entry else {
            let says = crate::pane::PaneError { reason: "pane.reason_format", name: None };
            self.pane().notes_mut().fail(says);
            self.pane().play_mut().end_video();
            return cx.notify();
        };
        let path = entry.path.clone();
        let why = Failure::ask(self.base, path.clone(), cx);
        wait_for_file(&self.viewer.panes[self.ix], entry, cx, why, move |this, (ix, _), why, cx| {
            // Copied to the end meanwhile, it may play now.
            let Some(why) = why else { return this.viewer.opener_of(&mut this.base, ix).reload(cx) };
            if this.viewer.opener_of(&mut this.base, ix).failed(&path, why, cx)
                || nothing_shown && this.viewer.stepper_of(&mut this.base, ix).leave_scene_out(cx)
            {
                return;
            }
            this.viewer.panes[ix].play_mut().end_video();
            cx.notify();
        });
    }

    /// Lets go of its sliders and closes its menus. A button let go of is never heard over a bar
    /// that is gone.
    fn close_its_controls(&mut self) {
        let (ix, controls) = (self.ix, &mut self.viewer.controls);
        controls.let_go_of_seek_bar(ix);
        controls.slider.take_if(|held| *held == Slider::Volume(ix));
        controls.volume.take_if(|open| *open == ix);
        let of_video = [PaneMenu::More, PaneMenu::Speed, PaneMenu::Tracks];
        controls.close_menu_if(|at, menu| at == ix && of_video.contains(&menu));
    }
}

/// Calls `show_waiting_frame` once the drawing under way is done.
///
/// Both windows that draw panes ask for it: the main one, and PiP while the
/// main one shows the library.
pub(crate) fn show_waiting_frame_later(rosier: gpui::WeakEntity<Rosier>, generation: u64, cx: &mut gpui::App) {
    cx.defer(move |cx| {
        let _ = rosier.update(cx, |this, cx| this.viewer.panes.show_waiting_frame(generation, cx));
    });
}
