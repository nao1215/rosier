//! Lists and sorts the files for each view of the library.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::index::kept;
use super::{Library, ListOf, PaneSource, Scope, Subfolders};
use crate::entries::EntryIx;
use crate::filters::{KindFilter, Orientation};
use rosier_media::media::{self, Kind};

/// The numbers next to the lists at the top of the sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ListCounts {
    pub favorites: usize,
    pub unfinished: usize,
    pub rated: usize,
    pub continued: usize,
    pub hidden: usize,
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

impl SortBy {
    const KEYS: [(Self, &str); 4] =
        [(Self::Name, "name"), (Self::Date, "date"), (Self::Size, "size"), (Self::Taken, "taken")];

    /// Its name in the session file.
    pub fn key(self) -> &'static str {
        Self::KEYS.iter().find(|(sort, _)| *sort == self).map_or("name", |(_, key)| key)
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::KEYS.iter().find(|(_, k)| *k == key).map(|(sort, _)| *sort)
    }
}

impl Dir {
    /// Its name in the session file.
    pub fn key(self) -> &'static str {
        if self == Dir::Asc { "asc" } else { "desc" }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Dir::Asc, Dir::Desc].into_iter().find(|dir| dir.key() == key)
    }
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
fn sort_on<K: Ord>(v: &mut [EntryIx], dir: Dir, key: impl Fn(EntryIx) -> K) {
    let key = |i: EntryIx| {
        #[cfg(test)]
        SORT_KEYS.set(SORT_KEYS.get() + 1);
        key(i)
    };
    match dir {
        Dir::Desc => v.sort_by_cached_key(|&i| std::cmp::Reverse(key(i))),
        Dir::Asc => v.sort_by_cached_key(|&i| key(i)),
    }
}

impl Narrowed {
    pub fn source(&self, si: usize) -> usize {
        self.sources.get(si).copied().unwrap_or(0)
    }

    pub fn folder(&self, dir: &Path) -> usize {
        self.folders.get(dir).copied().unwrap_or(0)
    }
}

impl Library {
    /// Whether entry `i` is the library's and of `orientation`.
    fn listed_as(&self, i: EntryIx, orientation: Orientation) -> bool {
        let e = &self.files.entries[i];
        kept(e.id) && self.learned.orientation(e) == Some(orientation)
    }

    /// The counts of the sidebar for `kind` and `orientation` together. None for
    /// every orientation, whose counts are kept.
    pub fn narrowed(&self, kind: KindFilter, orientation: Orientation) -> Option<Narrowed> {
        if orientation == Orientation::All {
            return None;
        }
        let fits = |i: EntryIx| self.files.is_kind(i, kind) && self.listed_as(i, orientation);
        let count = |v: &mut dyn Iterator<Item = EntryIx>| v.filter(|&i| fits(i)).count();
        let mut out = Narrowed { sources: vec![0; self.files.sources.len()], ..Default::default() };
        for (dir, files) in &self.files.dirs {
            let Some(si) = crate::db::source_of(&self.files.sources, dir) else { continue };
            let source = &self.files.sources[si];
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
        let e = &self.files.entries;
        let unfinished = |&i: &EntryIx| {
            e[i].kind != Kind::Image && !self.watch_of(i).finished && kept(e[i].id) && !self.is_hidden(i)
        };
        out.lists = ListCounts {
            favorites: count(&mut self.left_of(self.marks.favorites.iter().copied())),
            unfinished: count(&mut e.numbers().filter(unfinished)),
            rated: count(&mut self.left_of(self.marks.rated())),
            continued: count(&mut self.left_of(self.watched.stopped().map(|(id, _)| id))),
            hidden: count(&mut self.files.with_ids(self.marks.hidden.iter().copied())),
        };
        Some(out)
    }

    /// How many files each list of the sidebar holds under the kind filter
    /// `kind`, without building the lists. The sidebar asks on every frame.
    pub fn list_counts(&self, kind: KindFilter) -> ListCounts {
        // A library is mostly unfinished and the finished files are few, so those are taken off the
        // count of all, which leaves hidden ones out at once.
        let unfinished = |k| {
            let all: usize = self.files.source_counts.iter().map(|c| c.of(k)).sum();
            all.saturating_sub(self.files.count_kind(self.left_of(self.watched.finished()), k))
        };
        ListCounts {
            favorites: self.files.count_kind(self.left_of(self.marks.favorites.iter().copied()), kind),
            unfinished: match kind {
                KindFilter::All => unfinished(KindFilter::Videos) + unfinished(KindFilter::Books),
                KindFilter::Photos => 0,
                KindFilter::Videos | KindFilter::Books => unfinished(kind),
            },
            rated: self.files.count_kind(self.left_of(self.marks.rated()), kind),
            continued: self.files.count_kind(self.left_of(self.watched.stopped().map(|(id, _)| id)), kind),
            hidden: self.files.count_kind(self.files.with_ids(self.marks.hidden.iter().copied()), kind),
        }
    }

    /// Those of the files `ids` that are in the next list opened. One hidden just now is still in
    /// the grid, but not among them.
    fn left_of(&self, ids: impl Iterator<Item = i64>) -> impl Iterator<Item = EntryIx> {
        self.files.with_ids(ids).filter(|&i| !self.is_hidden(i))
    }

    /// Favorites that are in the library now, in the order they were added.
    pub fn favorite_entries(&self) -> Vec<EntryIx> {
        self.listed_of(self.marks.favorites.iter().copied()).collect()
    }

    /// Every tag in the order the sidebar has them, with how many files the filters leave of
    /// it. The first is for the files with any.
    pub fn count_tags(&self, kind: KindFilter, orientation: Orientation) -> Vec<(Option<String>, usize)> {
        // One hidden just now is in the grid still, and in no list opened next.
        let left = |&i: &EntryIx| {
            !self.is_hidden(i)
                && self.files.is_kind(i, kind)
                && (orientation == Orientation::All || self.listed_as(i, orientation))
        };
        let names = self.marks.tags.names().into_iter().map(Some);
        let names = (!self.marks.tags.is_empty()).then_some(None).into_iter().chain(names);
        names
            .map(|name| {
                (name.clone(), self.listed_of(self.marks.tags.files(name.as_deref()).into_iter()).filter(left).count())
            })
            .collect()
    }

    /// The files of `list` in its order, before one of them stands for others.
    pub fn list(&self, list: &ListOf) -> Vec<EntryIx> {
        let ListOf { scope, subfolders, kind, orientation, sort, dir, query } = list;
        let e = &self.files.entries;
        let mut shown: Vec<EntryIx> = match scope {
            Scope::All => e.numbers().filter(|&i| kept(e[i].id) && self.listed(i)).collect(),
            Scope::Favorites => self.favorite_entries(),
            Scope::Boards | Scope::Scenes => Vec::new(),
            Scope::Unfinished => e
                .numbers()
                .filter(|&i| e[i].kind != Kind::Image && !self.watch_of(i).finished && kept(e[i].id) && self.listed(i))
                .collect(),
            Scope::Rated => self.listed_of(self.marks.rated()).collect(),
            // The most recently watched or read first.
            Scope::Continue => {
                let at = |(id, at)| self.listed_of(std::iter::once(id)).next().map(|i| (at, i));
                let mut v: Vec<(i64, EntryIx)> = self.watched.stopped().filter_map(at).collect();
                v.sort_unstable_by(|a, b| b.cmp(a));
                v.into_iter().map(|(_, i)| i).collect()
            }
            Scope::Tag(name) => self.listed_of(self.marks.tags.files(name.as_deref()).into_iter()).collect(),
            Scope::Folder(p) if *subfolders == Subfolders::Included => self
                .files
                .dirs
                .iter()
                .filter(|(d, _)| d.starts_with(p))
                .flat_map(|(_, files)| files.iter().copied())
                // A folder looked at lists its files itself, and none above it does.
                .filter(|&i| self.listed(i) && (kept(e[i].id) || e[i].path.parent() == Some(p) && self.of_scans(i)))
                .collect(),
            Scope::Folder(p) => self.own_files(p),
            // Shown again from here: it stays in the list until it changes.
            Scope::Hidden => self.files.with_ids(self.marks.hidden.union(&self.marks.lingering).copied()).collect(),
        };
        shown.retain(|&i| self.files.is_kind(i, *kind));
        if *orientation != Orientation::All {
            shown.retain(|&i| self.listed_as(i, *orientation));
        }
        // Before the sort, which then has only what matches to put in order.
        self.search(&mut shown, query);
        // Index order is natural path order. The maps have none, and the sorts below keep ties as they
        // come. Favorites stay in the order they were added, and videos to continue most recent
        // first.
        let from_a_map = matches!(scope, Scope::Rated | Scope::Tag(_) | Scope::Hidden)
            || matches!(scope, Scope::Folder(_)) && *subfolders == Subfolders::Included;
        if from_a_map {
            shown.sort_unstable();
        }
        match sort {
            // Rated: the most stars first, in path order within each.
            SortBy::Name if *scope == Scope::Rated => match dir {
                Some(Dir::Asc) => shown.sort_unstable_by_key(|&i| (self.rating(i), i)),
                _ => shown.sort_unstable_by_key(|&i| (std::cmp::Reverse(self.rating(i)), i)),
            },
            SortBy::Name => {}
            SortBy::Date => sort_on(&mut shown, dir.unwrap_or(Dir::Desc), |i| e[i].mtime),
            SortBy::Size => sort_on(&mut shown, dir.unwrap_or(Dir::Desc), |i| e[i].size),
            SortBy::Taken => sort_on(&mut shown, dir.unwrap_or(Dir::Desc), |i| self.learned.taken_or_modified(&e[i])),
        }
        // A list's own order runs one way: paths and favorites from the
        // first, videos to continue from the most recent. Stars are sorted
        // above, so that equal stars stay in path order either way.
        let own = if *scope == Scope::Continue { Dir::Desc } else { Dir::Asc };
        if *sort == SortBy::Name && *scope != Scope::Rated && dir.is_some_and(|d| d != own) {
            shown.reverse();
        }
        shown
    }

    /// Whether the filters and the search of `list` let entry `i` through.
    pub fn fits(&self, i: EntryIx, list: &ListOf) -> bool {
        let mut found = vec![i];
        self.search(&mut found, &list.query);
        let shape = list.orientation == Orientation::All || self.listed_as(i, list.orientation);
        !found.is_empty() && shape && self.files.is_kind(i, list.kind)
    }

    /// Keeps the files of `shown` that match `query`, in their order.
    pub(super) fn search(&self, shown: &mut Vec<EntryIx>, query: &crate::query::Query) {
        if query.is_empty() {
            return;
        }
        if self.learned.prompts.is_empty() {
            shown.retain(|&i| self.files.keys.get(i.row()).is_some_and(|k| query.matches(k)));
            return;
        }
        shown.retain(|&i| {
            let prompt = self.files.entries.get(i).and_then(|e| self.learned.prompts.get(&e.id)).map_or("", |p| p);
            self.files.keys.get(i.row()).is_some_and(|k| query.matches_either(k, prompt))
        });
    }

    /// Files a pane plays for `source`, in order. A folder plays only its
    /// own files, not its subfolders'.
    pub fn items_for(&self, source: &PaneSource) -> Vec<EntryIx> {
        match source {
            PaneSource::Favorites => self.favorite_entries(),
            PaneSource::Folder(dir) => self.own_files(dir),
        }
    }

    /// The files that stand for `path`, a folder or book opened before. They
    /// are those directly in the folder, or the book. None when it is
    /// not in the library now (hidden, or on a drive that is out). A dot file asked for by
    /// itself is not one of them.
    pub fn stand_for(&self, path: &Path) -> impl Iterator<Item = EntryIx> {
        let folder = self.files.dirs.get(path);
        let book = folder.is_none().then(|| self.files.find(path)).flatten();
        let folder = folder.into_iter().flatten().copied().filter(|&i| self.of_scans(i));
        folder.chain(book).filter(|&i| self.listed(i))
    }

    /// Files directly in `dir`, not in its subfolders, in natural order. One no
    /// scan lists, which was asked for by itself, is not among them.
    fn own_files(&self, dir: &Path) -> Vec<EntryIx> {
        self.files
            .dirs
            .get(dir)
            .map_or_default(|v| v.iter().copied().filter(|&i| self.listed(i) && self.of_scans(i)).collect())
    }

    /// Whether a scan lists entry `i`: one of the library's, or one only looked at with no
    /// dot at the start of its name. A dot file asked for by itself is in no folder's list.
    fn of_scans(&self, i: EntryIx) -> bool {
        let e = &self.files.entries[i];
        kept(e.id) || !media::dot_name(&e.path)
    }
}

// How many keys the sorts on this thread took, for the tests.
#[cfg(test)]
std::thread_local! { pub(super) static SORT_KEYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
