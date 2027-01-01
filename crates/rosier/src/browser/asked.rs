//! What the rest of rosier asks of the library screen, and has it do.

use super::Browser;
use crate::library::{Revisions, Scope};
use crate::lists::{JustListed, Tiled};
use crate::tagging::Tagging;
use gpui::{App, Window};

/// What is listed.
impl Browser {
    /// The tiles, with the list they are of. The library may have changed since.
    pub(crate) fn tiled(&self) -> Option<Tiled<'_>> {
        let list = self.tiles.of.as_ref()?;
        Some(Tiled { list, shown: &self.tiles.shown, stacks: &self.tiles.stacks })
    }

    /// The same once they were `just` listed.
    pub(crate) fn just_tiled(&self, just: JustListed) -> Option<(Tiled<'_>, JustListed)> {
        self.tiled().map(|tiled| (tiled, just))
    }

    /// Changes the folder listed with `change`, as it was renamed.
    pub(crate) fn rename_scope(&mut self, change: impl FnOnce(&mut Scope)) {
        change(&mut self.listing.scope);
    }

    /// Whether the counts of the sidebar are from before a file was marked.
    pub(crate) fn counts_are_old(&self, revisions: &Revisions) -> bool {
        self.counted_at != Some(revisions.lists())
    }

    /// Has the sidebar count its lists again as it is drawn.
    pub(crate) fn count_again(&mut self) {
        self.counted_at = None;
    }

    /// Notes that the player was left at the file `id` of the database, whose tile is in view once
    /// the grid is drawn.
    pub(crate) fn come_back_to(&mut self, id: i64) {
        // The window may have another height now, which is known once it is drawn.
        self.grid.reveal_again = true;
        self.left_at = Some((id, self.listing.clone()));
        // Where the grid was when a rescan came is not where to go back to.
        self.grid.packing.let_go();
    }

    pub(crate) fn forget_left(&mut self) {
        self.left_at = None;
    }

    /// Whether the player was left at the file `id`, and the list is still the same.
    pub(crate) fn was_left_at(&self, id: i64) -> bool {
        self.left_at.as_ref().is_some_and(|(at, list)| *at == id && self.listing == *list)
    }
}

/// The sidebar, the search box and what opens over the library.
impl Browser {
    /// Whether the name of a tag or of a kept search is being written.
    pub(crate) fn name_has_keys(&self, tagging: &Tagging, window: &Window, cx: &App) -> bool {
        let tag = tagging.writing.as_ref().map(|(_, input)| input);
        let search = self.search.writing.as_ref().map(|(_, input)| input);
        tag.into_iter().chain(search).any(|input| input.read(cx).is_focused(window))
    }

    /// Which of the tags and the kept searches are open, to tell whether that changed.
    pub(crate) fn open_now(&self, tagging: &Tagging) -> [bool; 3] {
        [tagging.open.is_some(), tagging.menu.is_some(), self.search.is_open()]
    }

    /// Closes the tags and the kept searches.
    pub(crate) fn close_lists(&mut self, tagging: &mut Tagging) {
        tagging.close();
        self.search.close();
    }
}
