//! Loading and replacing the library, including its early single-image result.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui::Context;

use super::{Rosier, Screen};
use crate::library::{Index, Library, Scope, SourceIssue, Subfolders};
use crate::media::Kind;
use crate::render_images::drop_images;
use crate::{db, i18n, watch};

/// Which panes go through what the library lists (see `Rosier::following`).
#[derive(Default)]
struct Following {
    /// What it listed then.
    scope: Option<Scope>,
    panes: Vec<usize>,
    aside: Vec<usize>,
}

impl Rosier {
    /// Moves the grid from a folder renamed or deleted outside to the nearest
    /// one above it that is still there. It stayed on "Nothing here matches"
    /// before, after a restart too.
    fn leave_gone_folder(&mut self) {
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

    /// Rescans every source in the background and refreshes the library if
    /// anything changed on disk. A request while a scan runs queues one more.
    pub(crate) fn rescan(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        if self.hold_rescans {
            return;
        }
        if self.indexing {
            self.rescan_again = true;
            return;
        }
        self.indexing = true;
        // The status bar says folders are being checked (it may be a while).
        cx.notify();
        let (db_path, sources, stale) = (self.db_path.clone(), self.lib.sources.clone(), self.index_stale);
        let shown = self.index_stamp;
        let looked = self.looked.clone();
        let looked_bg = looked.clone();
        let entries = self.lib.entries.clone();
        let own = self.private_sources.clone();
        let scanned: Vec<(i64, PathBuf)> = sources.iter().map(|s| (s.id, s.path.clone())).collect();
        let watch_ready = self.watch.as_ref().map(watch::Watch::ready);
        let away = self.watch.as_ref().map(watch::Watch::away);
        cx.spawn(async move |this, cx| {
            // A change made while the folders were still being registered
            // would be missed if the scan had already passed it.
            if let Some(ready) = watch_ready {
                let _ = ready.recv().await;
            }
            let synced = cx
                .background_executor()
                .spawn(async move {
                    let mut conn = db::open(&db_path)?;
                    let mut total = db::SyncStats::default();
                    let mut issues = HashMap::new();
                    let mut failed = None;
                    // A folder left as an empty mount point is not read,
                    // as its files would be taken for gone. Its items stay
                    // as they were until the drive is back.
                    let away = away.map_or_default(|a| a.dirs());
                    for src in &sources {
                        if away.contains(&src.path) {
                            issues.insert(src.id, SourceIssue::Missing);
                            continue;
                        }
                        let s = match db::sync_source(&mut conn, src) {
                            Ok(s) => s,
                            // The other folders' changes are saved, and the
                            // next rescan finds nothing new in them: they
                            // show now, with the error.
                            Err(e) => {
                                failed = Some(e);
                                continue;
                            }
                        };
                        if let Some(issue) = SourceIssue::of(&src.path, s.unreadable) {
                            issues.insert(src.id, issue);
                        }
                        total.add(s);
                    }
                    // Another rosier on this library may have put in a new
                    // file first. This scan found nothing new then, though
                    // the file is not in the list on screen.
                    let stamp = db::stamp(&conn)?;
                    let index = if total.is_empty() && !stale && shown == Some(stamp) {
                        None
                    } else {
                        // A folder looked at that a library folder holds now
                        // was read by this scan, so its files are the library's.
                        let looking = looked_bg.without_held(&sources);
                        let elsewhere = db::private_elsewhere(&conn, &own)?;
                        let mut items = db::visible_items(&conn)?;
                        items.retain(|e| !elsewhere.iter().any(|d| e.path.starts_with(d)));
                        // Those the other rosier found written over: what is
                        // known here of the file before goes too.
                        let own: std::collections::HashSet<i64> = total.changed_ids.iter().copied().collect();
                        let was: HashMap<i64, &crate::media::Entry> = entries.iter().map(|e| (e.id, e)).collect();
                        let written_over = |e: &&crate::media::Entry| {
                            !own.contains(&e.id)
                                && was.get(&e.id).is_some_and(|w| w.path == e.path && !w.same_version(e))
                        };
                        let over: Vec<&crate::media::Entry> = items.iter().filter(written_over).collect();
                        // One with no marks at all in the database may be a
                        // new file under a deleted one's name and id, whose
                        // marks went with it.
                        if !over.is_empty() {
                            let marked = db::marked(&conn)?;
                            for e in over.iter().filter(|e| !marked.has(e)) {
                                total.replaced_ids.push(e.id);
                                total.replaced.push(e.path.clone());
                            }
                        }
                        total.changed_ids.extend(over.iter().map(|e| e.id));
                        Some(Index::build(&sources, crate::library::with_visit(items, looking.entries())))
                    };
                    // An edited file's thumbnails: one rewritten within the
                    // same second at the same size has the same name in the
                    // cache, and the old picture would be shown for it. Here
                    // and not where the result arrives, as each file has 24
                    // names to delete.
                    if !total.changed_ids.is_empty() {
                        let edited: std::collections::HashSet<i64> = total.changed_ids.iter().copied().collect();
                        entries.iter().filter(|e| edited.contains(&e.id)).for_each(crate::thumb::forget);
                    }
                    crate::thumb::forget_all(std::mem::take(&mut total.gone));
                    Ok::<_, anyhow::Error>((total, index.map(|i| (i, stamp)), issues, failed))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.indexing = false;
                let error = |e| Some(i18n::tf("status.rescan_error", &[("error", format!("{e:#}"))]));
                match synced {
                    Ok((total, index, issues, failed)) => {
                        if !total.changed_ids.is_empty() {
                            log::info!("rescan: {} file(s) changed", total.changed_ids.len());
                        }
                        this.lib.apply_sync(&total);
                        // The A and B marks were in the video written over.
                        for p in &mut this.panes {
                            let id = p.current().and_then(|i| this.lib.entries.get(i)).map(|e| e.id);
                            p.ab_off.take_if(|_| id.is_some_and(|id| total.changed_ids.contains(&id)));
                        }
                        for id in total.replaced_ids.iter().chain(&total.changed_ids) {
                            this.watch_unsaved.remove(id);
                            this.heat_unsaved.remove(id);
                        }
                        // An open info panel shows an edited file's details
                        // anew (they may have been what changed).
                        let edited =
                            |i: usize| this.lib.entries.get(i).is_some_and(|e| total.changed_ids.contains(&e.id));
                        let stale: Vec<usize> = (0..this.panes.len())
                            .filter(|&ix| this.panes[ix].info.as_ref().is_some_and(|(i, _)| edited(*i)))
                            .collect();
                        for ix in stale {
                            this.panes[ix].info = None;
                            if this.show_info {
                                this.read_info(ix, cx);
                            }
                        }
                        // A folder that just went missing or unreadable says
                        // so, in place of the count of files gone.
                        let new_issue = this.lib.sources.iter().find_map(|s| {
                            let issue = *issues.get(&s.id)?;
                            (this.lib.source_issues.get(&s.id) != Some(&issue)).then(|| (s.clone(), issue))
                        });
                        let mut unsaid = None;
                        // A folder gone took its watch with it. It is
                        // watched and read again once it is back.
                        if let Some(w) = &this.watch {
                            for s in &this.lib.sources {
                                if issues.get(&s.id) == Some(&SourceIssue::Missing) {
                                    w.lost(&s.path);
                                }
                            }
                        }
                        this.lib.source_issues = issues;
                        // Readable since, with nothing else about it changed.
                        if this.reading.failed.try_away_again() {
                            this.probe_durations(cx);
                            this.read_taken(cx);
                            this.read_shapes(cx);
                            this.read_prompts(cx);
                        }
                        if let Some(e) = failed {
                            // Over the count of files, which would hide it.
                            this.sync_note = error(e);
                        } else if new_issue.is_some() {
                            unsaid = new_issue;
                        } else if total.added + total.missing > 0 {
                            let note = i18n::tf(
                                "status.rescan",
                                &[("added", total.added.to_string()), ("gone", total.missing.to_string())],
                            );
                            this.flash_note(note, cx);
                        }
                        // The sources changed while this ran (a folder added
                        // or taken out): the queued rescan reads them again.
                        // Otherwise what this one found shows now, even with
                        // another queued: in a library files keep coming
                        // into, every scan has the next one queued.
                        let same_sources = this.lib.sources.len() == scanned.len()
                            && this
                                .lib
                                .sources
                                .iter()
                                .zip(&scanned)
                                .all(|(s, (id, path))| s.id == *id && s.path == *path);
                        // A file was opened from outside while this ran. This
                        // list lacks its folder, and the next one has it.
                        if !looked.covers(&this.looked) {
                            this.index_stale = true;
                            this.rescan_again = true;
                        } else if let Some((index, stamp)) = index {
                            if this.rescan_again && !same_sources {
                                this.index_stale = true;
                            } else {
                                this.index_stale = false;
                                this.index_stamp = Some(stamp);
                                let held: Vec<db::Source> = scanned
                                    .iter()
                                    .map(|(id, path)| db::Source { id: *id, path: path.clone() })
                                    .collect();
                                this.looked = this.looked.without_held(&held);
                                this.replace_library(|lib| lib.set_index(index), cx);
                            }
                        }
                        // With names hidden, by the number it has now.
                        if let Some((s, issue)) = unsaid {
                            let name = this.folder_alias(&s.path).unwrap_or_else(|| crate::grid::source_name(&s));
                            this.flash_note(issue.note(name), cx);
                        }
                    }
                    Err(e) => {
                        // Folders read before it failed are saved: the next
                        // rescan finds nothing new in them, so it reads the
                        // whole list again.
                        this.index_stale = true;
                        this.sync_note = error(e);
                    }
                }
                if std::mem::take(&mut this.rescan_again) {
                    this.rescan(cx);
                }
                cx.notify();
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

    /// The panes that go through what the library lists now, and the places of
    /// those set aside that do.
    fn following(&self) -> Following {
        if !self.panes.iter().any(|p| p.listed) && self.set_aside.is_empty() {
            return Following::default();
        }
        let list = self.stacks.opened(&self.shown);
        let panes = (0..self.panes.len()).filter(|&ix| self.panes[ix].goes_through(&list)).collect();
        let aside = self.set_aside.iter().filter(|(_, a)| a.goes_through(&list)).map(|(place, _)| *place).collect();
        Following { scope: Some(self.scope.clone()), panes, aside }
    }

    /// Has the panes that went through the library's list take in the files new
    /// to it. What each shows stays.
    fn take_in_new(&mut self, following: Following, cx: &mut Context<Self>) {
        // Its folder went, and the library lists another.
        if following.scope.as_ref() != Some(&self.scope) {
            return;
        }
        let list = self.stacks.opened(&self.shown);
        for place in following.aside {
            if let Some(aside) = self.set_aside.get_mut(&place) {
                aside.take_in(&list);
            }
        }
        for ix in following.panes {
            let p = &self.panes[ix];
            if !p.listed || p.source.is_none() {
                continue;
            }
            let (pair, files) = (self.pair_shown(ix), p.items.len());
            self.panes[ix].take_in(&list);
            if self.panes[ix].items.len() == files || self.pair_again(ix, pair, cx) {
                continue;
            }
            if self.strip_at(ix).is_some() {
                self.fill_strip(ix, cx);
            } else if self.panes[ix].shown.is_some() {
                self.prefetch(ix, cx);
            }
        }
    }

    /// Applies `update` to the library. The selection and the panes keep
    /// pointing at the same files.
    pub(crate) fn replace_library(&mut self, update: impl FnOnce(&mut Library), cx: &mut Context<Self>) {
        self.hover_tile(None, (0, 0), cx);
        // The file each pane is on, as it was, to tell one written over.
        let old_wanted: Vec<Option<crate::media::Entry>> =
            self.panes.iter().map(|p| p.current().and_then(|i| self.lib.entries.get(i)).cloned()).collect();
        // The tile at the top of the grid, so a rescan landing mid-scroll
        // (Page Down through a folder still being read) leaves the view
        // where it was instead of back at the top.
        let old_top = self.anchor_at(1.0, 0.0).map(|(i, frac, _)| (i, frac));
        let old_scroll = self.scroll_top();
        let old = self.lib.entries.clone();
        let following = self.following();
        update(&mut self.lib);
        // The file each pane is on, by its name now (it may have been renamed
        // in case only).
        let old_current: Vec<Option<PathBuf>> = old_wanted
            .iter()
            .zip(&self.panes)
            .map(|(was, p)| {
                let now = p.current().and_then(|i| self.lib.moved(&old, i)).and_then(|k| self.lib.path(k));
                now.map(PathBuf::from).or_else(|| was.as_ref().map(|e| e.path.clone()))
            })
            .collect();
        // Where the files of the old list are now, by their old places.
        let lib = &self.lib;
        let moved = |v: &[usize]| -> Vec<usize> { v.iter().filter_map(|&i| lib.moved(&old, i)).collect() };
        let kept: Vec<Option<Vec<usize>>> = self.panes.iter().map(|p| p.listed.then(|| moved(&p.items))).collect();
        for aside in self.set_aside.values_mut() {
            aside.follow(lib, &old);
        }
        // Where a pane goes on when its file went: at the next one there.
        let next = |p: &crate::pane::Pane| p.items.get(p.pos..)?.iter().find_map(|&i| lib.moved(&old, i));
        let next: Vec<Option<usize>> = self.panes.iter().map(next).collect();
        // The random order of a pane going through its folder, made again
        // from the folder below.
        let old_random: Vec<Option<Vec<usize>>> =
            self.panes.iter().map(|p| (!p.listed && p.unshuffled.is_some()).then(|| moved(&p.items))).collect();
        // A shuffled list's own order, to go back to with shuffle off.
        let mut old_unshuffled: Vec<Option<Vec<usize>>> =
            self.panes.iter().map(|p| p.unshuffled.as_ref().filter(|_| p.listed).map(|order| moved(order))).collect();
        // The tile to keep in place: the one tiles were just resized around,
        // if the rows are still to be built for that, or the topmost.
        let anchor = self.resize_anchor.take().or(old_top.map(|(i, frac)| (i, frac, 0.0)));
        self.resize_anchor = anchor.and_then(|(i, frac, y)| Some((self.lib.moved(&old, i)?, frac, y)));
        if self.resize_anchor.is_none() {
            self.scroll_keep = Some(old_scroll);
        }
        // Thumbnails follow their files to their new places; a file that
        // changed on disk gets a new one.
        let lib = &self.lib;
        let to = |i: usize| {
            let k = lib.moved(&old, i)?;
            lib.entries[k].same_version(&old[i]).then_some(k)
        };
        drop_images(self.strip_thumbs.remap(to), cx);
        let gone = self.thumbs.remap(to);
        log::info!("thumbnails: rescan let {} go", gone.len());
        drop_images(gone, cx);
        // So do the small pictures of a book's pages.
        let written_over = |page: &PathBuf| {
            let was = |book: &Path| old.binary_search_by(|e| crate::media::natural_cmp(&e.path, book)).ok();
            page.ancestors().skip(1).find_map(was).is_some_and(|i| to(i).is_none())
        };
        let pages = self.bookmark_thumbs.extract_if(|page, _| written_over(page)).filter_map(|(_, image)| image);
        drop_images(pages.collect(), cx);
        let gone = self.moving_tiles.remap(to);
        drop_images(gone, cx);
        self.selected = self.selected.and_then(|i| self.lib.moved(&old, i));
        let found = self.open_when_found.as_ref().and_then(|(f, ix)| Some((self.lib.find(f)?, *ix)));
        let showed_something = old_current.iter().any(Option::is_some);
        for (ix, ((current, kept), wanted)) in old_current.into_iter().zip(kept).zip(old_wanted).enumerate() {
            let shown = self.panes[ix].shown.and_then(|i| old.get(i)).cloned();
            drop_images(self.panes[ix].clear_ready(), cx);
            // The files shuffle went through, by their new places.
            let p = &self.panes[ix];
            let ways = p.shuffle_back.iter().chain(&p.shuffle_ahead).filter_map(|&at| p.items.get(at).copied());
            let ways = ways.filter_map(|i| Some((i, self.lib.moved(&old, i)?))).collect();
            let book_was = p.book.as_ref().and_then(|b| old.get(b.entry)).cloned();
            let moved = self.refresh_pane_items(ix, current, next[ix], kept, &ways);
            if let Some(order) = &old_random[ix] {
                // The order made stays, the files new to the folder at its
                // end; shuffle off goes back to the folder's order now.
                self.panes[ix].keep_order(order);
            }
            if let Some(order) = old_unshuffled[ix].take() {
                self.panes[ix].set_unshuffled(order);
            }
            let p = &mut self.panes[ix];
            // Its last file went (the other panes may still show theirs):
            // the pane is empty, not left on that file's picture.
            if p.source.is_some() && p.items.is_empty() {
                drop_images(p.clear(), cx);
                continue;
            }
            // Pages of a column that were written over are read again.
            let rewritten = |path: &std::path::Path| {
                let was = old.binary_search_by(|e| crate::media::natural_cmp(&e.path, path)).ok();
                was.is_some_and(|i| self.lib.rewritten(&old[i]))
            };
            let pages: Vec<_> = p.strip.extract_if(.., |s| rewritten(&s.path)).collect();
            p.strip_failed.retain(|path| !rewritten(path));
            for page in pages {
                // Of another shape now, its row is seen from the top.
                let beside = usize::from(p.layout.is_some_and(|l| l.spread));
                let mut row = p.items.iter().skip(p.pos).take(1 + beside);
                if row.any(|&i| self.lib.entries[i].path == page.path) {
                    p.scroll = 0.0;
                }
                p.aspects.remove(&page.path);
                drop_images(vec![page.image], cx);
            }
            p.shown = p.shown.and_then(|i| self.lib.moved(&old, i));
            // Its full-size picture too: decoded again, it took a second and
            // hundreds of MB beside the one it had.
            let same = |i: usize| self.lib.same_file(old.get(i)?);
            p.full_res = p.full_res.take().and_then(|(i, full)| Some((same(i)?, full)));
            p.full_res_loading = p.full_res_loading.and_then(same);
            // The info panel's details follow their file to its new place;
            // left at the old one, another file there showed them.
            p.info = p.info.take().and_then(|(i, info)| Some((same(i)?, info)));
            // The picture shown was written over (another size or time): the
            // new one shows. Not a video, which a recorder may still be
            // writing to: it would start over at every rescan.
            let rewritten = shown.zip(p.shown).is_some_and(|(was, i)| {
                let now = &self.lib.entries[i];
                now.kind != Kind::Video && !now.same_version(&was)
            });
            // The file shown went: show what took its place. Otherwise the
            // pictures decoded ahead were dropped with the old list; the
            // next one is decoded again.
            // A file that could not be opened (still being copied in, say)
            // and is complete now: opened again.
            let repaired = p.error.is_some()
                && wanted.zip(p.current()).is_some_and(|(was, i)| {
                    self.lib.entries[i].path == was.path && !self.lib.entries[i].same_version(&was)
                });
            // The open book was written over: its pages are listed anew, and it
            // stays at the page it was on if there still is one.
            let book_again = p.book.as_ref().zip(book_was).is_some_and(|(b, was)| {
                let now = &self.lib.entries[b.entry];
                now.path == was.path && !now.same_version(&was)
            });
            if book_again {
                let place = self.panes[ix].resumed.then(|| self.place_shown(ix)).flatten();
                let p = &mut self.panes[ix];
                p.close_book();
                if place.is_some() {
                    p.back_at = place;
                    p.page = 0;
                }
                // What a column had of its pages. Their shapes stay until the
                // new ones are read, for the place to be found again.
                let was = p.current().and_then(|i| self.lib.path(i)).map_or_default(PathBuf::from);
                let pages = p.strip.extract_if(.., |s| s.path.starts_with(&was)).map(|s| s.image).collect();
                drop_images(pages, cx);
            }
            let p = &mut self.panes[ix];
            if moved {
                // One the user is shown now, in the mode it is now.
                p.shown = None;
                self.load_current(ix, cx);
            } else if book_again || repaired || (rewritten && p.shown == p.current()) {
                self.reload_current(ix, cx);
            } else if p.shown.is_some() {
                self.prefetch(ix, cx);
            }
            // Those that could not be read are tried again too.
            if self.strip_at(ix).is_some() {
                self.fill_strip(ix, cx);
            }
        }
        self.leave_gone_folder();
        // The folder the keys are on may have gone, or been hidden.
        self.settle_side_cursor();
        self.recompute_shown();
        self.take_in_new(following, cx);
        // Every file the viewer showed went and nothing took its place (its
        // folder is empty now): the library, not a pane loading forever.
        if self.screen == Screen::Split
            && showed_something
            && found.is_none()
            && self.panes.iter().all(|p| p.current().is_none())
        {
            self.go_browse(None, cx);
        }
        // Once the library is read: before it, the list is the one picture
        // rosier was started on.
        if self.loaded {
            self.reading.failed.try_away_again();
            self.probe_durations(cx);
            self.read_taken(cx);
            self.read_prompts(cx);
            self.read_shapes(cx);
            self.read_new_folder_colors(cx);
        }
        if let Some((i, ix)) = found {
            self.open_when_found = None;
            self.play_file(ix.min(self.panes.len() - 1), i, cx);
        }
        cx.notify();
    }
}
