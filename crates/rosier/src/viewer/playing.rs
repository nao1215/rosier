//! Opening files in the panes.

use crate::viewer::drive;
use std::path::PathBuf;

use gpui::Context;

use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::library::Scope;
use crate::pane::{Compared, Pane, PaneSource};
use crate::reel::Playing;

/// The file pane `p` is on.
pub(crate) fn current_path(lib: &crate::library::Library, p: &Pane) -> Option<PathBuf> {
    p.current().and_then(|i| lib.path(i)).map(PathBuf::from)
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
        self.ingest.chosen_in(ix, from_outside);
        // The favorites leave out one that is hidden or only looked at.
        let picked = !from_outside && self.browser.listing().scope == Scope::Favorites && self.lib.is_favorite(i);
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
        let from_grid = !from_outside && self.nav.in_library() && self.browser.tiles.shows(i);
        let own_list = from_grid || several.is_some();
        let mut items = match several {
            Some(given) => given,
            None if from_grid => self.browser.tiles.files_listed(),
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
        if let Some(hidden) = self.undo.hidden_mut() {
            hidden.leave(&self.viewer.panes[ix]);
        }
        // The folder's remembered book view, if it has one; else the pane
        // keeps the one it reads in.
        let remembered = self.lib.path(i).and_then(|p| p.parent()).and_then(|d| self.lib.kept.layout_of(d));
        let unseen = !self.nav.in_player() && self.viewer.pip.window.is_none();
        let pane = &mut self.viewer.panes[ix];
        if remembered.is_some() {
            pane.reading_mut().read_folders_as(remembered);
        }
        if unseen {
            pane.let_go_of_what_it_showed(Some(i));
        }
        let compared_or_scenes = compared.is_some() || reel.is_some();
        pane.open(crate::pane::Opened {
            source,
            items,
            pos,
            listed: own_list,
            given: is_given,
            opened_from: from_grid.then(|| self.browser.listing().clone()),
            private_list: self.record.private().on() || from_grid && self.browser.search.is_of_private_mode(),
            asked,
            compared,
            reel,
        });
        // One opened from outside at a start that is locked waits.
        pane.play_mut().open_paused(self.shell.lock.covers());
        self.viewer.stop_picking();
        // With picture in picture open, the main window stays on the library
        // so the user can keep sending files to the PiP panes.
        if self.viewer.pip.window.is_none() {
            self.screens().go(crate::navigation::To::Player(crate::navigation::Enter::Opening), cx);
        }
        self.viewer.set_focus(&mut self.tagging, &mut self.window, ix);
        self.viewer.resume_videos(self.shell.lock.unlocked());
        drive::opener(ix, self).load(cx);
        // The others too, not shown since rosier started in the library.
        if self.nav.in_player() {
            self.viewer.load_waiting_beside(&self.lib, &self.settings, &self.record, &self.nav, Some(ix), cx);
        }
        if !compared_or_scenes {
            self.viewer.note_opened(&mut self.lib, &mut self.record, ix);
            self.keep_what_opened();
        }
        cx.notify();
    }

    /// Opens entry `i` from the grid: into the pane being picked for, or the
    /// focused pane.
    pub(crate) fn open(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        // Picture in picture may have gone on to another file since.
        let there = self
            .viewer
            .panes
            .get(self.viewer.panes.focused)
            .and_then(|p| p.current())
            .map(|k| self.browser.tiles.tile_of(k))
            == Some(i);
        // Nor is a file in it that was hidden since and is gone from the library.
        let hidden = |p: &crate::pane::Pane| {
            p.items.iter().any(|&k| self.lib.is_hidden(k) && !self.browser.tiles.listed_tile_of(k).is_some())
        };
        let there = there && !self.viewer.panes.iter().any(|p| p.listed && hidden(p));
        // Nor one that left the list since (its stars, say), which the pane still goes through.
        let there = there
            && self
                .viewer
                .panes
                .get(self.viewer.panes.focused)
                .is_none_or(|p| !p.listed || p.given || self.browser.tiles.goes_through_shown(p));
        if there
            && self.viewer.pip.window.is_none()
            && !self.viewer.pick_asked
            && self.browser.was_left_at(self.lib.entries()[i].id)
        {
            // Chosen after what was dropped and is still looked at, as in `play`.
            self.ingest.chosen_in(self.viewer.panes.focused, false);
            self.queues().go_on_as_listed(cx);
            {
                let unlocked = self.shell.lock.unlocked();
                self.screens().go_split(unlocked, cx);
            };
            return;
        }
        let ix = self.viewer.picking_for.unwrap_or(self.viewer.panes.focused).min(self.viewer.panes.len() - 1);
        let video = self.lib.entries().get(i).is_some_and(|e| e.kind == rosier_media::media::Kind::Video);
        let tile =
            video.then(|| self.browser.plays.tile_of(&self.settings, &self.nav, self.pictures.grid(), i)).flatten();
        self.play(ix, Asked::File(i), cx);
        if let Some((image, Some((x, y, w, h)))) = tile {
            // The tile was drawn in the window, the panes lie under rosier's own title bar.
            let from = (x, y - self.window.titlebar_h(), w, h);
            let pane = &mut self.viewer.panes[ix];
            if pane.current() == Some(i) && pane.play.video.is_some() && pane.screen.frame.is_none() {
                pane.screen_mut().stand_in(image, from);
            }
        }
        self.queues().go_on_as_listed(cx);
    }
}
