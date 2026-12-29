//! The lists of scenes the library has, one of all its videos and one for each
//! folder, and opening them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui::Context;

use super::Rosier;
use crate::library::{KindFilter, Scope};
use crate::media::Kind;
use crate::reel::Playing;
use crate::scenes::{Reel, Scene};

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
    pub(crate) lists: Vec<Listed>,
    /// Those the pane opened next plays.
    pub(super) opening: Option<Playing>,
    /// The tile the keys are on, and whether it moved since it was drawn.
    pub(crate) at: Option<usize>,
    pub(crate) at_moved: bool,
    pub(crate) cols: usize,
    pub(crate) scroll: gpui::ScrollHandle,
}

impl Rosier {
    /// Lists the scenes anew, if the settings say so.
    pub(super) fn list_scenes(&mut self) {
        let on = self.settings.scenes && !self.private && matches!(self.kind, KindFilter::All | KindFilter::Videos);
        let of_videos = if on { self.lib.scenes() } else { Vec::new() };
        let mut lists: Vec<Listed> = Vec::new();
        let all: Vec<Scene> = of_videos.iter().flat_map(|(_, scenes)| scenes.iter().copied()).collect();
        // In the order of their paths, those of a folder are in a row, but for
        // the files after its subfolders.
        for (i, scenes) in of_videos {
            let Some(dir) = self.lib.path(i).and_then(Path::parent) else { continue };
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
        let on = self.scenes.at.and_then(|k| self.scenes.lists.get(k)).map(|l| l.folder.clone());
        self.scenes.at = on.and_then(|folder| lists.iter().position(|l| l.folder == folder));
        self.scenes.lists = lists;
    }

    /// Has the sidebar go by the setting, which changed.
    pub(crate) fn scenes_switched(&mut self, cx: &mut Context<Self>) {
        if !self.settings.scenes && self.scope == Scope::Scenes {
            self.set_scope(Scope::All, cx);
        }
        self.count_narrowed();
    }

    /// Plays the scenes of `folder`, or of the whole library with None.
    pub(crate) fn open_scenes_of(&mut self, folder: Option<&Path>, cx: &mut Context<Self>) {
        if let Some(k) = self.scenes.lists.iter().position(|l| l.folder.as_deref() == folder) {
            self.open_scenes(k, cx);
        }
    }

    pub(crate) fn scene_count(&self) -> usize {
        self.scenes.lists.first().map_or(0, |l| l.scenes.len())
    }

    /// Plays the scenes of the `k`th list, in the pane being picked for or the focused one.
    pub(crate) fn open_scenes(&mut self, k: usize, cx: &mut Context<Self>) {
        // One clicked takes the keys from the sidebar.
        self.side_cursor = None;
        self.scenes.at = Some(k);
        let Some(list) = self.scenes.lists.get(k) else { return };
        let there = |s: &Scene| self.lib.find_id(s.item);
        let scenes: Vec<Scene> = list.scenes.iter().copied().filter(|s| there(s).is_some()).collect();
        let mut videos: Vec<usize> = scenes.iter().filter_map(there).collect();
        videos.dedup();
        debug_assert!(videos.iter().all(|&i| self.lib.entries[i].kind == Kind::Video));
        let Some(reel) = Reel::new(scenes) else { return };
        let versions = videos.iter().map(|&i| &self.lib.entries[i]).map(|e| (e.id, e.version())).collect();
        self.scenes.opening = Some(Playing::new(reel, versions));
        let ix = self.picking_for.unwrap_or(self.focused).min(self.panes.len() - 1);
        self.play_several(ix, videos, cx);
        self.scenes.opening = None;
        cx.notify();
    }

    /// The keys of the lists of scenes. Whether `key` is one.
    pub(crate) fn scene_list_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(last) = self.scenes.lists.len().checked_sub(1) else { return false };
        let cols = self.scenes.cols.max(1);
        let to = match (key, self.scenes.at) {
            ("enter", Some(at)) => {
                self.open_scenes(at, cx);
                return true;
            }
            ("right" | "l" | "left" | "h" | "down" | "j" | "up" | "k", None) => 0,
            ("right" | "l", Some(at)) => at + 1,
            ("left" | "h", Some(at)) => at.saturating_sub(1),
            ("down" | "j", Some(at)) => at + cols,
            ("up" | "k", Some(at)) => at.checked_sub(cols).unwrap_or(at),
            ("home", _) => 0,
            ("end", _) => last,
            _ => return false,
        };
        self.scenes.at = Some(to.min(last));
        self.scenes.at_moved = true;
        true
    }
}
