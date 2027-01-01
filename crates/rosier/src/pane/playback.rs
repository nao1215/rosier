//! Plays the video, animation or slideshow of a pane.

use crate::render_images::Drawable;
use std::time::{Duration, Instant};

use super::{Pane, PlayOrder};
use rosier_media::media::Entry;
use rosier_media::mpv::TrackKind;
use rosier_media::sphere;
use rosier_media::video::Video;

/// A video counts as at its start up to this second.
pub const START: f64 = 0.5;

/// How far into a video the back button still counts as at its start, and goes to the one before.
/// Pressed twice, it goes back to the start and then on: the second press comes before this.
pub const BACK_AT_START: f64 = 1.5;

impl Pane {
    /// Whether the play button shows "pause": a video, an animated picture or a
    /// slideshow running.
    pub fn playing(&self) -> bool {
        !self.play.paused && (self.play.video.is_some() || self.play.slideshow || self.is_animation())
    }

    /// Whether an animated GIF, WebP or PNG is on screen, which plays and pauses
    /// as a video does. In vertical scroll the pages move on their own.
    pub fn is_animation(&self) -> bool {
        self.animation().is_some() || (self.screen.partial && self.screen.frame.is_some() && self.shows_one_picture())
    }

    fn shows_one_picture(&self) -> bool {
        // Looked around in (V), it is a view of the first frame.
        let still = self.around.mode.is_some() || self.reading.layout.is_some_and(|l| l.vertical);
        self.play.video.is_none() && self.notes.error.is_none() && !still
    }

    /// The animation on screen, once all of its frames are there.
    pub fn animation(&self) -> Option<&Drawable> {
        self.screen.frame.as_ref().filter(|f| f.frame_count() > 1 && self.shows_one_picture())
    }

    /// The blurred picture for the bars over it. An animation has none, as it
    /// would be of the first frame, whose colors stayed there over the others.
    pub fn blur_under_bars(&self) -> Option<Drawable> {
        self.screen.glass.clone().filter(|_| !self.is_animation())
    }

    /// Moves the animation on to the frame due now, or keeps it still while the
    /// pane is paused. Returns whether it plays.
    pub fn play_frames(&mut self) -> bool {
        let Some(image) = self.animation().filter(|_| !self.play.paused).cloned() else {
            self.state.screen.s.frames.stop();
            return false;
        };
        let delay = |k| Duration::from(image.delay(k));
        self.state.screen.s.frames.play(Instant::now(), image.frame_count(), self.play.speed, delay);
        true
    }

    /// Puts the animation at the fraction `f` of its frames.
    pub fn seek_frame(&mut self, f: f64) {
        if let Some(n) = self.animation().map(|image| image.frame_count()) {
            self.state.screen.s.frames.go((f.clamp(0.0, 1.0) * (n - 1) as f64).round() as usize);
        }
    }

    /// Handles the play button and Space. On a still image the first press
    /// starts the slideshow. After that, and for a video or an animation, it
    /// pauses and resumes.
    pub fn play_pause(&mut self) {
        if self.play.video.is_none() && !self.is_animation() && !self.play.slideshow {
            self.state.play.toggle_slideshow();
            self.state.play.s.paused = false;
        } else {
            self.state.play.toggle_pause();
        }
    }

    /// Plays `video` of the file `of` from where the pane was in it. `kept_loop` is the loop
    /// kept in the library. Hidden behind the library it waits.
    pub fn start_video(&mut self, video: Video, of: Entry, hidden: bool, kept_loop: Option<(f64, f64)>) {
        video.set_target(self.view.px_size.0, self.view.px_size.1);
        // Not the size of the picture before. The video's own comes on the next tick, once
        // mpv knows it.
        self.state.view.s.full = (0, 0);
        video.set_paused(self.play.paused || hidden);
        if let Some(back) = &self.state.reading.s.back_at {
            (self.state.play.s.ab, self.state.play.s.ab_off) = (back.ab, back.ab_off);
            video.set_ab(self.state.play.s.ab);
            if let Some([audio, sub]) = back.tracks {
                video.set_track(TrackKind::Audio, audio);
                video.set_track(TrackKind::Sub, sub);
            }
        } else if self.play.reel.is_none() {
            // Off, for A-B to start.
            self.state.play.s.ab_off = kept_loop;
        }
        // A VR video named as such opens looked around in.
        self.state.around.mode = sphere::detect(&of.path, true);
        if let Some(degrees) = sphere::bare_number(&of.path) {
            self.state.around.named = self.state.around.mode.take().map(|mode| (mode, degrees));
        }
        if let Some(mode) = self.around.mode {
            let (w, h) = sphere::view_size(self.view.px_size);
            video.set_sphere(Some(&sphere::video_filter(mode, self.around.view, w, h)));
        }
        (self.state.play.s.video, self.state.play.s.video_of, self.state.play.s.video_tail) =
            (Some(video), Some(of), None);
        self.state.play.s.tracks.clear();
        self.state.play.s.chapters.clear();
        self.state.play.s.time = (0.0, 0.0);
    }

    /// At the first frame of a video whose name only hints that it is one to look around in,
    /// does so if the frame has the shape for it. Returns whether it does.
    pub fn look_around_as_named(&mut self) -> bool {
        let Some((mode, degrees)) = self.state.around.named.take() else { return false };
        let size = self.play.video.as_ref().and_then(Video::decoded_size);
        let fits = size.is_some_and(|size| sphere::shape_fits(degrees, size));
        if fits {
            self.state.around.mode = Some(mode);
        }
        fits
    }

    /// Where the video is, how long it is and how loud. Once it is over the player has
    /// let go of the file and says 0, so it is at the end that was known before.
    pub fn video_status(&self) -> Option<(f64, f64, f64)> {
        let (pos, length, volume) = self.play.video.as_ref()?.status();
        let known = self.play.time.1;
        Some(if length <= 0.0 && known > 0.0 { (known, known, volume) } else { (pos, length, volume) })
    }

    /// Takes over what the video says of itself. Returns whether something shown changed besides
    /// its time and volume.
    pub fn is_at(&mut self, (pos, dur, volume): (f64, f64, f64)) -> bool {
        let Some(v) = &self.state.play.s.video else { return false };
        let mut changed = false;
        self.state.play.s.time = (pos, dur);
        self.state.play.s.volume = volume;
        if let Some(playing) = &mut self.state.play.s.reel {
            playing.is_at(pos);
        }
        self.state.reading.s.back_at.take_if(|b| b.reached(pos, dur));
        // The video's own size, not the picture's before it.
        if let Some(size) = v.source_size().filter(|&s| s != self.view.full) {
            self.state.view.s.full = size;
            changed = true;
        }
        // Once it is over the player names no tracks, and those from before stay.
        if let Some(tracks) = v.new_tracks().filter(|tracks| !tracks.is_empty()) {
            self.state.play.s.tracks = tracks;
            changed = true;
        }
        if self.play.chapters.is_empty() {
            self.state.play.s.chapters = v.chapters();
            changed |= !self.play.chapters.is_empty();
        }
        changed
    }

    /// Plays the audio or subtitle track `id` (None turns subtitles off).
    pub fn pick_track(&mut self, kind: TrackKind, id: Option<i64>) {
        let Some(v) = &self.play.video else { return };
        v.set_track(kind, id);
        self.state.play.s.tracks = v.tracks();
        if let Some(playing) = &mut self.state.play.s.reel {
            playing.pick_track(kind, id);
        }
        if let Some([audio, sub]) = self.state.reading.s.back_at.as_mut().and_then(|b| b.tracks.as_mut()) {
            *(if kind == TrackKind::Audio { audio } else { sub }) = id;
        }
    }

    /// The file that plays was written on, and is `now`. Its place is to be noted again.
    pub fn video_grew(&mut self, now: Entry) {
        self.state.play.s.video_of = Some(now);
        self.state.reading.s.noted.place = None;
    }

    /// Goes to the next play order, as the play order button does.
    ///
    /// They are, in turn, in order stopping after the last, shuffled, round and
    /// round (after the last the first), and, for a video (`video`), that one
    /// again and again. A picture has no "one again", as it would only stay.
    pub fn next_mode(&mut self, video: bool) {
        self.state.list.s.order = match self.mode(video) {
            PlayOrder::InOrder => PlayOrder::Shuffle,
            PlayOrder::Shuffle => PlayOrder::Loop,
            PlayOrder::Loop if video => PlayOrder::RepeatOne,
            PlayOrder::Loop | PlayOrder::RepeatOne => PlayOrder::InOrder,
        };
        self.state.play.s.shown_at = Instant::now();
        if let Some(v) = &self.play.video {
            v.set_looping(self.repeats_video());
        }
    }

    pub fn seek_by(&mut self, secs: f64) {
        if self.play.reel.is_some() {
            return self.seek_to(self.play.bar_time().0 + secs);
        }
        let (pos, dur) = self.play.time;
        if let Some(v) = &self.play.video {
            v.seek(secs);
            if let Some(back) = &mut self.state.reading.s.back_at {
                back.at = (back.at + secs).max(0.0);
                back.sent_back |= secs < 0.0;
            }
            self.state.play.s.time.0 = (pos + secs).clamp(0.0, dur.max(0.0));
            self.state.reading.s.noted.sought_start = self.play.time.0 <= START;
            self.state.play.leave_ab_past(self.play.time.0);
        }
    }

    /// Goes back to the start of its video, unless it is at the start already. Returns whether it
    /// did: at the start, the back button goes to the one before instead.
    pub fn back_to_start(&mut self) -> bool {
        if self.play.video.is_none() || self.play.bar_time().0 <= BACK_AT_START {
            return false;
        }
        // A seek needs the length, which a video just opened may not have told yet.
        if self.play.reel.is_none() && self.play.time.1 <= 0.0 {
            return false;
        }
        self.seek(0.0);
        true
    }

    /// Goes to `a`, where its A-B loop begins.
    pub fn go_to_loop(&mut self, a: f64) {
        if let Some(video) = &self.play.video {
            video.seek_to(a);
            self.state.reading.s.noted.sought_start = a <= START;
        }
    }

    /// Takes note that the video goes to the chapter that starts at `start`, by a key.
    pub fn went_to_chapter(&mut self, start: f64) {
        self.state.reading.s.noted.sought_start = start <= START;
        // One past B leaves the A-B loop, as any seek past it does.
        self.state.play.leave_ab_past(start);
    }

    /// Goes to `secs` of the scenes, or notes it for `Viewer::settle_scenes` when that
    /// is in another one.
    pub fn seek_to(&mut self, secs: f64) {
        if let (Some(playing), Some(video)) = (&mut self.state.play.s.reel, &self.state.play.s.video)
            && let Some(pos) = playing.seek(secs)
        {
            video.seek_to(pos);
            if let Some(back) = &mut self.state.reading.s.back_at {
                back.sent_back |= pos < back.at;
                back.at = pos;
            }
            self.state.play.s.time.0 = pos;
        }
    }

    pub fn seek(&mut self, f: f64) {
        if self.play.reel.is_some() {
            return self.seek_to(f * self.play.bar_time().1);
        }
        let dur = self.play.time.1;
        if let Some(v) = &self.play.video
            && dur > 0.0
        {
            v.seek_to(f * dur);
            if let Some(back) = &mut self.state.reading.s.back_at {
                back.sent_back |= f * dur < back.at;
                back.at = f * dur;
            }
            self.state.play.s.time.0 = f * dur;
            self.state.reading.s.noted.sought_start = self.play.time.0 <= START;
            self.state.play.leave_ab_past(self.play.time.0);
        }
    }

    /// Moves the video or animation one frame back or forward and pauses there
    /// ("," and "."). An animation goes round.
    pub fn frame_step(&mut self, forward: bool) {
        if let Some(n) = self.animation().map(|image| image.frame_count()) {
            let at = self.screen.frames.at(n);
            self.state.screen.s.frames.go(if forward { (at + 1) % n } else { (at + n - 1) % n });
            self.state.play.s.paused = true;
        }
        if let Some(v) = &self.play.video {
            v.frame_step(forward);
            self.state.play.s.paused = true;
        }
    }
}

/// The second the seek preview shows for fraction `f` of a `dur` second video.
///
/// It goes in whole seconds (or 1% steps of a long video), so nearby pointer
/// positions share one grabbed frame. It is never the very end, where there may
/// be no frame to grab.
pub(super) fn preview_second(f: f32, dur: f64) -> f64 {
    let step = (dur / 100.0).max(1.0);
    ((f64::from(f) * dur / step).round() * step).min(dur - 0.5).max(0.0)
}

/// The shortest A-B loop the marks can be dragged to, in seconds.
pub const AB_MIN: f64 = 0.5;

/// The A-B loop `ab` of a video `dur` long once its end (`b`) or its start is
/// dragged to `t` seconds. It is kept inside the video and `AB_MIN` from the
/// other end. None while the length is not known yet, right after the video was
/// opened. B went to 0 then, before A.
pub fn drag_ab(ab: (f64, f64), b: bool, t: f64, dur: f64) -> Option<(f64, f64)> {
    let (a0, b0) = ab;
    (dur > 0.0).then(|| {
        if b { (a0, t.min(dur).max(a0 + AB_MIN).min(dur)) } else { (t.max(0.0).min(b0 - AB_MIN).max(0.0), b0) }
    })
}
