//! Indexes the files of the library, and builds the folder tree of the sidebar.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::VISIT_IDS;
use crate::db::Source;
use crate::entries::{Entries, EntryIx};
use crate::filters::KindFilter;
use rosier_media::media::{self, Entry, Kind};

/// How many files a sidebar row holds, all of them and the pictures, videos and
/// books among them, so the counts follow the kind filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: usize,
    pub photos: usize,
    pub videos: usize,
    pub books: usize,
}

/// Sidebar entry for a folder under a source, at any depth.
#[derive(Debug, PartialEq, Eq)]
pub struct SideFolder {
    /// The folder's name, after the names of the folders sharing its row.
    pub name: String,
    pub path: PathBuf,
    /// The row's level in the tree, 1 right under the source.
    pub depth: usize,
    /// Whether the rows right after this one are its subfolders.
    pub has_subfolders: bool,
    /// Files in the folder and in its subfolders.
    pub count: Counts,
}

/// Lookups over one list of files, built off the UI thread and then handed to
/// `Library::set_index`.
#[derive(Default)]
pub struct Index {
    pub(super) entries: Entries,
    pub(super) id_index: HashMap<i64, EntryIx>,
    /// Files directly in each folder, in natural order.
    pub(super) dirs: HashMap<PathBuf, Vec<EntryIx>>,
    pub(super) source_counts: Vec<Counts>,
    /// Folders under each source, each followed by its subfolders.
    pub(super) side_folders: Vec<Vec<SideFolder>>,
    /// What the search looks in, by entry (see `search_keys`).
    pub(super) keys: Arc<Vec<Box<str>>>,
}

/// What the search compares each file with, which is its path below the library
/// folder that holds it, folded (`query::key`). The folders above say nothing
/// about the file, and would match every file at once.
fn search_keys(sources: &[Source], items: &Entries) -> Vec<Box<str>> {
    items
        .iter()
        .map(|e| {
            let rel = sources.iter().find_map(|s| e.path.strip_prefix(&s.path).ok());
            let rel = rel.unwrap_or_else(|| e.path.file_name().map_or(e.path.as_path(), Path::new));
            crate::query::key(&rel.to_string_lossy()).into_boxed_str()
        })
        .collect()
}

/// Puts the files of a folder looked at from outside the library (a file opened
/// from the file manager, or dropped on the window) in with the library's
/// `items`, in path order.
///
/// They take negative ids, which no row of the database has, so nothing about
/// them is saved and the library's own lists leave them out. A file the library
/// has too is the library's, so a folder looked at and then added keeps its
/// place in the viewer, before and after the scan that takes its files in.
pub fn with_visit(items: Vec<Entry>, visit: &[Entry]) -> Vec<Entry> {
    if visit.is_empty() {
        return items;
    }
    let mut out = Vec::with_capacity(items.len() + visit.len());
    let mut extra = visit.iter().peekable();
    let mut items = items.into_iter().peekable();
    while let Some(v) = extra.peek() {
        match items.peek().map(|e| media::natural_cmp(&e.path, &v.path)) {
            Some(std::cmp::Ordering::Less) => out.extend(items.next()),
            Some(std::cmp::Ordering::Equal) => {
                out.extend(items.next());
                extra.next();
            }
            _ => out.extend(extra.next().cloned()),
        }
    }
    out.extend(items);
    out
}

/// The folders looked at from outside the library while rosier runs, and
/// their files in path order (see `with_visit`). Shared with background
/// work, which merges them into each list of the library it builds.
#[derive(Clone, Default)]
pub struct Looked {
    pub(super) dirs: Vec<PathBuf>,
    entries: Arc<Vec<Entry>>,
}

/// Whether one of `sources` holds `path` and shows it. Not one the scan leaves
/// out (its name begins with a dot, or it is rosier's own), nor one in a folder
/// the user hid (`hidden`). Those are looked at.
pub fn held_by(sources: &[Source], hidden: &[PathBuf], path: &Path) -> bool {
    !hidden.iter().any(|x| path.starts_with(x))
        && sources.iter().any(|s| path.starts_with(&s.path) && !crate::dirs::scan_leaves_out(&s.path, path))
}

/// Gives the files of a folder looked at their ids (see `with_visit`).
/// Each new one is below every id given before, so stars or a place noted
/// for one file in memory never pass to another.
pub fn visit_entries(mut entries: Vec<Entry>) -> Vec<Entry> {
    // By path, so a folder read again (a file made in it since, or two
    // reads at once) gives each file the id it had. New ids count down
    // from the last given, never reusing a forgotten one.
    let mut ids = VISIT_IDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (next, ids) = ids.get_or_insert_with(|| (-1, HashMap::new()));
    for e in &mut entries {
        e.id = *ids.entry(e.path.clone()).or_insert_with(|| {
            let id = *next;
            *next -= 1;
            id
        });
    }
    entries
}

/// Lets go of the ids of the files at `paths`, whose folder is no longer looked
/// at.
fn forget_visit_ids<'a>(paths: impl Iterator<Item = &'a Path>) {
    let mut ids = VISIT_IDS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, ids)) = ids.as_mut() {
        for p in paths {
            ids.remove(p);
        }
    }
}

/// Whether item `id` is one of the library's, not of a folder only looked
/// at (see `with_visit`).
pub fn kept(id: i64) -> bool {
    id >= 0
}

/// Files per source, and every folder under each with the files it and its
/// subfolders hold. A folder that holds only folders gets a row too.
fn sidebar(
    sources: &[Source],
    dirs: &HashMap<PathBuf, Vec<EntryIx>>,
    items: &Entries,
) -> (Vec<Counts>, Vec<Vec<SideFolder>>) {
    let mut counts = vec![Counts::default(); sources.len()];
    let mut folders: Vec<HashMap<PathBuf, Counts>> = vec![HashMap::new(); sources.len()];
    for (dir, files) in dirs {
        let Some(si) = crate::db::source_of(sources, dir) else { continue };
        let Ok(rel) = dir.strip_prefix(&sources[si].path) else { continue };
        let mut held = Counts::default();
        // One only looked at (in a folder the user hid) is no part of the library.
        for &f in files.iter().filter(|&&f| kept(items[f].id)) {
            held.add(items[f].kind);
        }
        if held == Counts::default() {
            continue;
        }
        counts[si] += held;
        let mut folder = sources[si].path.clone();
        for part in rel.components() {
            folder.push(part);
            *folders[si].entry(folder.clone()).or_default() += held;
        }
    }
    let holds_files = |d: &Path| dirs.get(d).is_some_and(|v| !v.is_empty());
    let side = folders.into_iter().map(|m| folder_tree(m, &holds_files)).collect();
    (counts, side)
}

/// The folders of one source in tree order, each folder before its subfolders
/// and siblings in natural order.
///
/// A folder with no files of its own and a single subfolder shares that
/// subfolder's row ("2024/Trip"), as VS Code's Explorer compacts folders, so a
/// deep chain takes one row.
fn folder_tree(folders: HashMap<PathBuf, Counts>, holds_files: &dyn Fn(&Path) -> bool) -> Vec<SideFolder> {
    let mut tree: Vec<SideFolder> = folders
        .into_iter()
        .map(|(path, count)| SideFolder {
            name: path.file_name().map_or_default(|n| n.to_string_lossy().into_owned()),
            depth: 0,
            has_subfolders: false,
            path,
            count,
        })
        .collect();
    tree.sort_by(|a, b| tree_cmp(&a.path, &b.path));
    let mut subfolders: HashMap<PathBuf, usize> = HashMap::new();
    for f in &tree {
        if let Some(parent) = f.path.parent() {
            *subfolders.entry(parent.to_path_buf()).or_default() += 1;
        }
    }
    // A folder passed on to its subfolder's row: that row's depth, and the
    // name so far. The depth of each row by its folder.
    let mut passed: HashMap<PathBuf, (usize, String)> = HashMap::new();
    let mut depths: HashMap<PathBuf, usize> = HashMap::new();
    let mut rows = Vec::with_capacity(tree.len());
    for mut f in tree {
        let parent = f.path.parent();
        let (depth, name) = match parent.and_then(|p| passed.get(p)) {
            Some((depth, above)) => (*depth, format!("{above}/{}", f.name)),
            None => (parent.and_then(|p| depths.get(p)).map_or(1, |d| d + 1), std::mem::take(&mut f.name)),
        };
        if !holds_files(&f.path) && subfolders.get(&f.path) == Some(&1) {
            passed.insert(f.path, (depth, name));
            continue;
        }
        depths.insert(f.path.clone(), depth);
        f.depth = depth;
        f.name = name;
        rows.push(f);
    }
    for k in 1..rows.len() {
        if rows[k].depth > rows[k - 1].depth {
            rows[k - 1].has_subfolders = true;
        }
    }
    rows
}

/// Natural order compared one folder name at a time, so that a folder's
/// subfolders come right after it. That gives "a", "a/b", "a b" and not "a", "a
/// b", "a/b".
pub(super) fn tree_cmp(a: &Path, b: &Path) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.components(), b.components());
    loop {
        match (a.next(), b.next()) {
            (Some(x), Some(y)) => match media::natural_cmp(Path::new(x.as_os_str()), Path::new(y.as_os_str())) {
                std::cmp::Ordering::Equal => continue,
                order => return order,
            },
            (x, y) => return x.is_some().cmp(&y.is_some()),
        }
    }
}

impl Counts {
    pub fn of(&self, kind: KindFilter) -> usize {
        match kind {
            KindFilter::All => self.all,
            KindFilter::Photos => self.photos,
            KindFilter::Videos => self.videos,
            KindFilter::Books => self.books,
        }
    }

    pub(super) fn add(&mut self, kind: Kind) {
        self.all += 1;
        match kind {
            Kind::Image => self.photos += 1,
            Kind::Video => self.videos += 1,
            Kind::Book => self.books += 1,
        }
    }

    pub(super) fn remove(&mut self, kind: Kind) {
        self.all = self.all.saturating_sub(1);
        match kind {
            Kind::Image => self.photos = self.photos.saturating_sub(1),
            Kind::Video => self.videos = self.videos.saturating_sub(1),
            Kind::Book => self.books = self.books.saturating_sub(1),
        }
    }
}

impl std::ops::AddAssign for Counts {
    fn add_assign(&mut self, other: Counts) {
        self.all += other.all;
        self.photos += other.photos;
        self.videos += other.videos;
        self.books += other.books;
    }
}

impl Index {
    /// Whether the library holds the file at `path` as one of its own.
    pub fn holds(&self, path: &Path) -> bool {
        let files = path.parent().and_then(|dir| self.dirs.get(dir));
        files.is_some_and(|files| files.iter().any(|&i| self.entries[i].path == path && kept(self.entries[i].id)))
    }

    /// The file with the number `id`.
    pub fn by_id(&self, id: i64) -> Option<&Entry> {
        self.entries.get(*self.id_index.get(&id)?)
    }

    /// The files indexed, to build another index from.
    pub fn into_entries(self) -> Vec<Entry> {
        self.entries.into_vec()
    }

    /// Indexes `items` (in natural path order) for the given sources.
    pub fn build(sources: &[Source], items: Vec<Entry>) -> Self {
        let entries = Entries::new(items);
        let id_index = entries.numbered().map(|(i, e)| (e.id, i)).collect();
        let mut dirs: HashMap<PathBuf, Vec<EntryIx>> = HashMap::new();
        // Files of one folder are mostly next to each other, so the folder
        // is looked up only when it changes.
        let mut run: Option<(&Path, Vec<EntryIx>)> = None;
        for (i, e) in entries.numbered() {
            let parent = e.path.parent().unwrap_or(Path::new(""));
            match &mut run {
                Some((dir, files)) if *dir == parent => files.push(i),
                _ => {
                    if let Some((dir, files)) = run.replace((parent, vec![i])) {
                        dirs.entry(dir.to_path_buf()).or_default().extend(files);
                    }
                }
            }
        }
        if let Some((dir, files)) = run {
            dirs.entry(dir.to_path_buf()).or_default().extend(files);
        }
        let (source_counts, side_folders) = sidebar(sources, &dirs, &entries);
        let keys = Arc::new(search_keys(sources, &entries));
        Index { entries, id_index, dirs, source_counts, side_folders, keys }
    }
}

impl Looked {
    pub fn has(&self, dir: &Path) -> bool {
        self.dirs.iter().any(|d| d == dir)
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn find(&self, path: &Path) -> Option<&Entry> {
        self.entries.iter().find(|e| e.path == path)
    }

    /// Whether this holds every folder `other` holds.
    pub fn covers(&self, other: &Looked) -> bool {
        other.dirs.iter().all(|d| self.has(d))
    }

    /// These and the folder `dir` with its files `files` (see `visit_entries`).
    /// A folder held already is read anew, and its files are `files` now.
    pub fn with(&self, dir: PathBuf, files: Vec<Entry>) -> Looked {
        let mut dirs = self.dirs.clone();
        if !self.has(&dir) {
            dirs.push(dir.clone());
        }
        let mut entries: Vec<Entry> =
            self.entries.iter().filter(|e| e.path.parent() != Some(dir.as_path())).cloned().collect();
        entries.extend(files);
        entries.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
        Looked { dirs, entries: Arc::new(entries) }
    }

    /// These and the folders of `other`. When both hold a folder, its files are
    /// those of `other`, the later read.
    pub fn union(&self, other: &Looked) -> Looked {
        let mut all = self.clone();
        for d in &other.dirs {
            let files = other.entries.iter().filter(|e| e.path.parent() == Some(d.as_path())).cloned().collect();
            all = all.with(d.clone(), files);
        }
        all
    }

    /// Only the folders in `dirs`. The files let go get new ids if their folder
    /// is opened again (see `visit_entries`).
    pub fn keep(&self, dirs: &[PathBuf]) -> Looked {
        if self.dirs.iter().all(|d| dirs.contains(d)) {
            return self.clone();
        }
        let gone: Vec<&Entry> =
            self.entries.iter().filter(|e| e.path.parent().is_none_or(|p| !dirs.iter().any(|d| d == p))).collect();
        forget_visit_ids(gone.iter().map(|e| e.path.as_path()));
        let entries = self
            .entries
            .iter()
            .filter(|e| e.path.parent().is_some_and(|p| dirs.iter().any(|d| d == p)))
            .cloned()
            .collect();
        Looked { dirs: self.dirs.iter().filter(|d| dirs.contains(d)).cloned().collect(), entries: Arc::new(entries) }
    }

    /// Without the folders that `sources` hold and `hidden` does not. Once a scan of those took
    /// their files in, the library's own entries are the ones to show.
    pub fn without_held(&self, sources: &[Source], hidden: &[PathBuf]) -> Looked {
        let held = |d: &Path| held_by(sources, hidden, d);
        if !self.dirs.iter().any(|d| held(d)) {
            return self.clone();
        }
        // By the file. One the scan leaves out, as a name that begins with a dot,
        // stays looked at in a folder it holds.
        let entries: Vec<Entry> = self.entries.iter().filter(|e| !held(&e.path)).cloned().collect();
        let of_one = |d: &PathBuf| entries.iter().any(|e| e.path.parent() == Some(d));
        let dirs: Vec<PathBuf> = self.dirs.iter().filter(|d| !held(d) || of_one(d)).cloned().collect();
        Looked { dirs, entries: Arc::new(entries) }
    }
}
