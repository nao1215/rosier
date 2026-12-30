//! Tiles picked with Ctrl or Shift, and what is done to all of them.

use crate::library::{Library, Replaced};
use crate::pane::Pane;
use crate::stacks::Stacks;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui::Context;

use crate::app::Rosier;
use crate::entries::EntryIx;

/// The tiles picked, by their files. They are dragged to the board together.
#[derive(Default)]
pub(crate) struct Picks {
    pub(crate) files: HashSet<PathBuf>,
    /// Where a range picked with Shift begins.
    pub(crate) from: Option<PathBuf>,
}

/// The tiles of the list, in their order, and which of them are chosen.
pub(crate) struct Tiles {
    /// The file each shows.
    pub(super) shown: Vec<EntryIx>,
    /// The tiles that stand for several files.
    pub(super) stacks: Stacks,
    pub(super) selected: Option<EntryIx>,
    /// Nobody chose the tile selected. It is the first of the list, or took the place of one
    /// that left it.
    pub(super) selected_first: bool,
    pub(super) picks: Picks,
}

impl Default for Tiles {
    fn default() -> Self {
        Self {
            shown: Vec::new(),
            stacks: Stacks::default(),
            selected: None,
            selected_first: true,
            picks: Picks::default(),
        }
    }
}

impl Tiles {
    /// Points at the same files after the library was replaced. The caller lists them anew.
    pub(super) fn follow(&mut self, to: &Replaced) {
        let Self {
            shown: _,
            stacks: _,
            selected,
            // It holds no number of a file.
            selected_first: _,
            picks,
        } = self;
        *selected = selected.and_then(|i| to.now(i));
        // The tiles picked are known by their paths.
        picks.files = picks.files.iter().filter_map(|p| to.path(p)).collect();
        picks.from = picks.from.as_deref().and_then(|p| to.path(p));
    }

    /// The files of the tiles picked that are shown, in their order.
    pub(crate) fn picked_tiles(&self, lib: &Library) -> Vec<std::path::PathBuf> {
        self.picked_shown(lib).into_iter().filter_map(|i| lib.path(i)).map(Path::to_path_buf).collect()
    }

    fn picked_shown(&self, lib: &Library) -> Vec<EntryIx> {
        let picked = |i: &EntryIx| lib.path(*i).is_some_and(|p| self.picks.files.contains(p));
        if self.picks.files.is_empty() { Vec::new() } else { self.shown.iter().copied().filter(picked).collect() }
    }

    /// The places in the list of the tiles picked.
    #[cfg(test)]
    pub(crate) fn picked_shown_at(&self, lib: &Library) -> Vec<usize> {
        let picked = self.picked_shown(lib);
        (0..self.shown.len()).filter(|&k| picked.contains(&self.shown[k])).collect()
    }

    /// The tiles that stars, favorites and the like go to. They are those picked, or
    /// with none the selected one.
    pub(crate) fn tiles_to_mark(&self, lib: &Library) -> Vec<EntryIx> {
        let picked = self.picked_shown(lib);
        if picked.is_empty() { self.selected.into_iter().collect() } else { picked }
    }

    /// What is dragged with the tile of `file`, which is all picked when it is one of
    /// them. It is the first, which goes where it is let go of, and the others come in the
    /// order of the library.
    pub(crate) fn dragged_with(&self, lib: &Library, file: &Path) -> Vec<std::path::PathBuf> {
        let mut all = if self.picks.files.contains(file) { self.picked_tiles(lib) } else { Vec::new() };
        all.retain(|p| p != file);
        all.insert(0, file.to_path_buf());
        all
    }

    /// Handles a click on the tile of `file` with `m` held. Ctrl adds or removes the tile, and
    /// Shift picks all from the last one to it. Returns false for a plain click, which opens the
    /// tile.
    pub(crate) fn pick_tile(&mut self, lib: &Library, file: &Path, m: gpui::Modifiers) -> bool {
        let at = |p: &Path| self.shown.iter().position(|&i| lib.path(i) == Some(p));
        if m.shift {
            let selected = self.selected.and_then(|i| lib.path(i)).map(Path::to_path_buf);
            let from = self.picks.from.clone().or(selected);
            if let (Some(a), Some(b)) = (from.as_deref().and_then(at), at(file)) {
                let range = self.shown[a.min(b)..=a.max(b)].iter();
                let new: Vec<_> = range.filter_map(|&i| lib.path(i)).map(Path::to_path_buf).collect();
                self.picks.files.extend(new);
            }
        } else if crate::keys::shortcut(&m) {
            if !self.picks.files.remove(file) {
                // The one with the frame before looks chosen, and is. Only the first tile of
                // a list has it of itself.
                let framed = self.selected.filter(|_| self.picks.files.is_empty() && !self.selected_first);
                let framed = framed.filter(|i| self.shown.contains(i)).and_then(|i| lib.path(i));
                self.picks.files.extend(framed.map(Path::to_path_buf));
                self.picks.files.insert(file.to_path_buf());
            }
            self.picks.begin_range(file);
        } else {
            self.pick_no_tiles();
            return false;
        }
        // The last one taken out again keeps the frame, and is not chosen by it.
        self.put_frame(lib.find(file), !self.picks.files.is_empty());
        true
    }

    /// Lets go of the tiles picked, which the list may not have any more. The one that
    /// keeps the frame is not chosen by it either.
    pub(crate) fn pick_no_tiles(&mut self) {
        self.selected_first |= !self.picks.files.is_empty();
        self.picks.files.clear();
        self.picks.from = None;
    }

    /// Puts the frame of the selection on tile `i`. It is `chosen` by the user, or else only
    /// where Enter or an arrow begins from.
    pub(crate) fn put_frame(&mut self, i: Option<EntryIx>, chosen: bool) {
        (self.selected, self.selected_first) = (i, !chosen);
    }

    /// Selects tile `i`, as the user chose it.
    pub(crate) fn choose(&mut self, i: EntryIx) {
        self.put_frame(Some(i), true);
    }

    /// Puts the frame on a tile nobody chose.
    pub(crate) fn start_on(&mut self, i: Option<EntryIx>) {
        self.put_frame(i, false);
    }

    /// Keeps the frame on the first tile, which was `was` before others came.
    pub(crate) fn stay_on_first(&mut self, was: Option<EntryIx>) {
        self.selected = self.shown.first().copied();
        self.selected_first |= self.selected != was;
    }

    pub(crate) fn deselect(&mut self) {
        self.selected = None;
    }

    /// The tiles, in their order.
    pub(crate) fn shown(&self) -> &[EntryIx] {
        &self.shown
    }

    /// Whether `i` is a tile.
    pub(crate) fn shows(&self, i: EntryIx) -> bool {
        self.shown.contains(&i)
    }

    /// The tile that stands for file `i`.
    pub(crate) fn tile_of(&self, i: EntryIx) -> EntryIx {
        self.stacks.tile_of(i)
    }

    /// That tile, if it is listed.
    pub(crate) fn listed_tile_of(&self, i: EntryIx) -> Option<EntryIx> {
        Some(self.tile_of(i)).filter(|i| self.shows(*i))
    }

    /// The files that all the tiles stand for, in their order.
    pub(crate) fn files_listed(&self) -> Vec<EntryIx> {
        self.stacks.opened(&self.shown)
    }

    /// The files that `tiles` stand for.
    pub(crate) fn files_of(&self, tiles: &[EntryIx]) -> Vec<EntryIx> {
        self.stacks.opened(tiles)
    }

    /// The pictures of the burst that tile `i` stands for, or it alone.
    pub(crate) fn burst(&self, i: EntryIx) -> Vec<EntryIx> {
        self.stacks.burst(i).map_or_else(|| vec![i], <[EntryIx]>::to_vec)
    }

    /// Whether tile `i` stands for a RAW file too.
    pub(crate) fn has_raw(&self, i: EntryIx) -> bool {
        self.stacks.has_raw(i)
    }

    /// Whether pane `p` goes through what the library lists now.
    pub(crate) fn goes_through_shown(&self, p: &Pane) -> bool {
        p.goes_through(&self.files_listed())
    }

    pub(crate) fn selected(&self) -> Option<EntryIx> {
        self.selected
    }

    /// Whether the frame is on the first tile, or on none with no tile there.
    pub(crate) fn is_on_first(&self) -> bool {
        self.selected == self.shown.first().copied()
    }

    /// Whether tiles were picked with Ctrl or Shift.
    pub(crate) fn picked_any(&self) -> bool {
        !self.picks.files.is_empty()
    }

    pub(crate) fn unpick(&mut self) {
        self.picks = super::picks::Picks::default();
    }

    /// None is picked that is not seen. One that went under another's tile is that one.
    pub(super) fn picks_follow(&mut self, lib: &Library) {
        if self.picks.files.is_empty() && self.picks.from.is_none() {
            return;
        }
        let shown: std::collections::HashSet<EntryIx> = self.shown.iter().copied().collect();
        let tile = |p: &Path| {
            let i = lib.find(p).map(|i| self.stacks.tile_of(i)).filter(|i| shown.contains(i))?;
            lib.path(i).map(Path::to_path_buf)
        };
        let files = self.picks.files.iter().filter_map(|p| tile(p)).collect();
        let from = self.picks.from.as_deref().and_then(tile);
        self.picks = super::picks::Picks { files, from };
    }

    /// Lets go of a selected tile that the filters have left out. Enter opened it all the same.
    pub(super) fn select_only_shown(&mut self) {
        self.selected.take_if(|i| !self.shown.contains(i));
    }
}

impl Picks {
    /// Has a range picked with Shift begin at `file`.
    pub(crate) fn begin_range(&mut self, file: &Path) {
        self.from = Some(file.to_path_buf());
    }
}

impl Rosier {
    /// Makes the tiles picked favorites, or takes them out once all are.
    pub(crate) fn toggle_favorites_picked(&mut self, cx: &mut Context<Self>) {
        let tiles = self.browser.tiles.tiles_to_mark(&self.base.lib);
        let on = !tiles.iter().all(|&i| self.base.lib.is_favorite(i));
        self.set_favorites(&tiles, on, cx);
    }
}
