//! What the library screen lists, and what is chosen in it.

mod asked;
mod folder_colors;
mod picks;
#[cfg(test)]
mod probe;
pub(crate) mod saved;
mod sidebar;
pub(crate) mod tags;
pub(crate) mod tile_play;
mod tiles;
mod ui;

pub(crate) use folder_colors::{Colors, start_color_writer};
pub(crate) use picks::{Tiles, toggle_favorites_picked};
#[cfg(test)]
pub(crate) use sidebar::SideRow;
pub(crate) use sidebar::{SideOf, Sidebar};
pub(crate) use tile_play::follow_window;
pub(crate) use tiles::Grid;
#[cfg(test)]
pub(crate) use tiles::Packing;
pub(crate) use ui::{tag_list, tile_badge};

use gpui::Entity;

use crate::entries::EntryIx;
use crate::features::Features;
use crate::library::{KindFilter, ListOf, Orientation, Replaced, Scope, SortBy, Subfolders};
use crate::query::Query;
use crate::session::Session;
use crate::theme;

pub(crate) struct Browser {
    /// What is listed, and how.
    listing: ListOf,
    /// The counts of the sidebar while an orientation is chosen.
    narrowed: Option<crate::library::Narrowed>,
    /// The counts in `narrowed` are from before a file was marked.
    counted_at: Option<u64>,
    /// The pointer is on the filter buttons.
    over_filters: bool,
    pub(crate) tiles: Tiles,
    pub(crate) grid: Grid,
    pub(crate) search: saved::SearchBox,
    pub(crate) sidebar: Sidebar,
    pub(crate) colors: Colors,
    /// The lists of scenes the sidebar has, to play one after another.
    pub(crate) scenes: crate::scene_lists::Scenes,
    /// The tile the player was left at, and the list it is in. Opened again from
    /// there, the panes go on as they were.
    left_at: Option<(i64, ListOf)>,
    pub(crate) plays: tile_play::Plays,
}

impl Browser {
    /// Lists what the last session did, in the same order and size.
    pub(crate) fn restore(&mut self, s: &Session, features: Features) {
        self.list(s.scope.clone(), features);
        (self.listing.kind, self.listing.orientation) = (s.kind, s.orientation);
        (self.listing.sort, self.listing.dir) = (s.sort, s.sort_dir);
        self.grid.tile_size = s.tile_size.clamp(theme::TILE_MIN, theme::TILE_MAX);
        self.grid.justified = s.justified;
        self.sidebar.visible = s.sidebar;
        self.sidebar.width = s.sidebar_w.clamp(theme::SIDEBAR_MIN, theme::SIDEBAR_MAX);
    }

    /// What picks and orders the tiles of the library now.
    pub(crate) fn listing(&self) -> &ListOf {
        &self.listing
    }

    /// Changes what is listed, before the list is made again. The list of a feature turned off
    /// is all files.
    pub(crate) fn list(&mut self, scope: Scope, features: Features) {
        self.listing.scope = features.list(scope);
    }

    pub(crate) fn filter_kind(&mut self, kind: KindFilter) {
        self.listing.kind = kind;
    }

    pub(crate) fn filter_orientation(&mut self, orientation: Orientation) {
        self.listing.orientation = orientation;
    }

    pub(crate) fn look_for(&mut self, query: Query) {
        self.listing.query = query;
    }

    /// Goes on from the tiles that the files are under now, as those of a burst share one.
    pub(crate) fn follow_stacks(&mut self) {
        self.tiles.selected = self.tiles.selected.map(|i| self.tiles.stacks.tile_of(i));
        self.grid.packing.follow(|i| Some(self.tiles.stacks.tile_of(i)));
        self.grid.pack_again();
        // The list going to its place is no scrolling.
        self.grid.month_shown.0 = None;
    }

    pub(crate) fn list_subfolders(&mut self, choice: Subfolders) {
        self.listing.subfolders = choice;
    }

    pub(crate) fn new(search: Entity<crate::search::SearchInput>, colors: folder_colors::Colors) -> Self {
        Self {
            listing: ListOf {
                scope: Scope::All,
                subfolders: Subfolders::Included,
                kind: KindFilter::All,
                orientation: Orientation::All,
                sort: SortBy::Name,
                dir: None,
                query: Query::default(),
            },
            narrowed: None,
            counted_at: Some(0),
            over_filters: false,
            tiles: Tiles::default(),
            grid: Grid::new(),
            search: saved::SearchBox::new(search),
            sidebar: Default::default(),
            colors,
            scenes: Default::default(),
            left_at: None,
            plays: tile_play::Plays::new(),
        }
    }

    /// Points everything at the same files after the library was replaced. `top` is the tile at the
    /// top of the grid, scrolled down `scrolled` px.
    pub(crate) fn follow(&mut self, to: &Replaced, top: Option<(EntryIx, f32)>, scrolled: f32) {
        let Self {
            tiles,
            grid,
            plays,
            // These hold no number of a file.
            listing: _,
            narrowed: _,
            counted_at: _,
            over_filters: _,
            search: _,
            sidebar: _,
            colors: _,
            scenes: _,
            left_at: _,
        } = self;
        tiles.follow(to);
        grid.follow(to, top, scrolled);
        plays.follow(to);
    }
}
