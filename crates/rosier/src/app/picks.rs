//! Tiles picked with Ctrl or Shift, and what is done to all of them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui::Context;

use super::Rosier;
use crate::entries::EntryIx;

/// The tiles picked, by their files. They are dragged to the board together.
#[derive(Default)]
pub(crate) struct Picks {
    pub(crate) files: HashSet<PathBuf>,
    /// Where a range picked with Shift begins.
    pub(crate) from: Option<PathBuf>,
}

impl Picks {
    /// Has a range picked with Shift begin at `file`.
    pub(crate) fn begin_range(&mut self, file: &Path) {
        self.from = Some(file.to_path_buf());
    }
}

impl Rosier {
    /// The files of the tiles picked that are shown, in their order.
    pub(crate) fn picked_tiles(&self) -> Vec<std::path::PathBuf> {
        self.picked_shown().into_iter().filter_map(|i| self.lib.path(i)).map(Path::to_path_buf).collect()
    }

    fn picked_shown(&self) -> Vec<EntryIx> {
        let picked = |i: &EntryIx| self.lib.path(*i).is_some_and(|p| self.browser.picks.files.contains(p));
        if self.browser.picks.files.is_empty() {
            Vec::new()
        } else {
            self.browser.shown.iter().copied().filter(picked).collect()
        }
    }

    /// The places in the list of the tiles picked.
    #[cfg(test)]
    pub(crate) fn picked_shown_at(&self) -> Vec<usize> {
        let picked = self.picked_shown();
        (0..self.browser.shown.len()).filter(|&k| picked.contains(&self.browser.shown[k])).collect()
    }

    /// The tiles that stars, favorites and the like go to. They are those picked, or
    /// with none the selected one.
    pub(crate) fn tiles_to_mark(&self) -> Vec<EntryIx> {
        let picked = self.picked_shown();
        if picked.is_empty() { self.browser.selected.into_iter().collect() } else { picked }
    }

    /// Makes the tiles picked favorites, or takes them out once all are.
    pub(crate) fn toggle_favorites_picked(&mut self, cx: &mut Context<Self>) {
        let tiles = self.tiles_to_mark();
        let on = !tiles.iter().all(|&i| self.lib.is_favorite(i));
        self.set_favorites(&tiles, on, cx);
    }

    /// What is dragged with the tile of `file`, which is all picked when it is one of
    /// them. It is the first, which goes where it is let go of, and the others come in the
    /// order of the library.
    pub(crate) fn dragged_with(&self, file: &Path) -> Vec<std::path::PathBuf> {
        let mut all = if self.browser.picks.files.contains(file) { self.picked_tiles() } else { Vec::new() };
        all.retain(|p| p != file);
        all.insert(0, file.to_path_buf());
        all
    }

    /// Handles a click on the tile of `file` with `m` held. Ctrl adds or removes the tile, and
    /// Shift picks all from the last one to it. Returns false for a plain click, which opens the
    /// tile.
    pub(crate) fn pick_tile(&mut self, file: &Path, m: gpui::Modifiers) -> bool {
        let at = |p: &Path| self.browser.shown.iter().position(|&i| self.lib.path(i) == Some(p));
        if m.shift {
            let selected = self.browser.selected.and_then(|i| self.lib.path(i)).map(Path::to_path_buf);
            let from = self.browser.picks.from.clone().or(selected);
            if let (Some(a), Some(b)) = (from.as_deref().and_then(at), at(file)) {
                let range = self.browser.shown[a.min(b)..=a.max(b)].iter();
                let new: Vec<_> = range.filter_map(|&i| self.lib.path(i)).map(Path::to_path_buf).collect();
                self.browser.picks.files.extend(new);
            }
        } else if crate::keys::shortcut(&m) {
            if !self.browser.picks.files.remove(file) {
                // The one with the frame before looks chosen, and is. Only the first tile of
                // a list has it of itself.
                let framed = self
                    .browser
                    .selected
                    .filter(|_| self.browser.picks.files.is_empty() && !self.browser.selected_first);
                let framed = framed.filter(|i| self.browser.shown.contains(i)).and_then(|i| self.lib.path(i));
                self.browser.picks.files.extend(framed.map(Path::to_path_buf));
                self.browser.picks.files.insert(file.to_path_buf());
            }
            self.browser.picks.begin_range(file);
        } else {
            self.browser.pick_no_tiles();
            return false;
        }
        // The last one taken out again keeps the frame, and is not chosen by it.
        self.browser.put_frame(self.lib.find(file), !self.browser.picks.files.is_empty());
        true
    }
}

impl crate::app::Browser {
    /// Lets go of the tiles picked, which the list may not have any more. The one that
    /// keeps the frame is not chosen by it either.
    pub(crate) fn pick_no_tiles(&mut self) {
        self.selected_first |= !self.picks.files.is_empty();
        self.picks.files.clear();
        self.picks.from = None;
    }
}
