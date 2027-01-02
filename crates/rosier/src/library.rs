//! What the library holds and what each view of it shows: the indexed files,
//! favorites, hidden folders, the sidebar counts, and the filters that pick and
//! order the files for the grid and the panes.
//!
//! It draws nothing and reads no files, apart from checking whether a source
//! folder is still there, so the rules are tested here directly.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub use crate::db::Source;
use crate::db::{self, Watch};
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

/// Where `dir` is now that the folders `renamed` have other names.
pub(crate) fn folder_now(dir: &Path, renamed: &[(PathBuf, PathBuf)]) -> Option<PathBuf> {
    moved(dir, renamed.iter().map(|(from, to)| (from.as_path(), to.as_path())))
}

/// Where `dir` is after the folders `renamed` (from, to) were: the one next to it says most.
fn moved<'a>(dir: &Path, renamed: impl Iterator<Item = (&'a Path, &'a Path)>) -> Option<PathBuf> {
    let (from, to) =
        renamed.filter(|(from, _)| dir.starts_with(from)).max_by_key(|(from, _)| from.as_os_str().len())?;
    let rest = dir.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) })
}

impl Scope {
    /// Has the scope be of the same folder as before the folders `renamed` (from, to).
    pub(crate) fn follow_renamed(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        if let Scope::Folder(dir) = self
            && let Some(now) = folder_now(dir, renamed)
        {
            *dir = now;
        }
    }

    /// Has the scope be of the folder it was before the folders `renamed` (from, to).
    pub(crate) fn follow_renamed_back(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        if let Scope::Folder(dir) = self
            && let Some(before) = moved(dir, renamed.iter().map(|(from, to)| (to.as_path(), from.as_path())))
        {
            *dir = before;
        }
    }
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

/// The ids `visit_entries` gave, by path, and the next one to give.
static VISIT_IDS: std::sync::Mutex<Option<(i64, HashMap<PathBuf, i64>)>> = std::sync::Mutex::new(None);

/// What a read of the library database gave, made off the UI thread.
///
/// It is complete, except for the early one for a picture opened from outside,
/// which carries only sources, its index, favorites and excluded folders.
pub struct Snapshot {
    pub library_id: Option<rosier_core::LibraryId>,
    pub versions: HashMap<(i64, rosier_core::MarkKind), i64>,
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

impl Snapshot {
    /// Reads what the database keeps, for the files `items` in `sources`. The folders `elsewhere`
    /// are another rosier's in private mode, and what is hidden in them is left out.
    pub fn of(
        conn: &crate::db::Store,
        elsewhere: &[PathBuf],
        sources: Vec<Source>,
        items: Vec<rosier_media::media::Entry>,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            library_id: conn.library_id(),
            versions: db::mark_revisions(conn)?,
            index: Index::build(&sources, items),
            sources,
            favorites: db::favorites(conn)?,
            excluded: db::excluded_here(conn, elsewhere)?,
            hidden: db::hidden_items(conn)?,
            watch: db::watch(conn)?,
            heat: db::heat(conn)?,
            loops: db::loops(conn)?,
            ratings: db::ratings(conn)?,
            tags: db::tags(conn)?,
            private_tags: db::private_tags(conn)?.into_iter().collect(),
            searches: db::searches(conn)?,
            taken: db::taken(conn)?,
            shapes: db::shapes(conn)?,
            layouts: db::layouts(conn)?,
            crops: db::crops(conn)?,
            recent: db::recent(conn)?,
            shifts: db::shifts(conn)?,
            bookmarks: db::bookmarks(conn)?,
            turns: db::turns(conn)?,
        })
    }
}

/// The files of the folders added, with what the user marked, as they are in memory.
/// The database has the same.
#[derive(Default)]
pub struct Library {
    library_id: Option<rosier_core::LibraryId>,
    versions: HashMap<(i64, rosier_core::MarkKind), i64>,
    files: Files,
    pub(crate) marks: Marks,
    pub(crate) kept: Kept,
    pub(crate) learned: Learned,
    watched: Watched,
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

mod by_entry;
mod files;
mod index;
mod kept;
mod learned;
mod marked;
mod marks;
mod names;
mod others;
mod pending;
#[cfg(test)]
mod probe;
mod shown;
pub(crate) mod watched;

use files::Files;
use kept::Kept;
use learned::Learned;
use marks::Marks;

pub use marked::{Mark, Marked, Place, Revisions, Trace};
pub use names::{folder_crumbs, folder_title, source_name};
pub use others::add_found_by_another;
#[cfg(test)]
use watched::HEAT_BINS;
pub use watched::{Watched, at_video_end};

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
    /// The size of those files of the library that are of these kinds and whose header does not say
    /// it, or that have none. A picture whose header is still to be read is not among them.
    Size(crate::filters::Kinds),
    /// The length of a video.
    Length,
    /// The prompt of a picture or video.
    Prompt,
}

impl Library {
    /// Forgets the files `ids`. Their source went from the database, and their marks with it.
    pub fn source_removed(&mut self, ids: &HashSet<i64>) {
        self.marks.tags.forget(ids);
        self.learned.prompts.retain(|id, _| !ids.contains(id));
        self.learned.shapes.retain(|id, _| !ids.contains(id));
    }

    /// Takes everything a database read gave.
    ///
    /// It has to have what was marked here and not saved by then (see `Snapshot::give`).
    fn apply(&mut self, mut s: Snapshot) {
        // The database has nothing about files only looked at (see
        // `with_visit`), nor about books and folders outside every library
        // folder. What was noted for them in memory stays.
        let visited: HashSet<PathBuf> =
            self.files.entries.iter().filter(|e| !kept(e.id)).map(|e| e.path.clone()).collect();
        let outside = |p: &Path| visited.contains(p) || !s.sources.iter().any(|src| p.starts_with(&src.path));
        fn keep_ids<V>(old: &mut HashMap<i64, V>, new: &mut HashMap<i64, V>) {
            new.extend(old.drain().filter(|(id, _)| !kept(*id)));
        }
        keep_ids(&mut self.marks.ratings, &mut s.ratings);
        keep_ids(&mut self.marks.loops, &mut s.loops);
        keep_ids(&mut self.learned.taken, &mut s.taken);
        self.marks.tags.take_read(s.tags, kept);
        self.kept.searches.take_read(s.searches);
        s.hidden.extend(self.marks.hidden.iter().copied().filter(|&id| !kept(id)));
        s.favorites.extend(self.marks.favorites.iter().copied().filter(|&id| !kept(id)));
        let layouts = s.layouts.into_iter().map(|(p, b)| (p, rosier_media::book::Layout::from_bits(b))).collect();
        // It has all that was marked here (see `Snapshot::give`), so nothing here outranks it.
        self.kept.read_began();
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
        self.watched.take_read(s.watch, s.heat);
        self.marks.loops = s.loops;
        self.marks.ratings = s.ratings;
        self.library_id = s.library_id;
        self.versions = s.versions;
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
            self.forget_set_for(p);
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
        // Its date, shape and length are read again, and where the user stopped was in the old one,
        // as `db::forget_content` has it.
        for id in stats.replaced_ids.iter().chain(&stats.changed_ids) {
            self.learned.forget(*id);
            self.watched.forget(*id);
            self.marks.loops.remove(id);
        }
        // An edited file keeps its stars. A new file under a deleted one's name may have its id, and
        // starts without its marks.
        self.marks.forget(&stats.replaced_ids.iter().copied().collect());
    }

    /// The turn the picture at `path`, only looked at, was given here, which is let go of once
    /// it is told. It goes into the library with the picture.
    /// One given to another file that had that name before is let go of too.
    pub fn take_turned(&mut self, file: &rosier_media::media::Entry) -> Option<u8> {
        let (turn, of) = self.kept.turned.remove(&file.path)?;
        file.same_version(&of).then_some(turn)
    }

    /// Forgets all that was given to `paths`, files only looked at, as private mode gave it.
    /// What a read brings for them is what the database has.
    pub fn forget_looked_at(&mut self, paths: &[PathBuf]) {
        let ids: HashSet<i64> = paths
            .iter()
            .filter_map(|p| self.find(p))
            .map(|i| self.files.entries[i].id)
            .filter(|&id| !kept(id))
            .collect();
        self.marks.forget(&ids);
        // What the library has of its own files stays.
        let ours = |p: &Path| self.find(p).is_some_and(|i| kept(self.files.entries[i].id));
        let paths: Vec<&PathBuf> = paths.iter().filter(|p| !ours(p)).collect();
        for p in paths {
            self.kept.turned.remove(p);
            rosier_media::turn::let_go(p);
            self.kept.bookmarks.let_go(p);
            self.kept.crops.let_go(p);
            self.kept.layouts.let_go(p);
            self.kept.shifts.let_go(p);
        }
    }

    /// Forgets what is kept in memory for the file at `path` by its path: its turn, and a book's
    /// bookmarks, margins, view and pages set alone.
    pub fn forget_set_for(&mut self, path: &Path) {
        rosier_media::turn::forget(path);
        self.kept.bookmarks.set(path, None);
        self.kept.crops.set(path, None);
        self.kept.layouts.set(path, None);
        self.kept.shifts.set(path, None);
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
        let hidden: Vec<EntryIx> = self.files.with_ids(self.marks.hidden.iter().copied()).collect();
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

    /// Those of the files `ids` that the lists have, in their order.
    fn listed_of(&self, ids: impl Iterator<Item = i64>) -> impl Iterator<Item = EntryIx> {
        self.files.with_ids(ids).filter(|&i| self.listed(i))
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

    /// The files whose `what` has not been read yet.
    pub fn unread(&self, what: Unread) -> Vec<Entry> {
        let new = |e: &&Entry| match what {
            Unread::Taken => e.kind == Kind::Image && !self.learned.taken.contains_key(&e.id),
            Unread::Shape => e.kind == Kind::Image && !self.learned.shapes.contains_key(&e.id),
            Unread::Size(kinds) => kept(e.id) && kinds.takes(e.kind) && self.learned.lacks_size(e),
            Unread::Length => e.kind == Kind::Video && self.watched.of(e.id).duration.is_none(),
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
                self.learned.take_prompt(id, text);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
