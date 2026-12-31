//! The video, animation or slideshow of a pane, and how it plays.

use std::time::{Duration, Instant};

use super::parts::{PreviewOf, SeekPreview, read_through};
use super::playback::preview_second;
use super::{MAX_VOLUME, PanePreferences, SPEEDS};
use crate::reel::Playing;
use rosier_media::media::Tail;
use rosier_media::video::Video;

/// What plays in the pane, and how. A video is told of each change.
pub struct Play {
    pub(super) s: PlayState,
}

pub struct PlayState {
    /// Paused by the user (slideshow timer, video and animation all stop).
    pub paused: bool,
    pub slideshow: bool,
    pub interval: Duration,
    pub shown_at: Instant,
    /// The user muted this pane's sound (every pane plays its own).
    pub muted: bool,
    /// 0..=100.
    pub volume: f64,
    /// Video playback speed (1 = normal), kept for the next video too.
    pub speed: f64,
    pub video: Option<Video>,
    /// The file `video` plays, as it was when opened. When the file is written
    /// over (a new export under its name), the old one plays on, but where it
    /// is in it is not the new file's.
    pub video_of: Option<rosier_media::media::Entry>,
    /// How much of that file there was then and a hash of its end, for one still
    /// being written.
    pub video_tail: Option<rosier_media::media::Tail>,
    /// Playback position and duration in seconds, polled from mpv.
    pub time: (f64, f64),
    /// The A-B loop playing, as its start and end in seconds.
    pub ab: Option<(f64, f64)>,
    /// Its marks while the loop is off, for A-B to start it between them again.
    pub ab_off: Option<(f64, f64)>,
    /// Audio and subtitle tracks of the playing video.
    pub tracks: Vec<rosier_media::mpv::Track>,
    /// Chapter start times of the playing video, in seconds.
    pub chapters: Vec<f64>,
    pub seek_preview: SeekPreview,
    /// The scenes it plays as if they were one video, of the videos in its list.
    pub reel: Option<crate::reel::Playing>,
}

read_through!(Play, PlayState);

impl Default for Play {
    fn default() -> Self {
        let preferences = PanePreferences::default();
        let s = PlayState {
            paused: false,
            slideshow: false,
            interval: preferences.interval,
            shown_at: Instant::now(),
            muted: preferences.muted,
            volume: preferences.volume,
            speed: preferences.speed,
            video: None,
            video_of: None,
            video_tail: None,
            time: (0.0, 0.0),
            ab: None,
            ab_off: None,
            tracks: Vec::new(),
            chapters: Vec::new(),
            seek_preview: SeekPreview::default(),
            reel: None,
        };
        Self { s }
    }
}

impl Play {
    /// Follows the file that plays, which has the name of `now`.
    pub fn video_is_of(&mut self, now: &rosier_media::media::Entry) {
        if let Some(was) = &mut self.s.video_of
            && was.id == now.id
            && was.same_version(now)
        {
            was.path.clone_from(&now.path);
        }
    }

    /// The A and B marks of a loop that is off, for `fits` to say whether they still do.
    pub fn take_loop(&mut self, fits: impl Fn((f64, f64)) -> bool) -> Option<(f64, f64)> {
        self.s.ab_off.take().filter(|ab| fits(*ab))
    }

    /// Takes the scenes it plays, for the caller to change and give back.
    pub fn take_reel(&mut self) -> Option<Playing> {
        self.s.reel.take()
    }

    /// Plays `scenes` as one video, or the videos of its list one by one.
    pub fn play_scenes(&mut self, scenes: Option<crate::reel::Playing>) {
        self.s.reel = scenes;
    }

    /// Shows its item for its whole time from now on.
    pub fn count_slide_anew(&mut self) {
        self.count_slide_from(Instant::now());
    }

    pub fn count_slide_from(&mut self, now: Instant) {
        self.s.shown_at = now;
    }

    pub fn seek_preview_mut(&mut self) -> &mut SeekPreview {
        &mut self.s.seek_preview
    }

    pub fn reel_mut(&mut self) -> Option<&mut crate::reel::Playing> {
        self.s.reel.as_mut()
    }

    /// Lets go of the video that failed. Left in place, it kept a slideshow waiting on a video
    /// that never ends. The error shows for the slide's time, then the next item follows.
    pub fn end_video(&mut self) {
        self.s.video = None;
        self.count_slide_anew();
    }

    /// Keeps `tail` of the file that plays, to know it by while it grows.
    pub fn keep_tail(&mut self, tail: Option<Tail>) {
        self.s.video_tail = tail;
    }

    pub fn be_as_loud_as(&mut self, was: &PanePreferences) {
        (self.s.volume, self.s.muted) = (was.volume, was.muted);
    }

    pub fn pause(&mut self) {
        self.s.paused = true;
        if let Some(v) = &self.video {
            v.set_paused(true);
        }
    }

    /// Has it wait, or not, once its file is open.
    pub fn open_paused(&mut self, paused: bool) {
        self.s.paused = paused;
    }

    pub fn stop_slideshow(&mut self) {
        self.s.slideshow = false;
    }

    pub(super) fn toggle_pause(&mut self) {
        self.s.paused = !self.paused;
        self.s.shown_at = Instant::now();
        if let Some(v) = &self.video {
            v.set_paused(self.paused);
        }
    }

    /// Makes pictures move on by themselves (Play), or stay (Pause).
    ///
    /// A video plays to its end and the next item follows either way, unless
    /// the pane repeats one.
    pub fn toggle_slideshow(&mut self) {
        self.s.slideshow = !self.slideshow;
        self.s.shown_at = Instant::now();
        // Paused, as an animation at one of its frames or a picture back from the last
        // session, it would hold it up unseen.
        if self.slideshow && self.video.is_none() {
            self.s.paused = false;
        }
    }

    /// Steps the slideshow interval by one second, within 1 to 60.
    pub fn step_interval(&mut self, dir: i32) {
        self.s.interval = crate::prefs::step_interval(self.interval, dir);
        self.s.shown_at = Instant::now();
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

    pub fn start_ab(&mut self, ab: (f64, f64)) {
        self.s.ab = Some(ab);
        if let Some(v) = &self.video {
            v.set_ab(self.ab);
        }
    }

    /// Moves the marks to `ab`, with the loop on or off.
    pub fn move_ab(&mut self, ab: (f64, f64)) {
        if self.ab.is_some() {
            self.start_ab(ab);
        } else {
            self.s.ab_off = Some(ab);
        }
    }

    pub fn forget_ab(&mut self) {
        (self.s.ab, self.s.ab_off) = (None, None);
    }

    /// Forgets the marks of a loop that is off.
    pub fn forget_ab_marks(&mut self) {
        self.s.ab_off = None;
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
        self.s.ab_off = self.s.ab.take().filter(|&ab| !self.is_whole(ab));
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

    /// Mutes it, or lets it be heard again (the speaker button or M).
    pub fn toggle_mute(&mut self) {
        self.s.muted = !self.muted;
        if let Some(v) = &self.video {
            v.set_muted(self.muted);
        }
    }

    pub fn set_volume(&mut self, vol: f64) {
        self.s.volume = vol.clamp(0.0, MAX_VOLUME);
        if let Some(v) = &self.video {
            v.set_volume(self.volume);
        }
    }

    /// Plays a video at `speed` (one of `SPEEDS`), here and in the videos
    /// after it.
    pub fn set_speed(&mut self, speed: f64) {
        self.s.speed = speed;
        if let Some(v) = &self.video {
            v.set_speed(self.speed);
        }
    }

    /// Goes one step faster (`dir` > 0) or slower along `SPEEDS`. 0 goes back
    /// to normal speed.
    pub fn step_speed(&mut self, dir: i32) {
        let k = SPEEDS.iter().position(|&s| s >= self.speed).unwrap_or(SPEEDS.len() - 1);
        self.s.speed = match dir.signum() {
            0 => 1.0,
            1 => SPEEDS[(k + 1).min(SPEEDS.len() - 1)],
            _ => SPEEDS[k.saturating_sub(1)],
        };
        if let Some(v) = &self.video {
            v.set_speed(self.speed);
        }
    }
}

/// What becomes of each field as the pane goes on, which is settled for all of them here.
impl Play {
    /// Nothing here holds the number of a file.
    pub(super) fn follow(&self) {
        let PlayState {
            paused: _,
            slideshow: _,
            interval: _,
            shown_at: _,
            muted: _,
            volume: _,
            speed: _,
            video: _,
            video_of: _,
            video_tail: _,
            time: _,
            ab: _,
            ab_off: _,
            tracks: _,
            chapters: _,
            seek_preview: _,
            reel: _,
        } = &self.s;
    }

    /// Lets go of what belongs to the file on screen.
    pub(super) fn forget_item(&mut self) {
        let PlayState {
            paused: _,
            slideshow: _,
            interval: _,
            shown_at: _,
            muted: _,
            volume: _,
            speed: _,
            video,
            video_of,
            video_tail,
            time: _,
            ab: _,
            ab_off: _,
            tracks: _,
            chapters: _,
            seek_preview,
            reel: _,
        } = &mut self.s;
        (*video, *video_of, *video_tail) = (None, None, None);
        (seek_preview.making.busy, seek_preview.at) = (false, None);
    }

    /// Begins with the item that loads now.
    pub(super) fn begin_item(&mut self) {
        let PlayState {
            paused: _,
            slideshow: _,
            interval: _,
            shown_at,
            muted: _,
            volume: _,
            speed: _,
            video,
            video_of,
            video_tail,
            time,
            ab,
            ab_off,
            tracks: _,
            chapters: _,
            seek_preview,
            reel: _,
        } = &mut self.s;
        (*video, *video_of, *video_tail) = (None, None, None);
        *time = (0.0, 0.0);
        (*ab, *ab_off) = (None, None);
        seek_preview.making.busy = false;
        *shown_at = Instant::now();
    }
}
