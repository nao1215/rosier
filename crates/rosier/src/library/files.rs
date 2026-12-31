//! The files the library lists, by their numbers, with their folders.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::index::tree_cmp;
use super::{Counts, KindFilter, SideFolder, SourceIssue, kept};
use crate::db::Source;
use crate::entries::{Entries, EntryIx};
use rosier_media::media::{self, Entry, Kind};

/// The files the library lists, by their numbers, with their folders.
#[derive(Default)]
pub struct Files {
    pub(super) sources: Vec<Source>,
    pub(super) entries: Entries,
    pub(super) id_index: HashMap<i64, EntryIx>,
    pub(super) dirs: HashMap<PathBuf, Vec<EntryIx>>,
    /// Folders hidden from the library (and their subfolders).
    pub(super) excluded: Vec<PathBuf>,
    /// Files per source, for the sidebar. `side_folders` holds the folders
    /// under each at every depth.
    pub(super) source_counts: Vec<Counts>,
    pub(super) side_folders: Vec<Vec<SideFolder>>,
    /// Sources the last scan could not read in full, by source id.
    pub(super) source_issues: HashMap<i64, SourceIssue>,
    /// Each entry's path as the search compares it.
    pub(super) keys: Arc<Vec<Box<str>>>,
}

impl Files {
    /// Adds entry `i` to the sidebar counts, or takes it off. A file only looked at is not counted.
    pub(super) fn count(&mut self, i: EntryIx, add: bool) {
        let e = &self.entries[i];
        if !kept(e.id) {
            return;
        }
        let Some(si) = crate::db::source_of(&self.sources, &e.path) else {
            return;
        };
        let update = |c: &mut Counts| if add { c.add(e.kind) } else { c.remove(e.kind) };
        if let Some(c) = self.source_counts.get_mut(si) {
            update(c);
        }
        let source = self.sources[si].path.as_path();
        if let Some(folders) = self.side_folders.get_mut(si) {
            for dir in e.path.ancestors().skip(1).take_while(|d| *d != source) {
                if let Ok(k) = folders.binary_search_by(|f| tree_cmp(&f.path, dir)) {
                    update(&mut folders[k].count);
                }
            }
        }
    }

    /// The folders of source `si` the sidebar lists, each with its place in
    /// `side_folders[si]`. The subfolders of a folder not in `open` stay out.
    pub fn listed_folders(&self, si: usize, open: &HashSet<PathBuf>) -> Vec<(usize, &SideFolder)> {
        let mut closed_depth: Option<usize> = None;
        let folders = self.side_folders.get(si).map_or(&[][..], Vec::as_slice);
        folders
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                if closed_depth.is_some_and(|d| f.depth > d) {
                    return false;
                }
                closed_depth = (f.has_subfolders && !open.contains(&f.path)).then_some(f.depth);
                true
            })
            .collect()
    }

    /// Whether a file of the library lies in `dir` or below it.
    pub fn holds_folder(&self, dir: &Path) -> bool {
        self.dirs.keys().any(|d| d.starts_with(dir))
    }

    /// Index of the entry at `path`, if it is in the library.
    pub fn find(&self, path: &Path) -> Option<EntryIx> {
        // Entries are sorted with `natural_cmp`, so a binary search finds it.
        self.entries.find(path)
    }

    /// The JPEG a camera saved with the RAW file at `i`, of the same name in the
    /// same folder.
    pub fn jpeg_beside(&self, i: EntryIx) -> Option<EntryIx> {
        self.beside(i.row(), self.path(i)?, &rosier_media::formats::RAW, &media::JPEG).next()
    }

    /// The RAW files saved with the JPEG at `i`. There are two when a camera's
    /// was converted to DNG.
    ///
    /// With both a .jpg and a .jpeg of the name, they are the first one's.
    pub fn raws_beside(&self, i: EntryIx) -> Vec<EntryIx> {
        let Some(jpeg) = self.path(i) else { return Vec::new() };
        let raws = self.beside(i.row(), jpeg, &media::JPEG, &rosier_media::formats::RAW);
        raws.filter(|&raw| self.jpeg_beside(raw) == Some(i)).collect()
    }

    /// The files named as `path`, one of `from` whose place is `at`, but for an
    /// extension of `to`, in any case.
    ///
    /// Entries are in the order of their names, so they lie next to it. A name
    /// with another number of zeros can lie between.
    pub(super) fn beside<'a>(
        &'a self,
        at: usize,
        path: &'a Path,
        from: &[&str],
        to: &'a [&str],
    ) -> impl Iterator<Item = EntryIx> + use<'a> {
        const NEAR: usize = 16;
        let is = |path: &Path, of: &[&str]| media::ext_lower(path).is_some_and(|e| of.contains(&e.as_str()));
        let stem = |path: &'a Path| {
            let all = path.as_os_str().as_encoded_bytes();
            &all[..all.iter().rposition(|&b| b == b'.').unwrap_or(all.len())]
        };
        let path = Some(path).filter(|p| is(p, from));
        path.into_iter().flat_map(move |path| {
            self.entries.range(at.saturating_sub(NEAR)..at + NEAR + 1).filter(move |&k| {
                let other = &self.entries[k].path;
                stem(other) == stem(path) && is(other, to)
            })
        })
    }

    /// Where the file `e` is now, for what was read from it meanwhile. None
    /// when it is gone or was written over.
    pub fn unchanged(&self, e: &Entry) -> Option<EntryIx> {
        self.find(&e.path).filter(|&i| self.entries[i].same_version(e))
    }

    /// Whether the file `e`, or the book it is a page of, was written over since.
    /// What is in no list was not.
    pub fn rewritten(&self, e: &Entry) -> bool {
        let book = |p: &Path| (media::kind_of(p) == Some(Kind::Book)).then(|| self.find(p)).flatten();
        let at = self.find(&e.path).or_else(|| e.path.ancestors().skip(1).find_map(book));
        at.is_some_and(|i| !self.entries[i].same_version(e))
    }

    /// As `unchanged`, also under a name it was given since. It is for
    /// what was read already, as a read under way can fail under the old name.
    pub fn same_file(&self, e: &Entry) -> Option<EntryIx> {
        self.find(&e.path).or_else(|| self.renamed(e)).filter(|&i| self.entries[i].same_version(e))
    }

    /// As `unchanged`, for what is kept by id. The file must still have the id
    /// it had, as SQLite can give a removed file's id to a file added since.
    pub fn unchanged_with_id(&self, e: &Entry) -> Option<EntryIx> {
        self.unchanged(e).filter(|&i| self.entries[i].id == e.id)
    }

    /// Where file `i` of `old`, the list before this one, is now.
    ///
    /// It is found by its id, in one step. The path is compared too, as an id
    /// can go to another file, and is searched for when it does not match. A
    /// renamed or moved file kept its id.
    #[cfg_attr(test, track_caller)]
    pub fn moved(&self, old: &Entries, i: EntryIx) -> Option<EntryIx> {
        let was = old.get(i)?;
        // The version of a comic in volumes changes with its name (see `db::same_set`).
        let set = || self.find_id(was.id).filter(|&k| crate::db::same_set(was.version(), &self.entries[k]));
        self.renamed(was).or_else(|| self.find(&was.path)).or_else(set)
    }

    /// Where `was` is by its id, which it kept if it has another name now. Under its own
    /// name, or one that differs in case only, it may have been written over as well.
    fn renamed(&self, was: &Entry) -> Option<EntryIx> {
        let same = |now: &Entry| now.same_version(was) || crate::db::same_but_case(&now.path, &was.path);
        self.find_id(was.id).filter(|&k| same(&self.entries[k]))
    }

    /// Index of the entry with item id `id`, if it is in the library.
    pub fn find_id(&self, id: i64) -> Option<EntryIx> {
        self.id_index.get(&id).copied()
    }

    #[cfg_attr(test, track_caller)]
    pub fn path(&self, i: EntryIx) -> Option<&Path> {
        self.entries.get(i).map(|e| e.path.as_path())
    }

    /// Whether the library holds a book.
    pub fn has_books(&self) -> bool {
        self.source_counts.iter().any(|c| c.books > 0)
    }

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

    /// Where those of the files `ids` are that the library has now.
    pub(super) fn with_ids(&self, ids: impl Iterator<Item = i64>) -> impl Iterator<Item = EntryIx> {
        ids.filter(|&id| kept(id)).filter_map(|id| self.id_index.get(&id).copied())
    }

    /// How many of the entries `v` the kind filter `kind` keeps.
    pub(super) fn count_kind(&self, v: impl Iterator<Item = EntryIx>, kind: KindFilter) -> usize {
        match kind {
            KindFilter::All => v.count(),
            KindFilter::Photos => v.filter(|&i| self.entries[i].kind == Kind::Image).count(),
            KindFilter::Videos => v.filter(|&i| self.entries[i].kind == Kind::Video).count(),
            KindFilter::Books => v.filter(|&i| self.entries[i].kind == Kind::Book).count(),
        }
    }

    pub(super) fn is_kind(&self, i: EntryIx, kind: KindFilter) -> bool {
        kind.takes(self.entries[i].kind)
    }

    /// The folder or book entry `i` counts as when it is opened. A book is
    /// itself, any other file its folder. None for a file only looked at.
    pub fn opened_as(&self, i: EntryIx) -> Option<&Path> {
        let e = self.entries.get(i).filter(|e| kept(e.id))?;
        if e.kind == Kind::Book { Some(&e.path) } else { e.path.parent() }
    }
}
