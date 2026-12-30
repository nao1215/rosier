//! Goes from scene to scene in a pane that plays them as one video.
//!
//! The pane goes through the videos the scenes are of, and its `reel` says which
//! scene plays.

use crate::entries::EntryIx;
use std::collections::HashSet;
use std::path::Path;

use gpui::Context;

use crate::app::Rosier;
use crate::library::Library;
use crate::pane::{BackAt, Pane, Step};
use crate::prefs::PlayOrder;
use crate::viewer::Slider;
use rosier_media::video::INTO_CHAPTER;

/// How long before a scene ends the next one is opened, in seconds.
const AHEAD: f64 = 6.0;

/// Where the video `item` is in the list of `pane`.
fn place_of(pane: &Pane, lib: &Library, item: i64) -> Option<usize> {
    pane.items.iter().position(|&i| lib.entries().get(i).is_some_and(|e| e.id == item))
}

/// Leaves out the scenes of `pane` whose video went, is hidden or has another content now
/// (see `Playing::keep`). With none left it plays its list as any other.
fn keep_scenes(pane: &mut Pane, lib: &Library, current: bool) {
    let Some(mut playing) = pane.play_mut().take_reel() else { return };
    let listed: HashSet<EntryIx> = pane.items.iter().copied().collect();
    let now = |item: i64| {
        let i = lib.find_id(item).filter(|i| listed.contains(i) && !lib.is_hidden(*i))?;
        lib.entries().get(i)
    };
    if playing.keep(current, now) {
        pane.play_mut().play_scenes(Some(playing));
    }
}

/// Has the list of `pane` be at the video of its scene, or the scene be one of the video it
/// is at. That was stepped to by itself (Home), or came in the place of one that went.
pub(super) fn meet_scene(pane: &mut Pane, lib: &Library) {
    keep_scenes(pane, lib, false);
    let at = pane.current().and_then(|i| lib.entries().get(i)).map(|e| e.id);
    if let Some(playing) = pane.play_mut().reel_mut()
        && !at.is_some_and(|item| playing.meet(item, None))
    {
        let item = playing.reel.scene().item;
        if let Some(pos) = place_of(pane, lib, item) {
            pane.list_mut().go_to(pos);
        }
    }
}

impl crate::viewer::Viewer {
    /// Opens the scene that comes next in each pane, a little before it does.
    pub(crate) fn open_scenes_ahead(&mut self, lib: &Library) {
        for pane in self.panes.iter_mut() {
            let Some(playing) = &pane.play.reel else { continue };
            let round = pane.order != PlayOrder::InOrder;
            let left = (playing.reel.scene().to - pane.play.time.0) / pane.play.speed.max(0.1);
            let waits = playing.from.is_some() || playing.sought.is_some();
            if pane.play.video.is_none() || pane.play.paused || waits || left > AHEAD {
                continue;
            }
            let Some(scene) = playing.reel.next(round) else { continue };
            if playing.ahead.as_ref().is_some_and(|a| a.scene == scene) {
                continue;
            }
            let Some(at) = place_of(pane, lib, scene.item) else { continue };
            let entry = &lib.entries()[pane.items[at]];
            let (sound, size) = ((pane.play.muted, pane.play.volume, pane.play.speed), pane.view.px_size);
            if let Some(playing) = pane.play_mut().reel_mut() {
                playing.open_ahead(scene, entry, sound, size);
            }
        }
    }
}

impl crate::viewer::Viewer {
    /// Leaves out the scenes that went from the library, in each pane. What plays goes on.
    pub(crate) fn keep_scenes(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        for ix in 0..self.panes.len() {
            let pane = &mut self.panes[ix];
            let before = pane.play.reel.as_ref().map(|playing| playing.reel.len());
            keep_scenes(pane, &base.lib, true);
            // Another scene can be under the pointer now.
            if before != pane.play.reel.as_ref().map(|playing| playing.reel.len())
                && pane.play.seek_preview.at.is_some()
            {
                let f = pane.play.seek_preview.at;
                self.hover_seek(base, ix, f, cx);
            }
        }
    }
}

impl Rosier {
    /// Goes to scene `k` of pane `ix`, `pos` into its video or to its start.
    pub(super) fn go_scene(&mut self, ix: usize, k: usize, pos: Option<f64>, cx: &mut Context<Self>) {
        let pane = &mut self.viewer.panes[ix];
        let Some(playing) = pane.play_mut().reel_mut() else { return };
        playing.go(k, pos);
        let item = playing.reel.scene().item;
        if let Some(pos) = place_of(pane, &self.base.lib, item) {
            pane.list_mut().go_to(pos);
        }
        pane.screen_mut().forget_shown();
        self.load_current(ix, cx);
    }

    /// Leaves out the scene of pane `ix`, of which nothing showed, and plays the next.
    /// Returns false when it was the last.
    pub(crate) fn leave_scene_out(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        let Some(mut playing) = self.viewer.panes[ix].play_mut().take_reel() else { return false };
        if !playing.reel.leave_out() {
            // Its list is not what was asked for. The slideshow would play it.
            self.viewer.panes[ix].play_mut().stop_slideshow();
            return false;
        }
        let k = playing.reel.at();
        self.viewer.panes[ix].play_mut().play_scenes(Some(playing));
        self.go_scene(ix, k, None, cx);
        true
    }

    /// Goes `delta` scenes on in pane `ix`. Back from well into one is to its start.
    ///
    /// Past either end it goes round. By itself, it stops after the last if the
    /// pane plays in order.
    pub(super) fn step_scene(&mut self, ix: usize, step: Step, cx: &mut Context<Self>) {
        let Step { delta, auto } = step;
        let pane = &mut self.viewer.panes[ix];
        keep_scenes(pane, &self.base.lib, true);
        let Some(playing) = &pane.play.reel else { return };
        // Over while the seek bar was held in another one, or before that was opened.
        if let Some(secs) = playing.sought.filter(|_| auto) {
            let (k, pos) = playing.reel.find(secs);
            return self.go_scene(ix, k, Some(pos), cx);
        }
        let (at, n) = (playing.reel.at() as isize, playing.reel.len() as isize);
        let into = pane.play.time.0 - playing.reel.scene().from;
        if !auto && delta < 0 && playing.from.is_none() && into > INTO_CHAPTER {
            return self.go_scene(ix, at as usize, None, cx);
        }
        let round = !(0..n).contains(&(at + delta));
        if round && auto && pane.order == PlayOrder::InOrder && !playing.over {
            if let Some(playing) = pane.play_mut().reel_mut() {
                playing.end();
            }
            pane.play_mut().open_paused(true);
            pane.screen_mut().forget_shown();
            return self.load_current(ix, cx);
        }
        self.go_scene(ix, (at + delta).rem_euclid(n) as usize, None, cx);
        if round && !auto && n > 1 {
            self.viewer.note(ix, Some(delta > 0), cx);
        }
    }

    /// Goes where the seek bar was left in another scene. While it is held only the
    /// frame there shows, as each scene passed over would be opened.
    pub(crate) fn settle_scenes(&mut self, cx: &mut Context<Self>) {
        for ix in 0..self.viewer.panes.len() {
            if self.viewer.controls.slider == Some(Slider::Seek(ix)) {
                continue;
            }
            let pane = &mut self.viewer.panes[ix];
            let Some(playing) = pane.play_mut().reel_mut() else { continue };
            let Some(secs) = playing.sought else { continue };
            let (k, pos) = playing.reel.find(secs);
            if k != playing.reel.at() {
                self.go_scene(ix, k, Some(pos), cx);
            } else if playing.from.is_none() {
                pane.seek_to(secs);
            }
        }
    }

    /// Leaves the scenes of pane `ix` for the video of the one that plays, which goes
    /// on from there with the rest of its folder.
    pub(crate) fn leave_scenes(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.viewer.panes.get_mut(ix) else { return };
        let (Some(playing), Some(i)) = (&pane.play.reel, pane.current()) else { return };
        let Some(path) = self.base.lib.path(i).map(Path::to_path_buf) else { return };
        let at = playing.from.unwrap_or(pane.play.time.0).max(playing.reel.scene().from);
        let tracks = pane.place_in(Some(path.clone())).and_then(|place| place.tracks);
        // Another video written over it since has a place of its own.
        let of_it = crate::app::plays_listed(&self.base.lib, pane, i);
        pane.play_mut().play_scenes(None);
        let (ab, ab_off) = (None, self.base.lib.loop_of(i));
        let place = BackAt { path, at, ab, ab_off, tracks, scroll: 0.0, end_seen: false, sent_back: false };
        pane.reading_mut().come_back_to(of_it.then_some(place));
        self.play_with_folder(ix, i, cx);
    }
}
