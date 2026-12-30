//! What the tests look at behind the methods of `Browser`, and what they set up.

use super::*;

impl Browser {
    pub(crate) fn sidebar(&self) -> &sidebar::Sidebar {
        &self.sidebar
    }

    pub(crate) fn pointed(&self) -> &tile_play::PointedTile {
        &self.pointed
    }

    pub(crate) fn moving_tiles(&self) -> &tile_play::MovingTiles {
        &self.moving_tiles
    }

    pub(crate) fn tagging(&self) -> &tags::Tagging {
        &self.tagging
    }

    pub(crate) fn rows(&self) -> &grid::Layout {
        &self.rows
    }

    pub(crate) fn picks(&self) -> &picks::Picks {
        &self.picks
    }

    pub(crate) fn grid(&self) -> &ListState {
        &self.list
    }

    pub(crate) fn cell_w(&self) -> f32 {
        self.cell_w
    }

    pub(crate) fn packing(&self) -> &tiles::Packing {
        &self.packing
    }

    pub(crate) fn narrowed(&self) -> Option<&crate::library::Narrowed> {
        self.narrowed.as_ref()
    }

    pub(crate) fn subfolders(&self) -> Subfolders {
        self.listing.subfolders
    }

    pub(crate) fn justified(&self) -> bool {
        self.justified
    }

    pub(crate) fn grid_h(&self) -> f32 {
        self.grid_h
    }

    pub(crate) fn selected_first(&self) -> bool {
        self.selected_first
    }

    pub(crate) fn stacks(&self) -> &crate::stacks::Stacks {
        &self.stacks
    }

    pub(crate) fn narrowed_stale(&self) -> bool {
        self.narrowed_stale
    }

    pub(crate) fn keeping(&self) -> &saved::Keeping {
        &self.keeping
    }

    pub(crate) fn cols(&self) -> usize {
        self.cols
    }

    pub(crate) fn pointed_mut(&mut self) -> &mut tile_play::PointedTile {
        &mut self.pointed
    }

    pub(crate) fn moving_tiles_mut(&mut self) -> &mut tile_play::MovingTiles {
        &mut self.moving_tiles
    }

    pub(crate) fn picks_mut(&mut self) -> &mut picks::Picks {
        &mut self.picks
    }

    pub(crate) fn tagging_mut(&mut self) -> &mut tags::Tagging {
        &mut self.tagging
    }

    pub(crate) fn packing_mut(&mut self) -> &mut tiles::Packing {
        &mut self.packing
    }

    pub(crate) fn set_tile_size(&mut self, tile_size: f32) {
        self.tile_size = tile_size;
    }

    pub(crate) fn set_justified(&mut self, justified: bool) {
        self.justified = justified;
    }

    pub(crate) fn set_sort(&mut self, sort: SortBy) {
        self.listing.sort = sort;
    }

    pub(crate) fn set_sort_dir(&mut self, sort_dir: Option<crate::library::Dir>) {
        self.listing.dir = sort_dir;
    }

    pub(crate) fn set_shown(&mut self, shown: Vec<EntryIx>) {
        self.shown = shown;
    }

    pub(crate) fn set_selected_first(&mut self, selected_first: bool) {
        self.selected_first = selected_first;
    }

    pub(crate) fn sidebar_mut(&mut self) -> &mut sidebar::Sidebar {
        &mut self.sidebar
    }
}
