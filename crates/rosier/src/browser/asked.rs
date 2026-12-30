//! What the rest of rosier asks of the library screen, and has it do.

use std::time::{Duration, Instant};

use super::{Browser, TagsOf};
use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::jobs;
use crate::library::{Dir, KindFilter, Orientation, Scope, SortBy};
use crate::pane::Pane;
use crate::query::Query;
use crate::search::SearchInput;
use crate::theme;
use gpui::{App, Context, Entity, Window};

/// What is listed.
impl Browser {
    pub(crate) fn scope(&self) -> &Scope {
        &self.listing.scope
    }

    pub(crate) fn kind(&self) -> KindFilter {
        self.listing.kind
    }

    pub(crate) fn orientation(&self) -> Orientation {
        self.listing.orientation
    }

    /// Whether files are left out for their shape.
    pub(crate) fn sifts_shapes(&self) -> bool {
        self.listing.orientation != Orientation::All
    }

    /// Whether the shapes of files say what is listed or how it lies.
    pub(crate) fn goes_by_shapes(&self) -> bool {
        self.justified || self.sifts_shapes()
    }

    pub(crate) fn sort(&self) -> SortBy {
        self.listing.sort
    }

    pub(crate) fn sort_dir(&self) -> Option<Dir> {
        self.listing.dir
    }

    pub(crate) fn query(&self) -> &Query {
        &self.listing.query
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

    /// The files of `list`, which the library may show now or not.
    pub(crate) fn files_of_list(
        &self,
        lib: &crate::library::Library,
        settings: &crate::prefs::Settings,
        list: &crate::library::ListOf,
    ) -> Vec<EntryIx> {
        if self.listing == *list {
            return self.files_listed();
        }
        let mut shown = lib.list(list);
        crate::stacks::fold(lib, &mut shown, settings).opened(&shown)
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

    /// Changes the folder listed with `change`, as it was renamed.
    pub(crate) fn rename_scope(&mut self, change: impl FnOnce(&mut Scope)) {
        change(&mut self.listing.scope);
    }

    /// Whether the counts of the sidebar are from before a file was marked.
    pub(crate) fn counts_are_old(&self) -> bool {
        self.narrowed_stale
    }

    /// Has the sidebar count its lists again as it is drawn.
    pub(crate) fn count_again(&mut self) {
        self.narrowed_stale = true;
    }

    /// Notes that the player was left at the file `id` of the database, whose tile is in view once
    /// the grid is drawn.
    pub(crate) fn come_back_to(&mut self, id: i64) {
        // The window may have another height now, which is known once it is drawn.
        self.reveal_again = true;
        self.left_at = Some((id, self.listing.clone()));
        // Where the grid was when a rescan came is not where to go back to.
        self.packing.let_go();
    }

    pub(crate) fn forget_left(&mut self) {
        self.left_at = None;
    }

    /// Whether the player was left at the file `id`, and the list is still the same.
    pub(crate) fn was_left_at(&self, id: i64) -> bool {
        self.left_at.as_ref().is_some_and(|(at, list)| *at == id && self.listing == *list)
    }
}

/// What is chosen, and how it is laid out.
impl Browser {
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

    pub(crate) fn is_justified(&self) -> bool {
        self.justified
    }

    pub(crate) fn tile_size(&self) -> f32 {
        self.tile_size
    }

    /// How wide the place for the tiles is.
    pub(crate) fn tiles_w(&self) -> f32 {
        self.grid_w - theme::TILE_GAP
    }

    /// Whether the rows are to be built again, which the next frame does.
    #[cfg(feature = "devtools")]
    pub(crate) fn is_to_pack(&self) -> bool {
        self.packing.dirty
    }

    /// Packs the rows again for shapes that came in.
    pub(crate) fn pack_for_shapes(&mut self) {
        self.packing.pack_again();
    }

    /// Whether a tile plays under the pointer.
    pub(crate) fn plays_pointed(&self) -> bool {
        self.pointed.play.is_some()
    }

    /// The tile under the pointer, once that has moved.
    #[cfg(feature = "devtools")]
    pub(crate) fn pointed_tile(&self) -> Option<EntryIx> {
        self.pointed.tile.filter(|_| self.pointed.moved)
    }

    /// Whether the month scrolled to shows.
    #[cfg(feature = "devtools")]
    pub(crate) fn shows_month(&self) -> bool {
        self.month_shown.1.is_some()
    }
}

/// The sidebar, the search box and what opens over the library.
impl Browser {
    /// Whether the sidebar is there if it has room, and how wide.
    pub(crate) fn sidebar_look(&self) -> (bool, f32) {
        (self.sidebar.visible, self.sidebar.width)
    }

    pub(crate) fn toggle_sidebar(&mut self) {
        self.sidebar.toggle();
        self.sidebar.give_keys_back();
    }

    /// Whether the keys go to the sidebar.
    pub(crate) fn sidebar_has_keys(&self) -> bool {
        self.sidebar.cursor.is_some() && self.sidebar_drawn()
    }

    /// Gives the keys of the sidebar back to the tiles.
    pub(crate) fn give_keys_to_tiles(&mut self) {
        self.sidebar.give_keys_back();
    }

    pub(crate) fn search(&self) -> &Entity<SearchInput> {
        &self.search
    }

    /// Whether the search box has the keys.
    pub(crate) fn search_has_keys(&self, window: &Window, cx: &App) -> bool {
        self.search.read(cx).is_focused(window)
    }

    /// Whether the name of a tag or of a kept search is being written.
    pub(crate) fn name_has_keys(&self, window: &Window, cx: &App) -> bool {
        let tag = self.tagging.writing.as_ref().map(|(_, input)| input);
        let search = self.keeping.writing.as_ref().map(|(_, input)| input);
        tag.into_iter().chain(search).any(|input| input.read(cx).is_focused(window))
    }

    /// Whether the list of tags or the menu of one is open.
    pub(crate) fn tags_open(&self) -> bool {
        self.tagging.open.is_some() || self.tagging.menu.is_some()
    }

    /// Whether the kept searches are open under the box.
    pub(crate) fn searches_open(&self) -> bool {
        self.keeping.open || self.keeping.writing.is_some()
    }

    /// Which of the tags and the kept searches are open, to tell whether that changed.
    pub(crate) fn open_now(&self) -> [bool; 3] {
        [self.tagging.open.is_some(), self.tagging.menu.is_some(), self.searches_open()]
    }

    /// Closes the tags and the kept searches.
    pub(crate) fn close_lists(&mut self) {
        self.tagging.close();
        self.keeping.close();
    }

    /// The pane whose tags are open.
    pub(crate) fn pane_with_tags(&self) -> Option<usize> {
        match self.tagging.open {
            Some(TagsOf::Pane(ix, _)) => Some(ix),
            _ => None,
        }
    }

    /// The tags made in private mode since the start.
    pub(crate) fn private_tags(&self) -> &[String] {
        &self.tagging.private
    }

    /// Notes that the video `generation` ended under its open tags. The next one waits for them.
    pub(crate) fn ended_under_tags(&mut self, generation: u64) {
        self.tagging.ended = Some(generation);
    }

    /// Notes that the video `generation` plays on.
    pub(crate) fn plays_on(&mut self, generation: u64) {
        self.tagging.ended.take_if(|ended| *ended == generation);
    }

    /// The video that ended under its tags, once those are closed.
    pub(crate) fn take_ended(&mut self) -> Option<u64> {
        self.tagging.ended.take_if(|_| self.tagging.open.is_none())
    }
}

impl crate::browser::Browser {
    /// Packs the justified rows again for the shapes that came in, at most twice a second. A shape
    /// that comes sooner waits for the next turn.
    ///
    /// Thumbnails arriving one per frame each packed 200,000 tiles on the UI thread.
    pub(crate) fn reflow_soon(&mut self, cx: &mut Context<Rosier>) {
        const EVERY: Duration = Duration::from_millis(500);
        let packing = &mut self.packing;
        let since = packing.last.map_or(EVERY, |t: Instant| t.elapsed());
        if since >= EVERY {
            packing.pack_again();
            return;
        }
        if std::mem::replace(&mut packing.waiting, true) {
            return;
        }
        jobs::later(cx, EVERY - since, move |this, cx| {
            this.browser.packing.waiting = false;
            this.browser.packing.pack_again();
            cx.notify();
        });
    }
}
