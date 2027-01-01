//! The lists of scenes the library has, one of all its videos and one for each
//! folder, and opening them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui::Context;

use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::library::{KindFilter, Library};
use crate::prefs::ScenesOf;
use crate::private_mode::PrivateMode;
use crate::reel::Playing;
use crate::scenes::{Reel, Scene};
use crate::viewer::Asked;
use rosier_media::media::Kind;

pub(crate) mod ui;

/// Scenes that play one after another.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Listed {
    /// The folder their videos are in. None for those of the whole library.
    pub(crate) folder: Option<PathBuf>,
    pub(crate) scenes: Vec<Scene>,
    /// The video whose picture stands for them, by its id.
    pub(crate) face: i64,
}

impl Listed {
    pub(crate) fn long(&self) -> f64 {
        self.scenes.iter().map(Scene::long).sum()
    }
}

#[derive(Default)]
pub(crate) struct Scenes {
    lists: Vec<Listed>,
    /// The tile the keys are on, and whether it moved since it was drawn.
    at: Option<usize>,
    at_moved: bool,
    cols: usize,
    scroll: gpui::ScrollHandle,
}

impl Scenes {
    /// The lists, in the order of their tiles.
    pub(crate) fn lists(&self) -> &[Listed] {
        &self.lists
    }

    /// The tile the keys are on.
    pub(crate) fn at(&self) -> Option<usize> {
        self.at
    }

    #[cfg(test)]
    pub(crate) fn put_at(&mut self, at: Option<usize>) {
        self.at = at;
    }

    /// Which list is of `folder`, or of the whole library with None.
    pub(crate) fn of(&self, folder: Option<&Path>) -> Option<usize> {
        self.lists.iter().position(|l| l.folder.as_deref() == folder)
    }

    /// Puts the keys on the `k`th tile, and gives its list if there is one.
    pub(crate) fn pick(&mut self, k: usize) -> Option<&Listed> {
        self.at = Some(k);
        self.lists.get(k)
    }

    /// Moves the keys to the next or the previous tile, or to a row or an end, for `key`.
    /// Returns whether `key` is one of these.
    pub(crate) fn step(&mut self, key: &str) -> bool {
        let Some(last) = self.lists.len().checked_sub(1) else { return false };
        let to = crate::grid::step_in_tiles(key, self.at, self.cols, last);
        if to.is_none() {
            return false;
        }
        self.at = to;
        self.at_moved = true;
        true
    }

    /// Lays the tiles out in `cols` columns. When the keys moved since, scrolls to their row
    /// and gives it.
    pub(crate) fn lay_out(&mut self, cols: usize) -> Option<usize> {
        self.cols = cols;
        let to = self.at.filter(|_| std::mem::take(&mut self.at_moved)).map(|at| at / cols);
        if let Some(row) = to {
            self.scroll.scroll_to_item(row);
        }
        to
    }

    pub(crate) fn scroll(&self) -> &gpui::ScrollHandle {
        &self.scroll
    }
}

impl Scenes {
    pub(crate) fn scene_count(&self) -> usize {
        self.lists.first().map_or(0, |l| l.scenes.len())
    }

    /// Lists the scenes anew, if the settings say so.
    pub(crate) fn list(&mut self, lib: &Library, of: ScenesOf, private: &PrivateMode, kind: KindFilter) {
        let lists = lists_of(lib, of, private, kind);
        let on = self.at.and_then(|k| self.lists.get(k)).map(|l| l.folder.clone());
        self.at = on.and_then(|folder| lists.iter().position(|l| l.folder == folder));
        self.lists = lists;
    }
}

/// The lists as they are now.
pub(crate) fn lists_of(lib: &Library, of: ScenesOf, private: &PrivateMode, kind: KindFilter) -> Vec<Listed> {
    let on = !private.on() && matches!(kind, KindFilter::All | KindFilter::Videos);
    let of_videos = if on { lib.scenes(of) } else { Vec::new() };
    let mut lists: Vec<Listed> = Vec::new();
    let all: Vec<Scene> = of_videos.iter().flat_map(|(_, scenes)| scenes.iter().copied()).collect();
    // In the order of their paths, those of a folder are in a row, but for
    // the files after its subfolders.
    for (i, scenes) in of_videos {
        let Some(dir) = lib.path(i).and_then(Path::parent) else { continue };
        match lists.iter_mut().find(|l| l.folder.as_deref() == Some(dir)) {
            Some(list) => list.scenes.extend(scenes),
            None => lists.push(Listed { folder: Some(dir.to_path_buf()), face: scenes[0].item, scenes }),
        }
    }
    // One folder that has them all is not listed again.
    if lists.len() == 1 {
        lists.clear();
    }
    // The longest scene stands for the whole library, of the videos that do not
    // stand for their folder.
    let taken: HashSet<i64> = lists.iter().map(|l| l.face).collect();
    let longest = all.iter().max_by(|a, b| {
        let key = |s: &Scene| (!taken.contains(&s.item), s.long());
        key(a).0.cmp(&key(b).0).then(key(a).1.total_cmp(&key(b).1))
    });
    if let Some(face) = longest.map(|s| s.item) {
        lists.insert(0, Listed { folder: None, face, scenes: all });
    }
    lists
}

impl Rosier {
    /// Plays the scenes of `folder`, or of the whole library with None.
    pub(crate) fn open_scenes_of(&mut self, folder: Option<&Path>, cx: &mut Context<Self>) {
        if let Some(k) = self.browser.scenes.of(folder) {
            self.open_scenes(k, cx);
        }
    }

    /// Plays the scenes of the `k`th list, in the pane being picked for or the focused one.
    pub(crate) fn open_scenes(&mut self, k: usize, cx: &mut Context<Self>) {
        // One clicked takes the keys from the sidebar.
        self.browser.sidebar.give_keys_back();
        let Some(list) = self.browser.scenes.pick(k) else { return };
        let there = |s: &Scene| self.base.lib.find_id(s.item);
        let scenes: Vec<Scene> = list.scenes.iter().copied().filter(|s| there(s).is_some()).collect();
        let mut videos: Vec<EntryIx> = scenes.iter().filter_map(there).collect();
        videos.dedup();
        debug_assert!(videos.iter().all(|&i| self.base.lib.entries()[i].kind == Kind::Video));
        let Some(reel) = Reel::new(scenes) else { return };
        let versions = videos.iter().map(|&i| &self.base.lib.entries()[i]).map(|e| (e.id, e.version())).collect();
        let ix = self.viewer.pane_to_fill();
        self.play(ix, Asked::Scenes { videos, playing: Box::new(Playing::new(reel, versions)) }, cx);
        cx.notify();
    }

    /// The keys of the lists of scenes. Whether `key` is one.
    pub(crate) fn scene_list_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let scenes = &self.browser.scenes;
        if scenes.lists().is_empty() {
            return false;
        }
        if let ("enter", Some(at)) = (key, scenes.at()) {
            self.open_scenes(at, cx);
            return true;
        }
        self.browser.scenes.step(key)
    }
}
