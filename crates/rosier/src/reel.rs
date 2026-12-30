//! What a pane needs to play scenes one after another, as if they were one
//! video. `viewer::scenes` opens them.
//!
//! mpv is told to stop where a scene ends. A second player opens the next one a
//! little ahead and waits paused at its first frame, as one opened only then
//! leaves the picture standing for half a second.

use std::collections::HashMap;

use async_channel::Receiver;

use crate::scenes::{Reel, Scene};
use rosier_media::media::{Entry, Version};
use rosier_media::mpv::TrackKind;
use rosier_media::video::{Msg, Video};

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
    /// It has played to the end of the last scene and stands there. Played on, it begins
    /// with the first.
    pub over: bool,
    /// The videos as they were, by id. The scenes are of those contents.
    versions: HashMap<i64, Version>,
    /// The tracks picked in a video, by its id. Its next scene has them too.
    tracks: HashMap<(i64, TrackKind), Option<i64>>,
}

/// How far from its end a scene is opened at the latest, in seconds.
const AT_END: f64 = 0.1;

/// How a video sounds and how fast it goes, as `Video::start` takes them.
type Sound = (bool, f64, f64);

impl Playing {
    pub fn new(reel: Reel, versions: HashMap<i64, Version>) -> Self {
        Self { reel, from: None, sought: None, ahead: None, over: false, versions, tracks: HashMap::new() }
    }

    /// The same scenes, with no player, to come back to.
    pub fn parked(&self) -> Self {
        Self { tracks: self.tracks.clone(), ..Self::new(self.reel.clone(), self.versions.clone()) }
    }

    /// Leaves out the scenes whose video `now` does not find, or finds with another
    /// content. The one it is on stays with `current`, as the old file plays on.
    /// Returns whether any is left.
    pub fn keep<'a>(&mut self, current: bool, now: impl Fn(i64) -> Option<&'a Entry>) -> bool {
        let on = self.reel.scene();
        // The seek bar was left in a scene. That is at another place on it once an
        // earlier one goes.
        let sought = self.sought.map(|secs| self.reel.find(secs)).map(|(k, pos)| (self.reel.nth(k), pos));
        let versions = &self.versions;
        let same = |item: i64| now(item).is_some_and(|e| versions.get(&item).is_some_and(|v| v.same_as(e.version())));
        let there = |s: &Scene| current && *s == on || same(s.item);
        self.ahead.take_if(|a| !there(&a.scene));
        let any = self.reel.keep(there);
        if !any || self.reel.scene() != on {
            self.start_over();
        }
        self.sought = sought.filter(|_| any).and_then(|(scene, pos)| self.reel.place_in(&scene, pos));
        any
    }

    /// Where it was to go in the scene before is not for the one it is on now.
    fn start_over(&mut self) {
        (self.from, self.sought, self.over) = (None, None, false);
    }

    /// Stops at the end of the last scene.
    pub fn end(&mut self) {
        let last = self.reel.len() - 1;
        self.go(last, Some(self.reel.nth(last).to));
        self.over = true;
    }

    /// Goes to scene `k`, `pos` into its video or to its start.
    pub fn go(&mut self, k: usize, pos: Option<f64>) {
        self.reel.go(k);
        let scene = self.reel.scene();
        self.start_over();
        // At its very end it would be over as it opens.
        self.from = pos.map(|pos| pos.min(scene.to - AT_END).max(scene.from));
    }

    /// Goes to a scene of the video `item`, the one `pos` is in if any (see `Reel::meet`).
    pub fn meet(&mut self, item: i64, pos: Option<f64>) -> bool {
        let on = self.reel.scene();
        let has = self.reel.meet(item, pos);
        if has && pos.is_some() {
            self.go(self.reel.at(), pos);
        } else if self.reel.scene() != on {
            self.start_over();
        }
        has
    }

    pub fn pick_track(&mut self, kind: TrackKind, id: Option<i64>) {
        self.tracks.insert((self.reel.scene().item, kind), id);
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
        self.over = false;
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
        let (video, rx) = match waits {
            Some(Ahead { video, rx, .. }) => {
                // It may have changed since that was opened.
                video.set_muted(sound.0);
                video.set_volume(sound.1);
                video.set_speed(sound.2);
                (video, rx)
            }
            None => open(entry, sound, size, (from, scene.to))?,
        };
        for kind in [TrackKind::Audio, TrackKind::Sub] {
            if let Some(&id) = self.tracks.get(&(scene.item, kind)) {
                video.set_track(kind, id);
            }
        }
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
