//! Opening files in the panes.

use std::path::PathBuf;

use gpui::Context;

use super::{Rosier, Screen};
use crate::entries::EntryIx;
use crate::library::{KindFilter, Orientation, Scope, SortBy, Subfolders};
use crate::pane::{Pane, PaneSource};

/// See `Rosier::list_shown`.
pub(super) type ListShown =
    (Scope, Subfolders, KindFilter, Orientation, SortBy, Option<crate::library::Dir>, crate::query::Query);

impl Rosier {
    pub(super) fn current_path(&self, p: &Pane) -> Option<PathBuf> {
        p.current().and_then(|i| self.lib.path(i)).map(PathBuf::from)
    }

    /// Whether pane `ix` shows its current item, so stars and favorites given
    /// there go to what is seen.
    ///
    /// A column in vertical scroll draws its pages as they come. Otherwise the
    /// item's own picture must have arrived.
    pub(crate) fn mark_ready(&self, ix: usize) -> bool {
        let Some(p) = self.viewer.panes.get(ix) else { return false };
        if self.strip_at(ix).is_none() {
            return p.on_screen();
        }
        if p.book.is_some() {
            return true;
        }
        // In a column of pictures it is the topmost, which may still be read.
        let path = p.current().and_then(|i| self.lib.path(i));
        path.is_some_and(|path| {
            p.column.pages.iter().any(|s| s.path == path) || p.column.failed.iter().any(|f| f == path)
        })
    }

    /// The pane loading or showing `generation`'s item, wherever it is now.
    pub(crate) fn pane_of(&self, generation: u64) -> Option<usize> {
        self.viewer.panes.iter().position(|p| p.generation == generation)
    }

    /// Rebuilds pane `ix`'s list after the library changed. Returns whether the
    /// pane now shows another file.
    ///
    /// The list comes from its source, or for a list opened from the library
    /// from the files of `kept` still there. The pane stays on `current`. When
    /// that is gone it goes to `next`, the first file after it that is still
    /// there, or to what took its place.
    pub(super) fn refresh_pane_items(
        &mut self,
        ix: usize,
        current: Option<PathBuf>,
        next: Option<EntryIx>,
        kept: Option<Vec<EntryIx>>,
        moved: &std::collections::HashMap<EntryIx, EntryIx>,
    ) -> bool {
        let Some(source) = self.viewer.panes[ix].source.clone() else { return false };
        let items = match kept {
            Some(items) if self.viewer.panes[ix].listed => items,
            _ => {
                let mut items = self.lib.items_for(&source);
                // A hidden file opened from outside, which the folder leaves out.
                if let Some(i) = self.viewer.panes[ix].asked.as_ref().and_then(|f| self.lib.find(f))
                    && let Err(at) = items.binary_search(&i)
                {
                    items.insert(at, i);
                }
                items
            }
        };
        let found = current.as_ref().and_then(|p| items.iter().position(|&k| self.lib.entries[k].path == *p));
        if let Some(at) = next.filter(|_| found.is_none()).and_then(|n| items.iter().position(|&k| k == n)) {
            self.viewer.panes[ix].go_to(at);
        }
        self.viewer.panes[ix].replace_items(items, None, found, current.is_some(), |i| moved.get(&i).copied())
    }

    /// Plays entry `i` in pane `ix`, with the rest of its folder (or of the
    /// favorites, when picked from there) queued around it.
    pub(crate) fn play_in_pane(&mut self, ix: usize, i: EntryIx, cx: &mut Context<Self>) {
        self.play(ix, i, None, cx);
    }

    /// Plays the entries `given` from outside (the command line, or dropped on the
    /// window) in pane `ix`. One plays with the rest of its folder. Where `several`
    /// were given they are a list of their own, also when one is left of them.
    ///
    /// What the library happens to list has nothing to do with it, and right
    /// after start the library lists the file alone.
    pub(super) fn play_files(&mut self, ix: usize, given: Vec<EntryIx>, several: bool, cx: &mut Context<Self>) {
        if let Some(&first) = given.first() {
            self.play(ix, first, Some((given, several)), cx);
        }
    }

    /// Plays `videos` in pane `ix`, a list of their own.
    pub(super) fn play_several(&mut self, ix: usize, videos: Vec<EntryIx>, cx: &mut Context<Self>) {
        self.play_files(ix, videos, true, cx);
    }

    /// Plays entry `i` in pane `ix` with the rest of its folder.
    pub(crate) fn play_with_folder(&mut self, ix: usize, i: EntryIx, cx: &mut Context<Self>) {
        self.play_files(ix, vec![i], false, cx);
    }

    /// Plays entry `i` in the first pane as a file opened from a file manager.
    #[cfg(test)]
    pub(crate) fn open_from_outside_for_test(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        self.play_files(0, vec![i], false, cx);
    }

    fn play(&mut self, ix: usize, i: EntryIx, given: Option<(Vec<EntryIx>, bool)>, cx: &mut Context<Self>) {
        let from_outside = given.is_some();
        let several = given.filter(|(_, several)| *several).map(|(given, _)| given);
        let is_given = several.is_some();
        // Chosen after a file dropped from outside, so that one, still
        // being read, does not take the pane when it is.
        self.ingest.opening.retain(|o| o.pane != ix || from_outside && o.looking.is_some());
        // The favorites leave out one that is hidden or only looked at.
        let picked = !from_outside && self.browser.scope == Scope::Favorites && self.lib.is_favorite(i);
        let source = if picked && self.lib.favorite_entries().contains(&i) {
            PaneSource::Favorites
        } else {
            match self.lib.path(i).and_then(|p| p.parent()) {
                Some(p) => PaneSource::Folder(p.to_path_buf()),
                None => return,
            }
        };
        // Opened from the library: the pane goes through what the library
        // lists, in its order (across folders when it shows several), so the
        // next picture is the next tile. The favorites too: with only photos
        // shown, a favorite video does not come next. Otherwise the
        // picture's folder.
        let from_grid = !from_outside && self.screen == Screen::Browse && self.browser.shown.contains(&i);
        let own_list = from_grid || several.is_some();
        let mut items = match several {
            Some(given) => given,
            None if from_grid => self.browser.stacks.opened(&self.browser.shown),
            None => self.lib.items_for(&source),
        };
        let mut asked = None;
        // A hidden file opened from outside: its folder's list leaves it
        // out, but it is the one asked for (folder lists are in path order,
        // as entry indices are).
        if !own_list
            && let Err(at) = items.binary_search(&i)
            && matches!(source, PaneSource::Folder(_))
        {
            asked = self.lib.path(i).map(PathBuf::from);
            items.insert(at, i);
        }
        let pos = items.iter().position(|&k| k == i).unwrap_or(0);
        // What was hidden from the list before does not come back into this one.
        if let Some(hidden) = &mut self.browser.just_hidden {
            hidden.leave(self.viewer.panes[ix].place);
        }
        // The folder's remembered book view, if it has one; else the pane
        // keeps the one it reads in.
        let remembered = self.lib.path(i).and_then(|p| p.parent()).and_then(|d| self.lib.layouts.get(d)).copied();
        let pane = &mut self.viewer.panes[ix];
        if remembered.is_some() {
            pane.folder_layout = remembered;
        }
        pane.source = Some(source);
        pane.queue.open(items, pos);
        pane.listed = own_list;
        pane.given = is_given;
        pane.asked = asked;
        pane.compared = self.viewer.comparing.take();
        pane.reel = self.scenes.opening.take();
        let compared_or_scenes = pane.compared.is_some() || pane.reel.is_some();
        pane.only = if from_grid {
            crate::library::Only {
                kind: self.browser.kind,
                orientation: self.browser.orientation,
                query: self.browser.query.clone(),
            }
        } else {
            crate::library::Only::default()
        };
        pane.forget_begun();
        pane.jump(pos);
        // One opened from outside at a start that is locked waits.
        pane.paused = self.shell.locked.is_some();
        self.viewer.picking_for = None;
        // With picture in picture open, the main window stays on the library
        // so the user can keep sending files to the PiP panes.
        if self.viewer.pip.is_none() {
            self.count_slides_anew();
            self.screen = Screen::Split;
        }
        self.set_focus(ix);
        self.resume_videos();
        self.load_current(ix, cx);
        // The others too, not shown since rosier started in the library.
        if self.screen == Screen::Split {
            self.load_waiting_beside(Some(ix), cx);
        }
        if !compared_or_scenes {
            self.note_opened(ix);
            self.keep_what_opened();
        }
        cx.notify();
    }

    /// Opens entry `i` from the grid: into the pane being picked for, or the
    /// focused pane.
    pub(crate) fn open(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        let as_left = |(id, list): &(i64, ListShown)| self.lib.entries[i].id == *id && self.list_shown() == *list;
        // Picture in picture may have gone on to another file since.
        let there = self
            .viewer
            .panes
            .get(self.viewer.focused)
            .and_then(|p| p.current())
            .map(|k| self.browser.stacks.tile_of(k))
            == Some(i);
        // Nor is a file in it that was hidden since and is gone from the library.
        let hidden = |p: &crate::pane::Pane| {
            p.items
                .iter()
                .any(|&k| self.lib.is_hidden(k) && !self.browser.shown.contains(&self.browser.stacks.tile_of(k)))
        };
        let there = there && !self.viewer.panes.iter().any(|p| p.listed && hidden(p));
        // Nor one that left the list since (its stars, say), which the pane still goes through.
        let there = there
            && self
                .viewer
                .panes
                .get(self.viewer.focused)
                .is_none_or(|p| !p.listed || p.given || self.goes_through_shown(p));
        if there
            && self.viewer.pip.is_none()
            && !self.viewer.pick_asked
            && self.browser.left_at.as_ref().is_some_and(as_left)
        {
            // Chosen after what was dropped and is still looked at, as in `play`.
            self.ingest.opening.retain(|o| o.pane != self.viewer.focused);
            self.go_split(cx);
            return;
        }
        let ix = self.viewer.picking_for.unwrap_or(self.viewer.focused).min(self.viewer.panes.len() - 1);
        self.play_in_pane(ix, i, cx);
    }

    /// Whether pane `p` goes through what the library lists now.
    fn goes_through_shown(&self, p: &Pane) -> bool {
        p.goes_through(&self.browser.stacks.opened(&self.browser.shown))
    }

    /// What picks and orders the tiles of the library now.
    pub(super) fn list_shown(&self) -> ListShown {
        (
            self.browser.scope.clone(),
            self.browser.subfolders,
            self.browser.kind,
            self.browser.orientation,
            self.browser.sort,
            self.browser.sort_dir,
            self.browser.query.clone(),
        )
    }
}
