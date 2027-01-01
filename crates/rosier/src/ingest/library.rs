//! Loading and replacing the library, including its early single-image result.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;

use crate::app::Rosier;
use crate::both::Marker;
use crate::browser::Browser;
use crate::ingest::Ingest;
use crate::jobs;
use crate::library::{Fresh, Index, Library, Looked, Scope, Snapshot, Subfolders};
use crate::prefs::Settings;
use crate::private_mode::PrivateMode;
use crate::saver::{Moment, UpTo};
use crate::viewer::Viewer;
use crate::{db, i18n, watch};
use rosier_media::media::{Entry, Kind};

/// How long after the start an old database is cleaned (see `db::clean`).
const CLEAN_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// What a picture waiting to open shows with, which is the sources, their index,
/// the favorites, the hidden folders, and the folder looked at it is in.
type Early = (Vec<db::Source>, Index, Vec<i64>, Vec<PathBuf>, Option<Looked>);

/// A read of the whole library from the database.
struct Reading {
    db_path: PathBuf,
    /// The folders to add first.
    add: Vec<PathBuf>,
    /// Those a drop in private mode added (see `dropped`).
    own: Vec<PathBuf>,
    /// The tags made in private mode here.
    own_tags: Vec<String>,
    /// The files waiting to open, those of each pane together.
    files: Vec<Vec<PathBuf>>,
    looked: Looked,
    /// Says which marks made here the database has.
    saved: Arc<UpTo>,
}

/// The library as it was read, and when that was (see `Given`).
type Read = (Snapshot, Moment, Looked, db::Stamp);

impl Reading {
    /// Reads it, and sends the picture waiting to open ahead through `first`.
    fn read(mut self, first: async_channel::Sender<Early>) -> anyhow::Result<Read> {
        let conn = db::open(&self.db_path)?;
        for p in &self.add {
            let private = self.own.contains(&rosier_media::media::canonical_or_original(p));
            db::add_source_in(&conn, p, private)?;
        }
        match self.files.concat().as_slice() {
            [f] => {
                if let Some(early) = self.file_first(&conn, f)? {
                    let _ = first.try_send(early);
                }
            }
            // Several open together, once all are read.
            files => {
                let (sources, hidden) = self.folders(&conn)?;
                for f in files {
                    self.take_in(&conn, f, &sources, &hidden)?;
                }
            }
        }
        drop(first);
        // All from one moment. A folder another rosier adds in private mode in between would show.
        let conn = conn.unchecked_transaction()?;
        // The moment is that of the first look.
        let (moment, stamp) = self.saved.while_at(|| db::stamp(&conn));
        Ok((self.snapshot(&conn)?, moment, self.looked, stamp?))
    }

    /// The library folders and the hidden ones, but for those another rosier shows in private
    /// mode. All are from one moment, as one it adds in between would show.
    fn folders(&self, conn: &rusqlite::Connection) -> anyhow::Result<(Vec<db::Source>, Vec<PathBuf>)> {
        let conn = conn.unchecked_transaction()?;
        let elsewhere = db::private_elsewhere(&conn, &self.own)?;
        Ok((shown_sources(&conn, &elsewhere)?, db::excluded_here(&conn, &elsewhere)?))
    }

    /// The file `f`, which waits to open, put in the index or looked at with the
    /// rest of its folder.
    ///
    /// A file no library folder holds is only looked at. So is one the library
    /// leaves out (a folder the user hid, one with a dot, rosier's own), as put in
    /// it was gone again after the scan. None for a file of the library that does
    /// not go ahead of it, as a book waits to open where it was left.
    fn file_first(&mut self, conn: &rusqlite::Connection, f: &Path) -> anyhow::Result<Option<Early>> {
        let (sources, hidden) = self.folders(conn)?;
        let known = self.looked.find(f).is_some();
        if self.take_in(conn, f, &sources, &hidden)? {
            let Some(e) = db::visible_item(conn, f)?.filter(|e| e.kind == Kind::Image) else { return Ok(None) };
            let index = Index::build(&sources, vec![e]);
            return Ok(Some((sources, index, db::favorites(conn)?, hidden, None)));
        }
        if known || self.looked.find(f).is_none() {
            return Ok(None);
        }
        let index = Index::build(&sources, self.looked.entries().to_vec());
        Ok(Some((sources, index, db::favorites(conn)?, hidden, Some(self.looked.clone()))))
    }

    /// Puts `f` in the index, or has it looked at with the rest of its folder. Whether
    /// a library folder holds it.
    fn take_in(
        &mut self,
        conn: &rusqlite::Connection,
        f: &Path,
        sources: &[db::Source],
        hidden: &[PathBuf],
    ) -> anyhow::Result<bool> {
        if crate::library::held_by(sources, hidden, f) {
            if db::add_file(conn, f)? {
                rosier_media::turn::forget(f);
            }
            return Ok(true);
        }
        let now = |f: &Path| rosier_media::media::entry(f.to_path_buf(), || std::fs::metadata(f).ok());
        let as_it_was = |e: &rosier_media::media::Entry| now(f).is_some_and(|now| now.same_version(e));
        let Some(dir) = f.parent().filter(|_| !self.looked.find(f).is_some_and(as_it_was)) else {
            return Ok(false);
        };
        let mut files = rosier_media::media::scan_folder(dir).entries;
        // The files asked for, even if the folder's list missed them (a folder
        // that cannot be listed), and those asked for before, which a pane may
        // still show.
        let before = self.looked.entries().iter().map(|e| &e.path);
        let asked: Vec<_> = self.files.iter().flatten().chain(before).filter(|p| p.parent() == Some(dir)).collect();
        for file in asked {
            if let Err(at) = files.binary_search_by(|e| rosier_media::media::natural_cmp(&e.path, file))
                && let Some(e) = now(file)
            {
                files.insert(at, e);
            }
        }
        if !files.is_empty() {
            self.looked = self.looked.with(dir.to_path_buf(), crate::library::visit_entries(files));
        }
        Ok(false)
    }

    /// All the library keeps.
    fn snapshot(&self, conn: &rusqlite::Connection) -> anyhow::Result<Snapshot> {
        let elsewhere = &db::private_elsewhere(conn, &self.own)?;
        let sources = shown_sources(conn, elsewhere)?;
        let mut items = db::visible_items(conn)?;
        items.retain(|e| !elsewhere.iter().any(|d| e.path.starts_with(d)));
        let items = crate::library::with_visit(items, self.looked.entries());
        let mut read = Snapshot::of(conn, elsewhere, sources, items)?;
        read.private_tags.retain(|t| !self.own_tags.contains(t));
        Ok(read)
    }
}

fn index_error(e: &anyhow::Error) -> String {
    i18n::tf("status.index_error", &[("error", format!("{e:#}"))])
}

/// The library folders, but for those another rosier shows in private mode.
pub(crate) fn shown_sources(conn: &rusqlite::Connection, elsewhere: &[PathBuf]) -> anyhow::Result<Vec<db::Source>> {
    let mut sources = db::sources(conn)?;
    sources.retain(|s| !elsewhere.iter().any(|d| s.path.starts_with(d)));
    Ok(sources)
}

/// What was marked of a file with no number yet.
pub(crate) struct MarksOf {
    file: Entry,
    stars: u8,
    favorite: bool,
    tags: Vec<String>,
    /// Its turn, as it is shown.
    turn: u8,

    /// It came in through private mode. None of it goes into the library.
    private: bool,
}

impl crate::ingest::Ingest {
    /// Watches the source folders, rescanning when files appear, change or
    /// go away (pictures from an image generator show up as they are saved).
    fn watch_sources(&mut self, lib: &Library, cx: &mut Context<Rosier>) {
        #[cfg(test)]
        if self.unwatched {
            return;
        }
        let dirs: Vec<PathBuf> = lib.sources().iter().map(|s| s.path.clone()).collect();
        if self.watch.as_ref().is_some_and(|w| w.dirs() == dirs.as_slice()) {
            return;
        }
        self.watch_again(lib, cx);
    }

    /// Starts watching the sources afresh. Folders the last watch found
    /// left as empty mount points stay away while they still are.
    pub(crate) fn watch_again(&mut self, lib: &Library, cx: &mut Context<Rosier>) {
        let dirs: Vec<PathBuf> = lib.sources().iter().map(|s| s.path.clone()).collect();
        let away = self.watch.take().map_or_default(|w| w.away().dirs());
        if dirs.is_empty() {
            return;
        }
        let (watch, changed, attributes) = watch::Watch::start(dirs, away);
        self.watch = Some(watch);
        jobs::listen(cx, changed, |this: &mut Rosier, (), cx| {
            this.base.ingest.rescan(&this.base.lib, &mut this.base.record, &this.base.home, cx);
            true
        });
        jobs::listen(cx, attributes, move |this, changed, cx| {
            this.browser.colors.attributes_changed(&this.base.settings, &this.base.lib, &this.base.home, changed, cx);
            true
        });
    }
}

/// The stars, favorites and tags of files only looked at, or shown before the library
/// said which it has.
/// Lets go of what private mode set for the files only looked at among `early` that the
/// library takes in now, with `incoming`. What it reads for them then is what the database
/// has: another rosier may have saved some of it meanwhile.
pub(crate) fn let_go_of_private(lib: &mut Library, early: &[MarksOf], incoming: &crate::library::Index) {
    let taken = |m: &&MarksOf| m.private && incoming.holds(&m.file.path);
    let private: Vec<PathBuf> = early.iter().filter(taken).map(|m| m.file.path.clone()).collect();
    lib.forget_looked_at(&private);
}

pub(crate) fn marks_on_looked_at(lib: &Library, private: &PrivateMode) -> Vec<MarksOf> {
    let looked_at = lib.entries().numbered().filter(|(_, e)| !crate::library::kept(e.id));
    looked_at
        .map(|(i, e)| MarksOf {
            file: e.clone(),
            stars: lib.rating(i),
            favorite: lib.is_favorite(i),
            tags: lib.marks.tags().of(e.id),
            turn: rosier_media::turn::of(&e.path),
            // Whether the library holds it by now does not count.
            private: private.files().has(&e.path, || false),
        })
        .collect()
}

impl Viewer {
    /// Lets go of the folders only looked at that no pane shows, but for those of
    /// `files`, which wait to open.
    fn let_go_of_looked(&mut self, lib: &Library, ingest: &mut Ingest, files: &[PathBuf]) {
        // Folders opened from outside are kept while a pane shows one. The
        // others go, or each one opened would stay till rosier quits. Not
        // the pane the file waiting to open goes to, which shows it next. What was dropped
        // and is still looked at may be nothing to open.
        let into: Vec<usize> = ingest.opening.iter().filter(|o| o.looking.is_none()).map(|o| o.pane).collect();
        let mut shown: Vec<PathBuf> = self
            .panes
            .iter()
            .enumerate()
            .filter(|(ix, _)| !into.contains(ix))
            .filter_map(|(_, p)| match &p.source {
                Some(crate::library::PaneSource::Folder(d)) => Some(d.clone()),
                _ => None,
            })
            .chain(self.panes.folders_set_aside())
            .collect();
        // A list of files given at once has files of other folders too.
        let of_lists = self.panes.all().enumerate().filter(|(ix, p)| p.listed && !into.contains(ix));
        let of_lists = of_lists.map(|(_, p)| p);
        let looked_at = of_lists.flat_map(|p| &p.items).filter_map(|&i| lib.entries().get(i));
        let looked_at = looked_at.filter(|e| !crate::library::kept(e.id));
        shown.extend(looked_at.filter_map(|e| e.path.parent()).map(PathBuf::from));
        // The folder of a file waiting to open stays, read again with the
        // ids it had (another file of a folder looked at, dropped on it).
        shown.extend(files.iter().filter_map(|f| f.parent()).map(PathBuf::from));
        ingest.looked = ingest.looked.keep(&shown);
    }
}

impl Browser {
    /// Moves the grid from a folder renamed or deleted outside to the nearest
    /// one above it that is still there. It stayed on "Nothing here matches"
    /// before, after a restart too.
    pub(crate) fn leave_gone_folder(&mut self, lib: &mut Library, settings: &Settings, ingest: &Ingest) {
        let Scope::Folder(dir) = &self.listing().scope else { return };
        // While the library is being read its list is not whole yet.
        if !ingest.loaded || lib.holds_folder(dir) {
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

impl Rosier {
    /// Registers `add` as sources, shows the indexed files right away, then
    /// rescans every source in the background.
    pub(crate) fn load_library(&mut self, add: Vec<PathBuf>, cx: &mut Context<Self>) {
        // The file waiting to open goes in first, so it shows without
        // waiting for the scan of its folder.
        let files: Vec<Vec<PathBuf>> =
            self.base.ingest.opening.iter().filter(|o| o.looking.is_none()).map(|o| o.files.clone()).collect();
        self.viewer.let_go_of_looked(&self.base.lib, &mut self.base.ingest, &files.concat());
        self.base.ingest.index.added.extend(add.iter().map(|p| rosier_media::media::canonical_or_original(p)));
        // The folders added are scanned next, even if the library cannot be read after that.
        self.base.ingest.index.again |= !add.is_empty();
        self.base.record.begin_read();
        let (looks, gate) = (crate::probe::gate("library looks"), crate::probe::gate("library"));
        let read = Reading {
            db_path: self.base.home.db().to_path_buf(),
            add,
            own: self.base.record.private_mut().files_mut().added().to_vec(),
            own_tags: self.base.record.private().tags().to_vec(),
            files: files.clone(),
            looked: self.base.ingest.looked.clone(),
            saved: self.base.record.given().saved(),
        };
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
            self.base.ingest.looked = self.base.ingest.looked.union(&looked);
        }
        // Not while a pane shows something (a picture dropped on
        // the second pane): with only the picture in the
        // library, the other panes would lose what they show, and
        // those set aside what they are to come back with.
        if self.base.ingest.opening.iter().any(|o| o.looking.is_none()) && self.viewer.panes.is_bare() {
            self.replace_library(Fresh::Early { sources, index, favorites: favs, excluded }, None, cx);
        }
    }

    /// Shows the library that was read, and has its folders read again. `files` waited
    /// to open as the read was asked for.
    fn show_library(&mut self, mut read: anyhow::Result<Read>, files: &[Vec<PathBuf>], cx: &mut Context<Self>) {
        if let Ok((snapshot, moment, looked, _)) = &mut read {
            // What a later look at the database gave is on screen. All of it is read once more, with
            // what this one was to open.
            if self.base.ingest.index.latest > moment.nth {
                self.base.ingest.looked = looked.union(&self.base.ingest.looked);
                self.base.record.end_read();
                return self.load_library(Vec::new(), cx);
            }
            self.base.ingest.index.latest = moment.nth;
            // A tag made or renamed here during the read is not another rosier's.
            let others = std::mem::take(&mut snapshot.private_tags);
            let own = self.base.record.private().tags();
            snapshot.tags.retain(|name, _| !others.contains(name) || own.contains(name));
            // While this read still counts as under way, as saved marks go once none is.
            self.browser.save_watch(&mut self.base);
            self.base.record.given().complete(snapshot, *moment);
        }
        self.base.record.end_read();
        for o in self.base.ingest.opening.iter_mut().filter(|o| files.contains(&o.files)) {
            o.read = true;
        }
        let first = !std::mem::replace(&mut self.base.ingest.loaded, true);
        if first {
            // Once the start is over, as it takes a while for a large library.
            jobs::later(cx, CLEAN_AFTER, |this, _| this.base.record.clean());
        }
        match read {
            Ok((mut snapshot, _, looked, stamp)) => {
                self.base.ingest.index.stamp = Some(stamp);
                // Another file was opened from outside while self
                // read ran. Its folder's files go in too, or a pane
                // showing one would lose it.
                let all = self.base.ingest.looked.union(&looked);
                if !looked.covers(&self.base.ingest.looked) {
                    let items = std::mem::take(&mut snapshot.index).into_entries();
                    snapshot.index = Index::build(&snapshot.sources, crate::library::with_visit(items, all.entries()));
                }
                self.base.ingest.looked = all;
                let board = self.base.ingest.restore.as_ref().filter(|_| first).map(|s| (s.board, s.board_side));
                // Also when the first time could not read the library.
                if let Some(on) = self.base.settings.features().boards() {
                    self.boards.list_boards(on, &self.base.record, &self.base.home, cx);
                }
                // With nothing in the library and no file opened, the
                // first screen shows.
                if first && snapshot.sources.is_empty() && !self.base.nav.in_player() {
                    self.screens().go(crate::navigation::To::FirstRun, cx);
                    self.base.ingest.restore = None;
                }
                let early = marks_on_looked_at(&self.base.lib, self.base.record.private());
                let_go_of_private(&mut self.base.lib, &early, &snapshot.index);
                let just = self.replace_library(Fresh::Read(Box::new(snapshot)), None, cx);
                // They may bring a file into the list or move it.
                let just = early.is_empty().then_some(just);
                // Another rosier may have taken the private folder out.
                self.base.record.private_mut().files_mut().retain_kept(|k| self.base.lib.source_of(k).is_some());
                self.marker().mark_again(early, cx);
                // The boards turned off leave the board of the last session where it is.
                if let Some(on) = self.base.settings.features().boards() {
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
                self.base.ingest.watch_sources(&self.base.lib, cx);
                self.base.ingest.rescan(&self.base.lib, &mut self.base.record, &self.base.home, cx);
            }
            Err(e) => {
                self.base.ingest.say(index_error(&e));
                self.base.ingest.rescan_if_asked(&self.base.lib, &mut self.base.record, &self.base.home, cx);
                cx.notify();
            }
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
            let Some(i) = self.base.lib.find(&file.path).filter(|&i| same(&self.base.lib.entries()[i])) else {
                continue;
            };
            if private {
                if turn != rosier_media::turn::of(&file.path) {
                    self.show_turned(i, cx);
                }
                continue;
            }
            // The turn it was given here, saved, upright too. One only opened has the library's.
            if let Some(given) = self.base.lib.take_turned(&file) {
                let by = rosier_media::turn::between(rosier_media::turn::of(&file.path), given);
                let marked = self.base.lib.turn(i, by);
                self.base.record.keep(&self.base.lib, marked);
                if by != 0 {
                    self.show_turned(i, cx);
                }
            }
            if stars > 0 {
                self.browser.rate_again(self.base, &[i], stars, cx);
            }
            if favorite && !self.base.lib.is_favorite(i) {
                self.favor_again(&[i], true, cx);
            }
            let id = self.base.lib.entries()[i].id;
            for name in tags {
                let marked = self.base.lib.change_tags(crate::tags::Change::Put { id, name, on: true });
                self.base.record.keep(&self.base.lib, marked);
            }
        }
    }
}
