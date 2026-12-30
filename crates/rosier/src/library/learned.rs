//! What is read from the files themselves, and what is known of the folders.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::{Counts, KindFilter, Library, SideFolder, Source, SourceIssue};
use crate::entries::Entries;
use crate::folder_colors::Color;

impl Library {
    pub fn entries(&self) -> &Entries {
        &self.entries
    }

    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// The library folder with the number `id`.
    pub fn source(&self, id: i64) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == id)
    }

    /// Whether `dir` is a folder that was added to the library.
    pub fn is_source(&self, dir: &Path) -> bool {
        self.sources.iter().any(|s| s.path == dir)
    }

    /// The library folder `path` is in, by its place in `sources`.
    pub fn source_of(&self, path: &Path) -> Option<usize> {
        crate::db::source_of(&self.sources, path)
    }

    /// Whether the library holds the file at `path`, or the book it is a page of.
    pub fn holds(&self, path: &Path) -> bool {
        super::held_by(&self.sources, &self.excluded, path)
    }

    /// The folders hidden from the library.
    pub fn excluded(&self) -> &[PathBuf] {
        &self.excluded
    }

    /// The folders under each library folder, at every depth.
    pub fn side_folders(&self) -> &[Vec<SideFolder>] {
        &self.side_folders
    }

    /// How many files of `kind` the library folder at `si` has.
    pub fn count_in_source(&self, si: usize, kind: KindFilter) -> usize {
        self.source_counts.get(si).map_or(0, |c: &Counts| c.of(kind))
    }

    /// How many files of `kind` all library folders have.
    pub fn count_in_sources(&self, kind: KindFilter) -> usize {
        self.source_counts.iter().map(|c| c.of(kind)).sum()
    }

    /// The library folders the last scan could not read in full, by their number.
    pub fn source_issues(&self) -> &HashMap<i64, SourceIssue> {
        &self.source_issues
    }

    pub fn found_issues(&mut self, issues: HashMap<i64, SourceIssue>) {
        self.source_issues = issues;
    }

    /// When the picture with the number `id` was taken, if its file says so.
    pub fn taken(&self, id: i64) -> Option<i64> {
        self.taken.get(&id).copied().filter(|&t| t != 0)
    }

    /// Takes note of when the picture was taken (0: no date in the file).
    pub fn learn_taken(&mut self, id: i64, at: i64) {
        self.taken.insert(id, at);
    }

    /// Takes note of what the search compares of a picture's prompt (empty: it has none).
    pub fn learn_prompt(&mut self, id: i64, text: String) {
        self.learned.insert(id);
        self.prompts.insert(id, text.into());
    }

    pub fn forget_prompts(&mut self) {
        self.learned.extend(self.prompts.keys());
        self.prompts = HashMap::default();
    }

    /// Takes note of the width and height in a picture's header.
    pub fn learn_size(&mut self, id: i64, wh: (u32, u32)) {
        self.learned.insert(id);
        self.shapes.insert(id, wh);
    }

    /// The same, where a thumbnail may have told it meanwhile. A header that did not say leaves that.
    pub fn learn_size_too(&mut self, id: i64, wh: (u32, u32)) {
        self.learned.insert(id);
        let known = self.shapes.entry(id).or_insert(wh);
        if wh.0 > 0 {
            *known = wh;
        }
    }

    /// Whether the prompt or the shape of file `i` changed since the lists were last made. It may
    /// belong to others now.
    pub fn learned_of(&self, i: crate::entries::EntryIx) -> bool {
        self.entries.get(i).is_some_and(|e| self.learned.contains(&e.id))
    }

    /// Notes that the lists were made with all that is known.
    pub fn listed_learned(&mut self) {
        self.learned = HashSet::new();
    }

    /// Whether the colors of the folder `dir` were read.
    pub fn knows_colors_of(&self, dir: &Path) -> bool {
        self.folder_colors.contains_key(dir)
    }

    pub fn learn_colors(&mut self, colors: impl IntoIterator<Item = (PathBuf, Vec<Color>)>) {
        self.folder_colors.extend(colors);
    }

    /// Forgets the colors of all folders but those `listed`.
    pub fn keep_colors_of(&mut self, listed: &HashSet<PathBuf>) {
        self.folder_colors.retain(|folder, _| listed.contains(folder));
    }
}
