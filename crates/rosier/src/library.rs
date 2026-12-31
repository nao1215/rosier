//! What the library holds and what each view of it shows: the indexed files,
//! favorites, hidden folders, the sidebar counts, and the filters that pick and
//! order the files for the grid and the panes.
//!
//! It draws nothing and reads no files, apart from checking whether a source
//! folder is still there, so the rules are tested here directly.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub use crate::db::Source;
use crate::db::Watch;
use crate::entries::{Entries, EntryIx};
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
    files: Files,
    pub(crate) marks: Marks,
    pub(crate) kept: Kept,
    pub(crate) learned: Learned,
    pub(crate) since: Since,
}

/// The files are read through the library itself, and changed by it alone.
impl std::ops::Deref for Library {
    type Target = Files;

    fn deref(&self) -> &Files {
        &self.files
    }
}

pub use crate::filters::{KindFilter, Orientation};
pub use crate::page_shift::BookShift;

mod files;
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
mod since;

use files::Files;
use kept::Kept;
use learned::Learned;
use marks::Marks;
use since::{Since, Touched};

pub use marked::{Mark, Marked, Revisions};
pub use marks::at_video_end;
pub use names::{folder_crumbs, folder_title, source_name};
pub use others::add_found_by_another;

pub use shown::{Dir, Narrowed, SortBy, next_sort};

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

impl ListOf {
    /// Whether files are left out for their shape.
    pub fn sifts_shapes(&self) -> bool {
        self.orientation != Orientation::All
    }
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

/// What is read from the files after they are listed.
#[derive(Clone, Copy)]
pub enum Unread {
    /// The date a picture was taken.
    Taken,
    /// The shape of a picture, which its header says.
    Shape,
    /// The length of a video.
    Length,
    /// The prompt of a picture or video.
    Prompt,
}

impl Library {
    /// Takes note that a database read is under way, until `apply` takes what
    /// it gave or `read_ended` says it failed.
    ///
    /// Returns whether it has to wait for the changes made here by path to be
    /// saved. It then has them, or what another rosier made of them since.
    pub fn read_started(&mut self) -> bool {
        self.since.reads += 1;
        // One under way may be from before changes that are no longer noted.
        self.since.reads > 1
            || [
                self.kept.bookmarks.read_began(),
                self.kept.layouts.read_began(),
                self.kept.crops.read_began(),
                self.kept.shifts.read_began(),
                self.marks.tags.read_began(),
                self.kept.searches.read_began(),
                rosier_media::turn::read_began(),
            ]
            .contains(&true)
    }

    /// Lets go of the changes noted here for the files `ids`, whose source went
    /// from the database with their marks.
    ///
    /// The next read has none of them, and must not take the ones made here for
    /// newer, as the ids go to the next files that come in.
    pub fn source_removed(&mut self, ids: &HashSet<i64>) {
        self.since.forget(ids);
        self.marks.tags.forget(ids);
        self.learned.prompts.retain(|id, _| !ids.contains(id));
        self.learned.shapes.retain(|id, _| !ids.contains(id));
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
        self.since.read_ended();
        // Marks made since the read was taken stay as they are now.
        let changed = self.since.take();
        fn keep_one<V: Clone>(now: &HashMap<i64, V>, read: &mut HashMap<i64, V>, id: i64) {
            match now.get(&id) {
                Some(v) => read.insert(id, v.clone()),
                None => read.remove(&id),
            };
        }
        for &(mark, id) in &changed.marks {
            match mark {
                Touched::Rating => keep_one(&self.marks.ratings, &mut s.ratings, id),
                Touched::Loop => keep_one(&self.marks.loops, &mut s.loops, id),
                Touched::Hidden if self.marks.hidden.contains(&id) => _ = s.hidden.insert(id),
                Touched::Hidden => _ = s.hidden.remove(&id),
                Touched::Favorite => {}
            }
        }
        // The favorites keep their order: one given stars stays in its place,
        // and those added since go last, in the order they were added.
        let touched = |id: &i64| changed.marks.contains(&(Touched::Favorite, *id));
        s.favorites.retain(|id| !touched(id) || self.marks.favorite_set.contains(id));
        let read: HashSet<i64> = s.favorites.iter().copied().collect();
        let added = |id: &&i64| kept(**id) && touched(id) && !read.contains(id);
        s.favorites.extend(self.marks.favorites.iter().filter(added));
        keep_ids(&mut self.marks.ratings, &mut s.ratings);
        // So do places. A length only the read has is taken.
        for id in changed.places {
            if let Some(&now) = self.marks.watch.get(&id) {
                let read = s.watch.entry(id).or_default();
                *read = Watch { duration: now.duration.or(read.duration), ..now };
            }
        }
        keep_ids(&mut self.marks.watch, &mut s.watch);
        // A profile of another length would be written past its end as the video plays.
        s.heat.retain(|_, bins| bins.len() == HEAT_BINS && bins.iter().all(|b| b.is_finite() && *b >= 0.0));
        // What was watched meanwhile adds to what the read has, as it does when it is saved.
        for id in changed.watched {
            if let Some(now) = self.marks.heat.get(&id) {
                let read = s.heat.entry(id).or_insert_with(|| vec![0.0; HEAT_BINS]);
                read.iter_mut().zip(now).for_each(|(read, now)| *read = read.max(*now));
            }
        }
        keep_ids(&mut self.marks.heat, &mut s.heat);
        keep_ids(&mut self.marks.loops, &mut s.loops);
        keep_ids(&mut self.learned.taken, &mut s.taken);
        self.marks.tags.take_read(s.tags, self.since.reads == 0, kept);
        self.kept.searches.take_read(s.searches, self.since.reads == 0);
        s.hidden.extend(self.marks.hidden.iter().copied().filter(|&id| !kept(id)));
        s.favorites.extend(self.marks.favorites.iter().copied().filter(|&id| !kept(id)));
        let layouts = s.layouts.into_iter().map(|(p, b)| (p, rosier_media::book::Layout::from_bits(b))).collect();
        self.kept.layouts.take_read(layouts, outside);
        self.kept.shifts.take_read(s.shifts, outside);
        self.kept.bookmarks.take_read(s.bookmarks, outside);
        self.kept.crops.take_read(s.crops, outside);
        rosier_media::turn::add_read(s.turns);
        self.kept.recent.merge(s.recent);
        // Before the index: it leaves them out of the counts.
        self.marks.hidden = s.hidden;
        // The read has no prompts. Those here stay with the files they were
        // read from, as an id may be another file's now.
        let same_file = |id: &i64| {
            let old = self.files.id_index.get(id).and_then(|&i| self.files.entries.get(i));
            let new = s.index.id_index.get(id).and_then(|&i| s.index.entries.get(i));
            old.zip(new).is_some_and(|(old, new)| old.path == new.path && old.same_version(new))
        };
        // Shapes learned from thumbnails are kept only here: a reload keeps
        // them over a header that did not say.
        let known = |wh: &(u32, u32)| wh.0 > 0 && wh.1 > 0;
        let learned: Vec<_> = self
            .learned
            .shapes
            .iter()
            .filter(|(id, wh)| known(wh) && same_file(id))
            .map(|(id, wh)| (*id, *wh))
            .collect();
        let mut prompts = std::mem::take(&mut self.learned.prompts);
        prompts.retain(|id, _| same_file(id));
        self.learned.prompts = prompts;
        self.take_list(s.sources, s.index, s.favorites, s.excluded);
        self.marks.watch = s.watch;
        self.since.ended.retain(|id| self.marks.watch.get(id).is_some_and(|w| w.finished));
        self.marks.heat = s.heat;
        self.marks.loops = s.loops;
        self.marks.ratings = s.ratings;
        self.learned.taken = s.taken;
        self.learned.shapes = s.shapes;
        for (id, wh) in learned {
            self.learned
                .shapes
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
            self.kept.bookmarks.set(p, None);
            self.kept.crops.set(p, None);
            self.kept.layouts.set(p, None);
            self.kept.shifts.set(p, None);
        }
        // Renamed next, as in the database: a file renamed in case and made
        // anew is new.
        // A large folder may be what was renamed.
        let opened: HashSet<PathBuf> = self.kept.recent.paths().map(PathBuf::from).collect();
        for (from, to) in &stats.renamed {
            rosier_media::turn::rename(from, to);
            if opened.contains(from) {
                self.kept.recent.rename(from, to);
            }
            self.kept.bookmarks.rename(from, to);
            self.kept.layouts.rename(from, to);
            self.kept.crops.rename(from, to);
            self.kept.shifts.rename(from, to);
        }
        // A folder read as pages has a layout too.
        for (from, to) in &stats.renamed_folders {
            self.kept.recent.rename(from, to);
            self.kept.layouts.rename(from, to);
        }
        for p in &stats.replaced {
            rosier_media::turn::forget(p);
            self.kept.bookmarks.set(p, None);
            self.kept.crops.set(p, None);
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
            self.learned.taken.remove(id);
            self.learned.prompts.remove(id);
            self.learned.shapes.remove(id);
            self.marks.watch.remove(id);
            self.since.ended.remove(id);
            self.marks.heat.remove(id);
            self.marks.loops.remove(id);
        }
    }

    /// Forgets what is kept by id for `ids`. These are files dropped for new
    /// ones under their names, and SQLite may give the new files the same ids.
    fn forget_ids(&mut self, ids: &[i64]) {
        self.forget_content(ids);
        let ids: HashSet<i64> = ids.iter().copied().collect();
        self.marks.favorites.retain(|id| !ids.contains(id));
        self.marks.favorite_set.retain(|id| !ids.contains(id));
        self.marks.hidden.retain(|id| !ids.contains(id));
        self.marks.lingering.retain(|id| !ids.contains(id));
        self.marks.ratings.retain(|id, _| !ids.contains(id));
        self.marks.tags.forget(&ids);
    }

    /// Takes a new list of files, and gives the one before. There is no other way to change which
    /// files the library has.
    pub fn install(&mut self, fresh: Fresh) -> Before {
        let before = Before(self.files.entries.clone());
        match fresh {
            Fresh::Read(snapshot) => self.apply(*snapshot),
            Fresh::Early { sources, index, favorites, excluded } => {
                self.take_list(sources, index, favorites, excluded);
            }
            Fresh::Found { index, excluded } => {
                self.files.excluded = excluded;
                self.set_index(index);
            }
            Fresh::Files(index) => self.set_index(index),
        }
        before
    }

    fn take_list(&mut self, sources: Vec<Source>, index: Index, favorites: Vec<i64>, excluded: Vec<PathBuf>) {
        (self.files.sources, self.marks.favorites, self.files.excluded) = (sources, favorites, excluded);
        self.set_index(index);
    }

    /// Replaces the file list, keeping sources and favorites.
    fn set_index(&mut self, index: Index) {
        let Index { entries, id_index, dirs, source_counts, side_folders, keys } = index;
        self.files.entries = entries;
        self.files.keys = keys;
        self.files.id_index = id_index;
        self.files.dirs = dirs;
        self.files.source_counts = source_counts;
        self.files.side_folders = side_folders;
        self.marks.favorite_set = self.marks.favorites.iter().copied().collect();
        // The sidebar counts leave hidden files out.
        let hidden: Vec<EntryIx> =
            self.marks.hidden.iter().filter_map(|id| self.files.id_index.get(id).copied()).collect();
        for i in hidden {
            self.files.count(i, false);
        }
    }

    #[cfg_attr(test, track_caller)]
    pub fn is_hidden(&self, i: EntryIx) -> bool {
        self.files.entries.get(i).is_some_and(|e| self.marks.hidden.contains(&e.id))
    }

    /// Whether entry `i` belongs in the lists other than the hidden one, being
    /// not hidden, or hidden only since the grid last changed list.
    fn listed(&self, i: EntryIx) -> bool {
        let id = self.files.entries[i].id;
        !self.marks.hidden.contains(&id) || self.marks.lingering.contains(&id)
    }

    /// Hidden files in the library now, in no order.
    fn hidden_iter(&self) -> impl Iterator<Item = EntryIx> + '_ {
        self.marks.hidden.iter().filter(|&&id| kept(id)).filter_map(|id| self.files.id_index.get(id).copied())
    }

    /// The same, and where a JPEG went that stood for its RAW file, that one.
    #[cfg_attr(test, track_caller)]
    pub fn moved_or_raw(&self, old: &Entries, i: EntryIx) -> Option<EntryIx> {
        self.files.moved(old, i).or_else(|| {
            let jpeg = &old.get(i)?.path;
            let at = self.files.entries.before(jpeg);
            self.files
                .beside(at, jpeg, &media::JPEG, &rosier_media::formats::RAW)
                .find(|&raw| self.listed(raw) && self.files.jpeg_beside(raw).is_none())
        })
    }

    /// The files of the library of `kind` whose shape is not known. A picture
    /// whose header is still to be read is not among them.
    pub fn without_size(&self, kind: KindFilter) -> Vec<Entry> {
        let unknown = |e: &Entry| match self.learned.shapes.get(&e.id) {
            Some(wh) => wh.0 == 0 || wh.1 == 0,
            None => e.kind != Kind::Image,
        };
        let wanted = |&(i, e): &(EntryIx, &Entry)| kept(e.id) && self.files.is_kind(i, kind) && unknown(e);
        self.files.entries.numbered().filter(wanted).map(|(_, e)| e.clone()).collect()
    }

    /// The files whose `what` has not been read yet.
    pub fn unread(&self, what: Unread) -> Vec<Entry> {
        let new = |e: &&Entry| match what {
            Unread::Taken => e.kind == Kind::Image && !self.learned.taken.contains_key(&e.id),
            Unread::Shape => e.kind == Kind::Image && !self.learned.shapes.contains_key(&e.id),
            Unread::Length => e.kind == Kind::Video && self.marks.watch.get(&e.id).is_none_or(|w| w.duration.is_none()),
            // Only of files that can hold one.
            Unread::Prompt => {
                e.kind != Kind::Book
                    && !self.learned.prompts.contains_key(&e.id)
                    && rosier_media::ai_meta::may_have(&e.path)
            }
        };
        self.files.entries.iter().filter(new).cloned().collect()
    }

    /// Takes the prompts kept in the database. One of a file written over since
    /// is left out, and one read here meanwhile is newer.
    pub fn take_prompts(&mut self, kept: HashMap<i64, (rosier_media::media::Version, Box<str>)>) {
        for (id, (version, text)) in kept {
            let here = self.files.find_id(id).and_then(|i| self.files.entries.get(i));
            if here.is_some_and(|e| e.version().same_as(version)) {
                self.learned.changed.insert(id);
                self.learned.prompts.entry(id).or_insert(text);
            }
        }
    }

    /// Entry `i`'s width over height in the justified grid. It is what was read
    /// or learned, else a video's usual 16:9, a book's page or a square.
    pub fn shape(&self, i: EntryIx) -> f32 {
        let Some(e) = self.files.entries.get(i) else { return 1.0 };
        match self.learned.shapes.get(&e.id) {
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
        let Some(e) = self.files.entries.get(i) else { return false };
        // Kept as the file has it: the thumbnail is turned as the user turned it.
        let wh = if rosier_media::turn::of(&e.path) % 2 == 1 { (wh.1, wh.0) } else { wh };
        if e.id == 0 || wh.0 == 0 || wh.1 == 0 || self.learned.shapes.get(&e.id).is_some_and(|&(w, h)| w > 0 && h > 0) {
            return false;
        }
        let before = self.shape(i);
        let id = e.id;
        self.learned.changed.insert(id);
        self.learned.shapes.insert(id, wh);
        (self.shape(i) - before).abs() > 0.01
    }
}

#[cfg(test)]
pub(crate) mod tests;
