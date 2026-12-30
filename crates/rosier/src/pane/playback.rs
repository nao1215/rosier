//! Plays the video, animation or slideshow of a pane.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::RenderImage;

use super::parts::PreviewOf;
use super::{MAX_VOLUME, Pane, PanePreferences, PlayOrder, SPEEDS};
use rosier_media::media::{Entry, Tail};
use rosier_media::mpv::TrackKind;
use rosier_media::sphere;
use rosier_media::video::Video;

/// A video counts as at its start up to this second.
pub const START: f64 = 0.5;

impl Pane {
    /// Whether the play button shows "pause": a video, an animated picture or a
    /// slideshow running.
    pub fn playing(&self) -> bool {
        !self.paused && (self.video.is_some() || self.slideshow || self.is_animation())
    }

    /// Whether an animated GIF, WebP or PNG is on screen, which plays and pauses
    /// as a video does. In vertical scroll the pages move on their own.
    pub fn is_animation(&self) -> bool {
        self.animation().is_some() || (self.partial && self.frame.is_some() && self.shows_one_picture())
    }

    fn shows_one_picture(&self) -> bool {
        // Looked around in (V), it is a view of the first frame.
        let still = self.around.mode.is_some() || self.layout.is_some_and(|l| l.vertical);
        self.video.is_none() && self.error.is_none() && !still
    }

    /// The animation on screen, once all of its frames are there.
    pub fn animation(&self) -> Option<&Arc<RenderImage>> {
        self.frame.as_ref().filter(|f| f.frame_count() > 1 && self.shows_one_picture())
    }

    /// The blurred picture for the bars over it. An animation has none, as it
    /// would be of the first frame, whose colors stayed there over the others.
    pub fn blur_under_bars(&self) -> Option<Arc<RenderImage>> {
        self.glass.clone().filter(|_| !self.is_animation())
    }

    /// Moves the animation on to the frame due now, or keeps it still while the
    /// pane is paused. Returns whether it plays.
    pub fn play_frames(&mut self) -> bool {
        let Some(image) = self.animation().filter(|_| !self.paused).cloned() else {
            self.state.frames.stop();
            return false;
        };
        let delay = |k| Duration::from(image.delay(k));
        self.state.frames.play(Instant::now(), image.frame_count(), self.speed, delay);
        true
    }

    /// Puts the animation at the fraction `f` of its frames.
    pub fn seek_frame(&mut self, f: f64) {
        if let Some(n) = self.animation().map(|image| image.frame_count()) {
            self.state.frames.go((f.clamp(0.0, 1.0) * (n - 1) as f64).round() as usize);
        }
    }

    /// Handles the play button and Space. On a still image the first press
    /// starts the slideshow. After that, and for a video or an animation, it
    /// pauses and resumes.
    pub fn play_pause(&mut self) {
        if self.video.is_none() && !self.is_animation() && !self.slideshow {
            self.toggle_slideshow();
            self.state.paused = false;
        } else {
            self.toggle_pause();
        }
    }

    /// Plays `video` of the file `of` from where the pane was in it. `kept_loop` is the loop
    /// kept in the library. Hidden behind the library it waits.
    pub fn start_video(&mut self, video: Video, of: Entry, hidden: bool, kept_loop: Option<(f64, f64)>) {
        video.set_target(self.px_size.0, self.px_size.1);
        // Not the size of the picture before. The video's own comes on the next tick, once
        // mpv knows it.
        self.state.full = (0, 0);
        video.set_paused(self.paused || hidden);
        if let Some(back) = &self.state.back_at {
            (self.state.ab, self.state.ab_off) = (back.ab, back.ab_off);
            video.set_ab(self.state.ab);
            if let Some([audio, sub]) = back.tracks {
                video.set_track(TrackKind::Audio, audio);
                video.set_track(TrackKind::Sub, sub);
            }
        } else if self.reel.is_none() {
            // Off, for A-B to start.
            self.state.ab_off = kept_loop;
        }
        // A VR video named as such opens looked around in.
        self.state.around.mode = sphere::detect(&of.path, true);
        if let Some(degrees) = sphere::bare_number(&of.path) {
            self.state.around.named = self.state.around.mode.take().map(|mode| (mode, degrees));
        }
        if let Some(mode) = self.around.mode {
            let (w, h) = sphere::view_size(self.px_size);
            video.set_sphere(Some(&sphere::video_filter(mode, self.around.view, w, h)));
        }
        (self.state.video, self.state.video_of, self.state.video_tail) = (Some(video), Some(of), None);
        self.state.tracks.clear();
        self.state.chapters.clear();
        self.state.time = (0.0, 0.0);
    }

    /// At the first frame of a video whose name only hints that it is one to look around in,
    /// does so if the frame has the shape for it. Returns whether it does.
    pub fn look_around_as_named(&mut self) -> bool {
        let Some((mode, degrees)) = self.state.around.named.take() else { return false };
        let size = self.video.as_ref().and_then(Video::decoded_size);
        let fits = size.is_some_and(|size| sphere::shape_fits(degrees, size));
        if fits {
            self.state.around.mode = Some(mode);
        }
        fits
    }

    /// Takes over what the video says of itself. Returns whether something shown changed besides
    /// its time and volume.
    pub fn is_at(&mut self, (pos, dur, volume): (f64, f64, f64)) -> bool {
        let Some(v) = &self.state.video else { return false };
        let mut changed = false;
        self.state.time = (pos, dur);
        self.state.volume = volume;
        if let Some(playing) = &mut self.state.reel {
            playing.is_at(pos);
        }
        self.state.back_at.take_if(|b| b.reached(pos, dur));
        // The video's own size, not the picture's before it.
        if let Some(size) = v.source_size().filter(|&s| s != self.full) {
            self.state.full = size;
            changed = true;
        }
        if let Some(tracks) = v.new_tracks() {
            self.state.tracks = tracks;
            changed = true;
        }
        if self.chapters.is_empty() {
            self.state.chapters = v.chapters();
            changed |= !self.chapters.is_empty();
        }
        changed
    }

    /// Plays the audio or subtitle track `id` (None turns subtitles off).
    pub fn pick_track(&mut self, kind: TrackKind, id: Option<i64>) {
        let Some(v) = &self.video else { return };
        v.set_track(kind, id);
        self.state.tracks = v.tracks();
        if let Some(playing) = &mut self.state.reel {
            playing.pick_track(kind, id);
        }
        if let Some([audio, sub]) = self.state.back_at.as_mut().and_then(|b| b.tracks.as_mut()) {
            *(if kind == TrackKind::Audio { audio } else { sub }) = id;
        }
    }

    /// Lets go of the video that failed. Left in place, it kept a slideshow waiting on a video
    /// that never ends. The error shows for the slide's time, then the next item follows.
    pub fn end_video(&mut self) {
        self.state.video = None;
        self.count_slide_anew();
    }

    /// Keeps `tail` of the file that plays, to know it by while it grows.
    pub fn keep_tail(&mut self, tail: Option<Tail>) {
        self.state.video_tail = tail;
    }

    /// The file that plays was written on, and is `now`. Its place is to be noted again.
    pub fn video_grew(&mut self, now: Entry) {
        self.state.video_of = Some(now);
        self.state.noted.place = None;
    }

    pub fn be_as_loud_as(&mut self, was: &PanePreferences) {
        (self.state.volume, self.state.muted) = (was.volume, was.muted);
    }

    pub fn pause(&mut self) {
        self.state.paused = true;
        if let Some(v) = &self.video {
            v.set_paused(true);
        }
    }

    /// Has it wait, or not, once its file is open.
    pub fn open_paused(&mut self, paused: bool) {
        self.state.paused = paused;
    }

    pub fn stop_slideshow(&mut self) {
        self.state.slideshow = false;
    }

    pub(super) fn toggle_pause(&mut self) {
        self.state.paused = !self.paused;
        self.state.shown_at = Instant::now();
        if let Some(v) = &self.video {
            v.set_paused(self.paused);
        }
    }

    /// Makes pictures move on by themselves (Play), or stay (Pause).
    ///
    /// A video plays to its end and the next item follows either way, unless
    /// the pane repeats one.
    pub fn toggle_slideshow(&mut self) {
        self.state.slideshow = !self.slideshow;
        self.state.shown_at = Instant::now();
        // Paused, as an animation at one of its frames or a picture back from the last
        // session, it would hold it up unseen.
        if self.slideshow && self.video.is_none() {
            self.state.paused = false;
        }
    }

    /// Goes to the next play order, as the play order button does.
    ///
    /// They are, in turn, in order stopping after the last, shuffled, round and
    /// round (after the last the first), and, for a video (`video`), that one
    /// again and again. A picture has no "one again", as it would only stay.
    pub fn next_mode(&mut self, video: bool) {
        self.state.order = match self.mode(video) {
            PlayOrder::InOrder => PlayOrder::Shuffle,
            PlayOrder::Shuffle => PlayOrder::Loop,
            PlayOrder::Loop if video => PlayOrder::RepeatOne,
            PlayOrder::Loop | PlayOrder::RepeatOne => PlayOrder::InOrder,
        };
        self.state.shown_at = Instant::now();
        if let Some(v) = &self.video {
            v.set_looping(self.repeats_video());
        }
    }

    /// Steps the slideshow interval by one second, within 1 to 60.
    pub fn step_interval(&mut self, dir: i32) {
        self.state.interval = crate::prefs::step_interval(self.interval, dir);
        self.state.shown_at = Instant::now();
    }

    pub fn seek_by(&mut self, secs: f64) {
        if self.reel.is_some() {
            return self.seek_to(self.bar_time().0 + secs);
        }
        let (pos, dur) = self.time;
        if let Some(v) = &self.video {
            v.seek(secs);
            if let Some(back) = &mut self.state.back_at {
                back.at = (back.at + secs).max(0.0);
                back.sent_back |= secs < 0.0;
            }
            self.state.time.0 = (pos + secs).clamp(0.0, dur.max(0.0));
            self.state.noted.sought_start = self.time.0 <= START;
            self.leave_ab_past(self.time.0);
        }
    }

    /// Goes to `a`, where its A-B loop begins.
    pub fn go_to_loop(&mut self, a: f64) {
        if let Some(video) = &self.video {
            video.seek_to(a);
            self.state.noted.sought_start = a <= START;
        }
    }

    /// Takes note that the video goes to the chapter that starts at `start`, by a key.
    pub fn went_to_chapter(&mut self, start: f64) {
        self.state.noted.sought_start = start <= START;
        // One past B leaves the A-B loop, as any seek past it does.
        self.leave_ab_past(start);
    }

    /// The time that goes with the seek bar, and how long that is. For scenes it is
    /// that of all of them.
    pub fn bar_time(&self) -> (f64, f64) {
        self.reel.as_ref().map_or(self.time, |playing| playing.time(self.time.0))
    }

    /// Which frame shows for `f` of the seek bar, and how far into its video that is.
    pub fn preview_at(&self, f: f32) -> (PreviewOf, f64) {
        let secs = preview_second(f, self.bar_time().1);
        let Some(playing) = &self.reel else { return ((0, secs as u32), secs) };
        let (k, pos) = playing.reel.find(secs);
        ((playing.reel.item(k), pos as u32), pos)
    }

    /// Goes to `secs` of the scenes, or notes it for `Rosier::settle_scenes` when that
    /// is in another one.
    pub fn seek_to(&mut self, secs: f64) {
        if let (Some(playing), Some(video)) = (&mut self.state.reel, &self.state.video)
            && let Some(pos) = playing.seek(secs)
        {
            video.seek_to(pos);
            if let Some(back) = &mut self.state.back_at {
                back.sent_back |= pos < back.at;
                back.at = pos;
            }
            self.state.time.0 = pos;
        }
    }

    pub fn seek(&mut self, f: f64) {
        if self.reel.is_some() {
            return self.seek_to(f * self.bar_time().1);
        }
        let dur = self.time.1;
        if let Some(v) = &self.video
            && dur > 0.0
        {
            v.seek_to(f * dur);
            if let Some(back) = &mut self.state.back_at {
                back.sent_back |= f * dur < back.at;
                back.at = f * dur;
            }
            self.state.time.0 = f * dur;
            self.state.noted.sought_start = self.time.0 <= START;
            self.leave_ab_past(self.time.0);
        }
    }

    pub fn start_ab(&mut self, ab: (f64, f64)) {
        self.state.ab = Some(ab);
        if let Some(v) = &self.video {
            v.set_ab(self.ab);
        }
    }

    /// Moves the marks to `ab`, with the loop on or off.
    pub fn move_ab(&mut self, ab: (f64, f64)) {
        if self.ab.is_some() {
            self.start_ab(ab);
        } else {
            self.state.ab_off = Some(ab);
        }
    }

    pub fn forget_ab(&mut self) {
        (self.state.ab, self.state.ab_off) = (None, None);
    }

    /// Forgets the marks of a loop that is off.
    pub fn forget_ab_marks(&mut self) {
        self.state.ab_off = None;
    }

    /// Ends the A-B loop on a seek to `t` past its B.
    ///
    /// mpv loops only when playback crosses B, so from there the video played
    /// on to its end with the loop still lit. Before A is fine, as
    /// playback comes to the loop.
    pub(crate) fn leave_ab_past(&mut self, t: f64) {
        if let Some((_, b)) = self.ab
            && t > b
        {
            self.end_ab();
        }
    }

    /// Ends the A-B loop. Its marks stay, unless they are at the ends of the
    /// video.
    pub(crate) fn end_ab(&mut self) {
        self.state.ab_off = self.state.ab.take().filter(|&ab| !self.is_whole(ab));
        if let Some(v) = &self.video {
            v.set_ab(None);
        }
    }

    /// The A and B marks on the seek bar, with the loop on or off.
    pub(crate) fn ab_marks(&self) -> Option<(f64, f64)> {
        self.ab.or(self.ab_off)
    }

    /// How long the video is, by the longer of mpv's length and the last one
    /// noted. With mpv's alone, a little under the one seeks clamp to, a seek
    /// to the end went past B and ended the loop.
    pub(crate) fn video_length(&self) -> f64 {
        self.time.1.max(self.video.as_ref().map_or(0.0, |v| v.status().1))
    }

    /// Whether an A-B loop goes over the whole video, as one just made does.
    pub(crate) fn is_whole(&self, (a, b): (f64, f64)) -> bool {
        a <= 0.05 && b >= self.video_length() - 0.05
    }

    pub fn toggle_mute(&mut self) {
        self.state.muted = !self.muted;
        if let Some(v) = &self.video {
            v.set_muted(self.muted);
        }
    }

    pub fn set_volume(&mut self, vol: f64) {
        self.state.volume = vol.clamp(0.0, MAX_VOLUME);
        if let Some(v) = &self.video {
            v.set_volume(self.volume);
        }
    }

    /// Plays a video at `speed` (one of `SPEEDS`), here and in the videos
    /// after it.
    pub fn set_speed(&mut self, speed: f64) {
        self.state.speed = speed;
        if let Some(v) = &self.video {
            v.set_speed(self.speed);
        }
    }

    /// Goes one step faster (`dir` > 0) or slower along `SPEEDS`. 0 goes back
    /// to normal speed.
    pub fn step_speed(&mut self, dir: i32) {
        let k = SPEEDS.iter().position(|&s| s >= self.speed).unwrap_or(SPEEDS.len() - 1);
        self.state.speed = match dir.signum() {
            0 => 1.0,
            1 => SPEEDS[(k + 1).min(SPEEDS.len() - 1)],
            _ => SPEEDS[k.saturating_sub(1)],
        };
        if let Some(v) = &self.video {
            v.set_speed(self.speed);
        }
    }

    /// Moves the video or animation one frame back or forward and pauses there
    /// ("," and "."). An animation goes round.
    pub fn frame_step(&mut self, forward: bool) {
        if let Some(n) = self.animation().map(|image| image.frame_count()) {
            let at = self.frames.at(n);
            self.state.frames.go(if forward { (at + 1) % n } else { (at + n - 1) % n });
            self.state.paused = true;
        }
        if let Some(v) = &self.video {
            v.frame_step(forward);
            self.state.paused = true;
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
