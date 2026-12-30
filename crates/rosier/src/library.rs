//! What the library holds and what each view of it shows: the indexed files,
//! favorites, hidden folders, the sidebar counts, and the filters that pick and
//! order the files for the grid and the panes.
//!
//! It draws nothing and reads no files, apart from checking whether a source
//! folder is still there, so the rules are tested here directly.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::db::{Source, Watch};
use crate::entries::{Entries, EntryIx};
use crate::folder_colors::Color;
use rosier_media::by_path::ByPath;
use rosier_media::media::{self, Entry, Kind};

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

/// Whether a picture of these sides is square, one no more than 5% longer than
/// the other.
fn is_square((w, h): (u32, u32)) -> bool {
    u64::from(w.max(h)) * 20 <= u64::from(w.min(h)) * 21
}

/// The fewest stars a file needs to be listed under Rated.
const RATED_MIN: u8 = 3;

/// How many stretches a video is split into for its watch profile.
const HEAT_BINS: usize = 100;

/// Positions this many seconds from the start or the end are not kept, and the
/// video starts from the beginning next time.
const RESUME_MARGIN: f64 = 10.0;

/// The ids `visit_entries` gave, by path, and the next one to give.
static VISIT_IDS: std::sync::Mutex<Option<(i64, HashMap<PathBuf, i64>)>> = std::sync::Mutex::new(None);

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
    sources: Vec<Source>,
    entries: Entries,
    id_index: HashMap<i64, EntryIx>,
    dirs: HashMap<PathBuf, Vec<EntryIx>>,
    /// The items whose prompt or shape changed since the lists that go by those were last made.
    learned: HashSet<i64>,
    /// Favorite item ids, in the order they were added.
    favorites: Vec<i64>,
    favorite_set: HashSet<i64>,
    /// Folders hidden from the library (and their subfolders).
    excluded: Vec<PathBuf>,
    /// Files hidden one by one, by item id. They stay in `entries` (the
    /// hidden list shows them) but no other list does.
    hidden: HashSet<i64>,
    /// Files hidden or shown again since the grid last changed list. They stay
    /// where they are until then, so a tile does not vanish under the pointer.
    lingering: HashSet<i64>,
    /// Stars (1 to 5) of rated files, by item id.
    ratings: HashMap<i64, u8>,
    /// The user's own tags, by item id too.
    tags: crate::tags::Tags,
    /// The searches kept under a name.
    searches: crate::saved::Searches,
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
    taken: HashMap<i64, i64>,
    /// What the search compares of each picture's prompt (empty: it has none),
    /// by item id. Read once prompts are searched, not with the library.
    prompts: HashMap<i64, Box<str>>,
    /// Width and height of pictures as shown, for the justified grid, by item
    /// id. They come from the headers, or from the whole-picture thumbnails.
    /// (0, 0) when a header could not be read.
    shapes: HashMap<i64, (u32, u32)>,
    /// Length and stopping point of videos, and page count and page
    /// reached of books, by item id.
    watch: HashMap<i64, Watch>,
    /// Seconds watched in each of `HEAT_BINS` stretches of a video, by item id.
    /// Parts watched again stand out.
    heat: HashMap<i64, Vec<f32>>,
    /// The A-B loop set in a video, in seconds, by item id.
    loops: HashMap<i64, (f64, f64)>,
    /// Book view per folder or book, as the user left it. A folder with no
    /// entry is shown one item at a time, and a book with none as a spread,
    /// read right to left unless it says otherwise.
    layouts: ByPath<rosier_media::book::Layout>,
    /// Whether a book's margins are cropped, where the user said so for that
    /// book.
    crops: ByPath<bool>,
    /// The folders and books opened last.
    recent: Recent,
    /// Bookmarked pages, by book.
    bookmarks: ByPath<std::collections::BTreeSet<usize>>,
    /// Pages set alone in a spread, by book.
    shifts: ByPath<BookShift>,
    /// Files per source, for the sidebar. `side_folders` holds the folders
    /// under each at every depth.
    source_counts: Vec<Counts>,
    side_folders: Vec<Vec<SideFolder>>,
    /// Sources the last scan could not read in full, by source id.
    source_issues: HashMap<i64, SourceIssue>,
    /// The colors of each folder the sidebar lists, once they are read. An
    /// empty list is a folder without colors.
    folder_colors: HashMap<PathBuf, Vec<Color>>,
    /// Each entry's path as the search compares it.
    keys: Arc<Vec<Box<str>>>,
}

pub use crate::filters::{KindFilter, Orientation};
pub use crate::page_shift::BookShift;
use crate::recent::Recent;

mod index;
mod kept;
mod learned;
mod marked;
mod marks;
mod names;
mod others;
#[cfg(test)]
mod probe;
mod shown;

pub use marked::{Mark, Marked};
pub use marks::at_video_end;
pub use names::{folder_crumbs, folder_title, source_name};
pub use others::add_found_by_another;

pub use shown::{Dir, Narrowed, SortBy, next_sort};

use index::tree_cmp;
pub use index::{Counts, Index, Looked, SideFolder, held_by, kept, visit_entries, with_visit};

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

/// What picks the files of a list of the library, and their order.
#[derive(Clone, Debug, PartialEq)]
pub struct ListOf {
    pub scope: Scope,
    /// Whether a folder has the files of its subfolders too. Each opens with them.
    pub subfolders: Subfolders,
    pub kind: KindFilter,
    pub orientation: Orientation,
    pub sort: SortBy,
    /// None for the way that the sort runs by itself.
    pub dir: Option<Dir>,
    pub query: crate::query::Query,
}

/// Notes in `ended` whether file `id` is at its end. Returns true as it gets there.
fn note_end(ended: &mut HashSet<i64>, id: i64, at_end: bool) -> bool {
    if !at_end {
        ended.remove(&id);
    }
    at_end && ended.insert(id)
}

/// A new list of files for the library.
pub enum Fresh {
    /// All the database has.
    Read(Box<Snapshot>),
    /// What shows until that is read.
    Early { sources: Vec<Source>, index: Index, favorites: Vec<i64>, excluded: Vec<PathBuf> },
    /// The files of the same folders, of which those `excluded` are hidden.
    Found { index: Index, excluded: Vec<PathBuf> },
    /// The files of the same folders.
    Files(Index),
}

/// The list as it was before another took its place. All that holds the number of a file goes by it
/// to where the file is now.
#[must_use = "all that holds the number of a file has to follow"]
pub struct Before(Entries);

impl Before {
    /// What `lib`, which has the new list, made of this one.
    pub fn replaced<'a>(&'a self, lib: &'a Library) -> Replaced<'a> {
        Replaced { lib, old: &self.0 }
    }
}

impl std::ops::Deref for Before {
    type Target = Entries;

    fn deref(&self) -> &Entries {
        &self.0
    }
}

/// The library whose list was replaced, with the list before.
pub struct Replaced<'a> {
    pub lib: &'a Library,
    pub old: &'a Entries,
}

impl Replaced<'_> {
    /// Where the file at `i` of the list before is now.
    pub fn now(&self, i: EntryIx) -> Option<EntryIx> {
        self.lib.moved(self.old, i)
    }

    /// The same, unless the file was written over.
    pub fn unchanged(&self, i: EntryIx) -> Option<EntryIx> {
        self.now(i).filter(|&k| self.lib.entries[k].same_version(&self.old[i]))
    }

    /// What the file at `path` is called now.
    pub fn path(&self, path: &Path) -> Option<PathBuf> {
        Some(self.lib.path(self.now(self.old.find(path)?)?)?.to_path_buf())
    }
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
                rosier_media::turn::read_began(),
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
    fn apply(&mut self, mut s: Snapshot) {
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
        let layouts = s.layouts.into_iter().map(|(p, b)| (p, rosier_media::book::Layout::from_bits(b))).collect();
        self.layouts.take_read(layouts, outside);
        self.shifts.take_read(s.shifts, outside);
        self.bookmarks.take_read(s.bookmarks, outside);
        self.crops.take_read(s.crops, outside);
        rosier_media::turn::add_read(s.turns);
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
        self.take_list(s.sources, s.index, s.favorites, s.excluded);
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
            rosier_media::turn::forget(p);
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
            rosier_media::turn::rename(from, to);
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
            rosier_media::turn::forget(p);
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
    fn forget_ids(&mut self, ids: &[i64]) {
        self.forget_content(ids);
        let ids: HashSet<i64> = ids.iter().copied().collect();
        self.favorites.retain(|id| !ids.contains(id));
        self.favorite_set.retain(|id| !ids.contains(id));
        self.hidden.retain(|id| !ids.contains(id));
        self.lingering.retain(|id| !ids.contains(id));
        self.ratings.retain(|id, _| !ids.contains(id));
        self.tags.forget(&ids);
    }

    /// Takes a new list of files, and gives the one before. There is no other way to change which
    /// files the library has.
    pub fn install(&mut self, fresh: Fresh) -> Before {
        let before = Before(self.entries.clone());
        match fresh {
            Fresh::Read(snapshot) => self.apply(*snapshot),
            Fresh::Early { sources, index, favorites, excluded } => {
                self.take_list(sources, index, favorites, excluded);
            }
            Fresh::Found { index, excluded } => {
                self.excluded = excluded;
                self.set_index(index);
            }
            Fresh::Files(index) => self.set_index(index),
        }
        before
    }

    fn take_list(&mut self, sources: Vec<Source>, index: Index, favorites: Vec<i64>, excluded: Vec<PathBuf>) {
        (self.sources, self.favorites, self.excluded) = (sources, favorites, excluded);
        self.set_index(index);
    }

    /// Replaces the file list, keeping sources and favorites.
    fn set_index(&mut self, index: Index) {
        let Index { entries, id_index, dirs, source_counts, side_folders, keys } = index;
        self.entries = entries;
        self.keys = keys;
        self.id_index = id_index;
        self.dirs = dirs;
        self.source_counts = source_counts;
        self.side_folders = side_folders;
        self.favorite_set = self.favorites.iter().copied().collect();
        // The sidebar counts leave hidden files out.
        let hidden: Vec<EntryIx> = self.hidden.iter().filter_map(|id| self.id_index.get(id).copied()).collect();
        for i in hidden {
            self.count(i, false);
        }
    }

    /// Adds entry `i` to the sidebar counts, or takes it off.
    fn count(&mut self, i: EntryIx, add: bool) {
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

    #[cfg_attr(test, track_caller)]
    pub fn is_hidden(&self, i: EntryIx) -> bool {
        self.entries.get(i).is_some_and(|e| self.hidden.contains(&e.id))
    }

    /// Whether entry `i` belongs in the lists other than the hidden one, being
    /// not hidden, or hidden only since the grid last changed list.
    fn listed(&self, i: EntryIx) -> bool {
        let id = self.entries[i].id;
        !self.hidden.contains(&id) || self.lingering.contains(&id)
    }

    /// Hidden files in the library now, in no order.
    fn hidden_iter(&self) -> impl Iterator<Item = EntryIx> + '_ {
        self.hidden.iter().filter(|&&id| kept(id)).filter_map(|id| self.id_index.get(id).copied())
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
    fn beside<'a>(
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

    /// The same, and where a JPEG went that stood for its RAW file, that one.
    #[cfg_attr(test, track_caller)]
    pub fn moved_or_raw(&self, old: &Entries, i: EntryIx) -> Option<EntryIx> {
        self.moved(old, i).or_else(|| {
            let jpeg = &old.get(i)?.path;
            let at = self.entries.before(jpeg);
            self.beside(at, jpeg, &media::JPEG, &rosier_media::formats::RAW)
                .find(|&raw| self.listed(raw) && self.jpeg_beside(raw).is_none())
        })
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

    /// The files of the library of `kind` whose shape is not known. A picture
    /// whose header is still to be read is not among them.
    pub fn without_size(&self, kind: KindFilter) -> Vec<Entry> {
        let unknown = |e: &Entry| match self.shapes.get(&e.id) {
            Some(wh) => wh.0 == 0 || wh.1 == 0,
            None => e.kind != Kind::Image,
        };
        let wanted = |&(i, e): &(EntryIx, &Entry)| kept(e.id) && self.is_kind(i, kind) && unknown(e);
        self.entries.numbered().filter(wanted).map(|(_, e)| e.clone()).collect()
    }

    /// Pictures whose date taken has not been read yet.
    pub fn without_taken(&self) -> Vec<Entry> {
        self.entries.iter().filter(|e| e.kind == Kind::Image && !self.taken.contains_key(&e.id)).cloned().collect()
    }

    /// Takes the prompts kept in the database. One of a file written over since
    /// is left out, and one read here meanwhile is newer.
    pub fn take_prompts(&mut self, kept: HashMap<i64, (rosier_media::media::Version, Box<str>)>) {
        for (id, (version, text)) in kept {
            let here = self.find_id(id).and_then(|i| self.entries.get(i));
            if here.is_some_and(|e| e.version().same_as(version)) {
                self.learned.insert(id);
                self.prompts.entry(id).or_insert(text);
            }
        }
    }

    /// Pictures and videos that can hold a prompt and have not been looked in yet.
    pub fn without_prompt(&self) -> Vec<Entry> {
        let new = |e: &&Entry| {
            e.kind != Kind::Book && !self.prompts.contains_key(&e.id) && rosier_media::ai_meta::may_have(&e.path)
        };
        self.entries.iter().filter(new).cloned().collect()
    }

    /// Pictures whose header has not been read for their shape yet.
    pub fn without_shape(&self) -> Vec<Entry> {
        self.entries.iter().filter(|e| e.kind == Kind::Image && !self.shapes.contains_key(&e.id)).cloned().collect()
    }

    /// Entry `i`'s width over height in the justified grid. It is what was read
    /// or learned, else a video's usual 16:9, a book's page or a square.
    pub fn shape(&self, i: EntryIx) -> f32 {
        let Some(e) = self.entries.get(i) else { return 1.0 };
        match self.shapes.get(&e.id) {
            Some(&(w, h)) if w > 0 && h > 0 => {
                // A quarter turn by the user swaps the sides.
                if rosier_media::turn::of(&e.path) % 2 == 1 { h as f32 / w as f32 } else { w as f32 / h as f32 }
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
    pub fn learn_shape(&mut self, i: EntryIx, wh: (u32, u32)) -> bool {
        let Some(e) = self.entries.get(i) else { return false };
        // Kept as the file has it: the thumbnail is turned as the user turned it.
        let wh = if rosier_media::turn::of(&e.path) % 2 == 1 { (wh.1, wh.0) } else { wh };
        if e.id == 0 || wh.0 == 0 || wh.1 == 0 || self.shapes.get(&e.id).is_some_and(|&(w, h)| w > 0 && h > 0) {
            return false;
        }
        let before = self.shape(i);
        let id = e.id;
        self.learned.insert(id);
        self.shapes.insert(id, wh);
        (self.shape(i) - before).abs() > 0.01
    }

    /// Videos in the library whose length is not known yet.
    pub fn without_duration(&self) -> Vec<Entry> {
        self.entries
            .iter()
            .filter(|e| e.kind == Kind::Video && self.watch.get(&e.id).is_none_or(|w| w.duration.is_none()))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests;
