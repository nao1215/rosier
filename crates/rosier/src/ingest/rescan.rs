//! Reading the library's folders again, off the window's thread, and showing
//! what changed.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use gpui::Context;

use super::Ingest;
use crate::app::Rosier;
use crate::entries::{Entries, EntryIx};
use crate::home::Home;
use crate::jobs;
use crate::library::{Fresh, Index, Library, ListOf, Looked, Scope, SourceIssue};
use crate::record::Record;
use crate::saver::{Moment, UpTo};
use crate::viewer::routes::{Following, scope_renamed};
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
    /// The hidden folders of the list on screen.
    hidden: Vec<PathBuf>,
    /// The folders added here in private mode.
    own: Vec<PathBuf>,
    away: Option<watch::Away>,
    /// Says when it saw the database.
    saved: Arc<UpTo>,
}

/// What a read of the folders found.
struct ReadBack {
    total: db::SyncStats,
    /// When it looked at the database, after it had written all it found.
    moment: Moment,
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

/// How long after a scan that was overtaken each time it is made again.
const OVERTAKEN_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);

fn same_sources(a: &[db::Source], b: &[db::Source]) -> bool {
    a.iter().map(|s| (s.id, &s.path)).eq(b.iter().map(|s| (s.id, &s.path)))
}

fn rescan_error(e: &anyhow::Error) -> String {
    i18n::tf("status.rescan_error", &[("error", format!("{e:#}"))])
}

impl ReadAgain {
    fn read(self) -> anyhow::Result<ReadBack> {
        let ReadAgain { db_path, sources, only, stale, shown, looked, entries, hidden: was_hidden, own, away, saved } =
            self;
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
        // All that follows is from one moment. A folder it adds in private mode in between would
        // show.
        let conn = conn.unchecked_transaction()?;
        let (moment, stamp) = saved.while_at(|| db::stamp(&conn));
        let stamp = stamp?;
        let elsewhere = db::private_elsewhere(&conn, &own)?;
        let hidden = db::excluded_here(&conn, &elsewhere)?;
        let index = if total.is_empty() && !stale && shown == Some(stamp) && hidden == was_hidden {
            None
        } else {
            // A folder looked at that a library folder holds now
            // was read by this scan, so its files are the library's.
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
        let now = super::library::shown_sources(&conn, &elsewhere)?;
        let other_sources = (!same_sources(&now, &sources)).then_some(now);
        Ok(ReadBack { total, moment, index, issues, other_sources, failed })
    }
}

/// Keeps the reads of the library and the scans of its folders in order.
#[derive(Default)]
pub(super) struct IndexReads {
    /// The number of the read or scan on screen, in the order in which they looked at the database.
    pub(super) latest: u64,
    /// Another rescan was asked for while one ran.
    pub(super) again: bool,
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
    /// The folders that were renamed since the list on screen was read, as each scan found them. The
    /// panes have the new names, and the list that has them was put off.
    renamed: Vec<Vec<(PathBuf, PathBuf)>>,
}

impl Ingest {
    /// `list` with its folder as the library on screen has it.
    pub(crate) fn as_on_screen(&self, list: &ListOf) -> ListOf {
        let mut list = list.clone();
        for renamed in self.index.renamed.iter().rev() {
            let back: Vec<_> = renamed.iter().map(|(from, to)| (to.clone(), from.clone())).collect();
            scope_renamed(&mut list.scope, &back);
        }
        list
    }

    /// Lets go of the names that `lib`, just put on screen, has. One read before the folders were
    /// renamed has the old ones still.
    pub(crate) fn names_on_screen(&mut self, lib: &Library) {
        self.index
            .renamed
            .retain(|renamed| renamed.iter().any(|(from, to)| lib.holds_folder(from) && !lib.holds_folder(to)));
    }
}

impl crate::viewer::Viewer {
    /// Reads the details in an open info panel again when their file was edited.
    fn read_info_of_edited(&mut self, lib: &Library, changed: &[i64], cx: &mut Context<Rosier>) {
        let edited = |i: EntryIx| lib.entries().get(i).is_some_and(|e| changed.contains(&e.id));
        for ix in self.panes.forget_info_of(edited) {
            if self.details.info_open() {
                self.details.read_info(&self.panes[ix], lib, cx);
            }
        }
    }
}

impl Ingest {
    /// Begins the rescan that was asked for while something was read, once nothing is.
    pub(super) fn rescan_if_asked(
        &mut self,
        lib: &Library,
        record: &mut Record,
        home: &Home,
        cx: &mut Context<Rosier>,
    ) {
        if !self.is_reading(record.reads_library()) && std::mem::take(&mut self.index.again) {
            self.rescan(lib, record, home, cx);
        }
    }

    /// Rescans every source in the background and refreshes the library if
    /// anything changed on disk. A request while a scan runs queues one more.
    pub(crate) fn rescan(&mut self, lib: &Library, record: &mut Record, home: &Home, cx: &mut Context<Rosier>) {
        if crate::probe::holds_rescans() {
            return;
        }
        if self.is_reading(record.reads_library()) {
            self.index.again = true;
            return;
        }
        self.scanning = true;
        // The status bar says folders are being checked (it may be a while).
        cx.notify();
        let before =
            Before { sources: lib.sources().to_vec(), looked: self.looked.clone(), excluded: lib.excluded().to_vec() };
        let sources = &before.sources;
        // Folders just added show before the others are read again, which may be long
        // or on a drive that sleeps.
        let added = std::mem::take(&mut self.index.added);
        let new: HashSet<i64> = sources.iter().filter(|s| added.contains(&s.path)).map(|s| s.id).collect();
        let only = (!new.is_empty() && new.len() < sources.len()).then_some(new);
        self.index.again = only.is_some();
        let gate = crate::probe::gate(if only.is_some() { "new folders" } else { "folders" });
        let again = ReadAgain {
            db_path: home.db().to_path_buf(),
            sources: sources.clone(),
            only: only.clone(),
            stale: self.index.stale,
            shown: self.index.stamp,
            looked: before.looked.clone(),
            entries: lib.entries().clone(),
            hidden: lib.excluded().to_vec(),
            own: record.private_mut().files_mut().added().to_vec(),
            away: self.watch.as_ref().map(watch::Watch::away),
            saved: record.given().saved(),
        };
        // The read of all that follows finds what changes meanwhile.
        let watch_ready = self.watch.as_ref().filter(|_| only.is_none()).map(watch::Watch::ready);
        let read = async move {
            // A change made while the folders were still being registered
            // would be missed if the scan had already passed it.
            if let Some(ready) = watch_ready {
                let _ = ready.recv().await;
            }
            again.read()
        };
        jobs::run(cx, gate.hold(read), move |this: &mut Rosier, read, cx| {
            this.base.ingest.scanning = false;
            match read {
                Ok(mut back) => {
                    // A folder that kept changing while it was scanned is scanned again once
                    // that may have stopped.
                    if back.total.overtaken {
                        jobs::repeat(cx, OVERTAKEN_AGAIN, |this: &mut Rosier, cx| {
                            this.base.ingest.rescan(&this.base.lib, &mut this.base.record, &this.base.home, cx);
                            None
                        });
                    }
                    if let Some(read) = only {
                        // The others are as they were found last.
                        let others = this.base.lib.source_issues().iter().filter(|(id, _)| !read.contains(id));
                        back.issues.extend(others.map(|(id, issue)| (*id, *issue)));
                    }
                    this.show_read_back(back, &before, cx);
                }
                Err(e) => {
                    // Folders read before it failed are saved: the next
                    // rescan finds nothing new in them, so it reads the
                    // whole list again.
                    this.base.ingest.index.stale = true;
                    this.base.ingest.say(rescan_error(&e));
                }
            }
            this.base.ingest.rescan_if_asked(&this.base.lib, &mut this.base.record, &this.base.home, cx);
            cx.notify();
        });
    }
}

impl Rosier {
    /// Shows the files a read of the folders listed, unless a later one has to.
    /// `same_sources` says that the library has the folders it read, `wrote` that it changed the
    /// database, and `moment` when it saw all of that there. Returns whether it shows them.
    fn take_index(
        &mut self,
        index: Option<(Index, db::Stamp, Vec<PathBuf>)>,
        before: &Before,
        (same_sources, wrote, moment): (bool, bool, Moment),
        following: Option<Following>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Before { sources, looked, excluded } = before;
        // A file was opened from outside while the read ran. This
        // list lacks its folder, and the next one has it. Or a folder was hidden or
        // shown again.
        if !looked.covers(&self.base.ingest.looked) || *excluded != self.base.lib.excluded() {
            self.base.ingest.index.stale = true;
            self.base.ingest.index.again = true;
        } else if let Some((index, stamp, hidden)) = index {
            if self.base.ingest.index.again && !same_sources {
                self.base.ingest.index.stale = true;
            } else {
                self.base.ingest.index.stale = false;
                if self.base.ingest.index.stamp.replace(stamp) != Some(stamp) || wrote {
                    self.base.ingest.index.latest = moment.nth;
                }
                // Files that the library has now are no longer among those only looked at.
                self.base.ingest.looked = self.base.ingest.looked.without_held(sources, &hidden);
                // One renamed in case only has another path now.
                // Those of a folder added since that were looked at before.
                let early = super::library::marks_on_looked_at(&self.base.lib, self.base.record.private());
                super::library::let_go_of_private(&mut self.base.lib, &early, &index);
                let index = Fresh::Found { index, excluded: hidden };
                self.replace_library(index, following, cx);
                self.marker().mark_again(early, cx);
                return true;
            }
        }
        false
    }

    /// Takes in what a read of the folders found.
    fn show_read_back(&mut self, back: ReadBack, before: &Before, cx: &mut Context<Self>) {
        let sources = &before.sources;
        let ReadBack { mut total, moment, index, issues, other_sources, failed } = back;
        let wrote = !total.is_empty();
        // The list on screen is from a later look at the database, and has all this scan found.
        let past = self.base.ingest.index.latest > moment.nth;
        let index = index.filter(|_| !past);
        // A read already showed the file as it is now, with what was marked in it since.
        let known = |id: i64| {
            let found = index.as_ref().and_then(|(index, ..)| index.by_id(id));
            let now = self.base.lib.find_id(id).and_then(|i| self.base.lib.entries().get(i));
            past || found.zip(now).is_some_and(|(found, now)| found.same_version(now))
        };
        let edited: HashSet<i64> = total.changed_ids.iter().copied().collect();
        total.changed_ids.retain(|&id| !known(id));
        total.replaced_ids.retain(|&id| !known(id));
        if !total.changed_ids.is_empty() {
            log::info!("rescan: {} file(s) changed", total.changed_ids.len());
        }
        // A file read in since under that name may have marks of its own.
        let (lib, gone) = (&self.base.lib, &total.replaced_ids);
        let old = |p: &PathBuf| lib.find(p).is_none_or(|i| gone.contains(&lib.entries()[i].id));
        total.replaced.retain(old);
        total.moved_onto.retain(old);
        // A board does not read the library again, so its pictures have the old names still.
        let for_boards = past.then(|| total.renamed.clone());
        if past {
            // The library shows them by their new names already. What has an old name there is
            // another file.
            total.renamed.retain(|(from, _)| self.base.lib.find(from).is_none());
        }
        // Before anything has the new names, as the library lists by the old ones still.
        let following = (!total.renamed_folders.is_empty()).then(|| self.queues().following());
        self.base.lib.apply_sync(&total);
        self.boards.board_follows(
            &self.base.lib,
            &self.base.record,
            &mut self.base.undo,
            for_boards.as_ref().unwrap_or(&total.renamed),
        );
        for (from, to) in &total.renamed_folders {
            self.base.record.private_mut().files_mut().renamed(from, to);
        }
        self.queues().follow_folders(&total.renamed_folders);
        self.viewer.panes.compared_were_renamed(&total.renamed);
        // A read may show the new file by now, while a pane still plays the old one.
        let lib = &self.base.lib;
        self.viewer.panes.forget_loops_of(|p, i| {
            let id = lib.entries().get(i).map(|e| e.id);
            let old = |id| total.changed_ids.contains(&id) || !crate::pane::plays_listed(lib, p, i);
            id.is_some_and(|id| edited.contains(&id) && old(id))
        });
        self.base.record.forget_files(&total.replaced_ids.iter().chain(&total.changed_ids).copied().collect());
        // A folder that just went missing or unreadable says
        // so, in place of the count of files gone.
        let new_issue = self.base.lib.sources().iter().find_map(|s| {
            let issue = *issues.get(&s.id)?;
            (self.base.lib.source_issues().get(&s.id) != Some(&issue)).then(|| (s.clone(), issue))
        });
        let mut unsaid = None;
        // A folder gone took its watch with it. It is
        // watched and read again once it is back.
        if let Some(w) = &self.base.ingest.watch {
            for s in self.base.lib.sources() {
                if issues.get(&s.id) == Some(&SourceIssue::Missing) {
                    w.lost(&s.path);
                }
            }
        }
        self.base.lib.found_issues(issues);
        // Readable since, with nothing else about it changed.
        if self.base.ingest.reading.failed.try_away_again() {
            self.base.ingest.probe_durations(&self.base.lib, &self.base.home, cx);
            self.base.ingest.read_taken(&self.base.lib, &self.base.home, cx);
            self.queues().read_shapes(cx);
            self.queues().read_prompts(cx);
        }
        if let Some(e) = failed {
            // Over the count of files, which would hide it.
            self.base.ingest.say(rescan_error(&e));
        } else if new_issue.is_some() {
            unsaid = new_issue;
        } else if total.added + total.missing > 0 {
            let note =
                i18n::tf("status.rescan", &[("added", total.added.to_string()), ("gone", total.missing.to_string())]);
            self.base.flash_note(note, cx);
        }
        // The sources changed while self ran (a folder added
        // or taken out): the queued rescan reads them again.
        // Otherwise what self one found shows now, even with
        // another queued: in a library files keep coming
        // into, every scan has the next one queued.
        let same_sources = same_sources(self.base.lib.sources(), sources);
        if !self.take_index(index, before, (same_sources, wrote, moment), following, cx)
            && !past
            && !total.renamed_folders.is_empty()
        {
            self.base.ingest.index.renamed.push(total.renamed_folders);
        }
        // A read of only the new folders tells nothing about the others.
        if !self.base.ingest.index.stale && !self.base.ingest.index.again {
            self.viewer.came_back.forget_files();
        }
        self.viewer.read_info_of_edited(&self.base.lib, &total.changed_ids, cx);
        // A mark for a file in a folder this one does not know was not saved.
        if let Some(now) = other_sources.filter(|_| same_sources) {
            let gone = |dir: &std::path::Path| db::source_of(&now, dir).is_none();
            if matches!(&self.browser.listing().scope, Scope::Folder(dir) if db::source_of(sources, dir).is_some() && gone(dir))
            {
                self.browser.list(Scope::All, self.base.settings.features());
                self.browser.tiles.deselect();
            }
            self.load_library(Vec::new(), cx);
        }
        // With names hidden, by the number it has now.
        if let Some((s, issue)) = unsaid {
            let name = self.base.names().folder_alias(&s.path).unwrap_or_else(|| crate::library::source_name(&s));
            self.base.flash_note(issue.note(name), cx);
        }
    }
}
