//! Goes from scene to scene in a pane that plays them as one video.
//!
//! The pane goes through the videos the scenes are of, and its `reel` says which
//! scene plays.

use std::path::Path;

use gpui::Context;

use crate::app::Rosier;
use crate::library::Library;
use crate::pane::{BackAt, Pane};
use crate::prefs::PlayOrder;
use crate::video::INTO_CHAPTER;

/// How long before a scene ends the next one is opened, in seconds.
const AHEAD: f64 = 6.0;

/// Where the video `item` is in the list of `pane`.
fn place_of(pane: &Pane, lib: &Library, item: i64) -> Option<usize> {
    pane.items.iter().position(|&i| lib.entries.get(i).is_some_and(|e| e.id == item))
}

impl Rosier {
    /// Goes to scene `k` of pane `ix`, `pos` into its video or to its start.
    fn go_scene(&mut self, ix: usize, k: usize, pos: Option<f64>, cx: &mut Context<Self>) {
        let pane = &mut self.panes[ix];
        let Some(mut playing) = pane.reel.take() else { return };
        // The scenes of a video that left the list go with it.
        let left = playing.reel.go_among(k, |item| place_of(pane, &self.lib, item).is_some());
        if left {
            let scene = playing.reel.scene();
            (playing.sought, playing.from) = (None, pos.filter(|&pos| scene.from <= pos && pos < scene.to));
            pane.go_to(place_of(pane, &self.lib, scene.item).unwrap_or(0));
            pane.reel = Some(playing);
        }
        pane.shown = None;
        self.load_current(ix, cx);
    }

    /// Leaves out the scene of pane `ix`, of which nothing showed, and plays the next.
    /// Returns false when it was the last.
    pub(crate) fn leave_scene_out(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        let Some(mut playing) = self.panes[ix].reel.take() else { return false };
        if !playing.reel.leave_out() {
            return false;
        }
        let k = playing.reel.at();
        self.panes[ix].reel = Some(playing);
        self.go_scene(ix, k, None, cx);
        true
    }

    /// Goes `delta` scenes on in pane `ix`. Back from well into one is to its start.
    ///
    /// Past either end it goes round. Not `by_hand`, it stops after the last if
    /// the pane plays in order.
    pub(super) fn step_scene(&mut self, ix: usize, delta: isize, by_hand: bool, cx: &mut Context<Self>) {
        let pane = &mut self.panes[ix];
        let Some(playing) = &pane.reel else { return };
        let (at, n) = (playing.reel.at() as isize, playing.reel.len() as isize);
        let into = pane.time.0 - playing.reel.scene().from;
        if by_hand && delta < 0 && playing.from.is_none() && into > INTO_CHAPTER {
            return self.go_scene(ix, at as usize, None, cx);
        }
        let round = !(0..n).contains(&(at + delta));
        if round && !by_hand && pane.order == PlayOrder::InOrder {
            pane.paused = true;
        }
        self.go_scene(ix, (at + delta).rem_euclid(n) as usize, None, cx);
        if round && by_hand && n > 1 {
            self.note(ix, Some(delta > 0), cx);
        }
    }

    /// Goes where the seek bar was left in another scene. While it is held only the
    /// frame there shows, as each scene passed over would be opened.
    pub(crate) fn settle_scenes(&mut self, cx: &mut Context<Self>) {
        for ix in 0..self.panes.len() {
            if self.slider_held.as_ref().is_some_and(|h| h.as_ref() == format!("seek-{ix}")) {
                continue;
            }
            let pane = &mut self.panes[ix];
            let Some(playing) = &mut pane.reel else { continue };
            let Some(secs) = playing.sought else { continue };
            let (k, pos) = playing.reel.find(secs);
            if k != playing.reel.at() {
                self.go_scene(ix, k, Some(pos), cx);
            } else if playing.from.is_none() {
                pane.seek_to(secs);
            }
        }
    }

    /// Opens the scene that comes next in each pane, a little before it does.
    pub(crate) fn open_scenes_ahead(&mut self) {
        for pane in &mut self.panes {
            let Some(playing) = &pane.reel else { continue };
            let round = pane.order != PlayOrder::InOrder;
            let left = (playing.reel.scene().to - pane.time.0) / pane.speed.max(0.1);
            let waits = playing.from.is_some() || playing.sought.is_some();
            if pane.video.is_none() || pane.paused || waits || left > AHEAD {
                continue;
            }
            let Some(scene) = playing.reel.next(round) else { continue };
            if playing.ahead.as_ref().is_some_and(|a| a.scene == scene) {
                continue;
            }
            let Some(at) = place_of(pane, &self.lib, scene.item) else { continue };
            let entry = &self.lib.entries[pane.items[at]];
            let (sound, size) = ((pane.muted, pane.volume, pane.speed), pane.px_size);
            if let Some(playing) = &mut pane.reel {
                playing.open_ahead(scene, entry, sound, size);
            }
        }
    }

    /// Leaves the scenes of pane `ix` for the video of the one that plays, which goes
    /// on from there with the rest of its folder.
    pub(crate) fn leave_scenes(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(ix) else { return };
        let (Some(playing), Some(i)) = (&pane.reel, pane.current()) else { return };
        let Some(path) = self.lib.path(i).map(Path::to_path_buf) else { return };
        let at = playing.from.unwrap_or(pane.time.0).max(playing.reel.scene().from);
        pane.reel = None;
        let (ab, ab_off) = (None, self.lib.loop_of(i));
        pane.back_at =
            Some(BackAt { path, at, ab, ab_off, tracks: None, scroll: 0.0, end_seen: false, sent_back: false });
        self.play_with_folder(ix, i, cx);
    }
}
