//! Reading the library's folders again, off the window's thread, and showing
//! what changed.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::Context;

use super::Rosier;
use crate::entries::{Entries, EntryIx};
use crate::library::{Index, Looked, Scope, SourceIssue};
use crate::{db, i18n, watch};

/// What the folders are read again with.
struct ReadAgain {
    db_path: PathBuf,
    sources: Vec<db::Source>,
    /// Those of them that are read now, when not all are.
    only: Option<HashSet<i64>>,
    /// The list on screen lacks something, whatever this read finds.
    stale: bool,
    /// What the database held when the list on screen was read from it.
    shown: Option<db::Stamp>,
    looked: Looked,
    /// The list on screen.
    entries: Entries,
    /// The folders added here in private mode.
    own: Vec<PathBuf>,
    away: Option<watch::Away>,
}

/// What a read of the folders found.
struct ReadBack {
    total: db::SyncStats,
    /// The new list, with what the database held then. None when it is the one
    /// on screen.
    index: Option<(Index, db::Stamp, Vec<std::path::PathBuf>)>,
    /// The library folders that are not there or partly unreadable.
    issues: HashMap<i64, SourceIssue>,
    /// The library folders, when another rosier added one or took one out.
    other_sources: Option<Vec<db::Source>>,
    /// Why the changes of one could not be saved.
    failed: Option<anyhow::Error>,
}

/// What the library was as a read of its folders began.
struct Before {
    sources: Vec<db::Source>,
    looked: Looked,
    excluded: Vec<PathBuf>,
}

fn same_sources(a: &[db::Source], b: &[db::Source]) -> bool {
    a.iter().map(|s| (s.id, &s.path)).eq(b.iter().map(|s| (s.id, &s.path)))
}

fn rescan_error(e: &anyhow::Error) -> String {
    i18n::tf("status.rescan_error", &[("error", format!("{e:#}"))])
}

impl ReadAgain {
    fn read(self) -> anyhow::Result<ReadBack> {
        let ReadAgain { db_path, sources, only, stale, shown, looked, entries, own, away } = self;
        let mut conn = db::open(&db_path)?;
        let mut total = db::SyncStats::default();
        let mut issues = HashMap::new();
        let mut failed = None;
        // A folder left as an empty mount point is not read,
        // as its files would be taken for gone. Its items stay
        // as they were until the drive is back.
        let away = away.map_or_default(|a| a.dirs());
        for src in sources.iter().filter(|s| only.as_ref().is_none_or(|ids| ids.contains(&s.id))) {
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
            let elsewhere = db::private_elsewhere(&conn, &own)?;
            let hidden = db::excluded_here(&conn, &elsewhere)?;
            let looking = looked.without_held(&sources, &hidden);
            let mut items = db::visible_items(&conn)?;
            items.retain(|e| !elsewhere.iter().any(|d| e.path.starts_with(d)));
            crate::library::add_found_by_another(&mut total, &entries, &items, || db::marked(&conn))?;
            let index = Index::build(&sources, crate::library::with_visit(items, looking.entries()));
            Some((index, stamp, hidden))
        };
        // An edited file's thumbnails: one rewritten within the
        // same second at the same size has the same name in the
        // cache, and the old picture would be shown for it. Here
        // and not where the result arrives, as each file has 24
        // names to delete.
        if !total.changed_ids.is_empty() {
            let edited: HashSet<i64> = total.changed_ids.iter().copied().collect();
            entries.iter().filter(|e| edited.contains(&e.id)).for_each(crate::thumb::forget);
        }
        crate::thumb::forget_all(std::mem::take(&mut total.gone));
        let now = super::library::shown_sources(&conn, &db::private_elsewhere(&conn, &own)?)?;
        let other_sources = (!same_sources(&now, &sources)).then_some(now);
        Ok(ReadBack { total, index, issues, other_sources, failed })
    }
}

/// Keeps the reads of the library and the scans of its folders in order.
#[derive(Default)]
pub(crate) struct IndexReads {
    /// How many reads of the library began, and which of them is the latest shown.
    pub(super) begun: u64,
    pub(super) latest: u64,
    /// Another rescan was asked for while one ran.
    pub(crate) again: bool,
    /// The folders added since the library's were read, which the next read begins with.
    pub(super) added: Vec<PathBuf>,
    /// A rescan wrote changes to the database but left the library as it was.
    ///
    /// The sources changed while it ran and another rescan was queued. That one
    /// must rebuild the library even when it finds nothing new on disk.
    stale: bool,
    /// The index as the library was last read from it. It differs from the
    /// database once another rosier has put in what it found.
    pub(super) stamp: Option<crate::db::Stamp>,
}

impl Rosier {
    /// Rescans every source in the background and refreshes the library if
    /// anything changed on disk. A request while a scan runs queues one more.
    pub(crate) fn rescan(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        if self.hold_rescans {
            return;
        }
        if self.ingest.indexing {
            self.ingest.index.again = true;
            return;
        }
        self.ingest.indexing = true;
        // The status bar says folders are being checked (it may be a while).
        cx.notify();
        let before = Before {
            sources: self.lib.sources.clone(),
            looked: self.ingest.looked.clone(),
            excluded: self.lib.excluded.clone(),
        };
        let sources = &before.sources;
        // Folders just added show before the others are read again, which may be long
        // or on a drive that sleeps.
        let added = std::mem::take(&mut self.ingest.index.added);
        let new: HashSet<i64> = sources.iter().filter(|s| added.contains(&s.path)).map(|s| s.id).collect();
        let only = (!new.is_empty() && new.len() < sources.len()).then_some(new);
        self.ingest.index.again |= only.is_some();
        let gate = self.gate(if only.is_some() { "new folders" } else { "folders" });
        let again = ReadAgain {
            db_path: self.saver.db_path.clone(),
            sources: sources.clone(),
            only: only.clone(),
            stale: self.ingest.index.stale,
            shown: self.ingest.index.stamp,
            looked: before.looked.clone(),
            entries: self.lib.entries.clone(),
            own: self.ingest.private_files.added().to_vec(),
            away: self.ingest.watch.as_ref().map(watch::Watch::away),
        };
        // The read of all that follows finds what changes meanwhile.
        let watch_ready = self.ingest.watch.as_ref().filter(|_| only.is_none()).map(watch::Watch::ready);
        cx.spawn(async move |this, cx| {
            // A change made while the folders were still being registered
            // would be missed if the scan had already passed it.
            if let Some(ready) = watch_ready {
                let _ = ready.recv().await;
            }
            let read = cx.background_executor().spawn(async move { again.read() }).await;
            gate.pass().await;
            let _ = this.update(cx, |this, cx| {
                this.ingest.indexing = false;
                match read {
                    Ok(mut back) => {
                        if let Some(read) = only {
                            // The others are as they were found last.
                            let others = this.lib.source_issues.iter().filter(|(id, _)| !read.contains(id));
                            back.issues.extend(others.map(|(id, issue)| (*id, *issue)));
                        }
                        this.show_read_back(back, &before, cx);
                    }
                    Err(e) => {
                        // Folders read before it failed are saved: the next
                        // rescan finds nothing new in them, so it reads the
                        // whole list again.
                        this.ingest.index.stale = true;
                        this.ingest.sync_note = Some(rescan_error(&e));
                    }
                }
                if std::mem::take(&mut this.ingest.index.again) {
                    this.rescan(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Shows the files a read of the folders listed, unless a later one has to.
    /// `same_sources` says that the library has the folders it read.
    fn take_index(
        &mut self,
        index: Option<(Index, db::Stamp, Vec<PathBuf>)>,
        before: &Before,
        same_sources: bool,
        cx: &mut Context<Self>,
    ) {
        let Before { sources, looked, excluded } = before;
        // A file was opened from outside while the read ran. This
        // list lacks its folder, and the next one has it. Or a folder was hidden or
        // shown again.
        if !looked.covers(&self.ingest.looked) || *excluded != self.lib.excluded {
            self.ingest.index.stale = true;
            self.ingest.index.again = true;
        } else if let Some((index, stamp, hidden)) = index {
            if self.ingest.index.again && !same_sources {
                self.ingest.index.stale = true;
            } else {
                self.ingest.index.stale = false;
                self.ingest.index.stamp = Some(stamp);
                self.ingest.looked = self.ingest.looked.without_held(sources, &hidden);
                let index = |lib: &mut crate::library::Library| {
                    // One renamed in case only has another path now.
                    lib.excluded = hidden;
                    lib.set_index(index);
                };
                // Those of a folder added since that were looked at before.
                let early = self.marks_on_looked_at();
                self.replace_library(index, cx);
                self.mark_again(early, cx);
            }
        }
    }

    /// Reads the details in an open info panel again when their file was edited.
    fn read_info_of_edited(&mut self, changed: &[i64], cx: &mut Context<Self>) {
        let edited = |i: EntryIx| self.lib.entries.get(i).is_some_and(|e| changed.contains(&e.id));
        let stale: Vec<usize> = (0..self.viewer.panes.len())
            .filter(|&ix| self.viewer.panes[ix].info.as_ref().is_some_and(|(i, _)| edited(*i)))
            .collect();
        for ix in stale {
            self.viewer.panes[ix].info = None;
            if self.viewer.show_info {
                self.read_info(ix, cx);
            }
        }
    }

    /// Takes in what a read of the folders found.
    fn show_read_back(&mut self, back: ReadBack, before: &Before, cx: &mut Context<Self>) {
        let sources = &before.sources;
        let ReadBack { mut total, index, issues, other_sources, failed } = back;
        if !total.changed_ids.is_empty() {
            log::info!("rescan: {} file(s) changed", total.changed_ids.len());
        }
        // A file read in since under that name may have marks of its own.
        let (lib, gone) = (&self.lib, &total.replaced_ids);
        let old = |p: &PathBuf| lib.find(p).is_none_or(|i| gone.contains(&lib.entries[i].id));
        total.replaced.retain(old);
        total.moved_onto.retain(old);
        self.lib.apply_sync(&total);
        self.board_follows(&total.renamed);
        if let Some(hidden) = &mut self.browser.just_hidden {
            hidden.renamed(&total.renamed);
        }
        for (from, to) in &total.renamed_folders {
            self.ingest.private_files.renamed(from, to);
        }
        self.follow_folders(&total.renamed_folders);
        for p in self.viewer.panes.iter_mut().chain(self.viewer.set_aside.values_mut().map(|a| &mut a.pane)) {
            if let Some(compared) = &mut p.compared
                && let Some((_, to)) = total.renamed.iter().find(|(from, _)| compared.is_of(from))
            {
                compared.path.clone_from(to);
            }
        }
        // The A and B marks were in the video written over.
        for p in &mut self.viewer.panes {
            let id = p.current().and_then(|i| self.lib.entries.get(i)).map(|e| e.id);
            // One still being written may be the same video (see
            // `follow_a_growing_file`).
            let grows = p.video_tail.is_some();
            p.ab_off.take_if(|_| !grows && id.is_some_and(|id| total.changed_ids.contains(&id)));
        }
        self.saver.unsaved.forget(&total.replaced_ids.iter().chain(&total.changed_ids).copied().collect());
        // A folder that just went missing or unreadable says
        // so, in place of the count of files gone.
        let new_issue = self.lib.sources.iter().find_map(|s| {
            let issue = *issues.get(&s.id)?;
            (self.lib.source_issues.get(&s.id) != Some(&issue)).then(|| (s.clone(), issue))
        });
        let mut unsaid = None;
        // A folder gone took its watch with it. It is
        // watched and read again once it is back.
        if let Some(w) = &self.ingest.watch {
            for s in &self.lib.sources {
                if issues.get(&s.id) == Some(&SourceIssue::Missing) {
                    w.lost(&s.path);
                }
            }
        }
        self.lib.source_issues = issues;
        // Readable since, with nothing else about it changed.
        if self.ingest.reading.failed.try_away_again() {
            self.probe_durations(cx);
            self.read_taken(cx);
            self.read_shapes(cx);
            self.read_prompts(cx);
        }
        if let Some(e) = failed {
            // Over the count of files, which would hide it.
            self.ingest.sync_note = Some(rescan_error(&e));
        } else if new_issue.is_some() {
            unsaid = new_issue;
        } else if total.added + total.missing > 0 {
            let note =
                i18n::tf("status.rescan", &[("added", total.added.to_string()), ("gone", total.missing.to_string())]);
            self.flash_note(note, cx);
        }
        // The sources changed while self ran (a folder added
        // or taken out): the queued rescan reads them again.
        // Otherwise what self one found shows now, even with
        // another queued: in a library files keep coming
        // into, every scan has the next one queued.
        let same_sources = same_sources(&self.lib.sources, sources);
        self.take_index(index, before, same_sources, cx);
        self.read_info_of_edited(&total.changed_ids, cx);
        // A mark for a file in a folder this one does not know was not saved.
        if let Some(now) = other_sources.filter(|_| same_sources) {
            let gone = |dir: &std::path::Path| db::source_of(&now, dir).is_none();
            if matches!(&self.browser.scope, Scope::Folder(dir) if db::source_of(sources, dir).is_some() && gone(dir)) {
                self.browser.scope = Scope::All;
                self.browser.selected = None;
            }
            self.load_library(Vec::new(), cx);
        }
        // With names hidden, by the number it has now.
        if let Some((s, issue)) = unsaid {
            let name = self.folder_alias(&s.path).unwrap_or_else(|| crate::library::source_name(&s));
            self.flash_note(issue.note(name), cx);
        }
    }
}
