//! Takes in the frames and events of the videos in the panes.

use gpui::Context;

use super::controls::Slider;
use super::load::Failure;
use super::work::wait_for_file;
use crate::app::PaneMenu;
use crate::app::marks::only_looked_into;
use crate::app::{Rosier, now_secs};
use crate::pane::Step;
use crate::render_images::to_render_image;
use crate::saver::noted_for;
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
    /// Lets the videos play that are not paused, and only while `unlocked`.
    pub(crate) fn resume_videos(&self, unlocked: Option<crate::shell::Unlocked>) {
        for p in self.panes.iter() {
            if let Some(v) = &p.play.video {
                v.set_paused(p.play.paused || unlocked.is_none());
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
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn on_video(
        &mut self,
        lib: &mut crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        input: &mut crate::input::Input,
        generation: u64,
        msg: Msg,
        cx: &mut Context<Rosier>,
    ) -> bool {
        self.panes.pane_of(generation).is_some_and(|ix| {
            self.film_of(lib, settings, record, nav, ingest, home, window, tagging, input, ix).hear(msg, cx)
        })
    }

    /// Has the video that ended under its tags go on, now that they are closed.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn go_on_after_tags(
        &mut self,
        lib: &mut crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        input: &mut crate::input::Input,
        cx: &mut Context<Rosier>,
    ) {
        let ended = tagging.take_ended().and_then(|generation| self.panes.pane_of(generation));
        if let Some(ix) = ended {
            // They may have been opened since.
            self.film_of(lib, settings, record, nav, ingest, home, window, tagging, input, ix).close_its_controls();
            self.film_of(lib, settings, record, nav, ingest, home, window, tagging, input, ix).go_on_after_end(cx);
        }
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
        self.tagging.plays_on(pane.generation);
        // Named like a VR video, and in the shape of one: this frame
        // is flat still, and the next comes looked around in.
        if pane.look_around_as_named() {
            self.viewer
                .sight_of(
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
                .apply_sphere(cx);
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
            self.viewer.refresh_glass(self.settings, self.ix, cx);
        }
        cx.notify();
    }

    /// Takes note that the video came to its end, and goes on. Returns whether to keep listening.
    fn ended(&mut self, cx: &mut Context<Rosier>) -> bool {
        self.close_its_controls();
        self.note_end();
        // The next one would close the tags, with what is written in them.
        if self.tagging.open_for_pane(self.ix) {
            self.tagging.ended_under(self.viewer.panes[self.ix].generation);
            // It may be sought back and play on.
            return true;
        }
        self.go_on_after_end(cx);
        false
    }

    /// Has the video start over the next time, as it was played to the end. That is settled in the
    /// mode it ends in, whenever the next one comes.
    fn note_end(&mut self) {
        let pane = &self.viewer.panes[self.ix];
        let lib = &mut self.lib;
        if let Some(i) = noted_for(lib, pane, self.record.private().on())
            && !only_looked_into(lib, pane, i)
            // Its length may not have been read yet.
            && let Some(d) = lib.duration(i).or_else(|| Some(pane.video_status()?.1).filter(|d| *d > 0.0))
            && let Some(place) = lib.record(i, d, d, !pane.reading.end_seen, now_secs())
        {
            self.record.note(place);
        }
    }

    /// Goes on to the next item. A video that was paused, by the lock or as the library came up too,
    /// stays at its end.
    fn go_on_after_end(&mut self, cx: &mut Context<Rosier>) {
        let away = !self.viewer.panes_show(self.nav);
        let paused = away || self.viewer.panes[self.ix].play.paused;
        let mut stepper = self.viewer.stepper_of(
            self.lib,
            self.settings,
            self.record,
            self.nav,
            self.ingest,
            self.home,
            self.window,
            self.tagging,
            self.ix,
        );
        if paused {
            stepper.stay_at_end(cx);
        } else {
            // Not a step by hand: in order, the last one stays at its end.
            stepper.advance(Step::AUTO, cx);
        }
    }

    /// Leaves out what cannot play, or says why it does not.
    fn failed(&mut self, nothing_shown: bool, cx: &mut Context<Rosier>) {
        self.close_its_controls();
        let entry = self.pane().current().and_then(|i| self.lib.entries().get(i)).cloned();
        let Some(entry) = entry else {
            let says = crate::pane::PaneError { reason: "pane.reason_format", name: None };
            self.pane().notes_mut().fail(says);
            self.pane().play_mut().end_video();
            return cx.notify();
        };
        let path = entry.path.clone();
        let why = Failure::ask(path.clone(), cx);
        wait_for_file(&self.viewer.panes[self.ix], entry, cx, why, move |this, (ix, _), why, cx| {
            // Copied to the end meanwhile, it may play now.
            let Some(why) = why else {
                return this
                    .viewer
                    .opener_of(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        ix,
                    )
                    .reload(cx);
            };
            if this
                .viewer
                .opener_of(
                    &mut this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &this.base.nav,
                    &mut this.base.ingest,
                    &this.base.home,
                    &mut this.base.window,
                    &mut this.base.tagging,
                    ix,
                )
                .failed(&path, why, cx)
                || nothing_shown
                    && this
                        .viewer
                        .stepper_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .leave_scene_out(cx)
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
