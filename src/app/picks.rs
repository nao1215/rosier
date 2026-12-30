//! The tiles picked with Ctrl or Shift, and what is done with all of them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui::Context;

use super::Rosier;

/// The tiles picked, by their files. They are dragged to the board together.
#[derive(Default)]
pub(crate) struct Picks {
    pub(crate) files: HashSet<PathBuf>,
    /// The one a range begins at.
    pub(crate) from: Option<PathBuf>,
}

impl Rosier {
    /// The files of the tiles picked that are shown, in their order.
    pub(crate) fn picked_tiles(&self) -> Vec<std::path::PathBuf> {
        self.picked_shown().into_iter().filter_map(|i| self.lib.path(i)).map(Path::to_path_buf).collect()
    }

    pub(crate) fn picked_shown(&self) -> Vec<usize> {
        let picked = |i: &usize| self.lib.path(*i).is_some_and(|p| self.picks.files.contains(p));
        if self.picks.files.is_empty() { Vec::new() } else { self.shown.iter().copied().filter(picked).collect() }
    }

    /// The places in the list of the tiles picked.
    #[cfg(test)]
    pub(crate) fn picked_shown_at(&self) -> Vec<usize> {
        let picked = self.picked_shown();
        (0..self.shown.len()).filter(|&k| picked.contains(&self.shown[k])).collect()
    }

    /// The tiles that stars, favorites and the like go to. They are those picked, or
    /// with none the selected one.
    pub(crate) fn tiles_to_mark(&self) -> Vec<usize> {
        let picked = self.picked_shown();
        if picked.is_empty() { self.selected.into_iter().collect() } else { picked }
    }

    /// Makes the tiles picked favorites, or takes them out once all are.
    pub(crate) fn toggle_favorites_picked(&mut self, cx: &mut Context<Self>) {
        let tiles = self.tiles_to_mark();
        let on = !tiles.iter().all(|&i| self.lib.is_favorite(i));
        self.set_favorites(&tiles, on, cx);
    }

    /// Lets go of the tiles picked, which the list may not have any more. The one that
    /// keeps the frame is not chosen by it either.
    pub(crate) fn pick_no_tiles(&mut self) {
        self.selected_first |= !self.picks.files.is_empty();
        self.picks.files.clear();
        self.picks.from = None;
    }

    /// What is dragged with the tile of `file`, which is all picked when it is one of
    /// them. It is the first, which goes where it is let go of, and the others come in the
    /// order of the library.
    pub(crate) fn dragged_with(&self, file: &Path) -> Vec<std::path::PathBuf> {
        let mut all = if self.picks.files.contains(file) { self.picked_tiles() } else { Vec::new() };
        all.retain(|p| p != file);
        all.insert(0, file.to_path_buf());
        all
    }

    /// Picks the tile of `file` as a click with `m` held does. With Ctrl it is picked with
    /// others or no more, with Shift all from the last one to it are. Returns whether the
    /// click was for that, as without them it opens the tile.
    pub(crate) fn pick_tile(&mut self, file: &Path, m: gpui::Modifiers) -> bool {
        let at = |p: &Path| self.shown.iter().position(|&i| self.lib.path(i) == Some(p));
        if m.shift {
            let selected = self.selected.and_then(|i| self.lib.path(i)).map(Path::to_path_buf);
            let from = self.picks.from.clone().or(selected);
            if let (Some(a), Some(b)) = (from.as_deref().and_then(at), at(file)) {
                let range = self.shown[a.min(b)..=a.max(b)].iter();
                let new: Vec<_> = range.filter_map(|&i| self.lib.path(i)).map(Path::to_path_buf).collect();
                self.picks.files.extend(new);
            }
        } else if crate::keys::shortcut(&m) {
            if !self.picks.files.remove(file) {
                // The one with the frame before looks chosen, and is. Only the first tile of
                // a list has it of itself.
                let framed = self.selected.filter(|_| self.picks.files.is_empty() && !self.selected_first);
                let framed = framed.filter(|i| self.shown.contains(i)).and_then(|i| self.lib.path(i));
                self.picks.files.extend(framed.map(Path::to_path_buf));
                self.picks.files.insert(file.to_path_buf());
            }
            self.picks.from = Some(file.to_path_buf());
        } else {
            self.pick_no_tiles();
            return false;
        }
        self.selected = self.lib.find(file);
        // The last one taken out again keeps the frame, and is not chosen by it.
        self.selected_first = self.picks.files.is_empty();
        true
    }
}
