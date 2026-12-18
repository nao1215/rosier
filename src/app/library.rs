//! Loading and replacing the library, including its early single-image result.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::Context;

use super::{Rosier, Screen};
use crate::library::{Index, Library, SourceIssue};
use crate::media::Kind;
use crate::render_images::drop_images;
use crate::{db, i18n, watch};

impl Rosier {
    /// Registers `add` as sources, shows the indexed files right away, then
    /// rescans every source in the background.
    pub(super) fn load_library(&mut self, add: Vec<PathBuf>, cx: &mut Context<Self>) {
        let db_path = self.db_path.clone();
        // The file waiting to open goes in first, so it shows without
        // waiting for the scan of its folder.
        let file = self.open_when_found.as_ref().map(|(f, _)| f.clone());
        self.indexing = true;
        // A picture waiting to open shows before the rest of the library is
        // read: in a library of a few hundred thousand files that read takes
        // longer than the picture's decode and the window together.
        let (first_tx, first_rx) = async_channel::bounded(1);
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                let conn = db::open(&db_path)?;
                for p in &add {
                    db::add_source(&conn, p)?;
                }
                if let Some(f) = &file {
                    db::add_file(&conn, f)?;
                    if let Some(e) = db::visible_item(&conn, f)?.filter(|e| e.kind == Kind::Image) {
                        let sources = db::sources(&conn)?;
                        let index = Index::build(&sources, vec![e]);
                        let _ = first_tx.send((sources, index, db::favorites(&conn)?, db::excluded(&conn)?)).await;
                    }
                }
                drop(first_tx);
                let sources = db::sources(&conn)?;
                let index = Index::build(&sources, db::visible_items(&conn)?);
                let watch = db::watch(&conn)?;
                let heat = db::heat(&conn)?;
                let ratings = db::ratings(&conn)?;
                let taken = db::taken(&conn)?;
                let shapes = db::shapes(&conn)?;
                let layouts = db::layouts(&conn)?;
                let shifts = db::shifts(&conn)?;
                let bookmarks = db::bookmarks(&conn)?;
                crate::turn::load(db::turns(&conn)?);
                Ok::<_, anyhow::Error>(crate::library::Snapshot {
                    sources,
                    index,
                    favorites: db::favorites(&conn)?,
                    excluded: db::excluded(&conn)?,
                    hidden: db::hidden_items(&conn)?,
                    watch,
                    heat,
                    ratings,
                    taken,
                    shapes,
                    layouts,
                    shifts,
                    bookmarks,
                })
            });
            // Closed without a message when there is no such picture.
            if let Ok((sources, index, favs, excluded)) = first_rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if this.open_when_found.is_some() {
                        this.replace_library(|lib| lib.replace(sources, index, favs, excluded), cx);
                    }
                });
            }
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                let first = !std::mem::replace(&mut this.loaded, true);
                this.indexing = false;
                match read {
                    Ok(snapshot) => {
                        if first && snapshot.sources.is_empty() {
                            this.screen = Screen::Onboarding;
                            this.restore = None;
                        }
                        this.replace_library(|lib| lib.apply(snapshot), cx);
                        this.restore_panes(cx);
                        this.watch_sources(cx);
                        this.rescan(cx);
                    }
                    Err(e) => {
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
        let watch_ready = self.watch.as_ref().map(watch::Watch::ready);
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
                    for src in &sources {
                        let s = db::sync_source(&mut conn, src)?;
                        total.added += s.added;
                        total.changed += s.changed;
                        total.missing += s.missing;
                        total.changed_ids.extend(s.changed_ids);
                        if let Some(issue) = SourceIssue::of(&src.path, s.unreadable) {
                            issues.insert(src.id, issue);
                        }
                    }
                    let index = if total.is_empty() && !stale {
                        None
                    } else {
                        Some(Index::build(&sources, db::visible_items(&conn)?))
                    };
                    Ok::<_, anyhow::Error>((total, index, issues))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.indexing = false;
                match synced {
                    Ok((total, index, issues)) => {
                        // Edited files: their date taken is read again, and
                        // a video's length too; where the user stopped in
                        // it and its watch profile belonged to the old one.
                        if !total.changed_ids.is_empty() {
                            log::info!("rescan: {} file(s) changed", total.changed_ids.len());
                        }
                        for id in &total.changed_ids {
                            // Its thumbnails too: one rewritten within the
                            // same second at the same size has the same
                            // name in the cache, and the old picture would
                            // be shown for it.
                            if let Some(e) = this.lib.find_id(*id).map(|i| &this.lib.entries[i]) {
                                crate::thumb::forget(e);
                            }
                            this.lib.taken.remove(id);
                            this.lib.shapes.remove(id);
                            this.lib.watch.remove(id);
                            this.lib.heat.remove(id);
                            this.watch_unsaved.remove(id);
                            this.heat_unsaved.remove(id);
                            this.probe_failed.remove(id);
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
                            (this.lib.source_issues.get(&s.id) != Some(&issue))
                                .then(|| issue.note(crate::grid::source_name(s)))
                        });
                        this.lib.source_issues = issues;
                        if let Some(note) = new_issue {
                            this.flash_note(note, cx);
                        } else if total.added + total.missing > 0 {
                            let note = i18n::tf(
                                "status.rescan",
                                &[("added", total.added.to_string()), ("gone", total.missing.to_string())],
                            );
                            this.flash_note(note, cx);
                        }
                        // The sources may have changed while this ran; the
                        // queued rescan then reads them again.
                        if let Some(index) = index {
                            if this.rescan_again {
                                this.index_stale = true;
                            } else {
                                this.index_stale = false;
                                this.replace_library(|lib| lib.set_index(index), cx);
                            }
                        }
                    }
                    Err(e) => this.sync_note = Some(i18n::tf("status.rescan_error", &[("error", format!("{e:#}"))])),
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
        self.watch = None;
        if dirs.is_empty() {
            return;
        }
        let (watch, changed) = watch::Watch::start(dirs);
        self.watch = Some(watch);
        cx.spawn(async move |this, cx| {
            while changed.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.rescan(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads, in the background, the Finder tags of the folders the sidebar
    /// lists. A request while a pass runs queues one more.
    pub(crate) fn read_folder_tags(&mut self, cx: &mut Context<Self>) {
        if !cfg!(target_os = "macos") {
            return;
        }
        if self.reading_tags {
            self.tags_again = true;
            return;
        }
        self.reading_tags = true;
        let folders: Vec<PathBuf> = self
            .lib
            .sources
            .iter()
            .map(|s| s.path.clone())
            .chain(self.lib.side_folders.iter().flatten().map(|f| f.path.clone()))
            .collect();
        cx.spawn(async move |this, cx| {
            let tags = cx.background_executor().spawn(async move { crate::finder_tags::of_folders(&folders) }).await;
            let _ = this.update(cx, |this, cx| {
                this.reading_tags = false;
                // The queued pass reads what changed while this one ran.
                if std::mem::take(&mut this.tags_again) {
                    this.read_folder_tags(cx);
                } else {
                    this.lib.folder_tags = tags;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Opens the tag colors menu for the folder `dir` at `at`.
    pub(crate) fn open_tag_menu(&mut self, dir: PathBuf, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.close_menus();
        self.tag_menu = Some((dir, at));
        cx.notify();
    }

    /// Puts the Finder tag of `color` on the folder `dir`, or takes it off.
    pub(crate) fn set_folder_tag(
        &mut self,
        dir: PathBuf,
        color: crate::finder_tags::TagColor,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let name = color.standard_name();
        cx.spawn(async move |this, cx| {
            let written = cx
                .background_executor()
                .spawn({
                    let dir = dir.clone();
                    async move { crate::finder_tags::set_tag(&dir, color, &name, on) }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = written {
                    log::warn!("could not change the Finder tags of {}: {e}", dir.display());
                    let folder = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy().into_owned();
                    this.flash_note(i18n::tf("status.tags_error", &[("name", folder)]), cx);
                }
                this.read_folder_tags(cx);
            });
        })
        .detach();
    }

    /// Applies `update` to the library. The selection and the panes keep
    /// pointing at the same files.
    pub(crate) fn replace_library(&mut self, update: impl FnOnce(&mut Library), cx: &mut Context<Self>) {
        self.hover_tile(None, 0, cx);
        let old_current: Vec<Option<PathBuf>> = self.panes.iter().map(|p| self.current_path(p)).collect();
        // The file each pane is on, as it was, to tell one written over.
        let old_wanted: Vec<Option<crate::media::Entry>> =
            self.panes.iter().map(|p| p.current().and_then(|i| self.lib.entries.get(i)).cloned()).collect();
        let old_items: Vec<Option<Vec<PathBuf>>> = self
            .panes
            .iter()
            .map(|p| p.listed.then(|| p.items.iter().filter_map(|&k| self.lib.path(k)).map(PathBuf::from).collect()))
            .collect();
        let old_selected = self.selected.and_then(|i| self.lib.path(i)).map(PathBuf::from);
        // The tile at the top of the grid, so a rescan landing mid-scroll
        // (Page Down through a folder still being read) leaves the view
        // where it was instead of back at the top.
        let old_top = self.anchor_at(1.0, 0.0).and_then(|(i, frac, _)| Some((self.lib.path(i)?.to_path_buf(), frac)));
        let old_scroll = self.scroll_top();
        let old = self.lib.entries.clone();
        update(&mut self.lib);
        if self.resize_anchor.is_none() {
            match old_top.and_then(|(p, frac)| Some((self.lib.find(&p)?, frac))) {
                Some((i, frac)) => self.resize_anchor = Some((i, frac, 0.0)),
                None => self.scroll_keep = Some(old_scroll),
            }
        }
        // Thumbnails follow their files to their new places; a file that
        // changed on disk gets a new one.
        let lib = &self.lib;
        drop_images(
            self.thumbs.remap(|i| {
                let e = &old[i];
                let k = lib.find(&e.path)?;
                lib.entries[k].same_version(e).then_some(k)
            }),
            cx,
        );
        self.selected = old_selected.and_then(|p| self.lib.find(&p));
        let found = self.open_when_found.as_ref().and_then(|(f, ix)| Some((self.lib.find(f)?, *ix)));
        let showed_something = old_current.iter().any(Option::is_some);
        for (ix, ((current, kept), wanted)) in old_current.into_iter().zip(old_items).zip(old_wanted).enumerate() {
            let shown = self.panes[ix].shown.and_then(|i| old.get(i)).cloned();
            drop_images(self.panes[ix].clear_ready(), cx);
            let kept = kept.map(|paths| paths.iter().filter_map(|p| self.lib.find(p)).collect());
            let moved = self.refresh_pane_items(ix, current, kept);
            let p = &mut self.panes[ix];
            // Its last file went (the other panes may still show theirs):
            // the pane is empty, not left on that file's picture.
            if p.source.is_some() && p.items.is_empty() {
                let gone = p.take_images();
                p.video = None;
                p.source = None;
                drop_images(gone, cx);
                continue;
            }
            p.shown = shown.as_ref().and_then(|e| self.lib.find(&e.path));
            // The info panel's details follow their file to its new place;
            // left at the old one, another file there showed them.
            p.info = p.info.take().and_then(|(i, info)| {
                let was = old.get(i)?;
                let k = self.lib.find(&was.path)?;
                self.lib.entries[k].same_version(was).then_some((k, info))
            });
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
            if moved || repaired || (rewritten && p.shown == p.current()) {
                self.reload_current(ix, cx);
            } else if p.shown.is_some() {
                self.prefetch(ix, cx);
            }
        }
        self.recompute_shown();
        // Every file the viewer showed went and nothing took its place (its
        // folder is empty now): the library, not a pane loading forever.
        if self.screen == Screen::Split
            && showed_something
            && found.is_none()
            && self.panes.iter().all(|p| p.current().is_none())
        {
            self.go_browse(None, cx);
        }
        self.probe_durations(cx);
        self.read_taken(cx);
        self.read_shapes(cx);
        self.count_pages(cx);
        self.read_folder_tags(cx);
        if let Some((i, ix)) = found {
            self.open_when_found = None;
            self.play_file(ix.min(self.panes.len() - 1), i, cx);
        }
        cx.notify();
    }
}
