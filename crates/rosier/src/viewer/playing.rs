//! Opening files in the panes.

use std::path::PathBuf;

use gpui::Context;

use crate::app::{Rosier, Screen};
use crate::entries::EntryIx;
use crate::library::{Library, Scope};
use crate::pane::{Compared, Pane, PaneSource};
use crate::reel::Playing;

impl crate::viewer::Viewer {
    /// Whether pane `ix` shows its current item, so stars and favorites given
    /// there go to what is seen.
    ///
    /// A column in vertical scroll draws its pages as they come. Otherwise the
    /// item's own picture must have arrived.
    pub(crate) fn mark_ready(&self, lib: &Library, ix: usize) -> bool {
        let Some(p) = self.panes.get(ix) else { return false };
        if self.strip_at(lib, ix).is_none() {
            return p.on_screen();
        }
        if p.book.is_some() {
            return true;
        }
        // In a column of pictures it is the topmost, which may still be read.
        let path = p.current().and_then(|i| lib.path(i));
        path.is_some_and(|path| {
            p.column.pages.iter().any(|s| s.path == path) || p.column.failed.iter().any(|f| f == path)
        })
    }
}

impl crate::viewer::Viewer {
    /// Rebuilds pane `ix`'s list after the library changed. Returns whether the
    /// pane now shows another file.
    ///
    /// The list comes from its source, or for a list opened from the library
    /// from the files of `kept` still there. The pane stays on `current`. When
    /// that is gone it goes to `next`, the first file after it that is still
    /// there, or to what took its place.
    pub(crate) fn refresh_pane_items(
        &mut self,
        lib: &Library,
        ix: usize,
        current: Option<PathBuf>,
        next: Option<EntryIx>,
        kept: Option<Vec<EntryIx>>,
        moved: &std::collections::HashMap<EntryIx, EntryIx>,
    ) -> bool {
        let Some(source) = self.panes[ix].source.clone() else { return false };
        let items = match kept {
            Some(items) if self.panes[ix].listed => items,
            _ => {
                let mut items = lib.items_for(&source);
                // A hidden file opened from outside, which the folder leaves out.
                if let Some(i) = self.panes[ix].asked.as_ref().and_then(|f| lib.find(f))
                    && let Err(at) = items.binary_search(&i)
                {
                    items.insert(at, i);
                }
                items
            }
        };
        let found = current.as_ref().and_then(|p| items.iter().position(|&k| lib.entries()[k].path == *p));
        if let Some(at) = next.filter(|_| found.is_none()).and_then(|n| items.iter().position(|&k| k == n)) {
            self.panes[ix].go_to(at);
        }
        self.panes[ix].replace_items(items, None, found, current.is_some(), |i| moved.get(&i).copied())
    }
}

impl crate::app::Base {
    pub(crate) fn current_path(&self, p: &Pane) -> Option<PathBuf> {
        p.current().and_then(|i| self.lib.path(i)).map(PathBuf::from)
    }
}

/// What a pane is asked to play.
pub(crate) enum Asked {
    /// A file of the library, with those next to it there or the rest of its folder.
    File(EntryIx),
    /// Files from outside (the command line, or dropped on the window). One plays with the rest
    /// of its folder. `several` are a list of their own, also when one is left of them.
    Given { files: Vec<EntryIx>, several: bool, compared: Option<Compared> },
    /// Scenes, and the videos they are in.
    Scenes { videos: Vec<EntryIx>, playing: Box<Playing> },
}

impl Rosier {
    /// Plays entry `i` in pane `ix`, with the rest of its folder (or of the
    /// favorites, when picked from there) queued around it.
    pub(crate) fn play_in_pane(&mut self, ix: usize, i: EntryIx, cx: &mut Context<Self>) {
        self.play(ix, Asked::File(i), cx);
    }

    /// Plays entry `i` in pane `ix` with the rest of its folder.
    ///
    /// What the library happens to list has nothing to do with it.
    pub(crate) fn play_with_folder(&mut self, ix: usize, i: EntryIx, cx: &mut Context<Self>) {
        self.play(ix, Asked::Given { files: vec![i], several: false, compared: None }, cx);
    }

    /// Plays entry `i` in the first pane as a file opened from a file manager.
    #[cfg(test)]
    pub(crate) fn open_from_outside_for_test(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        self.play_with_folder(0, i, cx);
    }

    /// Plays what is `asked` for in pane `ix`.
    pub(crate) fn play(&mut self, ix: usize, asked: Asked, cx: &mut Context<Self>) {
        let from_outside = !matches!(asked, Asked::File(_));
        let (first, several, compared, reel) = match asked {
            Asked::File(i) => (Some(i), None, None, None),
            Asked::Given { files, several, compared } => {
                let first = files.first().copied();
                (first, several.then_some(files), compared, None)
            }
            Asked::Scenes { videos, playing } => (videos.first().copied(), Some(videos), None, Some(*playing)),
        };
        let Some(i) = first else { return };
        let is_given = several.is_some();
        // Chosen after a file dropped from outside, so that one, still
        // being read, does not take the pane when it is.
        self.base.ingest.chosen_in(ix, from_outside);
        // The favorites leave out one that is hidden or only looked at.
        let picked = !from_outside && *self.browser.scope() == Scope::Favorites && self.base.lib.is_favorite(i);
        let source = if picked && self.base.lib.favorite_entries().contains(&i) {
            PaneSource::Favorites
        } else {
            match self.base.lib.path(i).and_then(|p| p.parent()) {
                Some(p) => PaneSource::Folder(p.to_path_buf()),
                None => return,
            }
        };
        // Opened from the library: the pane goes through what the library
        // lists, in its order (across folders when it shows several), so the
        // next picture is the next tile. The favorites too: with only photos
        // shown, a favorite video does not come next. Otherwise the
        // picture's folder.
        let from_grid = !from_outside && self.base.screen == Screen::Browse && self.browser.shows(i);
        let own_list = from_grid || several.is_some();
        let mut items = match several {
            Some(given) => given,
            None if from_grid => self.browser.files_listed(),
            None => self.base.lib.items_for(&source),
        };
        let mut asked = None;
        // A hidden file opened from outside: its folder's list leaves it
        // out, but it is the one asked for (folder lists are in path order,
        // as entry indices are).
        if !own_list
            && let Err(at) = items.binary_search(&i)
            && matches!(source, PaneSource::Folder(_))
        {
            asked = self.base.lib.path(i).map(PathBuf::from);
            items.insert(at, i);
        }
        let pos = items.iter().position(|&k| k == i).unwrap_or(0);
        // What was hidden from the list before does not come back into this one.
        if let Some(hidden) = &mut self.viewer.just_hidden {
            hidden.leave(self.viewer.panes[ix].place);
        }
        // The folder's remembered book view, if it has one; else the pane
        // keeps the one it reads in.
        let remembered = self.base.lib.path(i).and_then(|p| p.parent()).and_then(|d| self.base.lib.layout_of(d));
        let pane = &mut self.viewer.panes[ix];
        if remembered.is_some() {
            pane.read_folders_as(remembered);
        }
        let compared_or_scenes = compared.is_some() || reel.is_some();
        pane.open(crate::pane::Opened {
            source,
            items,
            pos,
            listed: own_list,
            given: is_given,
            opened_from: from_grid.then(|| self.browser.list_shown().clone()),
            private_list: self.base.saver.private(),
            asked,
            compared,
            reel,
        });
        // One opened from outside at a start that is locked waits.
        pane.open_paused(self.shell.lock.is_locked());
        self.viewer.stop_picking();
        // With picture in picture open, the main window stays on the library
        // so the user can keep sending files to the PiP panes.
        if self.viewer.pip.is_none() {
            self.viewer.count_slides_anew(&mut self.base);
            self.base.screen = Screen::Split;
        }
        self.set_focus(ix);
        self.resume_videos();
        self.load_current(ix, cx);
        // The others too, not shown since rosier started in the library.
        if self.base.screen == Screen::Split {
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
        // Picture in picture may have gone on to another file since.
        let there =
            self.viewer.panes.get(self.viewer.focused).and_then(|p| p.current()).map(|k| self.browser.tile_of(k))
                == Some(i);
        // Nor is a file in it that was hidden since and is gone from the library.
        let hidden = |p: &crate::pane::Pane| {
            p.items.iter().any(|&k| self.base.lib.is_hidden(k) && !self.browser.listed_tile_of(k).is_some())
        };
        let there = there && !self.viewer.panes.iter().any(|p| p.listed && hidden(p));
        // Nor one that left the list since (its stars, say), which the pane still goes through.
        let there = there
            && self
                .viewer
                .panes
                .get(self.viewer.focused)
                .is_none_or(|p| !p.listed || p.given || self.browser.goes_through_shown(p));
        if there
            && self.viewer.pip.is_none()
            && !self.viewer.pick_asked
            && self.browser.was_left_at(self.base.lib.entries()[i].id)
        {
            // Chosen after what was dropped and is still looked at, as in `play`.
            self.base.ingest.chosen_in(self.viewer.focused, false);
            self.go_on_as_listed(cx);
            self.go_split(cx);
            return;
        }
        let ix = self.viewer.picking_for.unwrap_or(self.viewer.focused).min(self.viewer.panes.len() - 1);
        self.play_in_pane(ix, i, cx);
        self.go_on_as_listed(cx);
    }
}
