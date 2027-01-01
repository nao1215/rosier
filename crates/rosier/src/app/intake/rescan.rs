//! The folders read again, and what the library then shows of them.

use crate::app::Rosier;
use crate::ingest::{Before, ReadBack, let_go_of_private, marks_on_looked_at, rescan_error, same_sources};
use crate::library::{Fresh, Index, Scope};
use crate::names::Names;
use crate::saver::Moment;
use crate::viewer::routes::Following;
use crate::{db, i18n};
use gpui::Context;
use std::collections::HashSet;
use std::path::PathBuf;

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
        let Some((index, hidden)) = self.ingest.settle_index(&self.lib, index, before, (same_sources, wrote, moment))
        else {
            return false;
        };
        // One renamed in case only has another path now.
        // Those of a folder added since that were looked at before.
        let early = marks_on_looked_at(&self.lib, self.record.private());
        let_go_of_private(&mut self.lib, &early, &index);
        let index = Fresh::Found { index, excluded: hidden };
        self.replace_library(index, following, cx);
        super::library::mark_again(self, early, cx);
        true
    }

    /// Takes in what a read of the folders found.
    pub(crate) fn show_read_back(&mut self, back: ReadBack, before: &Before, cx: &mut Context<Self>) {
        let sources = &before.sources;
        let ReadBack { mut total, moment, index, issues, other_sources, failed } = back;
        let wrote = !total.is_empty();
        // The list on screen is from a later look at the database, and has all this scan found.
        let past = self.ingest.shows_later_than(&moment);
        let index = index.filter(|_| !past);
        // A read already showed the file as it is now, with what was marked in it since.
        let known = |id: i64| {
            let found = index.as_ref().and_then(|(index, ..)| index.by_id(id));
            let now = self.lib.find_id(id).and_then(|i| self.lib.entries().get(i));
            past || found.zip(now).is_some_and(|(found, now)| found.same_version(now))
        };
        let edited: HashSet<i64> = total.changed_ids.iter().copied().collect();
        total.changed_ids.retain(|&id| !known(id));
        total.replaced_ids.retain(|&id| !known(id));
        if !total.changed_ids.is_empty() {
            log::info!("rescan: {} file(s) changed", total.changed_ids.len());
        }
        // A file read in since under that name may have marks of its own.
        let (lib, gone) = (&self.lib, &total.replaced_ids);
        let old = |p: &PathBuf| lib.find(p).is_none_or(|i| gone.contains(&lib.entries()[i].id));
        total.replaced.retain(old);
        total.moved_onto.retain(old);
        // A board does not read the library again, so its pictures have the old names still.
        let for_boards = past.then(|| total.renamed.clone());
        if past {
            // The library shows them by their new names already. What has an old name there is
            // another file.
            total.renamed.retain(|(from, _)| self.lib.find(from).is_none());
        }
        // Before anything has the new names, as the library lists by the old ones still.
        let following = (!total.renamed_folders.is_empty()).then(|| self.queues().following());
        self.lib.apply_sync(&total);
        self.boards.board_follows(
            &self.lib,
            &self.record,
            &mut self.undo,
            for_boards.as_ref().unwrap_or(&total.renamed),
        );
        for (from, to) in &total.renamed_folders {
            self.record.private_mut().files_mut().renamed(from, to);
        }
        self.queues().follow_folders(&total.renamed_folders);
        self.viewer.panes.compared_were_renamed(&total.renamed);
        // A read may show the new file by now, while a pane still plays the old one.
        let lib = &self.lib;
        self.viewer.panes.forget_loops_of(|p, i| {
            let id = lib.entries().get(i).map(|e| e.id);
            let old = |id| total.changed_ids.contains(&id) || !crate::pane::plays_listed(lib, p, i);
            id.is_some_and(|id| edited.contains(&id) && old(id))
        });
        self.record.forget_files(&total.replaced_ids.iter().chain(&total.changed_ids).copied().collect());
        // A folder that just went missing or unreadable says
        // so, in place of the count of files gone.
        let new_issue = self.lib.sources().iter().find_map(|s| {
            let issue = *issues.get(&s.id)?;
            (self.lib.source_issues().get(&s.id) != Some(&issue)).then(|| (s.clone(), issue))
        });
        let mut unsaid = None;
        // A folder gone took its watch with it. It is
        // watched and read again once it is back.
        self.ingest.lost_sources(&self.lib, &issues);
        self.lib.found_issues(issues);
        // Readable since, with nothing else about it changed.
        if self.ingest.try_away_again() {
            self.ingest.probe_durations(&self.lib, &self.home, cx);
            self.ingest.read_taken(&self.lib, &self.home, cx);
            self.queues().read_shapes(cx);
            self.queues().read_prompts(cx);
        }
        if let Some(e) = failed {
            // Over the count of files, which would hide it.
            self.ingest.say(rescan_error(&e));
        } else if new_issue.is_some() {
            unsaid = new_issue;
        } else if total.added + total.missing > 0 {
            let note =
                i18n::tf("status.rescan", &[("added", total.added.to_string()), ("gone", total.missing.to_string())]);
            crate::app::flash_note(&mut self.ingest, note, cx);
        }
        // The sources changed while self ran (a folder added
        // or taken out): the queued rescan reads them again.
        // Otherwise what self one found shows now, even with
        // another queued: in a library files keep coming
        // into, every scan has the next one queued.
        let same_sources = same_sources(self.lib.sources(), sources);
        if !self.take_index(index, before, (same_sources, wrote, moment), following, cx)
            && !past
            && !total.renamed_folders.is_empty()
        {
            self.ingest.renamed_meanwhile(total.renamed_folders);
        }
        // A read of only the new folders tells nothing about the others.
        if !self.ingest.reads_again() {
            self.viewer.came_back.forget_files();
        }
        self.viewer.read_info_of_edited(&self.lib, &total.changed_ids, cx);
        // A mark for a file in a folder this one does not know was not saved.
        if let Some(now) = other_sources.filter(|_| same_sources) {
            let gone = |dir: &std::path::Path| db::source_of(&now, dir).is_none();
            if matches!(&self.browser.listing().scope, Scope::Folder(dir) if db::source_of(sources, dir).is_some() && gone(dir))
            {
                self.browser.list(Scope::All, self.settings.features());
                self.browser.tiles.deselect();
            }
            self.load_library(Vec::new(), cx);
        }
        // With names hidden, by the number it has now.
        if let Some((s, issue)) = unsaid {
            let name = Names { lib: &self.lib, settings: &self.settings }
                .folder_alias(&s.path)
                .unwrap_or_else(|| crate::library::source_name(&s));
            crate::app::flash_note(&mut self.ingest, issue.note(name), cx);
        }
    }
}
