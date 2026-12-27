//! Loading and replacing the library, including its early single-image result.

use std::path::{Path, PathBuf};

use gpui::Context;

use super::{Rosier, Screen};
use crate::library::{Index, Scope, Subfolders};
use crate::media::Kind;
use crate::{db, i18n, watch};

impl Rosier {
    /// Moves the grid from a folder renamed or deleted outside to the nearest
    /// one above it that is still there. It stayed on "Nothing here matches"
    /// before, after a restart too.
    pub(super) fn leave_gone_folder(&mut self) {
        let Scope::Folder(dir) = &self.scope else { return };
        // While the library is being read its list is not whole yet.
        if !self.loaded || self.lib.holds_folder(dir) {
            return;
        }
        // The library's own folder stays, empty or not.
        let Some(source) = self.lib.sources.iter().find(|s| dir.starts_with(&s.path)) else { return };
        let there = |d: &&Path| *d == source.path || self.lib.holds_folder(d);
        if let Some(to) = dir.ancestors().find(there).map(PathBuf::from)
            && to != *dir
        {
            self.scope = Scope::Folder(to);
            self.subfolders = Subfolders::Included;
            self.lib.lingering.clear();
            self.selected = None;
        }
    }

    /// Registers `add` as sources, shows the indexed files right away, then
    /// rescans every source in the background.
    pub(super) fn load_library(&mut self, add: Vec<PathBuf>, cx: &mut Context<Self>) {
        // Those a drop in private mode added (see `dropped`).
        let own = self.private_sources.clone();
        let db_path = self.db_path.clone();
        // The file waiting to open goes in first, so it shows without
        // waiting for the scan of its folder.
        let file = self.open_when_found.as_ref().map(|(f, _)| f.clone());
        // Folders opened from outside are kept while a pane shows one. The
        // others go, or each one opened would stay till rosier quits. Not
        // the pane the file waiting to open goes to, which shows it next.
        let into = self.open_when_found.as_ref().map(|(_, ix)| *ix);
        let mut shown: Vec<PathBuf> = self
            .panes
            .iter()
            .enumerate()
            .filter(|(ix, _)| Some(*ix) != into)
            .filter_map(|(_, p)| match &p.source {
                Some(crate::library::PaneSource::Folder(d)) => Some(d.clone()),
                _ => None,
            })
            .chain(self.set_aside.values().filter_map(|a| a.folder().map(PathBuf::from)))
            .collect();
        // The folder of the file waiting to open stays, read again with the
        // ids it had (another file of a folder looked at, dropped on it).
        shown.extend(file.as_ref().and_then(|f| f.parent()).map(PathBuf::from));
        self.looked = self.looked.keep(&shown);
        let looked = self.looked.clone();
        self.indexing = true;
        let saved = self.lib.read_started().then(|| self.saved());
        // A picture waiting to open shows before the rest of the library is
        // read: in a library of a few hundred thousand files that read takes
        // longer than the picture's decode and the window together.
        let (first_tx, first_rx) = async_channel::bounded(1);
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                if let Some(saved) = saved {
                    let _ = saved.recv().await;
                }
                let conn = db::open(&db_path)?;
                for p in &add {
                    let private = own.contains(&crate::media::canonical_or_original(p));
                    db::add_source_in(&conn, p, private)?;
                }
                // Not those another rosier shows in private mode.
                let elsewhere = db::private_elsewhere(&conn, &own)?;
                let shown_here = |p: &std::path::Path| !elsewhere.iter().any(|d| p.starts_with(d));
                // A file no library folder holds is only looked at, with
                // the rest of its folder. So is one the library's scan leaves
                // out (a hidden folder, rosier's own): put in, it was gone
                // again after the scan.
                let held = |f: &std::path::Path, sources: &[db::Source]| {
                    sources.iter().any(|s| f.starts_with(&s.path) && !crate::media::scan_leaves_out(&s.path, f))
                };
                let mut looked = looked;
                if let Some(f) = &file {
                    let mut sources = db::sources(&conn)?;
                    sources.retain(|s| shown_here(&s.path));
                    if held(f, &sources) {
                        db::add_file(&conn, f)?;
                        if let Some(e) = db::visible_item(&conn, f)?.filter(|e| e.kind == Kind::Image) {
                            let index = Index::build(&sources, vec![e]);
                            let early = (sources, index, db::favorites(&conn)?, db::excluded(&conn)?, None);
                            let _ = first_tx.send(early).await;
                        }
                    } else if let Some(dir) = f.parent().filter(|_| !looked.entries().iter().any(|e| e.path == *f)) {
                        let mut files = crate::media::scan_folder(dir).entries;
                        // The file asked for, even if the folder's list
                        // missed it (a folder that cannot be listed).
                        if !files.iter().any(|e| e.path == *f)
                            && let Some(e) = crate::media::entry(f.clone(), || std::fs::metadata(f).ok())
                        {
                            let at = files.partition_point(|x| crate::media::natural_cmp(&x.path, f).is_lt());
                            files.insert(at, e);
                        }
                        if !files.is_empty() {
                            looked = looked.with(dir.to_path_buf(), crate::library::visit_entries(files));
                            let index = Index::build(&sources, looked.entries().to_vec());
                            let early =
                                (sources, index, db::favorites(&conn)?, db::excluded(&conn)?, Some(looked.clone()));
                            let _ = first_tx.send(early).await;
                        }
                    }
                }
                drop(first_tx);
                let mut sources = db::sources(&conn)?;
                sources.retain(|s| shown_here(&s.path));
                // Taken first: what another rosier adds in between is read
                // again by the next rescan.
                let stamp = db::stamp(&conn)?;
                let mut items = db::visible_items(&conn)?;
                items.retain(|e| shown_here(&e.path));
                let items = crate::library::with_visit(items, looked.entries());
                let index = Index::build(&sources, items);
                let watch = db::watch(&conn)?;
                let heat = db::heat(&conn)?;
                let loops = db::loops(&conn)?;
                let ratings = db::ratings(&conn)?;
                let taken = db::taken(&conn)?;
                let shapes = db::shapes(&conn)?;
                let layouts = db::layouts(&conn)?;
                let crops = db::crops(&conn)?;
                let recent = db::recent(&conn)?;
                let shifts = db::shifts(&conn)?;
                let bookmarks = db::bookmarks(&conn)?;
                let turns = db::turns(&conn)?;
                let snapshot = crate::library::Snapshot {
                    sources,
                    index,
                    favorites: db::favorites(&conn)?,
                    excluded: db::excluded(&conn)?,
                    hidden: db::hidden_items(&conn)?,
                    watch,
                    heat,
                    loops,
                    ratings,
                    taken,
                    shapes,
                    layouts,
                    crops,
                    recent,
                    shifts,
                    bookmarks,
                    turns,
                };
                Ok::<_, anyhow::Error>((snapshot, looked, stamp))
            });
            // Closed without a message when there is no such picture.
            if let Ok((sources, index, favs, excluded, looked)) = first_rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    // Known at once, so a rescan that ends before this read
                    // does not drop the folder's files (see `rescan`).
                    if let Some(looked) = looked {
                        this.looked = this.looked.union(&looked);
                    }
                    // Not while a pane shows something (a picture dropped on
                    // the second pane): with only the picture in the
                    // library, the other panes would lose what they show, and
                    // those set aside what they are to come back with.
                    if this.open_when_found.is_some()
                        && this.set_aside.is_empty()
                        && this.panes.iter().all(|p| p.source.is_none())
                    {
                        this.replace_library(|lib| lib.replace(sources, index, favs, excluded), cx);
                    }
                });
            }
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                let first = !std::mem::replace(&mut this.loaded, true);
                this.indexing = false;
                match read {
                    Ok((mut snapshot, looked, stamp)) => {
                        this.index_stamp = Some(stamp);
                        // Another file was opened from outside while this
                        // read ran. Its folder's files go in too, or a pane
                        // showing one would lose it.
                        if !looked.covers(&this.looked) {
                            let all = this.looked.union(&looked);
                            let items = std::mem::take(&mut snapshot.index).into_entries();
                            snapshot.index =
                                Index::build(&snapshot.sources, crate::library::with_visit(items, all.entries()));
                        }
                        this.looked = this.looked.union(&looked);
                        // With nothing in the library and no file opened, the
                        // first screen shows.
                        if first && snapshot.sources.is_empty() && this.screen != Screen::Split {
                            this.screen = Screen::Onboarding;
                            this.restore = None;
                        }
                        this.replace_library(|lib| lib.apply(snapshot), cx);
                        this.restore_panes(cx);
                        this.watch_sources(cx);
                        this.rescan(cx);
                    }
                    Err(e) => {
                        this.lib.read_ended();
                        this.sync_note = Some(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Watches the source folders, rescanning when files appear, change or
    /// go away (pictures from an image generator show up as they are saved).
    pub(super) fn watch_sources(&mut self, cx: &mut Context<Self>) {
        let dirs: Vec<PathBuf> = self.lib.sources.iter().map(|s| s.path.clone()).collect();
        if self.watch.as_ref().is_some_and(|w| w.dirs() == dirs.as_slice()) {
            return;
        }
        self.watch_again(cx);
    }

    /// Starts watching the sources afresh. Folders the last watch found
    /// left as empty mount points stay away while they still are.
    pub(crate) fn watch_again(&mut self, cx: &mut Context<Self>) {
        let dirs: Vec<PathBuf> = self.lib.sources.iter().map(|s| s.path.clone()).collect();
        let away = self.watch.take().map_or_default(|w| w.away().dirs());
        if dirs.is_empty() {
            return;
        }
        let (watch, changed, attributes) = watch::Watch::start(dirs, away);
        self.watch = Some(watch);
        cx.spawn(async move |this, cx| {
            while changed.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.rescan(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(changed) = attributes.recv().await {
                if this.update(cx, |this, cx| this.attributes_changed(changed, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}
