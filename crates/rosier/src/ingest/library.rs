//! Loading and replacing the library, including its early single-image result.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;

use crate::app::Rosier;
use crate::ingest::Ingest;
use crate::jobs;
use crate::library::{Index, Library, Looked, Snapshot};
use crate::private_mode::PrivateMode;
use crate::saver::{Moment, UpTo};
use crate::viewer::Viewer;
use crate::{db, i18n, watch};
use rosier_media::media::{Entry, Kind};

/// What a picture waiting to open shows with, which is the sources, their index,
/// the favorites, the hidden folders, and the folder looked at it is in.
pub(crate) type Early = (Vec<db::Source>, Index, Vec<i64>, Vec<PathBuf>, Option<Looked>);

/// A read of the whole library from the database.
pub(crate) struct Reading {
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
pub(crate) type Read = (Snapshot, Moment, Looked, db::Stamp);

impl Reading {
    /// Reads it, and sends the picture waiting to open ahead through `first`.
    pub(crate) fn read(mut self, first: async_channel::Sender<Early>) -> anyhow::Result<Read> {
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

pub(crate) fn index_error(e: &anyhow::Error) -> String {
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
    pub(crate) file: Entry,
    pub(crate) stars: u8,
    pub(crate) favorite: bool,
    pub(crate) tags: Vec<String>,
    /// Its turn, as it is shown.
    pub(crate) turn: u8,
    /// It came in through private mode. None of it goes into the library.
    pub(crate) private: bool,
}

impl crate::ingest::Ingest {
    /// Begins a read of the whole library from the database, which adds the folders `add` first
    /// and reads the files `files` waiting to open ahead of the rest.
    pub(crate) fn begin_reading(
        &mut self,
        add: Vec<PathBuf>,
        files: Vec<Vec<PathBuf>>,
        home: &crate::home::Home,
        record: &mut crate::record::Record,
    ) -> Reading {
        self.index.added.extend(add.iter().map(|p| rosier_media::media::canonical_or_original(p)));
        // The folders added are scanned next, even if the library cannot be read after that.
        self.index.again |= !add.is_empty();
        record.begin_read();
        Reading {
            db_path: home.db().to_path_buf(),
            add,
            own: record.private_mut().files_mut().added().to_vec(),
            own_tags: record.private().tags().to_vec(),
            files,
            looked: self.looked.clone(),
            saved: record.given().saved(),
        }
    }

    /// The files waiting to open, those of each pane together. What was dropped and is still
    /// looked at is not among them.
    pub(crate) fn waiting_files(&self) -> Vec<Vec<PathBuf>> {
        self.opening.iter().filter(|o| o.looking.is_none()).map(|o| o.files.clone()).collect()
    }

    /// Whether files wait to open (see `waiting_files`).
    pub(crate) fn waits_to_open(&self) -> bool {
        self.opening.iter().any(|o| o.looking.is_none())
    }

    /// Takes the folders a read `looked` at, over those known.
    pub(crate) fn look_at(&mut self, looked: &Looked) {
        self.looked = self.looked.union(looked);
    }

    /// Takes the folders an older read `looked` at, where nothing later knows them.
    pub(crate) fn looked_before(&mut self, looked: &Looked) {
        self.looked = looked.union(&self.looked);
    }

    /// The folders only looked at, with their files.
    pub(crate) fn looked(&self) -> &Looked {
        &self.looked
    }

    /// Whether what a later look at the database gave is on screen, than one at `moment`.
    pub(crate) fn shows_later_than(&self, moment: &Moment) -> bool {
        self.index.latest > moment.nth
    }

    /// The list on screen is what the database had at `moment`.
    pub(crate) fn shows_from(&mut self, moment: &Moment) {
        self.index.latest = moment.nth;
    }

    /// A read of the library that was to open `files` is over, so one of them still missing is
    /// not there.
    pub(crate) fn files_read(&mut self, files: &[Vec<PathBuf>]) {
        for o in self.opening.iter_mut().filter(|o| files.contains(&o.files)) {
            o.read = true;
        }
    }

    /// Notes that the library was read. Returns whether it was the first time.
    pub(crate) fn loaded_now(&mut self) -> bool {
        !std::mem::replace(&mut self.loaded, true)
    }

    /// Takes a read of the library from what the database had as `stamp`, which `looked` at its
    /// folders. Returns whether more was looked at meanwhile, which its list is to have too.
    pub(crate) fn took_read(&mut self, stamp: db::Stamp, looked: &Looked) -> bool {
        self.index.stamp = Some(stamp);
        let more = !looked.covers(&self.looked);
        self.look_at(looked);
        more
    }

    /// Watches the source folders, rescanning when files appear, change or
    /// go away (pictures from an image generator show up as they are saved).
    pub(crate) fn watch_sources(&mut self, lib: &Library, cx: &mut Context<Rosier>) {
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
            this.ingest.rescan(&this.lib, &mut this.record, &this.home, cx);
            true
        });
        jobs::listen(cx, attributes, move |this, changed, cx| {
            this.browser.colors.attributes_changed(&this.settings, &this.lib, &this.home, changed, cx);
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
    pub(crate) fn let_go_of_looked(&mut self, lib: &Library, ingest: &mut Ingest, files: &[PathBuf]) {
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
