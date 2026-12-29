//! What the library holds and what each view of it shows: the indexed files,
//! favorites, hidden folders, the sidebar counts, and the filters that pick and
//! order the files for the grid and the panes.
//!
//! It draws nothing and reads no files, apart from checking whether a source
//! folder is still there, so the rules are tested here directly.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::by_path::ByPath;
use crate::db::{Source, Watch};
use crate::folder_colors::Color;
use crate::media::{self, Entry, Kind};

/// What part of the library the grid shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Scope {
    All,
    Favorites,
    /// The boards, which are no files.
    Boards,
    /// The scenes of videos to play one after another, which are no files either.
    Scenes,
    /// Videos and books not watched or read to their end, those never opened
    /// included.
    Unfinished,
    /// Files rated `RATED_MIN` stars or more, the most stars first.
    Rated,
    /// Videos and books stopped part way, the most recent first.
    Continue,
    /// Files hidden one by one from the rest of the library.
    Hidden,
    /// Files with this tag of the user's, or with None any.
    Tag(Option<String>),
    /// A source or a folder inside one.
    Folder(PathBuf),
}

/// Whether a folder's grid shows the files in its subfolders too.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Subfolders {
    Included,
    Excluded,
}

/// The numbers next to the lists at the top of the sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ListCounts {
    pub favorites: usize,
    pub unfinished: usize,
    pub rated: usize,
    pub continued: usize,
    pub hidden: usize,
}

/// Whether a picture of these sides is square, one no more than 5% longer than
/// the other.
fn is_square((w, h): (u32, u32)) -> bool {
    u64::from(w.max(h)) * 20 <= u64::from(w.min(h)) * 21
}

/// How many files each list and folder of the sidebar holds of one kind and
/// orientation, counted as the list is made. `Counts` has them of all.
#[derive(Default, PartialEq, Debug)]
pub struct Narrowed {
    pub lists: ListCounts,
    pub all: usize,
    sources: Vec<usize>,
    folders: HashMap<PathBuf, usize>,
}

impl Narrowed {
    pub fn source(&self, si: usize) -> usize {
        self.sources.get(si).copied().unwrap_or(0)
    }

    pub fn folder(&self, dir: &Path) -> usize {
        self.folders.get(dir).copied().unwrap_or(0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortBy {
    Name,
    Date,
    Size,
    /// When the picture was taken (Exif). Files without a date go by their
    /// modification time.
    Taken,
}

/// Which way a sort runs. Descending puts the newest, largest, last name
/// (or, for a list's own order, the most recent and most stars) first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Desc,
    Asc,
}

/// The sort after a click on the `clicked` sort button.
///
/// A button sorts descending first and ascending on the next click. The click
/// after that turns sorting off, which gives the list's own order, `(Name,
/// None)`.
pub fn next_sort(now: (SortBy, Option<Dir>), clicked: SortBy) -> (SortBy, Option<Dir>) {
    match now {
        (s, Some(Dir::Desc)) if s == clicked => (s, Some(Dir::Asc)),
        (s, Some(Dir::Asc)) if s == clicked => (SortBy::Name, None),
        _ => (clicked, Some(Dir::Desc)),
    }
}

/// Sorts `v` by `key`, keeping the current order among equal keys.
///
/// Each key is taken once. A date taken is a lookup in a map, and one per
/// comparison was seven million of them for 200,000 pictures.
fn sort_on<K: Ord>(v: &mut [usize], dir: Dir, key: impl Fn(usize) -> K) {
    let key = |i: usize| {
        #[cfg(test)]
        SORT_KEYS.set(SORT_KEYS.get() + 1);
        key(i)
    };
    match dir {
        Dir::Desc => v.sort_by_cached_key(|&i| std::cmp::Reverse(key(i))),
        Dir::Asc => v.sort_by_cached_key(|&i| key(i)),
    }
}

// How many keys the sorts on this thread took, for the tests.
#[cfg(test)]
std::thread_local! { static SORT_KEYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// The fewest stars a file needs to be listed under Rated.
const RATED_MIN: u8 = 3;

/// How many stretches a video is split into for its watch profile.
const HEAT_BINS: usize = 100;

/// Positions this many seconds from the start or the end are not kept, and the
/// video starts from the beginning next time.
const RESUME_MARGIN: f64 = 10.0;

/// Whether a video of `dur` seconds is watched to its end at `pos`. The credits
/// need not be.
///
/// `RESUME_MARGIN` does not count here, or a clip of a few seconds would be
/// finished as soon as it opened.
pub fn at_video_end(pos: f64, dur: f64) -> bool {
    dur > 0.0 && pos >= dur * 0.95
}

/// How many files a sidebar row holds, all of them and the pictures, videos and
/// books among them, so the counts follow the kind filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: usize,
    pub photos: usize,
    pub videos: usize,
    pub books: usize,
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

    fn add(&mut self, kind: Kind) {
        self.all += 1;
        match kind {
            Kind::Image => self.photos += 1,
            Kind::Video => self.videos += 1,
            Kind::Book => self.books += 1,
        }
    }

    fn remove(&mut self, kind: Kind) {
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
    entries: Arc<Vec<Entry>>,
    id_index: HashMap<i64, usize>,
    /// Files directly in each folder, in natural order.
    dirs: HashMap<PathBuf, Vec<usize>>,
    source_counts: Vec<Counts>,
    /// Folders under each source, each followed by its subfolders.
    side_folders: Vec<Vec<SideFolder>>,
    /// What the search looks in, by entry (see `search_keys`).
    keys: Arc<Vec<Box<str>>>,
}

/// What the search compares each file with, which is its path below the library
/// folder that holds it, folded (`query::key`). The folders above say nothing
/// about the file, and would match every file at once.
fn search_keys(sources: &[Source], items: &[Entry]) -> Vec<Box<str>> {
    items
        .iter()
        .map(|e| {
            let rel = sources.iter().find_map(|s| e.path.strip_prefix(&s.path).ok());
            let rel = rel.unwrap_or_else(|| e.path.file_name().map_or(e.path.as_path(), Path::new));
            crate::query::key(&rel.to_string_lossy()).into_boxed_str()
        })
        .collect()
}

impl Index {
    /// The files indexed, to build another index from.
    pub fn into_entries(self) -> Vec<Entry> {
        Arc::unwrap_or_clone(self.entries)
    }

    /// Indexes `items` (in natural path order) for the given sources.
    pub fn build(sources: &[Source], items: Vec<Entry>) -> Self {
        let id_index = items.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
        let mut dirs: HashMap<PathBuf, Vec<usize>> = HashMap::new();
        // Files of one folder are mostly next to each other, so the folder
        // is looked up only when it changes.
        let mut run: Option<(&Path, Vec<usize>)> = None;
        for (i, e) in items.iter().enumerate() {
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
        let (source_counts, side_folders) = sidebar(sources, &dirs, &items);
        let keys = Arc::new(search_keys(sources, &items));
        Index { entries: Arc::new(items), id_index, dirs, source_counts, side_folders, keys }
    }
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
    dirs: Vec<PathBuf>,
    entries: Arc<Vec<Entry>>,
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

/// Whether one of `sources` holds `path` and shows it. Not one the scan leaves
/// out (its name begins with a dot, or it is rosier's own), nor one in a folder
/// the user hid (`hidden`). Those are looked at.
pub fn held_by(sources: &[Source], hidden: &[PathBuf], path: &Path) -> bool {
    !hidden.iter().any(|x| path.starts_with(x))
        && sources.iter().any(|s| path.starts_with(&s.path) && !crate::media::scan_leaves_out(&s.path, path))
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

/// The ids `visit_entries` gave, by path, and the next one to give.
static VISIT_IDS: std::sync::Mutex<Option<(i64, HashMap<PathBuf, i64>)>> = std::sync::Mutex::new(None);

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
    dirs: &HashMap<PathBuf, Vec<usize>>,
    items: &[Entry],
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
fn tree_cmp(a: &Path, b: &Path) -> std::cmp::Ordering {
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

/// What a read of the library database gave, made off the UI thread.
///
/// It is complete, except for the early one for a picture opened from outside,
/// which carries only sources, its index, favorites and excluded folders.
pub struct Snapshot {
    pub sources: Vec<Source>,
    pub index: Index,
    pub favorites: Vec<i64>,
    pub excluded: Vec<PathBuf>,
    pub hidden: HashSet<i64>,
    pub watch: HashMap<i64, Watch>,
    pub heat: HashMap<i64, Vec<f32>>,
    pub loops: HashMap<i64, (f64, f64)>,
    pub ratings: HashMap<i64, u8>,
    pub tags: HashMap<String, HashSet<i64>>,
    /// The tags another rosier made in private mode.
    pub private_tags: HashSet<String>,
    pub searches: Vec<crate::saved::Search>,
    pub taken: HashMap<i64, i64>,
    pub shapes: HashMap<i64, (u32, u32)>,
    pub layouts: HashMap<PathBuf, i64>,
    pub crops: HashMap<PathBuf, bool>,
    pub recent: Vec<(PathBuf, i64)>,
    pub shifts: HashMap<PathBuf, BookShift>,
    pub bookmarks: HashMap<PathBuf, std::collections::BTreeSet<usize>>,
    pub turns: HashMap<PathBuf, u8>,
}

/// The files of the folders added, with what the user marked, as they are in memory.
/// The database has the same.
#[derive(Default)]
pub struct Library {
    pub sources: Vec<Source>,
    /// Every file in natural path order. Shared with background work.
    pub entries: Arc<Vec<Entry>>,
    id_index: HashMap<i64, usize>,
    dirs: HashMap<PathBuf, Vec<usize>>,
    /// Favorite item ids, in the order they were added.
    pub favorites: Vec<i64>,
    favorite_set: HashSet<i64>,
    /// Folders hidden from the library (and their subfolders).
    pub excluded: Vec<PathBuf>,
    /// Files hidden one by one, by item id. They stay in `entries` (the
    /// hidden list shows them) but no other list does.
    pub hidden: HashSet<i64>,
    /// Files hidden or shown again since the grid last changed list. They stay
    /// where they are until then, so a tile does not vanish under the pointer.
    pub lingering: HashSet<i64>,
    /// Stars (1 to 5) of rated files, by item id.
    pub ratings: HashMap<i64, u8>,
    /// The user's own tags, by item id too.
    pub tags: crate::tags::Tags,
    /// The searches kept under a name.
    pub searches: crate::saved::Searches,
    /// Files whose stars, favorite, hidden state or A-B loop changed since the last
    /// database read arrived. A read taken before the change keeps them as they
    /// are now (see `apply`).
    touched: HashSet<i64>,
    /// Files whose place, or whether they are finished, changed since the last
    /// database read arrived.
    ///
    /// They are kept apart from `touched` because the first files show before
    /// their marks are read, so a place noted then says nothing about their
    /// stars.
    noted: HashSet<i64>,
    /// Files at their end now that were given to save as finished. The mark here
    /// may be from before, and taken off in another rosier since.
    ended: HashSet<i64>,
    /// How many database reads are under way.
    reads: usize,
    /// When pictures were taken (0: no date in the file), by item id.
    pub taken: HashMap<i64, i64>,
    /// What the search compares of each picture's prompt (empty: it has none),
    /// by item id. Read once prompts are searched, not with the library.
    pub prompts: HashMap<i64, Box<str>>,
    /// Width and height of pictures as shown, for the justified grid, by item
    /// id. They come from the headers, or from the whole-picture thumbnails.
    /// (0, 0) when a header could not be read.
    pub shapes: HashMap<i64, (u32, u32)>,
    /// Length and stopping point of videos, and page count and page
    /// reached of books, by item id.
    pub watch: HashMap<i64, Watch>,
    /// Seconds watched in each of `HEAT_BINS` stretches of a video, by item id.
    /// Parts watched again stand out.
    pub heat: HashMap<i64, Vec<f32>>,
    /// The A-B loop set in a video, in seconds, by item id.
    pub loops: HashMap<i64, (f64, f64)>,
    /// Book view per folder or book, as the user left it. A folder with no
    /// entry is shown one item at a time, and a book with none as a spread,
    /// read right to left unless it says otherwise.
    pub layouts: ByPath<crate::book::Layout>,
    /// Whether a book's margins are cropped, where the user said so for that
    /// book.
    pub crops: ByPath<bool>,
    /// The folders and books opened last.
    pub recent: Recent,
    /// Bookmarked pages, by book.
    pub bookmarks: ByPath<std::collections::BTreeSet<usize>>,
    /// Pages set alone in a spread, by book.
    pub shifts: ByPath<BookShift>,
    /// Files per source, for the sidebar. `side_folders` holds the folders
    /// under each at every depth.
    pub source_counts: Vec<Counts>,
    pub side_folders: Vec<Vec<SideFolder>>,
    /// Sources the last scan could not read in full, by source id.
    pub source_issues: HashMap<i64, SourceIssue>,
    /// The colors of each folder the sidebar lists, once they are read. An
    /// empty list is a folder without colors.
    pub folder_colors: HashMap<PathBuf, Vec<Color>>,
    /// Each entry's path as the search compares it.
    keys: Arc<Vec<Box<str>>>,
}

pub use crate::db::BookShift;
pub use crate::filters::{KindFilter, Orientation};
use crate::recent::Recent;

/// Where a pane takes its items from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PaneSource {
    Folder(PathBuf),
    Favorites,
}

/// Why a source's files may be out of date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceIssue {
    /// The folder is not there (a drive taken out, a folder moved). Its files
    /// are left out until it is back.
    Missing,
    /// This many folders or files in it could not be read (permissions, I/O
    /// errors). What was listed before stays.
    Unreadable(usize),
}

impl SourceIssue {
    /// What a scan of `path` found wrong, from its stats.
    pub fn of(path: &std::path::Path, unreadable: usize) -> Option<SourceIssue> {
        match std::fs::metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(SourceIssue::Missing),
            Ok(md) if !md.is_dir() => Some(SourceIssue::Missing),
            _ if unreadable > 0 => Some(SourceIssue::Unreadable(unreadable)),
            _ => None,
        }
    }
}

/// What narrows a list of the library beside the place it lists.
#[derive(Clone, Debug)]
pub struct Only {
    pub kind: KindFilter,
    pub orientation: Orientation,
    pub query: crate::query::Query,
}

impl Default for Only {
    fn default() -> Self {
        Only { kind: KindFilter::All, orientation: Orientation::All, query: crate::query::Query::default() }
    }
}

/// Notes in `ended` whether file `id` is at its end. Returns true as it gets there.
fn note_end(ended: &mut HashSet<i64>, id: i64, at_end: bool) -> bool {
    if !at_end {
        ended.remove(&id);
    }
    at_end && ended.insert(id)
}

impl Library {
    /// Takes note that a database read is under way, until `apply` takes what
    /// it gave or `read_ended` says it failed.
    ///
    /// Returns whether it has to wait for the changes made here by path to be
    /// saved. It then has them, or what another rosier made of them since.
    pub fn read_started(&mut self) -> bool {
        self.reads += 1;
        // One under way may be from before changes that are no longer noted.
        self.reads > 1
            || [
                self.bookmarks.read_began(),
                self.layouts.read_began(),
                self.crops.read_began(),
                self.shifts.read_began(),
                self.tags.read_began(),
                self.searches.read_began(),
                crate::turn::read_began(),
            ]
            .contains(&true)
    }

    /// How many database reads are under way.
    #[cfg(test)]
    pub fn reads(&self) -> usize {
        self.reads
    }

    pub fn read_ended(&mut self) {
        self.reads = self.reads.saturating_sub(1);
    }

    /// Lets go of the changes noted here for the files `ids`, whose source went
    /// from the database with their marks.
    ///
    /// The next read has none of them, and must not take the ones made here for
    /// newer, as the ids go to the next files that come in.
    pub fn source_removed(&mut self, ids: &HashSet<i64>) {
        self.touched.retain(|id| !ids.contains(id));
        self.noted.retain(|id| !ids.contains(id));
        self.tags.forget(ids);
        self.prompts.retain(|id, _| !ids.contains(id));
        self.shapes.retain(|id, _| !ids.contains(id));
    }

    /// Takes everything a database read gave.
    pub fn apply(&mut self, mut s: Snapshot) {
        // The database has nothing about files only looked at (see
        // `with_visit`), nor about books and folders outside every library
        // folder. What was noted for them in memory stays.
        let outside = |p: &Path| !s.sources.iter().any(|src| p.starts_with(&src.path));
        fn keep_ids<V>(old: &mut HashMap<i64, V>, new: &mut HashMap<i64, V>) {
            new.extend(old.drain().filter(|(id, _)| !kept(*id)));
        }
        // Another read under way may be from before these marks too.
        self.read_ended();
        let another = (self.reads > 0).then(|| (self.touched.clone(), self.noted.clone()));
        // Marks made since the read was taken stay as they are now.
        let touched = std::mem::take(&mut self.touched);
        for &id in &touched {
            match self.ratings.get(&id) {
                Some(&n) => s.ratings.insert(id, n),
                None => s.ratings.remove(&id),
            };
            match self.loops.get(&id) {
                Some(&ab) => s.loops.insert(id, ab),
                None => s.loops.remove(&id),
            };
            if self.hidden.contains(&id) {
                s.hidden.insert(id);
            } else {
                s.hidden.remove(&id);
            }
        }
        // The favorites keep their order: one given stars stays in its place,
        // and those added since go last, in the order they were added.
        s.favorites.retain(|id| !touched.contains(id) || self.favorite_set.contains(id));
        let read: HashSet<i64> = s.favorites.iter().copied().collect();
        s.favorites
            .extend(self.favorites.iter().filter(|&&id| kept(id) && touched.contains(&id) && !read.contains(&id)));
        keep_ids(&mut self.ratings, &mut s.ratings);
        // So do places. A length only the read has is taken.
        for id in std::mem::take(&mut self.noted) {
            if let Some(&now) = self.watch.get(&id) {
                let read = s.watch.entry(id).or_default();
                *read = Watch { duration: now.duration.or(read.duration), ..now };
            }
        }
        keep_ids(&mut self.watch, &mut s.watch);
        (self.touched, self.noted) = another.unwrap_or_default();
        keep_ids(&mut self.heat, &mut s.heat);
        keep_ids(&mut self.loops, &mut s.loops);
        keep_ids(&mut self.taken, &mut s.taken);
        self.tags.take_read(s.tags, self.reads == 0, kept);
        self.searches.take_read(s.searches, self.reads == 0);
        s.hidden.extend(self.hidden.iter().copied().filter(|&id| !kept(id)));
        s.favorites.extend(self.favorites.iter().copied().filter(|&id| !kept(id)));
        let layouts = s.layouts.into_iter().map(|(p, b)| (p, crate::book::Layout::from_bits(b))).collect();
        self.layouts.take_read(layouts, outside);
        self.shifts.take_read(s.shifts, outside);
        self.bookmarks.take_read(s.bookmarks, outside);
        self.crops.take_read(s.crops, outside);
        crate::turn::add_read(s.turns);
        self.recent.merge(s.recent);
        // Before the index: it leaves them out of the counts.
        self.hidden = s.hidden;
        // The read has no prompts. Those here stay with the files they were
        // read from, as an id may be another file's now.
        let same_file = |id: &i64| {
            let old = self.id_index.get(id).and_then(|&i| self.entries.get(i));
            let new = s.index.id_index.get(id).and_then(|&i| s.index.entries.get(i));
            old.zip(new).is_some_and(|(old, new)| old.path == new.path && old.same_version(new))
        };
        // Shapes learned from thumbnails are kept only here: a reload keeps
        // them over a header that did not say.
        let known = |wh: &(u32, u32)| wh.0 > 0 && wh.1 > 0;
        let learned: Vec<_> =
            self.shapes.iter().filter(|(id, wh)| known(wh) && same_file(id)).map(|(id, wh)| (*id, *wh)).collect();
        let mut prompts = std::mem::take(&mut self.prompts);
        prompts.retain(|id, _| same_file(id));
        self.prompts = prompts;
        self.replace(s.sources, s.index, s.favorites, s.excluded);
        self.watch = s.watch;
        self.ended.retain(|id| self.watch.get(id).is_some_and(|w| w.finished));
        self.heat = s.heat;
        self.loops = s.loops;
        self.ratings = s.ratings;
        self.taken = s.taken;
        self.shapes = s.shapes;
        for (id, wh) in learned {
            self.shapes
                .entry(id)
                .and_modify(|v| {
                    if v.0 == 0 || v.1 == 0 {
                        *v = wh;
                    }
                })
                .or_insert(wh);
        }
    }

    /// Follows what a scan changed in the database, for what is kept by path of
    /// the files renamed, and for what was kept of those replaced or edited.
    pub fn apply_sync(&mut self, stats: &crate::db::SyncStats) {
        // A file moved to where a deleted one was has only its own.
        for p in &stats.moved_onto {
            crate::turn::forget(p);
            self.bookmarks.set(p, None);
            self.crops.set(p, None);
            self.layouts.set(p, None);
            self.shifts.set(p, None);
        }
        // Renamed next, as in the database: a file renamed in case and made
        // anew is new.
        // A large folder may be what was renamed.
        let opened: HashSet<PathBuf> = self.recent.paths().map(PathBuf::from).collect();
        for (from, to) in &stats.renamed {
            crate::turn::rename(from, to);
            if opened.contains(from) {
                self.recent.rename(from, to);
            }
            self.bookmarks.rename(from, to);
            self.layouts.rename(from, to);
            self.crops.rename(from, to);
            self.shifts.rename(from, to);
        }
        // A folder read as pages has a layout too.
        for (from, to) in &stats.renamed_folders {
            self.recent.rename(from, to);
            self.layouts.rename(from, to);
        }
        for p in &stats.replaced {
            crate::turn::forget(p);
            self.bookmarks.set(p, None);
            self.crops.set(p, None);
        }
        // A new file under a deleted one's name may have its id: it starts
        // without the old one's marks.
        self.forget_ids(&stats.replaced_ids);
        // An edited file keeps its stars. Its date, shape and length are read
        // again, and where the user stopped was in the old one.
        self.forget_content(&stats.changed_ids);
    }

    /// Forgets what the files `ids` had that is not so any more once they are edited, as
    /// `db::forget_content` does.
    fn forget_content(&mut self, ids: &[i64]) {
        for id in ids {
            self.taken.remove(id);
            self.prompts.remove(id);
            self.shapes.remove(id);
            self.watch.remove(id);
            self.ended.remove(id);
            self.heat.remove(id);
            self.loops.remove(id);
        }
    }

    /// Forgets what is kept by id for `ids`. These are files dropped for new
    /// ones under their names, and SQLite may give the new files the same ids.
    pub fn forget_ids(&mut self, ids: &[i64]) {
        self.forget_content(ids);
        let ids: HashSet<i64> = ids.iter().copied().collect();
        self.favorites.retain(|id| !ids.contains(id));
        self.favorite_set.retain(|id| !ids.contains(id));
        self.hidden.retain(|id| !ids.contains(id));
        self.lingering.retain(|id| !ids.contains(id));
        self.ratings.retain(|id, _| !ids.contains(id));
        self.tags.forget(&ids);
    }

    pub fn replace(&mut self, sources: Vec<Source>, index: Index, favorites: Vec<i64>, excluded: Vec<PathBuf>) {
        self.sources = sources;
        self.favorites = favorites;
        self.excluded = excluded;
        self.set_index(index);
    }

    /// Replaces the file list, keeping sources and favorites.
    pub fn set_index(&mut self, index: Index) {
        let Index { entries, id_index, dirs, source_counts, side_folders, keys } = index;
        self.entries = entries;
        self.keys = keys;
        self.id_index = id_index;
        self.dirs = dirs;
        self.source_counts = source_counts;
        self.side_folders = side_folders;
        self.favorite_set = self.favorites.iter().copied().collect();
        // The sidebar counts leave hidden files out.
        let hidden: Vec<usize> = self.hidden.iter().filter_map(|id| self.id_index.get(id).copied()).collect();
        for i in hidden {
            self.count(i, false);
        }
    }

    /// Adds entry `i` to the sidebar counts, or takes it off.
    fn count(&mut self, i: usize, add: bool) {
        let e = &self.entries[i];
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

    pub fn colors_of(&self, dir: &Path) -> &[Color] {
        self.folder_colors.get(dir).map_or(&[], Vec::as_slice)
    }

    pub fn is_hidden(&self, i: usize) -> bool {
        self.entries.get(i).is_some_and(|e| self.hidden.contains(&e.id))
    }

    /// Whether entry `i` belongs in the lists other than the hidden one, being
    /// not hidden, or hidden only since the grid last changed list.
    fn listed(&self, i: usize) -> bool {
        let id = self.entries[i].id;
        !self.hidden.contains(&id) || self.lingering.contains(&id)
    }

    /// Hides entry `i` from the library, or shows it again. It stays where
    /// it is (see `lingering`). Returns its item id and whether it is hidden
    /// now, for the caller to save.
    pub fn toggle_hidden(&mut self, i: usize) -> Option<(i64, bool)> {
        let id = self.entries.get(i)?.id;
        self.touched.insert(id);
        let on = self.hidden.insert(id);
        if !on {
            self.hidden.remove(&id);
        }
        self.lingering.insert(id);
        self.count(i, !on);
        Some((id, on))
    }

    /// Hidden files in the library now, in no order.
    fn hidden_iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.hidden.iter().filter(|&&id| kept(id)).filter_map(|id| self.id_index.get(id).copied())
    }

    /// Index of the entry at `path`, if it is in the library.
    pub fn find(&self, path: &Path) -> Option<usize> {
        // Entries are sorted with `natural_cmp`, so a binary search finds it.
        self.entries.binary_search_by(|e| media::natural_cmp(&e.path, path)).ok()
    }

    /// The JPEG a camera saved with the RAW file at `i`, of the same name in the
    /// same folder.
    pub fn jpeg_beside(&self, i: usize) -> Option<usize> {
        self.beside(i, self.path(i)?, &crate::formats::RAW, &media::JPEG).next()
    }

    /// The RAW files saved with the JPEG at `i`. There are two when a camera's
    /// was converted to DNG.
    ///
    /// With both a .jpg and a .jpeg of the name, they are the first one's.
    pub fn raws_beside(&self, i: usize) -> Vec<usize> {
        let Some(jpeg) = self.path(i) else { return Vec::new() };
        let raws = self.beside(i, jpeg, &media::JPEG, &crate::formats::RAW);
        raws.filter(|&raw| self.jpeg_beside(raw) == Some(i)).collect()
    }

    /// The files named as `path`, one of `from` whose place is `i`, but for an
    /// extension of `to`, in any case.
    ///
    /// Entries are in the order of their names, so they lie next to it. A name
    /// with another number of zeros can lie between.
    fn beside<'a>(
        &'a self,
        i: usize,
        path: &'a Path,
        from: &[&str],
        to: &'a [&str],
    ) -> impl Iterator<Item = usize> + use<'a> {
        const NEAR: usize = 16;
        let is = |path: &Path, of: &[&str]| media::ext_lower(path).is_some_and(|e| of.contains(&e.as_str()));
        let stem = |path: &'a Path| {
            let all = path.as_os_str().as_encoded_bytes();
            &all[..all.iter().rposition(|&b| b == b'.').unwrap_or(all.len())]
        };
        let path = Some(path).filter(|p| is(p, from));
        path.into_iter().flat_map(move |path| {
            (i.saturating_sub(NEAR)..(i + NEAR + 1).min(self.entries.len())).filter(move |&k| {
                let other = &self.entries[k].path;
                stem(other) == stem(path) && is(other, to)
            })
        })
    }

    /// Where the file `e` is now, for what was read from it meanwhile. None
    /// when it is gone or was written over.
    pub fn unchanged(&self, e: &Entry) -> Option<usize> {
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
    pub fn same_file(&self, e: &Entry) -> Option<usize> {
        self.find(&e.path).or_else(|| self.renamed(e)).filter(|&i| self.entries[i].same_version(e))
    }

    /// As `unchanged`, for what is kept by id. The file must still have the id
    /// it had, as SQLite can give a removed file's id to a file added since.
    pub fn unchanged_with_id(&self, e: &Entry) -> Option<usize> {
        self.unchanged(e).filter(|&i| self.entries[i].id == e.id)
    }

    /// Where file `i` of `old`, the list before this one, is now.
    ///
    /// It is found by its id, in one step. The path is compared too, as an id
    /// can go to another file, and is searched for when it does not match. A
    /// renamed or moved file kept its id.
    pub fn moved(&self, old: &[Entry], i: usize) -> Option<usize> {
        let was = old.get(i)?;
        // The version of a comic in volumes changes with its name (see `db::same_set`).
        let set = || self.find_id(was.id).filter(|&k| crate::db::same_set(was.version(), &self.entries[k]));
        self.renamed(was).or_else(|| self.find(&was.path)).or_else(set)
    }

    /// The same, and where a JPEG went that stood for its RAW file, that one.
    pub fn moved_or_raw(&self, old: &[Entry], i: usize) -> Option<usize> {
        self.moved(old, i).or_else(|| {
            let jpeg = &old.get(i)?.path;
            let at = self.entries.partition_point(|e| media::natural_cmp(&e.path, jpeg).is_lt());
            self.beside(at, jpeg, &media::JPEG, &crate::formats::RAW)
                .find(|&raw| self.listed(raw) && self.jpeg_beside(raw).is_none())
        })
    }

    /// Where `was` is by its id, which it kept if it has another name now. Under its own
    /// name, or one that differs in case only, it may have been written over as well.
    fn renamed(&self, was: &Entry) -> Option<usize> {
        let same = |now: &Entry| now.same_version(was) || crate::db::same_but_case(&now.path, &was.path);
        self.find_id(was.id).filter(|&k| same(&self.entries[k]))
    }

    /// Index of the entry with item id `id`, if it is in the library.
    pub fn find_id(&self, id: i64) -> Option<usize> {
        self.id_index.get(&id).copied()
    }

    pub fn path(&self, i: usize) -> Option<&Path> {
        self.entries.get(i).map(|e| e.path.as_path())
    }

    pub fn is_favorite(&self, i: usize) -> bool {
        self.entries.get(i).is_some_and(|e| self.favorite_set.contains(&e.id))
    }

    /// Flips entry `i` in or out of the favorites. Returns its item id and
    /// whether it is a favorite now, for the caller to save.
    pub fn toggle_favorite(&mut self, i: usize) -> Option<(i64, bool)> {
        let id = self.entries.get(i)?.id;
        self.touched.insert(id);
        let on = self.favorite_set.insert(id);
        if on {
            self.favorites.push(id);
        } else {
            self.favorite_set.remove(&id);
            self.favorites.retain(|&f| f != id);
        }
        Some((id, on))
    }

    /// Whether the library holds a book.
    pub fn has_books(&self) -> bool {
        self.source_counts.iter().any(|c| c.books > 0)
    }

    /// How many of the entries `v` the kind filter `kind` keeps.
    fn count_kind(&self, v: impl Iterator<Item = usize>, kind: KindFilter) -> usize {
        match kind {
            KindFilter::All => v.count(),
            KindFilter::Photos => v.filter(|&i| self.entries[i].kind == Kind::Image).count(),
            KindFilter::Videos => v.filter(|&i| self.entries[i].kind == Kind::Video).count(),
            KindFilter::Books => v.filter(|&i| self.entries[i].kind == Kind::Book).count(),
        }
    }

    /// The shape of entry `i`. None while it is not known.
    fn orientation(&self, i: usize) -> Option<Orientation> {
        let wh = *self.shapes.get(&self.entries.get(i)?.id).filter(|wh| wh.0 > 0 && wh.1 > 0)?;
        Some(match self.shape(i) {
            _ if is_square(wh) => Orientation::Square,
            shape if shape < 1.0 => Orientation::Tall,
            _ => Orientation::Wide,
        })
    }

    /// Whether entry `i` is the library's and of `orientation`.
    fn listed_as(&self, i: usize, orientation: Orientation) -> bool {
        kept(self.entries[i].id) && self.orientation(i) == Some(orientation)
    }

    fn is_kind(&self, i: usize, kind: KindFilter) -> bool {
        kind.takes(self.entries[i].kind)
    }

    /// The counts of the sidebar for `kind` and `orientation` together. None for
    /// every orientation, whose counts are kept.
    pub fn narrowed(&self, kind: KindFilter, orientation: Orientation) -> Option<Narrowed> {
        if orientation == Orientation::All {
            return None;
        }
        let fits = |i: usize| self.is_kind(i, kind) && self.listed_as(i, orientation);
        let count = |v: &mut dyn Iterator<Item = usize>| v.filter(|&i| fits(i)).count();
        let mut out = Narrowed { sources: vec![0; self.sources.len()], ..Default::default() };
        for (dir, files) in &self.dirs {
            let Some(si) = crate::db::source_of(&self.sources, dir) else { continue };
            let source = &self.sources[si];
            let n = count(&mut files.iter().copied().filter(|&i| !self.is_hidden(i)));
            if n == 0 {
                continue;
            }
            out.sources[si] += n;
            for d in dir.ancestors().take_while(|d| *d != source.path) {
                *out.folders.entry(d.to_path_buf()).or_default() += n;
            }
        }
        out.all = out.sources.iter().sum();
        let e = &self.entries;
        let unfinished =
            |&i: &usize| e[i].kind != Kind::Image && !self.is_finished(i) && kept(e[i].id) && !self.is_hidden(i);
        out.lists = ListCounts {
            favorites: count(&mut self.favorite_iter().filter(|&i| !self.is_hidden(i))),
            unfinished: count(&mut (0..e.len()).filter(unfinished)),
            rated: count(&mut self.rated_iter().filter(|&i| !self.is_hidden(i))),
            continued: count(&mut self.continue_iter().map(|(_, i)| i).filter(|&i| !self.is_hidden(i))),
            hidden: count(&mut self.hidden_iter()),
        };
        Some(out)
    }

    /// The files of the library of `kind` whose shape is not known. A picture
    /// whose header is still to be read is not among them.
    pub fn without_size(&self, kind: KindFilter) -> Vec<Entry> {
        let unknown = |e: &Entry| match self.shapes.get(&e.id) {
            Some(wh) => wh.0 == 0 || wh.1 == 0,
            None => e.kind != Kind::Image,
        };
        let wanted = |&(i, e): &(usize, &Entry)| kept(e.id) && self.is_kind(i, kind) && unknown(e);
        self.entries.iter().enumerate().filter(wanted).map(|(_, e)| e.clone()).collect()
    }

    /// How many files each list of the sidebar holds under the kind filter
    /// `kind`, without building the lists. The sidebar asks on every frame.
    pub fn list_counts(&self, kind: KindFilter) -> ListCounts {
        ListCounts {
            // One hidden just now is in the grid still, and in no list opened next.
            favorites: self.count_kind(self.favorite_iter().filter(|&i| !self.is_hidden(i)), kind),
            unfinished: self.count_unfinished(kind),
            rated: self.count_kind(self.rated_iter().filter(|&i| !self.is_hidden(i)), kind),
            continued: self.count_kind(self.continue_iter().map(|(_, i)| i).filter(|&i| !self.is_hidden(i)), kind),
            hidden: self.count_kind(self.hidden_iter(), kind),
        }
    }

    /// How many files `Scope::Unfinished` holds under `kind`.
    ///
    /// A library is mostly unfinished and the finished files are few, so those
    /// are taken off the count of all, which leaves hidden ones out at once.
    fn count_unfinished(&self, kind: KindFilter) -> usize {
        let of = |k| {
            let all: usize = self.source_counts.iter().map(|c| c.of(k)).sum();
            all.saturating_sub(self.count_kind(self.finished_iter(), k))
        };
        match kind {
            KindFilter::All => of(KindFilter::Videos) + of(KindFilter::Books),
            KindFilter::Photos => 0,
            KindFilter::Videos | KindFilter::Books => of(kind),
        }
    }

    /// The files watched or read to their end, but for hidden ones.
    fn finished_iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.watch
            .iter()
            .filter(|&(&id, w)| w.finished && kept(id))
            .filter_map(|(id, _)| self.id_index.get(id).copied())
            .filter(|&i| !self.is_hidden(i))
    }

    /// Favorites that are in the library now, in the order they were added.
    pub fn favorite_entries(&self) -> Vec<usize> {
        self.favorite_iter().collect()
    }

    fn favorite_iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.favorites
            .iter()
            .filter(|&&id| kept(id))
            .filter_map(|id| self.id_index.get(id).copied())
            .filter(|&i| self.listed(i))
    }

    /// Entry `i`'s stars, 0 when it has none.
    pub fn rating(&self, i: usize) -> u8 {
        self.entries.get(i).and_then(|e| self.ratings.get(&e.id)).copied().unwrap_or(0)
    }

    /// Gives entry `i` `stars` (0 to 5, where 0 takes the rating away). Returns
    /// its item id and the stars, for the caller to save.
    pub fn set_rating(&mut self, i: usize, stars: u8) -> Option<(i64, u8)> {
        let id = self.entries.get(i)?.id;
        self.touched.insert(id);
        let stars = stars.min(5);
        if stars == 0 {
            self.ratings.remove(&id);
        } else {
            self.ratings.insert(id, stars);
        }
        Some((id, stars))
    }

    /// The A-B loop kept for the video at entry `i`.
    pub fn loop_of(&self, i: usize) -> Option<(f64, f64)> {
        self.loops.get(&self.entries.get(i)?.id).copied()
    }

    /// Keeps the A-B loop of the video at entry `i`, or forgets it (None).
    /// Returns its item id when that changed anything, for the caller to save.
    pub fn set_loop(&mut self, i: usize, ab: Option<(f64, f64)>) -> Option<i64> {
        let id = self.entries.get(i)?.id;
        let before = match ab {
            Some(ab) => self.loops.insert(id, ab),
            None => self.loops.remove(&id),
        };
        (before != ab).then(|| self.touched.insert(id))?;
        Some(id)
    }

    /// Files rated `RATED_MIN` or more that are in the library now.
    pub fn rated_entries(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.rated_iter().collect();
        v.sort_unstable();
        v
    }

    fn rated_iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.ratings
            .iter()
            .filter(|&(&id, &s)| s >= RATED_MIN && kept(id))
            .filter_map(|(id, _)| self.id_index.get(id).copied())
            .filter(|&i| self.listed(i))
    }

    /// The files with the tag `name`, or any with None, in no order.
    fn tagged_iter(&self, name: Option<&str>) -> impl Iterator<Item = usize> + '_ {
        let files = self.tags.files(name).into_iter().filter(|&id| kept(id));
        files.filter_map(|id| self.id_index.get(&id).copied()).filter(|&i| self.listed(i))
    }

    /// Every tag in the order the sidebar has them, with how many files the filters leave of
    /// it. The first is for the files with any.
    pub fn count_tags(&self, kind: KindFilter, orientation: Orientation) -> Vec<(Option<String>, usize)> {
        // One hidden just now is in the grid still, and in no list opened next.
        let left = |&i: &usize| {
            !self.is_hidden(i)
                && self.is_kind(i, kind)
                && (orientation == Orientation::All || self.listed_as(i, orientation))
        };
        let names = self.tags.names().into_iter().map(Some);
        let names = (!self.tags.is_empty()).then_some(None).into_iter().chain(names);
        names.map(|name| (name.clone(), self.tagged_iter(name.as_deref()).filter(left).count())).collect()
    }

    /// Pictures whose date taken has not been read yet.
    pub fn without_taken(&self) -> Vec<Entry> {
        self.entries.iter().filter(|e| e.kind == Kind::Image && !self.taken.contains_key(&e.id)).cloned().collect()
    }

    /// Takes the prompts kept in the database. One of a file written over since
    /// is left out, and one read here meanwhile is newer.
    pub fn take_prompts(&mut self, kept: HashMap<i64, (crate::media::Version, Box<str>)>) {
        for (id, (version, text)) in kept {
            let here = self.find_id(id).and_then(|i| self.entries.get(i));
            if here.is_some_and(|e| e.version().same_as(version)) {
                self.prompts.entry(id).or_insert(text);
            }
        }
    }

    /// Pictures and videos that can hold a prompt and have not been looked in yet.
    pub fn without_prompt(&self) -> Vec<Entry> {
        let new =
            |e: &&Entry| e.kind != Kind::Book && !self.prompts.contains_key(&e.id) && crate::ai_meta::may_have(&e.path);
        self.entries.iter().filter(new).cloned().collect()
    }

    /// Pictures whose header has not been read for their shape yet.
    pub fn without_shape(&self) -> Vec<Entry> {
        self.entries.iter().filter(|e| e.kind == Kind::Image && !self.shapes.contains_key(&e.id)).cloned().collect()
    }

    /// Entry `i`'s width over height in the justified grid. It is what was read
    /// or learned, else a video's usual 16:9, a book's page or a square.
    pub fn shape(&self, i: usize) -> f32 {
        let Some(e) = self.entries.get(i) else { return 1.0 };
        match self.shapes.get(&e.id) {
            Some(&(w, h)) if w > 0 && h > 0 => {
                // A quarter turn by the user swaps the sides.
                if crate::turn::of(&e.path) % 2 == 1 { h as f32 / w as f32 } else { w as f32 / h as f32 }
            }
            _ => match e.kind {
                Kind::Video => 16.0 / 9.0,
                Kind::Book => 1.0 / 1.414,
                Kind::Image => 1.0,
            },
        }
    }

    /// Takes entry `i`'s shape from its whole-picture thumbnail when no
    /// header said it. Returns whether that changed its shape.
    pub fn learn_shape(&mut self, i: usize, wh: (u32, u32)) -> bool {
        let Some(e) = self.entries.get(i) else { return false };
        // Kept as the file has it: the thumbnail is turned as the user turned it.
        let wh = if crate::turn::of(&e.path) % 2 == 1 { (wh.1, wh.0) } else { wh };
        if e.id == 0 || wh.0 == 0 || wh.1 == 0 || self.shapes.get(&e.id).is_some_and(|&(w, h)| w > 0 && h > 0) {
            return false;
        }
        let before = self.shape(i);
        let id = e.id;
        self.shapes.insert(id, wh);
        (self.shape(i) - before).abs() > 0.01
    }

    /// When entry `i` was taken, or else when it was last modified, both as
    /// a clock where it happened showed it.
    fn taken_or_modified(&self, i: usize) -> i64 {
        let e = &self.entries[i];
        self.taken
            .get(&e.id)
            .copied()
            .filter(|&t| t != 0)
            .unwrap_or_else(|| crate::camera::on_local_clock(e.mtime as i64))
    }

    /// The time entry `i` is sorted by, as a clock where it happened showed it.
    /// None when `sort` is not by a date.
    pub fn dated(&self, i: usize, sort: SortBy) -> Option<i64> {
        match sort {
            SortBy::Taken => Some(self.taken_or_modified(i)),
            SortBy::Date => Some(crate::camera::on_local_clock(self.entries[i].mtime as i64)),
            SortBy::Name | SortBy::Size => None,
        }
    }

    /// The video's length in seconds, or the book's page count, once known.
    pub fn duration(&self, i: usize) -> Option<f64> {
        self.watch.get(&self.entries.get(i)?.id)?.duration
    }

    /// Where to start entry `i`, which is where the user stopped, unless that
    /// was at the very start or end.
    pub fn resume_at(&self, i: usize) -> Option<f64> {
        let w = self.watch.get(&self.entries.get(i)?.id)?;
        (w.position > 0.0).then_some(w.position)
    }

    /// How far into entry `i` the user got, 0 to 1, for the tile's bar.
    pub fn progress(&self, i: usize) -> Option<f32> {
        let w = self.watch.get(&self.entries.get(i)?.id)?;
        let d = w.duration.filter(|d| *d > 0.0)?;
        (w.position > 0.0).then(|| (w.position / d).clamp(0.0, 1.0) as f32)
    }

    /// Notes that entry `i` is at `pos` of `dur` seconds. Returns the item id
    /// and what to save, when that changed.
    ///
    /// Near the start nothing is kept. Near the end it counts as watched and
    /// starts over next time. `finished` marks it as watched to its end, for
    /// good (see `at_video_end`), and what to save says whether it was now. The
    /// mark from before may have been taken off in another rosier since.
    pub fn record(&mut self, i: usize, pos: f64, dur: f64, finished: bool, now: i64) -> Option<(i64, Watch)> {
        let id = self.entries.get(i)?.id;
        let w = self.watch.entry(id).or_default();
        if dur > 0.0 {
            w.duration = Some(dur);
        }
        let near_end = dur > 0.0 && pos >= dur - RESUME_MARGIN || at_video_end(pos, dur);
        let position = if pos < RESUME_MARGIN || near_end { 0.0 } else { pos };
        w.finished |= finished;
        let ended = note_end(&mut self.ended, id, finished);
        if position == 0.0 && w.position == 0.0 && !ended {
            return None;
        }
        w.position = position;
        w.at = now;
        self.noted.insert(id);
        Some((id, Watch { finished, ..*w }))
    }

    /// Takes entry `i` off Continue watching by forgetting where it stopped, as
    /// when it is watched or read to its end.
    ///
    /// Its length and its watched parts stay. Returns the item id and what to
    /// save, or None when it had no place to forget.
    pub fn forget_place(&mut self, i: usize) -> Option<(i64, Watch)> {
        let id = self.entries.get(i)?.id;
        let w = self.watch.get_mut(&id).filter(|w| w.position > 0.0)?;
        w.position = 0.0;
        self.noted.insert(id);
        Some((id, Watch { finished: false, ..*w }))
    }

    /// The page to open book entry `i` at, which is where reading stopped,
    /// unless that was the first page or the book was read to its end.
    pub fn resume_page(&self, i: usize) -> Option<usize> {
        let w = self.watch.get(&self.entries.get(i)?.id)?;
        (w.position >= 1.0).then_some(w.position as usize)
    }

    /// Notes that book entry `i` of `pages` pages shows `page` first. `last` is
    /// the first page of its last view. Returns the item id and what to save,
    /// when that changed.
    ///
    /// On the first page nothing is kept, and on the last view it opens at its
    /// start next time. `finished` marks it as read to its end, for good (what to
    /// save says it as in `record`).
    pub fn record_page(
        &mut self,
        i: usize,
        page: usize,
        pages: usize,
        last: usize,
        finished: bool,
        now: i64,
    ) -> Option<(i64, Watch)> {
        if pages == 0 {
            return None;
        }
        let id = self.entries.get(i)?.id;
        let w = self.watch.entry(id).or_default();
        let position = if page >= last { 0.0 } else { page as f64 };
        w.finished |= finished;
        let ended = note_end(&mut self.ended, id, finished);
        if w.position == position && !ended && (position == 0.0 || w.duration == Some(pages as f64)) {
            return None;
        }
        w.duration = Some(pages as f64);
        w.position = position;
        w.at = now;
        self.noted.insert(id);
        Some((id, Watch { finished, ..*w }))
    }

    /// Whether entry `i` was watched or read to its end.
    pub fn is_finished(&self, i: usize) -> bool {
        self.entries.get(i).and_then(|e| self.watch.get(&e.id)).is_some_and(|w| w.finished)
    }

    /// Takes the mark of a finished video or book off entry `i`. Returns the
    /// item id and what to save, or None when it had none.
    pub fn unfinish(&mut self, i: usize) -> Option<(i64, Watch)> {
        let id = self.entries.get(i)?.id;
        let w = self.watch.get_mut(&id).filter(|w| w.finished)?;
        w.finished = false;
        self.ended.remove(&id);
        self.noted.insert(id);
        Some((id, *w))
    }

    /// Adds `secs` of playback at `pos` of `dur` seconds to entry `i`'s
    /// watch profile. Returns the item id.
    pub fn add_watched(&mut self, i: usize, pos: f64, dur: f64, secs: f64) -> Option<i64> {
        if dur <= 0.0 || secs <= 0.0 || !(0.0..dur).contains(&pos) {
            return None;
        }
        let id = self.entries.get(i)?.id;
        let bins = self.heat.entry(id).or_insert_with(|| vec![0.0; HEAT_BINS]);
        let b = ((pos * HEAT_BINS as f64 / dur) as usize).min(HEAT_BINS - 1);
        bins[b] += secs as f32;
        Some(id)
    }

    /// Entry `i`'s watch profile, smoothed over neighboring stretches and
    /// scaled to 0..=1. None until some part of it has been watched about
    /// twice, as a video watched once through is flat and shows nothing.
    pub fn heat_profile(&self, i: usize) -> Option<Vec<f32>> {
        let e = self.entries.get(i)?;
        let bins = self.heat.get(&e.id)?;
        let per_bin = (self.watch.get(&e.id)?.duration? / HEAT_BINS as f64) as f32;
        let smooth = crate::scenes::smoothed(bins);
        let max = crate::scenes::watched_most(&smooth, per_bin)?;
        Some(smooth.iter().map(|b| b / max).collect())
    }

    /// The videos in the library that have scenes, in its order, with those (see
    /// `scenes::of_video`).
    pub fn scenes(&self, of: crate::prefs::ScenesOf) -> Vec<(usize, Vec<crate::scenes::Scene>)> {
        let loops = self.loops.keys().filter(|_| of.loops());
        let ids: BTreeSet<i64> =
            loops.chain(self.heat.keys().filter(|_| of.watched())).copied().filter(|&id| kept(id)).collect();
        let of_video = |id: i64| {
            let i = self.find_id(id).filter(|&i| self.entries[i].kind == Kind::Video && !self.is_hidden(i))?;
            let bins = self.heat.get(&id).filter(|_| of.watched()).map_or(&[][..], |bins| bins);
            let ab = self.loops.get(&id).copied().filter(|_| of.loops());
            let parts = crate::scenes::of_video(ab, bins, self.duration(i));
            let scenes: Vec<_> =
                parts.into_iter().map(|(from, to)| crate::scenes::Scene { item: id, from, to }).collect();
            (!scenes.is_empty()).then_some((i, scenes))
        };
        let mut out: Vec<_> = ids.into_iter().filter_map(of_video).collect();
        out.sort_unstable_by_key(|&(i, _)| i);
        out
    }

    /// Notes a video's length read in the background.
    pub fn set_duration(&mut self, id: i64, dur: f64) {
        self.watch.entry(id).or_default().duration = Some(dur);
    }

    /// Videos in the library whose length is not known yet.
    pub fn without_duration(&self) -> Vec<Entry> {
        self.entries
            .iter()
            .filter(|e| e.kind == Kind::Video && self.watch.get(&e.id).is_none_or(|w| w.duration.is_none()))
            .cloned()
            .collect()
    }

    /// Videos and books stopped part way, the most recently watched or
    /// read first.
    pub fn continue_entries(&self) -> Vec<usize> {
        let mut v: Vec<(i64, usize)> = self.continue_iter().collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.into_iter().map(|(_, i)| i).collect()
    }

    /// The entries of `continue_entries` in no order, each with when it was
    /// last watched or read.
    fn continue_iter(&self) -> impl Iterator<Item = (i64, usize)> + '_ {
        self.watch
            .iter()
            .filter(|&(&id, w)| w.position > 0.0 && kept(id))
            .filter_map(|(id, w)| Some((w.at, *self.id_index.get(id)?)))
            .filter(|&(_, i)| self.listed(i))
    }

    /// `shown_matching` with nothing typed in the search box.
    #[cfg(test)]
    pub fn shown(
        &self,
        scope: &Scope,
        subfolders: Subfolders,
        kind: KindFilter,
        sort: SortBy,
        dir: Option<Dir>,
    ) -> Vec<usize> {
        let filter = (kind, Orientation::All);
        self.shown_matching(scope, subfolders, filter, sort, dir, &crate::query::Query::default())
    }

    /// Which files the grid shows for `scope`, the filters and `query`, in `sort`
    /// order, run in `dir` (None: the way each sort runs by default).
    ///
    /// A folder shows its subfolders' files too unless `subfolders` excludes
    /// them.
    pub fn shown_matching(
        &self,
        scope: &Scope,
        subfolders: Subfolders,
        (kind, orientation): (KindFilter, Orientation),
        sort: SortBy,
        dir: Option<Dir>,
        query: &crate::query::Query,
    ) -> Vec<usize> {
        let e = &self.entries;
        let mut shown: Vec<usize> = match scope {
            Scope::All => (0..e.len()).filter(|&i| kept(e[i].id) && self.listed(i)).collect(),
            Scope::Favorites => self.favorite_entries(),
            Scope::Boards | Scope::Scenes => Vec::new(),
            Scope::Unfinished => (0..e.len())
                .filter(|&i| e[i].kind != Kind::Image && !self.is_finished(i) && kept(e[i].id) && self.listed(i))
                .collect(),
            Scope::Rated => self.rated_entries(),
            Scope::Continue => self.continue_entries(),
            Scope::Tag(name) => {
                let mut v: Vec<usize> = self.tagged_iter(name.as_deref()).collect();
                v.sort_unstable();
                v
            }
            Scope::Folder(p) if subfolders == Subfolders::Included => {
                let mut v: Vec<usize> = self
                    .dirs
                    .iter()
                    .filter(|(d, _)| d.starts_with(p))
                    .flat_map(|(_, files)| files.iter().copied())
                    // A folder looked at lists its files itself, and none above it does.
                    .filter(|&i| self.listed(i) && (kept(e[i].id) || e[i].path.parent() == Some(p)))
                    .collect();
                // In the library's order: the map of folders gives another
                // on each rescan, and the sorts below keep ties as they come.
                v.sort_unstable();
                v
            }
            Scope::Folder(p) => self.own_files(p),
            // Shown again from here: it stays in the list until it changes.
            Scope::Hidden => {
                let mut v: Vec<usize> = self
                    .hidden
                    .iter()
                    .chain(&self.lingering)
                    .filter(|&&id| kept(id))
                    .filter_map(|id| self.id_index.get(id).copied())
                    .collect();
                v.sort_unstable();
                v.dedup();
                v
            }
        };
        shown.retain(|&i| self.is_kind(i, kind));
        if orientation != Orientation::All {
            shown.retain(|&i| self.listed_as(i, orientation));
        }
        // Before the sort, which then has only what matches to put in order.
        self.search(&mut shown, query);
        match sort {
            // Index order is natural path order; favorites stay in the
            // order they were added, and videos to continue most recent first.
            // Rated: the most stars first, in path order within each.
            SortBy::Name if *scope == Scope::Rated => match dir {
                Some(Dir::Asc) => shown.sort_unstable_by_key(|&i| (self.rating(i), i)),
                _ => shown.sort_unstable_by_key(|&i| (std::cmp::Reverse(self.rating(i)), i)),
            },
            SortBy::Name if !matches!(scope, Scope::Favorites | Scope::Continue) => shown.sort_unstable(),
            SortBy::Name => {}
            SortBy::Date => sort_on(&mut shown, dir.unwrap_or(Dir::Desc), |i| e[i].mtime),
            SortBy::Size => sort_on(&mut shown, dir.unwrap_or(Dir::Desc), |i| e[i].size),
            SortBy::Taken => sort_on(&mut shown, dir.unwrap_or(Dir::Desc), |i| self.taken_or_modified(i)),
        }
        // A list's own order runs one way: paths and favorites from the
        // first, videos to continue from the most recent. Stars are sorted
        // above, so that equal stars stay in path order either way.
        let own = if *scope == Scope::Continue { Dir::Desc } else { Dir::Asc };
        if sort == SortBy::Name && *scope != Scope::Rated && dir.is_some_and(|d| d != own) {
            shown.reverse();
        }
        shown
    }

    /// Whether a list with `only` has entry `i`.
    pub fn fits(&self, i: usize, only: &Only) -> bool {
        let mut found = vec![i];
        self.search(&mut found, &only.query);
        let shape = only.orientation == Orientation::All || self.listed_as(i, only.orientation);
        !found.is_empty() && shape && self.is_kind(i, only.kind)
    }

    /// Keeps the files of `shown` that match `query`, in their order.
    pub fn search(&self, shown: &mut Vec<usize>, query: &crate::query::Query) {
        if query.is_empty() {
            return;
        }
        if self.prompts.is_empty() {
            shown.retain(|&i| self.keys.get(i).is_some_and(|k| query.matches(k)));
            return;
        }
        shown.retain(|&i| {
            let prompt = self.entries.get(i).and_then(|e| self.prompts.get(&e.id)).map_or("", |p| p);
            self.keys.get(i).is_some_and(|k| query.matches_either(k, prompt))
        });
    }

    /// Files a pane plays for `source`, in order. A folder plays only its
    /// own files, not its subfolders'.
    pub fn items_for(&self, source: &PaneSource) -> Vec<usize> {
        match source {
            PaneSource::Favorites => self.favorite_entries(),
            PaneSource::Folder(dir) => self.own_files(dir),
        }
    }

    /// The folder or book entry `i` counts as when it is opened. A book is
    /// itself, any other file its folder. None for a file only looked at.
    pub fn opened_as(&self, i: usize) -> Option<&Path> {
        let e = self.entries.get(i).filter(|e| kept(e.id))?;
        if e.kind == Kind::Book { Some(&e.path) } else { e.path.parent() }
    }

    /// The files that stand for `path`, a folder or book opened before. They
    /// are the first `n` directly in the folder, or the book. Empty when it is
    /// not in the library now (hidden, or on a drive that is out).
    pub fn stand_for(&self, path: &Path, n: usize) -> Vec<usize> {
        if let Some(files) = self.dirs.get(path) {
            return files.iter().copied().filter(|&i| self.listed(i)).take(n).collect();
        }
        self.find(path).filter(|&i| self.listed(i)).into_iter().collect()
    }

    /// Files directly in `dir`, not in its subfolders, in natural order. One no
    /// scan lists, which was asked for by itself, is not among them.
    fn own_files(&self, dir: &Path) -> Vec<usize> {
        let of_scans = |i: usize| kept(self.entries[i].id) || !media::dot_name(&self.entries[i].path);
        self.dirs.get(dir).map_or_default(|v| v.iter().copied().filter(|&i| self.listed(i) && of_scans(i)).collect())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn entry(id: i64, path: &str, kind: Kind, size: u64, mtime: u64) -> Entry {
        Entry { id, path: PathBuf::from(path), kind, size, mtime, mtime_ns: 0 }
    }

    #[test]
    fn a_file_looked_at_twice_keeps_its_id() {
        let first = visit_entries(vec![entry(0, "/v/twice.jpg", Kind::Image, 1, 1)]);
        let again =
            visit_entries(vec![entry(0, "/v/twice.jpg", Kind::Image, 1, 1), entry(0, "/v/new.jpg", Kind::Image, 1, 1)]);
        assert_eq!(first[0].id, again[0].id);
        assert!(again[1].id < 0 && again[1].id != again[0].id);
    }

    /// A tile's shape in the justified grid is what the file says, turned as
    /// the user turned it, and a usual one until that is known.
    #[test]
    fn a_shape_comes_from_the_file_and_follows_the_turn() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/shapes") }];
        let items = vec![
            entry(1, "/shapes/1.jpg", Kind::Image, 1, 1),
            entry(2, "/shapes/2.mp4", Kind::Video, 1, 1),
            entry(3, "/shapes/3.cbz", Kind::Book, 1, 1),
            entry(4, "/shapes/4.jpg", Kind::Image, 1, 1),
        ];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        assert_eq!([lib.shape(0), lib.shape(1), lib.shape(9)], [1.0, 16.0 / 9.0, 1.0]);
        assert!((0.70..0.71).contains(&lib.shape(2)), "a book's page");
        assert_eq!(lib.without_shape().iter().map(|e| e.id).collect::<Vec<_>>(), [1, 4], "pictures only");
        // A header that gives no size leaves the usual one.
        for unread in [(0, 0), (0, 5), (5, 0)] {
            lib.shapes.insert(1, unread);
            assert_eq!(lib.shape(0), 1.0);
        }
        assert_eq!(lib.without_shape().iter().map(|e| e.id).collect::<Vec<_>>(), [4], "read already");
        // The thumbnail then says it, once.
        assert!(!lib.learn_shape(0, (0, 200)) && !lib.learn_shape(0, (300, 0)) && !lib.learn_shape(9, (3, 2)));
        assert!(lib.learn_shape(0, (300, 200)));
        assert_eq!(lib.shape(0), 1.5);
        assert!(!lib.learn_shape(0, (100, 200)), "known already");
        assert_eq!(lib.shape(0), 1.5);
        assert!(!lib.learn_shape(3, (300, 300)), "a square looks as it did");
        assert_eq!(lib.shapes.get(&4), Some(&(300, 300)));
        // Turned by the user, the sides swap, and a thumbnail comes turned.
        crate::turn::turn(Path::new("/shapes/1.jpg"), 1);
        assert!((lib.shape(0) - 200.0 / 300.0).abs() < 1e-6);
        lib.shapes.remove(&1);
        assert!(lib.learn_shape(0, (200, 300)));
        assert_eq!(lib.shapes.get(&1), Some(&(300, 200)), "kept as the file has it");
        crate::turn::forget(Path::new("/shapes/1.jpg"));
        lib.shapes.insert(1, (300, 100));
        assert_eq!(lib.shape(0), 3.0);
    }

    /// Ten seconds from either end, or the last twentieth of a long video,
    /// count as not started or watched.
    #[test]
    fn a_place_is_kept_only_away_from_both_ends() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
        let kept_at = |pos: f64, dur: f64| {
            let mut lib = Library::default();
            let items = vec![entry(1, "/a/1.mp4", Kind::Video, 1, 1)];
            lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
            lib.record(0, 30.0, 0.0, false, 1);
            assert_eq!(lib.duration(0), None, "a length of 0 is not known yet");
            lib.record(0, pos, dur, false, 2);
            lib.resume_at(0)
        };
        assert_eq!(kept_at(9.9, 100.0), None);
        assert_eq!(kept_at(10.0, 100.0), Some(10.0));
        assert_eq!(kept_at(89.0, 100.0), Some(89.0));
        assert_eq!(kept_at(90.0, 100.0), None);
        assert_eq!(kept_at(949.0, 1000.0), Some(949.0));
        assert_eq!(kept_at(950.0, 1000.0), None);
    }

    /// Where playback went is counted in the stretch of the video it is in.
    #[test]
    fn watched_seconds_go_to_their_stretch() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
        let mut lib = Library::default();
        let items = vec![entry(1, "/a/1.mp4", Kind::Video, 1, 1)];
        lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        let dur = 2.0 * HEAT_BINS as f64;
        for (pos, dur, secs) in [(1.0, 0.0, 1.0), (1.0, dur, 0.0), (-1.0, dur, 1.0), (dur, dur, 1.0)] {
            assert_eq!(lib.add_watched(0, pos, dur, secs), None);
        }
        assert_eq!(lib.add_watched(0, 0.5, dur, 2.0), Some(1));
        lib.add_watched(0, 7.0, dur, 4.0);
        lib.add_watched(0, 7.5, dur, 1.0);
        lib.add_watched(0, dur - 0.1, dur, 3.0);
        let bins = &lib.heat[&1];
        assert_eq!((bins[0], bins[3], bins[HEAT_BINS - 1]), (2.0, 5.0, 3.0));
        assert_eq!(bins.iter().sum::<f32>(), 10.0);
    }

    /// Folders looked at are held once each, read anew, merged and let go
    /// one by one.
    #[test]
    fn folders_looked_at_are_held_once_and_let_go_alone() {
        let dir = |d: &str| PathBuf::from(format!("/looked/{d}"));
        let files = |paths: &[&str]| -> Vec<Entry> {
            paths.iter().map(|p| entry(-1, &format!("/looked/{p}"), Kind::Image, 1, 1)).collect()
        };
        let holds = |l: &Looked, dirs: &[&str], paths: &[&str]| {
            let mut held = l.dirs.clone();
            held.sort();
            assert_eq!(held, dirs.iter().map(|d| dir(d)).collect::<Vec<_>>());
            let shown: Vec<_> = l.entries().iter().map(|e| e.path.clone()).collect();
            assert_eq!(shown, paths.iter().map(|p| dir(p)).collect::<Vec<_>>());
        };
        let b = Looked::default().with(dir("b"), files(&["b/1.jpg", "b/2.jpg"]));
        let ab = b.with(dir("a"), files(&["a/1.jpg"]));
        holds(&ab, &["a", "b"], &["a/1.jpg", "b/1.jpg", "b/2.jpg"]);
        assert!(ab.has(&dir("b")) && !b.has(&dir("a")));
        assert!(ab.covers(&b) && !b.covers(&ab));
        // Read again after a file went and another came.
        let anew = ab.with(dir("b"), files(&["b/2.jpg", "b/3.jpg"]));
        holds(&anew, &["a", "b"], &["a/1.jpg", "b/2.jpg", "b/3.jpg"]);
        // The other's read of a folder both hold wins.
        let bc = Looked::default().with(dir("b"), files(&["b/9.jpg"])).with(dir("c"), files(&["c/1.jpg"]));
        holds(&ab.union(&bc), &["a", "b", "c"], &["a/1.jpg", "b/9.jpg", "c/1.jpg"]);
        holds(&ab.keep(&[dir("a"), dir("z")]), &["a"], &["a/1.jpg"]);
        holds(&ab.keep(&[dir("b"), dir("a")]), &["a", "b"], &["a/1.jpg", "b/1.jpg", "b/2.jpg"]);
        // The library took `b` in. Its scan left the hidden folder out, so
        // that one stays looked at.
        let ab = ab.with(dir("b/.kept"), files(&["b/.kept/1.jpg"]));
        let source = |p: PathBuf| vec![Source { id: 1, path: p }];
        holds(&ab.without_held(&source(dir("b")), &[]), &["a", "b/.kept"], &["a/1.jpg", "b/.kept/1.jpg"]);
        holds(
            &ab.without_held(&source(dir("z")), &[]),
            &["a", "b", "b/.kept"],
            &["a/1.jpg", "b/.kept/1.jpg", "b/1.jpg", "b/2.jpg"],
        );
    }

    /// A file let go with its folder gets a new id when it is opened again,
    /// so what was noted for the old one is not taken for its own.
    #[test]
    fn a_file_let_go_gets_a_new_id() {
        let read = || visit_entries(vec![entry(0, "/let-go/1.jpg", Kind::Image, 1, 1)]);
        let first = read();
        let looked = Looked::default().with(PathBuf::from("/let-go"), first.clone());
        assert_eq!(read()[0].id, first[0].id, "while it is held");
        looked.keep(&[]);
        assert_ne!(read()[0].id, first[0].id);
    }

    /// The database knows nothing of files only looked at, so a read of it
    /// leaves what was noted for them. What it says of the library's own
    /// files takes the place of what was there.
    #[test]
    fn a_reload_keeps_what_was_noted_for_files_looked_at() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
        let items = vec![entry(1, "/a/1.jpg", Kind::Image, 1, 1)];
        let mut lib = Library::default();
        for id in [1, -5] {
            lib.ratings.insert(id, 4);
            lib.favorites.push(id);
            lib.favorite_set.insert(id);
            lib.hidden.insert(id);
            lib.taken.insert(id, 9);
            lib.watch.insert(id, Watch { duration: Some(60.0), ..Default::default() });
            lib.heat.insert(id, vec![1.0]);
        }
        let (inside, outside) = (PathBuf::from("/a/in.cbz"), PathBuf::from("/out/side.cbz"));
        for p in [&inside, &outside] {
            lib.bookmarks.extend([(p.clone(), [3].into())]);
            lib.shifts.extend([(p.clone(), Default::default())]);
            lib.layouts.extend([(p.clone(), crate::book::Layout::from_bits(1))]);
        }
        lib.apply(snapshot(&sources, items));
        fn only<K: Clone + Ord, V>(m: &HashMap<K, V>) -> Vec<K> {
            m.keys().cloned().collect()
        }
        assert_eq!([only(&lib.ratings), only(&lib.taken), only(&lib.watch), only(&lib.heat)], [[-5]; 4]);
        assert_eq!(lib.hidden, HashSet::from([-5]));
        assert_eq!(lib.favorites, [-5]);
        assert_eq!([only(&lib.bookmarks), only(&lib.shifts), only(&lib.layouts)], [(); 3].map(|()| [outside.clone()]));
    }

    #[test]
    fn a_reload_keeps_the_shapes_learned_from_thumbnails() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
        let items = vec![entry(1, "/a/1.webp", Kind::Image, 1, 1)];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items.clone()), vec![], vec![]);
        lib.shapes.insert(1, (300, 200));
        let snapshot = Snapshot { ratings: HashMap::from([(2, 3)]), ..snapshot(&sources, items) };
        lib.apply(snapshot);
        assert_eq!(lib.shapes.get(&1), Some(&(300, 200)));
    }

    /// A database read of `items` with nothing marked.
    fn snapshot(sources: &[Source], items: Vec<Entry>) -> Snapshot {
        Snapshot {
            tags: HashMap::new(),
            private_tags: HashSet::new(),
            searches: Vec::new(),
            sources: sources.to_vec(),
            index: Index::build(sources, items),
            favorites: vec![],
            excluded: vec![],
            hidden: HashSet::new(),
            watch: HashMap::new(),
            heat: HashMap::new(),
            loops: HashMap::new(),
            ratings: HashMap::new(),
            taken: HashMap::new(),
            shapes: HashMap::new(),
            layouts: HashMap::new(),
            crops: HashMap::new(),
            recent: Vec::new(),
            shifts: HashMap::new(),
            bookmarks: HashMap::new(),
            turns: HashMap::new(),
        }
    }

    /// Of what a scan found edited, replaced and renamed, each loses what was
    /// the old file's and keeps what is the user's. The others keep all.
    #[test]
    fn a_scans_changes_reach_what_is_kept_in_memory() {
        let mut lib = Library::default();
        for id in 1..=3 {
            lib.ratings.insert(id, 4);
            lib.favorites.push(id);
            lib.favorite_set.insert(id);
            lib.hidden.insert(id);
            lib.taken.insert(id, 9);
            lib.shapes.insert(id, (2, 1));
            lib.watch.insert(id, Watch { duration: Some(60.0), position: 30.0, at: 1, ..Default::default() });
            lib.heat.insert(id, vec![1.0]);
        }
        let path = |n: &str| PathBuf::from(format!("/scan-changes/{n}"));
        for n in ["gone.cbz", "old.cbz", "same.cbz"] {
            lib.bookmarks.extend([(path(n), Default::default())]);
            lib.layouts.extend([(path(n), crate::book::Layout::from_bits(1))]);
            crate::turn::turn(&path(n), 1);
        }
        lib.apply_sync(&crate::db::SyncStats {
            changed_ids: vec![1],
            replaced_ids: vec![2],
            replaced: vec![path("gone.cbz")],
            renamed: vec![(path("old.cbz"), path("Old.cbz"))],
            ..Default::default()
        });
        let kept = |id: i64| {
            (
                [lib.ratings.contains_key(&id), lib.favorite_set.contains(&id), lib.hidden.contains(&id)],
                [
                    lib.taken.contains_key(&id),
                    lib.shapes.contains_key(&id),
                    lib.watch.contains_key(&id),
                    lib.heat.contains_key(&id),
                ],
            )
        };
        assert_eq!(kept(1), ([true; 3], [false; 4]), "edited");
        assert_eq!(kept(2), ([false; 3], [false; 4]), "replaced");
        assert_eq!(kept(3), ([true; 3], [true; 4]), "untouched");
        assert_eq!(lib.favorites, vec![1, 3]);
        let of = |n: &str| {
            (lib.bookmarks.contains_key(&path(n)), lib.layouts.contains_key(&path(n)), crate::turn::of(&path(n)))
        };
        assert!(!of("gone.cbz").0 && of("gone.cbz").2 == 0, "replaced");
        assert_eq!(of("old.cbz"), (false, false, 0));
        assert_eq!(of("Old.cbz"), (true, true, 1), "renamed");
        assert_eq!(of("same.cbz"), (true, true, 1));
        for n in ["Old.cbz", "same.cbz"] {
            crate::turn::forget(&path(n));
        }
        // One moved to where another was, deleted before, has nothing of that.
        lib.bookmarks.extend([(path("there.cbz"), Default::default())]);
        lib.layouts.extend([(path("there.cbz"), crate::book::Layout::from_bits(1))]);
        crate::turn::turn(&path("there.cbz"), 1);
        crate::turn::turn(&path("moves.cbz"), 2);
        lib.apply_sync(&crate::db::SyncStats {
            moved_onto: vec![path("there.cbz")],
            renamed: vec![(path("moves.cbz"), path("there.cbz"))],
            ..Default::default()
        });
        assert!(!lib.bookmarks.contains_key(&path("there.cbz")) && !lib.layouts.contains_key(&path("there.cbz")));
        assert_eq!(crate::turn::of(&path("there.cbz")), 2, "its own");
        crate::turn::forget(&path("there.cbz"));
        // Another file came under a deleted one's name in another case. It is renamed and
        // then replaced, and has nothing of the deleted one.
        lib.bookmarks.extend([(path("Case.cbz"), Default::default())]);
        lib.apply_sync(&crate::db::SyncStats {
            replaced: vec![path("CASE.cbz")],
            renamed: vec![(path("Case.cbz"), path("CASE.cbz"))],
            ..Default::default()
        });
        assert!(!lib.bookmarks.contains_key(&path("CASE.cbz")));
    }

    /// A favorite given stars keeps its place among the favorites when the
    /// library is read again, and new ones go last in the order added.
    #[test]
    fn stars_do_not_move_a_favorite() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
        let items: Vec<Entry> = (1..=5).map(|n| entry(n, &format!("/a/{n}.jpg"), Kind::Image, 1, 1)).collect();
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items.clone()), vec![1, 2, 3], vec![]);
        lib.set_rating(0, 5);
        lib.toggle_favorite(4);
        lib.toggle_favorite(3);
        lib.toggle_favorite(1);
        // One from outside the library, which the database does not have.
        lib.favorites.push(-1);
        lib.touched.insert(-1);
        lib.apply(Snapshot { favorites: vec![1, 2, 3], ..snapshot(&sources, items) });
        assert_eq!(lib.favorites, vec![1, 3, 5, 4, -1]);
    }

    /// A renamed file kept its id, and is the same file. Another file under the id is
    /// not.
    #[test]
    fn a_renamed_file_is_followed() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
        let old = vec![entry(1, "/a/Photo.jpg", Kind::Image, 1, 1), entry(2, "/a/z.jpg", Kind::Image, 1, 2)];
        let mut lib = Library::default();
        let now = vec![entry(2, "/a/0.jpg", Kind::Image, 1, 1), entry(1, "/a/PHOTO.jpg", Kind::Image, 1, 1)];
        lib.replace(sources.clone(), Index::build(&sources, now), vec![], vec![]);
        assert_eq!(lib.moved(&old, 0), Some(1));
        assert_eq!(lib.moved(&old, 1), None);
        assert_eq!((lib.same_file(&old[0]), lib.same_file(&old[1])), (Some(1), None));
        // What is known of a comic in volumes has their names in it.
        let of = |path: &str, ns: u32| Entry { mtime_ns: ns, ..entry(3, path, Kind::Book, 9, 9) };
        lib.replace(sources.clone(), Index::build(&sources, vec![of("/a/new/c.part1.rar", 7)]), vec![], vec![]);
        assert_eq!(lib.moved(&[of("/a/old/c.part1.rar", 5)], 0), Some(0));
    }

    /// Sorting reads each file's date once, and only of what the search
    /// matches.
    #[test]
    fn sorting_reads_each_date_once() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
        let items: Vec<Entry> =
            (0..1000).map(|n| entry(n + 1, &format!("/a/{n:04}.jpg"), Kind::Image, 1, (n * 7 % 1000) as u64)).collect();
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        let count = |text: &str| {
            SORT_KEYS.set(0);
            let query = crate::query::Query::new(text, false);
            let v = lib.shown_matching(
                &Scope::All,
                Subfolders::Included,
                (KindFilter::All, Orientation::All),
                SortBy::Taken,
                None,
                &query,
            );
            assert!(v.is_sorted_by_key(|&i| std::cmp::Reverse(lib.entries[i].mtime)));
            (v.len(), SORT_KEYS.get())
        };
        assert_eq!(count(""), (1000, 1000));
        assert_eq!(count("099"), (11, 11), "0099 and 0990 to 0999");
    }

    /// Where reading stopped and which books are finished, changed while the
    /// library was read, stay too.
    #[test]
    fn places_noted_while_the_library_was_read_stay_when_it_arrives() {
        let sources = vec![Source { id: 1, path: "/b".into() }];
        let items =
            || (1..=3).map(|k| entry(k, &format!("/b/vol{k}.cbz"), Kind::Book, 60, k as u64)).collect::<Vec<_>>();
        let mut lib = Library::default();
        let done = Watch { duration: Some(20.0), position: 0.0, at: 1, finished: true };
        lib.apply(Snapshot { watch: HashMap::from([(1, done)]), ..snapshot(&sources, items()) });
        // Read before the changes below, with the third book's pages counted.
        let counted = Watch { duration: Some(8.0), ..Default::default() };
        let read = Snapshot { watch: HashMap::from([(1, done), (3, counted)]), ..snapshot(&sources, items()) };
        lib.unfinish(0).unwrap();
        lib.record_page(1, 19, 20, 19, true, 2).unwrap();
        lib.apply(read);
        assert!(!lib.is_finished(0), "the mark taken off");
        assert!(lib.is_finished(1), "the mark put on");
        assert_eq!(lib.duration(1), Some(20.0), "the pages counted here");
        assert_eq!(lib.duration(2), Some(8.0), "what only the read knew");
    }

    /// With two reads under way, both taken before a change, the change
    /// stays through the second one too.
    #[test]
    fn a_change_outlasts_every_read_taken_before_it() {
        let sources = vec![Source { id: 1, path: "/b".into() }];
        let read = || {
            let done = Watch { duration: Some(20.0), position: 0.0, at: 1, finished: true };
            let items = vec![entry(1, "/b/vol1.cbz", Kind::Book, 60, 1)];
            let ratings = HashMap::from([(1, 3)]);
            Snapshot { watch: HashMap::from([(1, done)]), ratings, ..snapshot(&sources, items) }
        };
        let mut lib = Library::default();
        lib.apply(read());
        lib.read_started();
        assert!(lib.read_started(), "it waits for what was changed before the first");
        lib.unfinish(0).unwrap();
        lib.set_rating(0, 0);
        for which in ["first", "second"] {
            lib.apply(read());
            assert!(!lib.is_finished(0), "{which}");
            assert_eq!(lib.rating(0), 0, "{which}");
        }
        // One taken after the change is believed again.
        lib.read_started();
        lib.apply(read());
        assert_eq!(lib.rating(0), 3);
        // Finished here, then taken off elsewhere: the end reached again is saved.
        lib.record_page(0, 19, 20, 19, true, 2).unwrap();
        for _ in 0..2 {
            lib.read_started();
            lib.apply(Snapshot { watch: HashMap::new(), ..read() });
        }
        assert!(!lib.is_finished(0));
        assert!(lib.record_page(0, 19, 20, 19, true, 3).is_some_and(|(_, w)| w.finished));
    }

    /// Stars, a favorite and a file hidden while the library was being read
    /// stay when the read arrives. It was taken from the database before them,
    /// and they went back off on screen until rosier started again.
    #[test]
    fn marks_made_while_the_library_was_read_stay_when_it_arrives() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
        let items = vec![entry(1, "/a/1.jpg", Kind::Image, 1, 1), entry(2, "/a/2.jpg", Kind::Image, 1, 1)];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items.clone()), vec![], vec![]);
        lib.ratings.insert(2, 3);
        // Read from the database now; the marks below come after.
        let snapshot = Snapshot {
            tags: HashMap::new(),
            private_tags: HashSet::new(),
            searches: Vec::new(),
            sources: sources.clone(),
            index: Index::build(&sources, items),
            favorites: vec![],
            excluded: vec![],
            hidden: HashSet::new(),
            watch: HashMap::new(),
            heat: HashMap::new(),
            loops: HashMap::new(),
            ratings: HashMap::from([(2, 3)]),
            taken: HashMap::new(),
            shapes: HashMap::new(),
            layouts: HashMap::new(),
            crops: HashMap::new(),
            recent: Vec::new(),
            shifts: HashMap::new(),
            bookmarks: HashMap::new(),
            turns: HashMap::new(),
        };
        lib.set_rating(0, 5);
        lib.toggle_favorite(0);
        lib.toggle_hidden(0);
        lib.set_rating(1, 0);
        lib.apply(snapshot);
        assert_eq!(lib.ratings.get(&1), Some(&5));
        assert!(lib.favorites.contains(&1) && lib.hidden.contains(&1));
        assert_eq!(lib.ratings.get(&2), None, "the stars taken away stay away");
    }

    /// So do what is kept by path. A bookmark added while a folder came in was
    /// saved, and gone from the screen until rosier started again.
    #[test]
    fn what_is_kept_by_path_and_set_while_the_library_was_read_stays() {
        let sources = vec![Source { id: 1, path: PathBuf::from("/by-path-read") }];
        let book = Path::new("/by-path-read/a.cbz");
        let mut lib = Library::default();
        let before = snapshot(&sources, vec![]);
        lib.bookmarks.set(book, Some([3].into()));
        lib.crops.set(book, Some(true));
        lib.shifts.set(book, Some(BookShift::default()));
        lib.layouts.set(book, Some(crate::book::Layout::from_bits(1)));
        crate::turn::turn(book, 1);
        lib.apply(before);
        let kept = |lib: &Library| {
            let maps = [lib.bookmarks.len(), lib.crops.len(), lib.shifts.len(), lib.layouts.len()];
            (maps, crate::turn::of(book))
        };
        assert_eq!(kept(&lib), ([1; 4], 1));
        // The database has none of them at the next read.
        assert!(lib.read_started(), "it waits until they are saved");
        lib.apply(snapshot(&sources, vec![]));
        assert_eq!(kept(&lib).0, [0; 4]);
        crate::turn::forget(book);
    }

    #[test]
    fn a_folder_looked_at_goes_in_path_order_and_stays_out_of_the_library_lists() {
        let items = vec![entry(1, "/a/1.jpg", Kind::Image, 1, 1), entry(2, "/c/1.jpg", Kind::Image, 1, 1)];
        let visit = visit_entries(vec![
            entry(0, "/b/1.jpg", Kind::Image, 1, 1),
            entry(0, "/b/10.jpg", Kind::Image, 1, 1),
            entry(0, "/b/2.jpg", Kind::Image, 1, 1),
        ]);
        let visit: Vec<Entry> = {
            let mut v = visit;
            v.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
            v
        };
        let merged = with_visit(items.clone(), &visit);
        let paths: Vec<&str> = merged.iter().map(|e| e.path.to_str().unwrap()).collect();
        assert_eq!(paths, ["/a/1.jpg", "/b/1.jpg", "/b/2.jpg", "/b/10.jpg", "/c/1.jpg"]);
        assert!(visit.iter().all(|e| !kept(e.id)));
        let sources = vec![Source { id: 1, path: PathBuf::from("/a") }, Source { id: 2, path: PathBuf::from("/c") }];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, merged), vec![], vec![]);
        let all = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Name, None);
        assert_eq!(all.len(), 2, "the library lists its own files only");
        let folder = lib.shown(&Scope::Folder("/b".into()), Subfolders::Included, KindFilter::All, SortBy::Name, None);
        assert_eq!(folder.len(), 3, "the folder looked at goes through its files");
        let b = lib.find(Path::new("/b/2.jpg")).unwrap();
        lib.set_rating(b, 5);
        assert!(lib.shown(&Scope::Rated, Subfolders::Included, KindFilter::All, SortBy::Name, None).is_empty());
        // The same file in the library and in the folder looked at (a folder
        // added after it was opened) is the library's.
        let mut items = items;
        items.insert(1, entry(3, "/b/2.jpg", Kind::Image, 1, 1));
        let merged = with_visit(items, &visit);
        assert_eq!(merged.len(), 5);
        assert_eq!(merged.iter().find(|e| e.path == Path::new("/b/2.jpg")).map(|e| e.id), Some(3));
    }

    #[test]
    fn a_source_issue_comes_from_the_folder_and_the_scan() {
        let dir = crate::test_dir::TempDir::new("issue");
        assert_eq!(SourceIssue::of(&dir, 0), None);
        assert_eq!(SourceIssue::of(&dir, 3), Some(SourceIssue::Unreadable(3)));
        assert_eq!(SourceIssue::of(&dir.join("gone"), 0), Some(SourceIssue::Missing));
        let file = dir.join("a.jpg");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(SourceIssue::of(&file, 0), Some(SourceIssue::Missing), "a file where the folder was");
    }

    /// Photos in `/`, each with when it was taken (0 is not known).
    pub(crate) fn photos(files: &[(&str, i64)]) -> Library {
        let mut items: Vec<Entry> =
            files.iter().enumerate().map(|(k, (path, _))| entry(k as i64 + 1, path, Kind::Image, 10, 1)).collect();
        items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
        let sources = vec![Source { id: 1, path: "/".into() }];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items), Vec::new(), Vec::new());
        lib.taken = files.iter().enumerate().map(|(k, &(_, at))| (k as i64 + 1, at)).collect();
        lib
    }

    fn sample() -> Library {
        let mut items = vec![
            entry(1, "/p/a.jpg", Kind::Image, 10, 3),
            entry(2, "/p/trip/b.jpg", Kind::Image, 30, 1),
            entry(3, "/p/trip/c.mp4", Kind::Video, 20, 2),
            entry(4, "/p/trip/day2/d.jpg", Kind::Image, 5, 5),
            entry(5, "/v/clip.mkv", Kind::Video, 50, 4),
        ];
        items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
        let sources = vec![Source { id: 1, path: "/p".into() }, Source { id: 2, path: "/v".into() }];
        let index = Index::build(&sources, items);
        let mut lib = Library::default();
        lib.replace(sources, index, vec![5, 2], Vec::new());
        lib
    }

    /// Files of the same date under a folder and its subfolders keep one order,
    /// the library's. They came in the order of a map of folders, another on
    /// each rescan, and the sort by date kept it.
    #[test]
    fn ties_under_subfolders_keep_the_library_order() {
        let mut items: Vec<Entry> =
            (0..8).map(|k| entry(k + 1, &format!("/p/f{k}/x.jpg"), Kind::Image, 10, 7)).collect();
        items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
        let sources = vec![Source { id: 1, path: "/p".into() }];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items), Vec::new(), Vec::new());
        let shown = lib.shown(&Scope::Folder("/p".into()), Subfolders::Included, KindFilter::All, SortBy::Date, None);
        assert_eq!(shown, (0..8).collect::<Vec<_>>());
    }

    fn ids(lib: &Library, v: &[usize]) -> Vec<i64> {
        v.iter().map(|&i| lib.entries[i].id).collect()
    }

    #[test]
    fn videos_resume_where_they_stopped_unless_at_either_end() {
        let mut lib = sample();
        let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
        let c = lib.find(Path::new("/p/trip/c.mp4")).unwrap();
        assert_eq!(lib.record(clip, 3.0, 600.0, false, 1), None, "the first seconds are not kept");
        assert_eq!(lib.resume_at(clip), None);
        assert_eq!(lib.duration(clip), Some(600.0), "the length is kept anyway");
        let (id, w) = lib.record(clip, 120.0, 600.0, false, 2).unwrap();
        assert_eq!((id, w.position, w.at), (5, 120.0, 2));
        assert_eq!(lib.resume_at(clip), Some(120.0));
        assert_eq!(lib.progress(clip), Some(0.2));
        lib.record(c, 50.0, 100.0, false, 3);
        assert_eq!(
            ids(&lib, &lib.shown(&Scope::Continue, Subfolders::Included, KindFilter::All, SortBy::Name, None)),
            vec![3, 5]
        );
        // Watched to the end: starts over, and leaves the list.
        let (_, w) = lib.record(clip, 595.0, 600.0, false, 4).unwrap();
        assert_eq!(w.position, 0.0);
        assert_eq!(lib.resume_at(clip), None);
        assert_eq!(ids(&lib, &lib.continue_entries()), vec![3]);
        assert_eq!(lib.record(clip, 0.5, 600.0, false, 5), None, "nothing new to save");
    }

    #[test]
    fn books_open_where_reading_stopped_unless_at_either_end() {
        let sources = vec![Source { id: 1, path: "/b".into() }];
        let items = vec![entry(6, "/b/vol1.cbz", Kind::Book, 60, 6), entry(7, "/b/vol2.cbz", Kind::Book, 60, 7)];
        let index = Index::build(&sources, items);
        let mut lib = Library::default();
        lib.replace(sources, index, Vec::new(), Vec::new());
        let book = lib.find(Path::new("/b/vol1.cbz")).unwrap();
        assert_eq!(lib.record_page(book, 0, 20, 19, false, 1), None, "the cover is not kept");
        assert_eq!(lib.resume_page(book), None);
        let (id, w) = lib.record_page(book, 7, 20, 19, false, 2).unwrap();
        assert_eq!((id, w.position, w.duration, w.at), (6, 7.0, Some(20.0), 2));
        assert_eq!(lib.resume_page(book), Some(7));
        assert_eq!(lib.progress(book), Some(0.35), "the tile's bar runs as far as the page");
        assert_eq!(lib.record_page(book, 7, 20, 19, false, 3), None, "the same page again: nothing new to save");
        assert_eq!(ids(&lib, &lib.continue_entries()), vec![6], "a book read part way is listed to go on with");
        // The last view (a spread starting at 19, or 18 and 19): read to the end.
        let (_, w) = lib.record_page(book, 19, 20, 19, true, 4).unwrap();
        assert_eq!(w.position, 0.0);
        assert_eq!(lib.resume_page(book), None);
        assert!(lib.continue_entries().is_empty());
        assert_eq!(lib.record_page(book, 3, 0, 0, false, 5), None, "a book with no pages is not kept");
    }

    /// The list of unfinished files holds the videos and books not marked
    /// finished, opened or not, and the photos never.
    #[test]
    fn a_video_watched_to_its_end_leaves_the_unfinished() {
        let mut lib = sample();
        let list = |lib: &Library, kind| {
            ids(lib, &lib.shown(&Scope::Unfinished, Subfolders::Included, kind, SortBy::Name, None))
        };
        assert_eq!(list(&lib, KindFilter::All), vec![3, 5], "never opened");
        assert!(list(&lib, KindFilter::Photos).is_empty() && list(&lib, KindFilter::Books).is_empty());
        let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
        lib.record(clip, 300.0, 600.0, false, 1).unwrap();
        assert_eq!(list(&lib, KindFilter::Videos), vec![3, 5], "part way");
        let (_, w) = lib.record(clip, 580.0, 600.0, true, 2).unwrap();
        assert!(w.finished && lib.is_finished(clip));
        assert_eq!(list(&lib, KindFilter::All), vec![3]);
        assert_eq!(lib.record(clip, 590.0, 600.0, true, 3), None, "nothing new to save");
        // Watched again, it stays finished, and is one to continue too.
        let (_, w) = lib.record(clip, 100.0, 600.0, false, 4).unwrap();
        assert!(lib.is_finished(clip) && !w.finished, "not finished now");
        assert_eq!((list(&lib, KindFilter::All), ids(&lib, &lib.continue_entries())), (vec![3], vec![5]));
        // Hidden, a finished file is not taken off the count twice.
        lib.toggle_hidden(clip);
        assert_eq!(lib.list_counts(KindFilter::All).unfinished, 1);
        lib.toggle_hidden(clip);
        assert_eq!(lib.list_counts(KindFilter::All).unfinished, 1);
        lib.unfinish(clip).unwrap();
        assert_eq!(list(&lib, KindFilter::All), vec![3, 5]);
        // Finished from its start on, as a clip shorter than the margin is.
        assert!(lib.record(3, 2.0, 2.0, true, 5).is_some());
        assert!(!at_video_end(0.5, 8.0) && at_video_end(7.7, 8.0) && at_video_end(6900.0, 7200.0));
        assert!(!at_video_end(5.0, 0.0), "of unknown length");
    }

    /// A book read to its end is marked, and stays marked while it is read
    /// again, until the mark is taken off.
    #[test]
    fn a_book_read_to_its_end_is_marked_until_the_mark_is_taken_off() {
        let sources = vec![Source { id: 1, path: "/b".into() }];
        let items = vec![entry(6, "/b/vol1.cbz", Kind::Book, 60, 6), entry(7, "/b/vol2.cbz", Kind::Book, 60, 7)];
        let index = Index::build(&sources, items);
        let mut lib = Library::default();
        lib.replace(sources, index, Vec::new(), Vec::new());
        let (one, two) = (0, 1);
        lib.record_page(one, 7, 20, 19, false, 1).unwrap();
        assert!(!lib.is_finished(one), "part way");
        assert_eq!(lib.unfinish(one), None);
        let (_, w) = lib.record_page(one, 19, 20, 19, true, 2).unwrap();
        assert!(w.finished && lib.is_finished(one) && !lib.is_finished(two));
        assert_eq!(lib.record_page(one, 19, 20, 19, true, 3), None, "the last page again: nothing new to save");
        let (_, w) = lib.record_page(one, 4, 20, 19, false, 4).unwrap();
        assert!(lib.is_finished(one) && !w.finished, "read again, not to its end");
        assert_eq!(lib.progress(one), Some(0.2));
        let (id, w) = lib.unfinish(one).unwrap();
        assert_eq!((id, w.finished, w.position), (6, false, 4.0), "the place stays");
        assert!(!lib.is_finished(one));
        // Two pages side by side are the first view and the last.
        let (_, w) = lib.record_page(two, 0, 2, 0, true, 5).unwrap();
        assert!(w.finished, "a book of one view");
    }

    #[test]
    fn books_can_be_shown_alone() {
        let sources = vec![Source { id: 1, path: "/b".into() }];
        let items = vec![
            entry(6, "/b/a.jpg", Kind::Image, 60, 6),
            entry(7, "/b/b.mp4", Kind::Video, 60, 7),
            entry(8, "/b/c.cbz", Kind::Book, 60, 8),
        ];
        let index = Index::build(&sources, items);
        let mut lib = Library::default();
        lib.replace(sources, index, Vec::new(), Vec::new());
        assert!(lib.has_books());
        assert_eq!(
            ids(&lib, &lib.shown(&Scope::All, Subfolders::Included, KindFilter::Books, SortBy::Name, None)),
            [8]
        );
        assert_eq!(lib.source_counts[0].of(KindFilter::Books), 1);
        assert_eq!(lib.count_kind(0..3, KindFilter::Books), 1);
        assert!(!sample().has_books());
    }

    #[test]
    fn a_file_taken_off_continue_keeps_its_length() {
        let mut lib = sample();
        let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
        let (id, _) = lib.record(clip, 120.0, 600.0, false, 5).unwrap();
        assert_eq!(lib.continue_entries(), vec![clip]);
        let (got, w) = lib.forget_place(clip).unwrap();
        assert_eq!((got, w.position, w.duration, w.at), (id, 0.0, Some(600.0), 5), "only the place goes");
        assert!(lib.continue_entries().is_empty());
        assert_eq!(lib.forget_place(clip), None, "nothing more to forget");
        let other = lib.find(Path::new("/p/a.jpg")).unwrap();
        assert_eq!(lib.forget_place(other), None, "a file never played");
    }

    #[test]
    fn parts_watched_again_stand_out() {
        let mut lib = sample();
        let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
        lib.set_duration(5, 100.0);
        // Once through, a second at a time: flat, nothing to show.
        for s in 0..100 {
            lib.add_watched(clip, f64::from(s), 100.0, 1.0);
        }
        assert_eq!(lib.heat_profile(clip), None);
        // Seconds 40 to 49 again, twice.
        for _ in 0..2 {
            for s in 40..50 {
                lib.add_watched(clip, f64::from(s), 100.0, 1.0);
            }
        }
        let p = lib.heat_profile(clip).unwrap();
        assert_eq!(p.len(), HEAT_BINS);
        assert_eq!(p[45], 1.0);
        assert!((p[10] - 1.0 / 3.0).abs() < 1e-6);
        assert!(p[40] > p[30] && p[40] < 1.0, "the edges of the stretch are smoothed");
        assert_eq!(lib.add_watched(clip, 120.0, 100.0, 1.0), None, "past the end");
        assert_eq!(lib.add_watched(clip, 10.0, 0.0, 1.0), None, "length unknown");
    }

    #[test]
    fn search_looks_below_the_library_folder() {
        use crate::query::Query;
        let lib = sample();
        let found = |text: &str, scope: &Scope| {
            let mut v = lib.shown(scope, Subfolders::Included, KindFilter::All, SortBy::Name, None);
            lib.search(&mut v, &Query::new(text, false));
            ids(&lib, &v)
        };
        assert_eq!(found("TRIP", &Scope::All), vec![2, 3, 4], "folder names match, in any case");
        assert_eq!(found("trip jpg", &Scope::All), vec![2, 4], "every word");
        assert_eq!(found("day2 d", &Scope::All), vec![4]);
        assert_eq!(found("/v", &Scope::All), Vec::<i64>::new(), "the library folder /v itself is not searched");
        assert_eq!(found("clip", &Scope::Favorites), vec![5], "within the list shown");
        assert_eq!(found("ｃｌｉｐ", &Scope::Folder("/p".into())), Vec::<i64>::new());
        assert_eq!(found("", &Scope::All), vec![1, 2, 3, 4, 5]);
        // A word that starts with a dot is an extension.
        assert_eq!(found(".jpg", &Scope::All), found("jpg", &Scope::All));
        assert_eq!(found(".pg", &Scope::All), Vec::<i64>::new());
        assert_eq!(found("trip -.JPG", &Scope::All), vec![3]);
        assert_eq!(found("clip.mkv", &Scope::All), vec![5]);
    }

    #[test]
    fn a_word_may_be_in_the_name_or_the_prompt() {
        use crate::query::Query;
        let mut lib = sample();
        let found = |lib: &Library, text: &str| {
            let mut v = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Name, None);
            lib.search(&mut v, &Query::new(text, false));
            ids(lib, &v)
        };
        assert_eq!(found(&lib, "fox"), Vec::<i64>::new());
        lib.prompts.insert(2, crate::query::fold("A red fox, in the snow").into());
        lib.prompts.insert(4, crate::query::fold("a lighthouse").into());
        lib.prompts.insert(1, "".into());
        assert_eq!(found(&lib, "Fox"), vec![2]);
        assert_eq!(found(&lib, "trip fox"), vec![2], "one word in each");
        assert_eq!(found(&lib, "fox lighthouse"), Vec::<i64>::new(), "every word in one file");
        assert_eq!(found(&lib, "trip -fox"), vec![3, 4], "left out by its prompt");
        assert_eq!(found(&lib, "clip"), vec![5], "a file without a prompt goes by its name");
    }

    #[test]
    fn a_prompt_kept_for_a_file_edited_since_is_not_taken() {
        let mut lib = sample();
        let (a, b) = (lib.entries[0].clone(), lib.entries[1].clone());
        let edited = crate::media::Version { size: b.size + 1, ..b.version() };
        lib.take_prompts(HashMap::from([(a.id, (a.version(), "fox".into())), (b.id, (edited, "bear".into()))]));
        assert_eq!(lib.prompts.keys().copied().collect::<Vec<_>>(), vec![a.id]);
        // What was read here meanwhile stays.
        lib.take_prompts(HashMap::from([(a.id, (a.version(), "old".into()))]));
        assert_eq!(&*lib.prompts[&a.id], "fox");
    }

    /// A database read has no prompts, so those read earlier stay, but only
    /// with the file they were read from.
    #[test]
    fn prompts_stay_with_their_files_across_a_read() {
        let source = Source { id: 1, path: "/p".into() };
        let entry = |id, path, size| entry(id, path, Kind::Image, size, 1);
        let mut lib = Library::default();
        let sources = std::slice::from_ref(&source);
        lib.apply(snapshot(sources, vec![entry(1, "/p/a.png", 1), entry(2, "/p/b.png", 1), entry(3, "/p/c.png", 1)]));
        for id in 1..=3 {
            lib.prompts.insert(id, "fox".into());
        }
        // The second was edited, and the third's id went to another file.
        lib.apply(snapshot(sources, vec![entry(1, "/p/a.png", 1), entry(2, "/p/b.png", 2), entry(3, "/p/d.png", 1)]));
        assert_eq!(lib.prompts.keys().copied().collect::<Vec<_>>(), vec![1]);
        assert_eq!(lib.without_prompt().iter().map(|e| e.id).collect::<Vec<_>>(), vec![2, 3]);
        lib.source_removed(&HashSet::from([1]));
        assert!(lib.prompts.is_empty());
    }

    /// Prints how long one keystroke's search takes over 200,000 files. Run it
    /// with `cargo test --release search_takes -- --ignored --nocapture`.
    #[test]
    #[ignore = "measures time"]
    fn search_takes_little_time_over_200k_files() {
        use crate::query::Query;
        for (series, volume, texts) in [
            (
                "Series",
                "Volume",
                ["s", "se", "series 1", "series 123 volume 07", "img_1999", "zzz", "zz|series 1|img_19", "s*1*7*9*zz"],
            ),
            (
                "シリーズ",
                "第巻",
                [
                    "し",
                    "シリ",
                    "シリーズ 1",
                    "しりーず 123 第巻 07",
                    "img_1999",
                    "ん",
                    "ん|シリーズ 1|img_19",
                    "し*1*7*9*zz",
                ],
            ),
        ] {
            let mut items: Vec<Entry> = (0..200_000)
                .map(|i| {
                    let path = format!("/lib/{series} {:03}/{volume} {:02}/IMG_{i:06}.jpg", i / 1000, (i / 50) % 20);
                    entry(i64::from(i) + 1, &path, Kind::Image, 1, 1)
                })
                .collect();
            items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
            let sources = vec![Source { id: 1, path: "/lib".into() }];
            let started = std::time::Instant::now();
            let index = Index::build(&sources, items);
            println!("index built in {:?}", started.elapsed());
            let mut lib = Library::default();
            lib.replace(sources, index, Vec::new(), Vec::new());
            for text in texts {
                let started = std::time::Instant::now();
                let mut v = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Name, None);
                let listed = started.elapsed();
                lib.search(&mut v, &Query::new(text, false));
                println!("{text:?}: {} found, list {listed:?}, search {:?}", v.len(), started.elapsed() - listed);
            }
        }
    }

    #[test]
    fn video_lengths_are_read_once() {
        let mut lib = sample();
        let ids_missing = |lib: &Library| lib.without_duration().iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids_missing(&lib), vec![3, 5], "only videos");
        lib.set_duration(5, 42.0);
        assert_eq!(ids_missing(&lib), vec![3]);
        assert_eq!(lib.duration(lib.find(Path::new("/v/clip.mkv")).unwrap()), Some(42.0));
    }

    #[test]
    fn scope_kind_and_sort_pick_the_grid() {
        let lib = sample();
        let all = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Name, None);
        assert_eq!(ids(&lib, &all), vec![1, 2, 3, 4, 5]);
        let trip =
            lib.shown(&Scope::Folder("/p/trip".into()), Subfolders::Included, KindFilter::All, SortBy::Name, None);
        assert_eq!(ids(&lib, &trip), vec![2, 3, 4], "a folder includes its subfolders");
        let trip_only =
            lib.shown(&Scope::Folder("/p/trip".into()), Subfolders::Excluded, KindFilter::All, SortBy::Name, None);
        assert_eq!(ids(&lib, &trip_only), vec![2, 3], "or only its own files");
        let all_anyway = lib.shown(&Scope::All, Subfolders::Excluded, KindFilter::All, SortBy::Name, None);
        assert_eq!(ids(&lib, &all_anyway), vec![1, 2, 3, 4, 5], "the switch is for folders only");
        let videos = lib.shown(&Scope::All, Subfolders::Included, KindFilter::Videos, SortBy::Name, None);
        assert_eq!(ids(&lib, &videos), vec![3, 5]);
        let photos = lib.shown(&Scope::All, Subfolders::Included, KindFilter::Photos, SortBy::Size, None);
        assert_eq!(ids(&lib, &photos), vec![2, 1, 4], "largest first");
        let newest = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Date, None);
        assert_eq!(ids(&lib, &newest), vec![4, 5, 1, 3, 2], "newest first");
        let favs = lib.shown(&Scope::Favorites, Subfolders::Included, KindFilter::All, SortBy::Name, None);
        assert_eq!(ids(&lib, &favs), vec![5, 2], "favorites keep the order they were added");
    }

    #[test]
    fn each_sort_runs_both_ways() {
        let mut lib = sample();
        let shown = |lib: &Library, scope: &Scope, sort, dir| {
            ids(lib, &lib.shown(scope, Subfolders::Included, KindFilter::All, sort, dir))
        };
        let (desc, asc) = (Some(Dir::Desc), Some(Dir::Asc));
        // mtimes: a 3, b 1, c.mp4 2, d 5, clip 4.
        assert_eq!(shown(&lib, &Scope::All, SortBy::Date, desc), vec![4, 5, 1, 3, 2]);
        assert_eq!(shown(&lib, &Scope::All, SortBy::Date, asc), vec![2, 3, 1, 5, 4]);
        assert_eq!(shown(&lib, &Scope::All, SortBy::Name, desc), vec![5, 4, 3, 2, 1]);
        assert_eq!(shown(&lib, &Scope::All, SortBy::Name, asc), vec![1, 2, 3, 4, 5]);
        assert_eq!(shown(&lib, &Scope::Favorites, SortBy::Name, desc), vec![2, 5], "the last added first");
        assert_eq!(shown(&lib, &Scope::Favorites, SortBy::Name, asc), vec![5, 2]);
        lib.taken = HashMap::from([(1, 7), (2, 7), (4, 7)]);
        let photos =
            |dir| ids(&lib, &lib.shown(&Scope::All, Subfolders::Included, KindFilter::Photos, SortBy::Taken, dir));
        assert_eq!(photos(desc), vec![1, 2, 4], "the same date stays in path order");
        assert_eq!(photos(asc), vec![1, 2, 4]);
        let (a, b) = (lib.find(Path::new("/p/a.jpg")).unwrap(), lib.find(Path::new("/p/trip/b.jpg")).unwrap());
        let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
        lib.set_rating(a, 3);
        lib.set_rating(b, 5);
        lib.set_rating(clip, 3);
        assert_eq!(shown(&lib, &Scope::Rated, SortBy::Name, desc), vec![2, 1, 5], "the most stars first");
        assert_eq!(shown(&lib, &Scope::Rated, SortBy::Name, asc), vec![1, 5, 2], "equal stars in path order");
    }

    #[test]
    fn a_sort_button_goes_down_up_then_off() {
        use SortBy::*;
        let off = (Name, None);
        let size_down = next_sort(off, Size);
        assert_eq!(size_down, (Size, Some(Dir::Desc)));
        let size_up = next_sort(size_down, Size);
        assert_eq!(size_up, (Size, Some(Dir::Asc)));
        assert_eq!(next_sort(size_up, Size), off);
        assert_eq!(next_sort(size_up, Date), (Date, Some(Dir::Desc)), "another button starts again");
        let name_down = next_sort(off, Name);
        assert_eq!(name_down, (Name, Some(Dir::Desc)), "the list's own order too");
        assert_eq!(next_sort(next_sort(name_down, Name), Name), off);
    }

    #[test]
    fn a_folder_pane_plays_only_that_folder() {
        let lib = sample();
        let items = lib.items_for(&PaneSource::Folder("/p/trip".into()));
        assert_eq!(ids(&lib, &items), vec![2, 3]);
        assert_eq!(ids(&lib, &lib.items_for(&PaneSource::Favorites)), vec![5, 2]);
    }

    #[test]
    fn rated_lists_three_stars_and_up_with_the_most_first() {
        let mut lib = sample();
        let at = |lib: &Library, p: &str| lib.find(Path::new(p)).unwrap();
        let (a, b, d, clip) =
            (at(&lib, "/p/a.jpg"), at(&lib, "/p/trip/b.jpg"), at(&lib, "/p/trip/day2/d.jpg"), at(&lib, "/v/clip.mkv"));
        assert_eq!(lib.set_rating(a, 3), Some((1, 3)));
        lib.set_rating(b, 5);
        lib.set_rating(d, 2);
        lib.set_rating(clip, 9);
        assert_eq!((lib.rating(a), lib.rating(d), lib.rating(clip)), (3, 2, 5), "capped at 5");
        let rated = lib.shown(&Scope::Rated, Subfolders::Included, KindFilter::All, SortBy::Name, None);
        assert_eq!(ids(&lib, &rated), vec![2, 5, 1], "2 stars are left out; 5 before 3, path order within");
        assert_eq!(
            ids(&lib, &lib.shown(&Scope::Rated, Subfolders::Included, KindFilter::Photos, SortBy::Name, None)),
            vec![2, 1]
        );
        assert_eq!(lib.set_rating(b, 0), Some((2, 0)));
        assert_eq!(lib.rating(b), 0);
        assert_eq!(ids(&lib, &lib.rated_entries()), vec![1, 5]);
        assert_eq!(lib.set_rating(99, 3), None);
    }

    #[test]
    fn list_counts_match_the_lists() {
        let mut lib = sample();
        let at = |lib: &Library, p: &str| lib.find(Path::new(p)).unwrap();
        let (a, b, clip) = (at(&lib, "/p/a.jpg"), at(&lib, "/p/trip/b.jpg"), at(&lib, "/v/clip.mkv"));
        lib.toggle_favorite(a);
        lib.toggle_favorite(clip);
        lib.set_rating(b, 4);
        lib.set_rating(clip, 3);
        lib.toggle_hidden(b);
        // The lists are those opened after it was hidden.
        lib.lingering.clear();
        for kind in [KindFilter::All, KindFilter::Photos, KindFilter::Videos, KindFilter::Books] {
            assert_eq!(
                lib.list_counts(kind),
                ListCounts {
                    favorites: lib.count_kind(lib.favorite_entries().into_iter(), kind),
                    unfinished: lib.shown(&Scope::Unfinished, Subfolders::Included, kind, SortBy::Name, None).len(),
                    rated: lib.count_kind(lib.rated_entries().into_iter(), kind),
                    continued: lib.count_kind(lib.continue_entries().into_iter(), kind),
                    hidden: lib.count_kind(lib.hidden_iter(), kind),
                },
                "{kind:?}"
            );
        }
        // Only the photo `b` is hidden.
        let hidden = [KindFilter::All, KindFilter::Photos, KindFilter::Videos].map(|k| lib.list_counts(k).hidden);
        assert_eq!(hidden, [1, 1, 0]);
    }

    #[test]
    fn sorting_by_date_taken_falls_back_to_the_file_time() {
        let mut lib = sample();
        // mtimes: a 3, b 1, c.mp4 2, d 5, clip 4. b was taken last, d has
        // no date (0) and sorts by its mtime.
        let clock = crate::camera::on_local_clock;
        lib.taken = HashMap::from([(1, clock(100)), (2, clock(900)), (4, 0)]);
        let order = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Taken, None);
        assert_eq!(ids(&lib, &order), vec![2, 1, 4, 5, 3]);
        assert_eq!(
            ids(&lib, &lib.shown(&Scope::All, Subfolders::Included, KindFilter::Photos, SortBy::Taken, None)),
            vec![2, 1, 4]
        );
        // Pictures not read yet; videos are never read.
        lib.taken.remove(&4);
        let todo: Vec<i64> = lib.without_taken().iter().map(|e| e.id).collect();
        assert_eq!(todo, vec![4]);
    }

    #[test]
    fn favorites_toggle_and_ignore_files_no_longer_indexed() {
        let mut lib = sample();
        let a = lib.find(Path::new("/p/a.jpg")).unwrap();
        assert!(!lib.is_favorite(a));
        assert_eq!(lib.toggle_favorite(a), Some((1, true)));
        assert!(lib.is_favorite(a));
        assert_eq!(lib.favorites, vec![5, 2, 1]);
        assert_eq!(lib.toggle_favorite(a), Some((1, false)));
        assert_eq!(lib.favorites, vec![5, 2]);
        assert_eq!(lib.toggle_favorite(99), None);
        // id 5 leaves the index: it stays saved but is not shown.
        let kept: Vec<Entry> = lib.entries.iter().filter(|e| e.id != 5).cloned().collect();
        lib.set_index(Index::build(&lib.sources, kept));
        assert_eq!(ids(&lib, &lib.favorite_entries()), vec![2]);
        assert_eq!(lib.favorites, vec![5, 2]);
    }

    /// A file dropped for a new one under its name gives its id away. The new
    /// file, which SQLite may give the same id, starts with no marks.
    #[test]
    fn forgotten_ids_lose_their_marks() {
        let mut lib = sample();
        let a = lib.find(Path::new("/p/a.jpg")).unwrap();
        let id = lib.entries[a].id;
        lib.toggle_favorite(a);
        lib.ratings.insert(id, 4);
        lib.hidden.insert(id);
        lib.shapes.insert(id, (3, 2));
        lib.forget_ids(&[id]);
        assert!(!lib.is_favorite(a) && !lib.favorites.contains(&id));
        assert!(!lib.ratings.contains_key(&id) && !lib.hidden.contains(&id) && !lib.shapes.contains_key(&id));
        // Others keep theirs.
        assert_eq!(lib.favorites, vec![5, 2]);
    }

    #[test]
    fn sidebar_counts_files_per_source_and_folder() {
        let lib = sample();
        assert_eq!(
            lib.source_counts,
            vec![Counts { all: 4, photos: 3, videos: 1, books: 0 }, Counts { all: 1, photos: 0, videos: 1, books: 0 }]
        );
        let trip = Counts { all: 3, photos: 2, videos: 1, books: 0 };
        let day2 = Counts { all: 1, photos: 1, videos: 0, books: 0 };
        assert_eq!(
            lib.side_folders[0],
            vec![
                SideFolder { name: "trip".into(), path: "/p/trip".into(), depth: 1, has_subfolders: true, count: trip },
                SideFolder {
                    name: "day2".into(),
                    path: "/p/trip/day2".into(),
                    depth: 2,
                    has_subfolders: false,
                    count: day2
                },
            ]
        );
        assert_eq!((trip.of(KindFilter::Photos), trip.of(KindFilter::Videos), trip.of(KindFilter::All)), (2, 1, 3));
        let all: Vec<usize> = (0..lib.entries.len()).collect();
        assert_eq!(lib.count_kind(all.into_iter(), KindFilter::Videos), 2);
        assert!(lib.side_folders[1].is_empty(), "files at a source's root make no folder row");
    }

    #[test]
    fn sidebar_folders_form_a_tree_at_any_depth() {
        let mut items = vec![
            entry(1, "/s/a/x/1.jpg", Kind::Image, 1, 1),
            entry(2, "/s/a b/2.jpg", Kind::Image, 1, 1),
            entry(3, "/s/a/y/z/3.mp4", Kind::Video, 1, 1),
            entry(4, "/s/b10/4.jpg", Kind::Image, 1, 1),
            entry(5, "/s/b9/5.jpg", Kind::Image, 1, 1),
        ];
        items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
        let sources = vec![Source { id: 1, path: "/s".into() }];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        let rows: Vec<(String, usize, bool, usize)> =
            lib.side_folders[0].iter().map(|f| (under_s(&f.path), f.depth, f.has_subfolders, f.count.all)).collect();
        assert_eq!(
            rows.iter().map(|(p, d, h, c)| (p.as_str(), *d, *h, *c)).collect::<Vec<_>>(),
            vec![
                ("a", 1, true, 2),
                ("a/x", 2, false, 1),
                ("a/y/z", 2, false, 1),
                ("a b", 1, false, 1),
                ("b9", 1, false, 1),
                ("b10", 1, false, 1),
            ],
            "each folder before its subfolders; a folder holding only folders still has a row"
        );
        let names: Vec<&str> = lib.side_folders[0].iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a", "x", "y/z", "a b", "b9", "b10"], "y has no files and one subfolder: one row");
    }

    /// A folder's path under the test source "/s", with "/" between names
    /// on every OS (Windows writes "\\").
    fn under_s(path: &Path) -> String {
        path.strip_prefix("/s").unwrap().to_string_lossy().replace('\\', "/")
    }

    #[test]
    fn a_chain_of_single_folders_takes_one_row() {
        let items = vec![
            entry(1, "/s/2024/trip/day1/1.jpg", Kind::Image, 1, 1),
            entry(2, "/s/2024/trip/day2/2.jpg", Kind::Image, 1, 1),
            entry(3, "/s/old/scans/3.jpg", Kind::Image, 1, 1),
            entry(4, "/s/old/4.jpg", Kind::Image, 1, 1),
        ];
        let sources = vec![Source { id: 1, path: "/s".into() }];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        let rows: Vec<(&str, String, usize, bool)> = lib.side_folders[0]
            .iter()
            .map(|f| (f.name.as_str(), under_s(&f.path), f.depth, f.has_subfolders))
            .collect();
        assert_eq!(
            rows.iter().map(|(n, p, d, h)| (*n, p.as_str(), *d, *h)).collect::<Vec<_>>(),
            vec![
                ("2024/trip", "2024/trip", 1, true),
                ("day1", "2024/trip/day1", 2, false),
                ("day2", "2024/trip/day2", 2, false),
                ("old", "old", 1, true),
                ("scans", "old/scans", 2, false),
            ],
            "the row opens the deepest folder of the chain; a folder with its own files keeps its row"
        );
    }

    #[test]
    fn a_closed_folder_hides_every_folder_below_it() {
        let items = vec![
            entry(1, "/s/a/b/c/1.jpg", Kind::Image, 1, 1),
            entry(2, "/s/a/d/2.jpg", Kind::Image, 1, 1),
            entry(3, "/s/e/3.jpg", Kind::Image, 1, 1),
        ];
        let sources = vec![Source { id: 1, path: "/s".into() }];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        let open = |dirs: &[&str]| dirs.iter().map(|d| Path::new("/s").join(d)).collect::<HashSet<_>>();
        let listed = |lib: &Library, dirs: &[&str]| {
            lib.listed_folders(0, &open(dirs)).into_iter().map(|(_, f)| under_s(&f.path)).collect::<Vec<_>>()
        };
        assert_eq!(listed(&lib, &["a/d"]), ["a", "e"], "a closed folder hides every row below it, open or not");
        // b holds only c, so they share a row.
        assert_eq!(listed(&lib, &["a"]), ["a", "a/b/c", "a/d", "e"], "an open folder lists its subfolders");
        let items = vec![
            entry(1, "/s/a/b/1.jpg", Kind::Image, 1, 1),
            entry(2, "/s/a/b/c/2.jpg", Kind::Image, 1, 1),
            entry(3, "/s/a/d/3.jpg", Kind::Image, 1, 1),
        ];
        lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        assert_eq!(listed(&lib, &["a"]), ["a", "a/b", "a/d"], "not theirs");
        assert_eq!(listed(&lib, &["a", "a/b"]), ["a", "a/b", "a/b/c", "a/d"]);
        let places: Vec<usize> = lib.listed_folders(0, &open(&["a"])).into_iter().map(|(k, _)| k).collect();
        assert_eq!(places, [0, 1, 3], "each row keeps its place in the whole list");
    }

    #[test]
    fn hiding_a_file_takes_it_off_every_folder_above_it() {
        let mut lib = sample();
        let d = lib.find(Path::new("/p/trip/day2/d.jpg")).unwrap();
        let alls = |lib: &Library| lib.side_folders[0].iter().map(|f| f.count.all).collect::<Vec<_>>();
        assert_eq!(alls(&lib), vec![3, 1]);
        lib.toggle_hidden(d);
        assert_eq!(alls(&lib), vec![2, 0]);
        assert_eq!(lib.source_counts[0].all, 3);
        lib.toggle_hidden(d);
        assert_eq!(alls(&lib), vec![3, 1]);
    }

    #[test]
    fn folders_whose_files_interleave_still_play_in_order() {
        // "A" and "a" sort together, so their files alternate.
        let mut items = vec![
            entry(1, "/s/A/1.jpg", Kind::Image, 1, 1),
            entry(2, "/s/a/2.jpg", Kind::Image, 1, 1),
            entry(3, "/s/A/3.jpg", Kind::Image, 1, 1),
            entry(4, "/s/a/4.jpg", Kind::Image, 1, 1),
        ];
        items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
        let sources = vec![Source { id: 1, path: "/s".into() }];
        let mut lib = Library::default();
        lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        assert_eq!(ids(&lib, &lib.items_for(&PaneSource::Folder("/s/A".into()))), vec![1, 3]);
        assert_eq!(ids(&lib, &lib.items_for(&PaneSource::Folder("/s/a".into()))), vec![2, 4]);
        assert_eq!(lib.source_counts[0].all, 4);
        assert!(lib.items_for(&PaneSource::Folder("/nowhere".into())).is_empty());
    }

    #[test]
    fn find_locates_entries_by_path() {
        let lib = sample();
        assert_eq!(lib.path(lib.find(Path::new("/p/trip/c.mp4")).unwrap()), Some(Path::new("/p/trip/c.mp4")));
        assert_eq!(lib.find(Path::new("/p/zzz.jpg")), None);
        assert_eq!(lib.path(99), None);
    }
}
