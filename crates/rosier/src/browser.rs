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

pub(crate) use folder_colors::Colors;
pub(crate) use tags::TagsOf;
#[cfg(test)]
pub(crate) use tiles::Packing;
pub(crate) use ui::tile_badge;

use std::sync::Arc;
use std::time::Instant;

use gpui::{Entity, ListAlignment, ListState, RenderImage, px};

use crate::entries::EntryIx;
use crate::library::{KindFilter, ListOf, Mark, Marked, Orientation, Replaced, Scope, SortBy, Subfolders};
use crate::query::Query;
use crate::session::Session;
use crate::{grid, theme};

pub(crate) struct Browser {
    scope: Scope,
    kind: KindFilter,
    orientation: Orientation,
    /// The counts of the sidebar while an orientation is chosen.
    narrowed: Option<crate::library::Narrowed>,
    /// The counts in `narrowed` are from before a file was marked.
    narrowed_stale: bool,
    /// The pointer is on the filter buttons.
    over_filters: bool,
    sort: SortBy,
    /// Which way `sort` runs; None for the list's own order.
    sort_dir: Option<crate::library::Dir>,
    /// Target tile width in logical pixels (status bar slider).
    tile_size: f32,
    /// Entry indices the grid shows, in display order.
    shown: Vec<EntryIx>,
    /// The tiles that stand for several files.
    stacks: crate::stacks::Stacks,
    rows: grid::Layout,
    /// Pictures kept in shape and packed into rows (the status bar's
    /// layout button) instead of square tiles.
    justified: bool,
    /// Whether the folder shown includes its subfolders' files (the status
    /// bar's subfolder button). Each folder opens with them included.
    subfolders: Subfolders,
    /// Width the grid's rows fill, tiles and the gap after each, in px.
    grid_w: f32,
    list: ListState,
    selected: Option<EntryIx>,
    /// Nobody chose the tile selected. It is the first of the list, or took the place of one
    /// that left it.
    selected_first: bool,
    cols: usize,
    cell_w: f32,
    grid_h: f32,
    /// Which way the grid moves, for the thumbnails made ahead.
    grid_motion: grid::Motion,
    /// Where the grid was when it was last drawn, and when it came there by
    /// scrolling, for the month beside the scrollbar.
    month_shown: (Option<f32>, Option<Instant>),
    /// The selected tile is to be in view once the grid is drawn.
    reveal_again: bool,
    packing: tiles::Packing,
    picks: picks::Picks,
    query: crate::query::Query,
    /// The search box over the sidebar, and what it narrows the grid to.
    search: Entity<crate::search::SearchInput>,
    sidebar: sidebar::Sidebar,
    colors: folder_colors::Colors,
    tagging: tags::Tagging,
    keeping: saved::Keeping,
    /// The tile the player was left at, and the list it is in. Opened again from
    /// there, the panes go on as they were.
    left_at: Option<(i64, ListOf)>,
    pointed: tile_play::PointedTile,
    /// The tiles that play or flip without the pointer.
    moving_tiles: tile_play::MovingTiles,
}

impl Browser {
    /// Lists what the last session did, in the same order and size.
    pub(crate) fn restore(&mut self, s: &Session) {
        self.scope = s.scope.clone();
        (self.kind, self.orientation) = (s.kind, s.orientation);
        (self.sort, self.sort_dir) = (s.sort, s.sort_dir);
        self.tile_size = s.tile_size.clamp(theme::TILE_MIN, theme::TILE_MAX);
        self.justified = s.justified;
        self.sidebar.visible = s.sidebar;
        self.sidebar.width = s.sidebar_w.clamp(theme::SIDEBAR_MIN, theme::SIDEBAR_MAX);
    }

    /// What picks and orders the tiles of the library now.
    pub(crate) fn list_shown(&self) -> ListOf {
        ListOf {
            scope: self.scope.clone(),
            subfolders: self.subfolders,
            kind: self.kind,
            orientation: self.orientation,
            sort: self.sort,
            dir: self.sort_dir,
            query: self.query.clone(),
        }
    }

    /// Changes what is listed, before the list is made again.
    pub(crate) fn list(&mut self, scope: Scope) {
        self.scope = scope;
    }

    pub(crate) fn filter_kind(&mut self, kind: KindFilter) {
        self.kind = kind;
    }

    pub(crate) fn filter_orientation(&mut self, orientation: Orientation) {
        self.orientation = orientation;
    }

    pub(crate) fn look_for(&mut self, query: Query) {
        self.query = query;
    }

    /// Has the rows built again at the next frame.
    pub(crate) fn pack_again(&mut self) {
        self.packing.dirty = true;
    }

    /// Makes the tiles larger or smaller. The one at the top left stays.
    pub(crate) fn size_tiles(&mut self, size: f32) {
        self.anchor_top_left();
        self.tile_size = size;
        self.pack_again();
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

    /// Goes on from the tiles that the files are under now, as those of a burst share one.
    pub(crate) fn follow_stacks(&mut self) {
        self.selected = self.selected.map(|i| self.stacks.tile_of(i));
        self.packing.follow(|i| Some(self.stacks.tile_of(i)));
        self.pack_again();
        // The list going to its place is no scrolling.
        self.month_shown.0 = None;
    }

    pub(crate) fn list_subfolders(&mut self, choice: Subfolders) {
        self.subfolders = choice;
    }

    pub(crate) fn deselect(&mut self) {
        self.selected = None;
    }

    /// Has the narrowed lists counted again if `marked` moves a file from one to another.
    pub(crate) fn marked(&mut self, marked: &Marked) {
        self.narrowed_stale |= match marked.mark() {
            Mark::Rating(..) | Mark::Favorite(..) | Mark::Hidden(..) | Mark::Tag(_) => true,
            // Files begun or finished do, and a loop is a scene.
            Mark::Watch(..) | Mark::Unfinished(_) | Mark::Loop(..) => true,
            Mark::Search(_)
            | Mark::Heat(..)
            | Mark::Turn(..)
            | Mark::Bookmarks(..)
            | Mark::Shift(..)
            | Mark::Layout(..)
            | Mark::Crop(..)
            | Mark::Recent(..) => false,
        };
    }

    pub(crate) fn new(search: Entity<crate::search::SearchInput>, colors: folder_colors::Colors) -> Self {
        Self {
            scope: Scope::All,
            kind: KindFilter::All,
            orientation: Orientation::All,
            narrowed: None,
            narrowed_stale: false,
            over_filters: false,
            sort: SortBy::Name,
            sort_dir: None,
            tile_size: theme::TILE_DEFAULT,
            shown: Vec::new(),
            stacks: Default::default(),
            rows: grid::Layout::default(),
            justified: false,
            subfolders: Subfolders::Included,
            grid_w: 0.0,
            // Overdraw doubles as prefetch: rows this far past the screen are
            // laid out, so their thumbnails are requested early.
            list: ListState::new(0, ListAlignment::Top, px(1600.0)),
            selected: None,
            selected_first: true,
            cols: 1,
            cell_w: theme::TILE_DEFAULT,
            grid_h: 600.0,
            grid_motion: grid::Motion::default(),
            month_shown: (None, None),
            reveal_again: false,
            packing: Default::default(),
            picks: Default::default(),
            query: crate::query::Query::default(),
            search,
            sidebar: Default::default(),
            colors,
            tagging: Default::default(),
            keeping: Default::default(),
            left_at: None,
            pointed: tile_play::PointedTile::new(),
            moving_tiles: tile_play::MovingTiles::default(),
        }
    }

    /// Points everything at the same files after the library was replaced. `top` is the tile at the
    /// top of the grid, scrolled down `scrolled` px. Returns the pictures let go.
    pub(crate) fn follow(
        &mut self,
        to: &Replaced,
        top: Option<(EntryIx, f32)>,
        scrolled: f32,
    ) -> Vec<Arc<RenderImage>> {
        let Self {
            shown,
            stacks,
            rows,
            selected,
            packing,
            picks,
            pointed,
            moving_tiles,
            // These hold no number of a file.
            scope: _,
            kind: _,
            orientation: _,
            narrowed: _,
            narrowed_stale: _,
            over_filters: _,
            sort: _,
            sort_dir: _,
            tile_size: _,
            justified: _,
            subfolders: _,
            grid_w: _,
            list: _,
            selected_first: _,
            cols: _,
            cell_w: _,
            grid_h: _,
            grid_motion: _,
            month_shown: _,
            reveal_again: _,
            query: _,
            search: _,
            sidebar: _,
            colors: _,
            tagging: _,
            keeping: _,
            left_at: _,
        } = self;
        // The caller lists the files anew, and drawing them builds the rows. The tile pointed at
        // was let go of.
        let _ = (shown, stacks, rows, pointed);
        // The tile to keep in place is the one the tiles were just resized around, if the
        // rows are still to be built for that, or else the topmost.
        packing.anchor = packing.anchor.or(top.map(|(i, frac)| (i, frac, 0.0)));
        packing.follow(|i| to.now(i));
        if packing.anchor.is_none() {
            packing.scroll_keep = Some(scrolled);
        }
        packing.of_old_list = true;
        *selected = selected.and_then(|i| to.now(i));
        // The tiles picked are known by their paths.
        picks.files = picks.files.iter().filter_map(|p| to.path(p)).collect();
        picks.from = picks.from.as_deref().and_then(|p| to.path(p));
        moving_tiles.remap(|i| to.unchanged(i))
    }
}
