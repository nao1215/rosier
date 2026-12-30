//! The lists of scenes the library has, one of all its videos and one for each
//! folder, and opening them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui::Context;

use crate::app::{Base, Rosier};
use crate::entries::EntryIx;
use crate::library::{KindFilter, Scope};
use crate::reel::Playing;
use crate::scenes::{Reel, Scene};
use rosier_media::media::Kind;

mod ui;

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
    /// Those the pane opened next plays.
    opening: Option<Playing>,
    /// The tile the keys are on, and whether it moved since it was drawn.
    at: Option<usize>,
    at_moved: bool,
    cols: usize,
    scroll: gpui::ScrollHandle,
}

impl Scenes {
    /// Those the pane opened now plays, if a list of them was chosen for it.
    pub(crate) fn take_opening(&mut self) -> Option<Playing> {
        self.opening.take()
    }

    #[cfg(test)]
    pub(crate) fn lists(&self) -> &[Listed] {
        &self.lists
    }

    #[cfg(test)]
    pub(crate) fn at(&self) -> Option<usize> {
        self.at
    }

    #[cfg(test)]
    pub(crate) fn put_at(&mut self, at: Option<usize>) {
        self.at = at;
    }
}

impl crate::scene_lists::Scenes {
    pub(crate) fn scene_count(&self) -> usize {
        self.lists.first().map_or(0, |l| l.scenes.len())
    }
}

impl crate::browser::Browser {
    /// Lists the scenes anew, if the settings say so.
    pub(super) fn list_scenes(&mut self, base: &mut crate::app::Base) {
        let lists = self.scene_lists(base);
        let on = base.scenes.at.and_then(|k| base.scenes.lists.get(k)).map(|l| l.folder.clone());
        base.scenes.at = on.and_then(|folder| lists.iter().position(|l| l.folder == folder));
        base.scenes.lists = lists;
    }

    /// The lists as they are now.
    pub(crate) fn scene_lists(&self, base: &Base) -> Vec<Listed> {
        let on = !base.saver.private() && matches!(self.kind(), KindFilter::All | KindFilter::Videos);
        let of_videos = if on { base.lib.scenes(base.settings.scenes) } else { Vec::new() };
        let mut lists: Vec<Listed> = Vec::new();
        let all: Vec<Scene> = of_videos.iter().flat_map(|(_, scenes)| scenes.iter().copied()).collect();
        // In the order of their paths, those of a folder are in a row, but for
        // the files after its subfolders.
        for (i, scenes) in of_videos {
            let Some(dir) = base.lib.path(i).and_then(Path::parent) else { continue };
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
}

impl Rosier {
    /// Has the sidebar go by the setting, which changed.
    pub(crate) fn scenes_switched(&mut self, cx: &mut Context<Self>) {
        if self.base.settings.scenes == crate::prefs::ScenesOf::None && *self.browser.scope() == Scope::Scenes {
            self.set_scope(Scope::All, cx);
        }
        self.browser.count_narrowed(&mut self.base);
    }

    /// Plays the scenes of `folder`, or of the whole library with None.
    pub(crate) fn open_scenes_of(&mut self, folder: Option<&Path>, cx: &mut Context<Self>) {
        if let Some(k) = self.base.scenes.lists.iter().position(|l| l.folder.as_deref() == folder) {
            self.open_scenes(k, cx);
        }
    }

    /// Plays the scenes of the `k`th list, in the pane being picked for or the focused one.
    pub(crate) fn open_scenes(&mut self, k: usize, cx: &mut Context<Self>) {
        // One clicked takes the keys from the sidebar.
        self.browser.give_keys_to_tiles();
        self.base.scenes.at = Some(k);
        let Some(list) = self.base.scenes.lists.get(k) else { return };
        let there = |s: &Scene| self.base.lib.find_id(s.item);
        let scenes: Vec<Scene> = list.scenes.iter().copied().filter(|s| there(s).is_some()).collect();
        let mut videos: Vec<EntryIx> = scenes.iter().filter_map(there).collect();
        videos.dedup();
        debug_assert!(videos.iter().all(|&i| self.base.lib.entries()[i].kind == Kind::Video));
        let Some(reel) = Reel::new(scenes) else { return };
        let versions = videos.iter().map(|&i| &self.base.lib.entries()[i]).map(|e| (e.id, e.version())).collect();
        self.base.scenes.opening = Some(Playing::new(reel, versions));
        let ix = self.viewer.pane_to_fill();
        self.play_several(ix, videos, cx);
        self.base.scenes.opening = None;
        cx.notify();
    }

    /// The keys of the lists of scenes. Whether `key` is one.
    pub(crate) fn scene_list_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(last) = self.base.scenes.lists.len().checked_sub(1) else { return false };
        if let ("enter", Some(at)) = (key, self.base.scenes.at) {
            self.open_scenes(at, cx);
            return true;
        }
        let to = crate::grid::step_in_tiles(key, self.base.scenes.at, self.base.scenes.cols, last);
        if to.is_none() {
            return false;
        }
        self.base.scenes.at = to;
        self.base.scenes.at_moved = true;
        true
    }
}
