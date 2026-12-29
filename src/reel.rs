//! What a pane needs to play scenes one after another, as if they were one
//! video. `viewer::scenes` opens them.
//!
//! mpv is told to stop where a scene ends. A second player opens the next one a
//! little ahead and waits paused at its first frame, as one opened only then
//! leaves the picture standing for half a second.

use async_channel::Receiver;

use crate::media::Entry;
use crate::scenes::{Reel, Scene};
use crate::video::{Msg, Video};

/// A player that waits at the first frame of a scene.
pub struct Ahead {
    pub scene: Scene,
    of: Entry,
    video: Video,
    rx: Receiver<Msg>,
}

/// The scenes of a pane and what is under way with them.
pub struct Playing {
    pub reel: Reel,
    /// Where in its video the scene is to begin, until mpv is there. It says 0 before.
    pub from: Option<f64>,
    /// Where the seek bar was left in another scene, which is still to be opened.
    pub sought: Option<f64>,
    pub ahead: Option<Ahead>,
}

/// How a video sounds and how fast it goes, as `Video::start` takes them.
type Sound = (bool, f64, f64);

impl Playing {
    pub fn new(reel: Reel) -> Self {
        Self { reel, from: None, sought: None, ahead: None }
    }

    /// Where it is among all the scenes, with its video at `pos`, and how long they are.
    pub fn time(&self, pos: f64) -> (f64, f64) {
        let place = self.sought.unwrap_or_else(|| self.reel.place(self.from.unwrap_or(pos)));
        (place, self.reel.long())
    }

    /// Goes to `secs` of all the scenes. Returns where in the video that is
    /// when it is the scene that plays. Another one is opened later.
    pub fn seek(&mut self, secs: f64) -> Option<f64> {
        let secs = secs.clamp(0.0, self.reel.long());
        let (k, pos) = self.reel.find(secs);
        let here = k == self.reel.at() && self.from.is_none();
        self.sought = (!here).then_some(secs);
        here.then_some(pos)
    }

    /// Takes note that the video is at `pos`, which may be where it was to begin.
    pub fn is_at(&mut self, pos: f64) {
        self.from.take_if(|from| pos >= *from - 0.5);
    }

    /// Lets go of the player that waits, to go on at `pos` of the scene's video later.
    pub fn put_away(&mut self, pos: f64) {
        let scene = self.reel.scene();
        self.ahead = None;
        self.from.get_or_insert(pos.clamp(scene.from, scene.to.max(scene.from)));
    }

    /// Opens the scene it is on, or takes the player that waits there.
    pub fn open(&mut self, entry: &Entry, sound: Sound, size: (u32, u32)) -> anyhow::Result<(Video, Receiver<Msg>)> {
        let scene = self.reel.scene();
        let from = self.from.unwrap_or(scene.from);
        self.from = Some(from);
        let waits = self.ahead.take();
        let waits = waits
            .filter(|a| a.scene == scene && from == scene.from && a.of.path == entry.path && a.of.same_version(entry));
        let Some(Ahead { video, rx, .. }) = waits else { return open(entry, sound, size, (from, scene.to)) };
        // It may have changed since that was opened.
        video.set_muted(sound.0);
        video.set_volume(sound.1);
        video.set_speed(sound.2);
        Ok((video, rx))
    }

    /// Opens `scene` of the video `entry`, for later.
    pub fn open_ahead(&mut self, scene: Scene, entry: &Entry, sound: Sound, size: (u32, u32)) {
        self.ahead = match open(entry, sound, size, (scene.from, scene.to)) {
            Ok((video, rx)) => Some(Ahead { scene, of: entry.clone(), video, rx }),
            Err(e) => return log::warn!("opening the next scene: {e:#}"),
        };
    }
}

fn open(entry: &Entry, sound: Sound, size: (u32, u32), part: (f64, f64)) -> anyhow::Result<(Video, Receiver<Msg>)> {
    let (video, rx) = Video::start_part(&entry.path, sound, part)?;
    video.set_target(size.0, size.1);
    Ok((video, rx))
}
