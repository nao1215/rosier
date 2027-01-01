//! The library read from the database, and shown as it comes.

use std::path::Path;

use crate::app::{Marker, Rosier};
use crate::browser::Browser;
use crate::ingest::{Early, Read, index_error, let_go_of_private, marks_on_looked_at};
use crate::ingest::{Ingest, MarksOf};
use crate::jobs;
use crate::library::{Fresh, Index};
use crate::library::{Library, Scope, Subfolders};
use crate::prefs::Settings;
use gpui::Context;
use rosier_media::media::Entry;
use std::path::PathBuf;

/// How long after the start an old database is cleaned (see `db::clean`).
const CLEAN_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

impl Rosier {
    /// Registers `add` as sources, shows the indexed files right away, then
    /// rescans every source in the background.
    pub(crate) fn load_library(&mut self, add: Vec<PathBuf>, cx: &mut Context<Self>) {
        // The file waiting to open goes in first, so it shows without
        // waiting for the scan of its folder.
        let shown = self.viewer.folders_looked_at(&self.lib, &self.ingest.panes_waiting());
        self.ingest.let_go_of_looked(shown);
        let files = self.ingest.waiting_files();
        let read = self.ingest.begin_reading(add, files.clone(), &self.home, &mut self.record);
        let (looks, gate) = (crate::probe::gate("library looks"), crate::probe::gate("library"));
        // A picture waiting to open shows before the rest of the library is
        // read: in a library of a few hundred thousand files that read takes
        // longer than the picture's decode and the window together.
        let (first_tx, first_rx) = async_channel::bounded(1);
        jobs::steps(cx, async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                looks.pass().await;
                read.read(first_tx)
            });
            // Closed without a message when there is no such picture.
            if let Ok(early) = first_rx.recv().await {
                let _ = this.update(cx, |this, cx| this.show_early_read(early, cx));
            }
            let read = gate.try_hold(read).await;
            let _ = this.update(cx, |this, cx| this.show_library(read, &files, cx));
        });
    }

    /// Shows the picture waiting to open, ahead of the library.
    fn show_early_read(&mut self, early: Early, cx: &mut Context<Self>) {
        let (sources, index, favs, excluded, looked) = early;
        // Known at once, so a rescan that ends before self read
        // does not drop the folder's files (see `rescan`).
        if let Some(looked) = looked {
            self.ingest.look_at(&looked);
        }
        // Not while a pane shows something (a picture dropped on
        // the second pane): with only the picture in the
        // library, the other panes would lose what they show, and
        // those set aside what they are to come back with.
        if self.ingest.waits_to_open() && self.viewer.panes.is_bare() {
            self.replace_library(Fresh::Early { sources, index, favorites: favs, excluded }, None, cx);
        }
    }

    /// Shows the library that was read, and has its folders read again. `files` waited
    /// to open as the read was asked for.
    fn show_library(&mut self, mut read: anyhow::Result<Read>, files: &[Vec<PathBuf>], cx: &mut Context<Self>) {
        if let Ok((snapshot, moment, looked, _)) = &mut read {
            // What a later look at the database gave is on screen. All of it is read once more, with
            // what this one was to open.
            if self.ingest.shows_later_than(moment) {
                self.ingest.looked_before(looked);
                self.record.end_read();
                return self.load_library(Vec::new(), cx);
            }
            self.ingest.shows_from(moment);
            // A tag made or renamed here during the read is not another rosier's.
            let others = std::mem::take(&mut snapshot.private_tags);
            let own = self.record.private().tags();
            snapshot.tags.retain(|name, _| !others.contains(name) || own.contains(name));
            // While this read still counts as under way, as saved marks go once none is.
            self.browser.save_watch(&mut self.lib, &self.settings, &mut self.record, &mut self.tagging);
            self.record.given().complete(snapshot, *moment);
        }
        self.record.end_read();
        self.ingest.files_read(files);
        let first = self.ingest.loaded_now();
        if first {
            // Once the start is over, as it takes a while for a large library.
            jobs::later(cx, CLEAN_AFTER, |this, _| this.record.clean());
        }
        match read {
            Ok((mut snapshot, _, looked, stamp)) => {
                // Another file was opened from outside while self
                // read ran. Its folder's files go in too, or a pane
                // showing one would lose it.
                if self.ingest.took_read(stamp, &looked) {
                    let items = std::mem::take(&mut snapshot.index).into_entries();
                    let all = self.ingest.looked().entries();
                    snapshot.index = Index::build(&snapshot.sources, crate::library::with_visit(items, all));
                }
                let board = self.ingest.last_session().filter(|_| first).map(|s| (s.board, s.board_side));
                // Also when the first time could not read the library.
                if let Some(on) = self.settings.features().boards() {
                    self.boards.list_boards(on, &self.record, &self.home, cx);
                }
                // With nothing in the library and no file opened, the
                // first screen shows.
                if first && snapshot.sources.is_empty() && !self.nav.in_player() {
                    self.screens().go(crate::navigation::To::FirstRun, cx);
                    self.ingest.take_last_session();
                }
                let early = marks_on_looked_at(&self.lib, self.record.private());
                let_go_of_private(&mut self.lib, &early, &snapshot.index);
                let just = self.replace_library(Fresh::Read(Box::new(snapshot)), None, cx);
                // They may bring a file into the list or move it.
                let just = early.is_empty().then_some(just);
                // Another rosier may have taken the private folder out.
                self.record.private_mut().files_mut().retain_kept(|k| self.lib.source_of(k).is_some());
                self.marker().mark_again(early, cx);
                // The boards turned off leave the board of the last session where it is.
                if let Some(on) = self.settings.features().boards() {
                    match board {
                        Some((Some(at), _)) => self.board_place().restore(on, at, cx),
                        Some((None, side)) if side.open && !side.apart => self.board_place().open_after_lock(on, cx),
                        _ if first && self.boards.stand.takes_place_now() => self.board_place().open_after_lock(on, cx),
                        _ => {}
                    }
                }
                self.restore_panes(just, cx);
                // The lists of the panes may need more of the files than that of the grid.
                self.queues().read_prompts(cx);
                self.queues().read_shapes(cx);
                self.ingest.watch_sources(&self.lib, cx);
                self.ingest.rescan(&self.lib, &mut self.record, &self.home, cx);
            }
            Err(e) => {
                self.ingest.say(index_error(&e));
                self.ingest.rescan_if_asked(&self.lib, &mut self.record, &self.home, cx);
                cx.notify();
            }
        }
    }
}

impl Browser {
    /// Moves the grid from a folder renamed or deleted outside to the nearest
    /// one above it that is still there. It stayed on "Nothing here matches"
    /// before, after a restart too.
    pub(crate) fn leave_gone_folder(&mut self, lib: &mut Library, settings: &Settings, ingest: &Ingest) {
        let Scope::Folder(dir) = &self.listing().scope else { return };
        // While the library is being read its list is not whole yet.
        if !ingest.is_loaded() || lib.holds_folder(dir) {
            return;
        }
        // The library's own folder stays, empty or not.
        let Some(si) = lib.source_of(dir) else { return };
        let source = &lib.sources()[si];
        let there = |d: &&Path| *d == source.path || lib.holds_folder(d);
        if let Some(to) = dir.ancestors().find(there).map(PathBuf::from)
            && to != *dir
        {
            self.list(Scope::Folder(to), settings.features());
            self.list_subfolders(Subfolders::Included);
            lib.settle_hidden();
            self.tiles.deselect();
        }
    }
}

impl Marker<'_> {
    /// Gives the library's own files the `marks` made before they were in it.
    ///
    /// Those that came in through private mode take nothing along. What was set for them by path
    /// is forgotten, and they show as the library has them.
    pub(crate) fn mark_again(&mut self, marks: Vec<MarksOf>, cx: &mut Context<Rosier>) {
        for MarksOf { file, stars, favorite, tags, turn, private } in marks {
            // Another file may have its name by now.
            let same = |now: &Entry| crate::library::kept(now.id) && now.same_version(&file);
            let Some(i) = self.lib.find(&file.path).filter(|&i| same(&self.lib.entries()[i])) else {
                continue;
            };
            if private {
                if turn != rosier_media::turn::of(&file.path) {
                    self.show_turned(i, cx);
                }
                continue;
            }
            // The turn it was given here, saved, upright too. One only opened has the library's.
            if let Some(given) = self.lib.take_turned(&file) {
                let by = rosier_media::turn::between(rosier_media::turn::of(&file.path), given);
                let marked = self.lib.turn(i, by);
                self.record.keep(self.lib, marked);
                if by != 0 {
                    self.show_turned(i, cx);
                }
            }
            if stars > 0 {
                self.rate_again(&[i], stars, cx);
            }
            if favorite && !self.lib.is_favorite(i) {
                self.favor_again(&[i], true, cx);
            }
            let id = self.lib.entries()[i].id;
            for name in tags {
                let marked = self.lib.change_tags(crate::tags::Change::Put { id, name, on: true });
                self.record.keep(self.lib, marked);
            }
        }
    }
}
