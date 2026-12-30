//! Lists and sorts the files for each view of the library.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::index::kept;
use super::{Library, ListOf, PaneSource, RATED_MIN, Scope, Subfolders, is_square};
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
    /// How many of the entries `v` the kind filter `kind` keeps.
    pub(super) fn count_kind(&self, v: impl Iterator<Item = EntryIx>, kind: KindFilter) -> usize {
        match kind {
            KindFilter::All => v.count(),
            KindFilter::Photos => v.filter(|&i| self.entries[i].kind == Kind::Image).count(),
            KindFilter::Videos => v.filter(|&i| self.entries[i].kind == Kind::Video).count(),
            KindFilter::Books => v.filter(|&i| self.entries[i].kind == Kind::Book).count(),
        }
    }

    /// The shape of entry `i`. None while it is not known.
    fn orientation(&self, i: EntryIx) -> Option<Orientation> {
        let wh = *self.shapes.get(&self.entries.get(i)?.id).filter(|wh| wh.0 > 0 && wh.1 > 0)?;
        Some(match self.shape(i) {
            _ if is_square(wh) => Orientation::Square,
            shape if shape < 1.0 => Orientation::Tall,
            _ => Orientation::Wide,
        })
    }

    /// Whether entry `i` is the library's and of `orientation`.
    fn listed_as(&self, i: EntryIx, orientation: Orientation) -> bool {
        kept(self.entries[i].id) && self.orientation(i) == Some(orientation)
    }

    pub(super) fn is_kind(&self, i: EntryIx, kind: KindFilter) -> bool {
        kind.takes(self.entries[i].kind)
    }

    /// The counts of the sidebar for `kind` and `orientation` together. None for
    /// every orientation, whose counts are kept.
    pub fn narrowed(&self, kind: KindFilter, orientation: Orientation) -> Option<Narrowed> {
        if orientation == Orientation::All {
            return None;
        }
        let fits = |i: EntryIx| self.is_kind(i, kind) && self.listed_as(i, orientation);
        let count = |v: &mut dyn Iterator<Item = EntryIx>| v.filter(|&i| fits(i)).count();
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
            |&i: &EntryIx| e[i].kind != Kind::Image && !self.is_finished(i) && kept(e[i].id) && !self.is_hidden(i);
        out.lists = ListCounts {
            favorites: count(&mut self.favorite_iter().filter(|&i| !self.is_hidden(i))),
            unfinished: count(&mut e.numbers().filter(unfinished)),
            rated: count(&mut self.rated_iter().filter(|&i| !self.is_hidden(i))),
            continued: count(&mut self.continue_iter().map(|(_, i)| i).filter(|&i| !self.is_hidden(i))),
            hidden: count(&mut self.hidden_iter()),
        };
        Some(out)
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
    fn finished_iter(&self) -> impl Iterator<Item = EntryIx> + '_ {
        self.watch
            .iter()
            .filter(|&(&id, w)| w.finished && kept(id))
            .filter_map(|(id, _)| self.id_index.get(id).copied())
            .filter(|&i| !self.is_hidden(i))
    }

    /// Favorites that are in the library now, in the order they were added.
    pub fn favorite_entries(&self) -> Vec<EntryIx> {
        self.favorite_iter().collect()
    }

    fn favorite_iter(&self) -> impl Iterator<Item = EntryIx> + '_ {
        self.favorites
            .iter()
            .filter(|&&id| kept(id))
            .filter_map(|id| self.id_index.get(id).copied())
            .filter(|&i| self.listed(i))
    }

    /// Files rated `RATED_MIN` or more that are in the library now.
    pub(super) fn rated_entries(&self) -> Vec<EntryIx> {
        let mut v: Vec<EntryIx> = self.rated_iter().collect();
        v.sort_unstable();
        v
    }

    fn rated_iter(&self) -> impl Iterator<Item = EntryIx> + '_ {
        self.ratings
            .iter()
            .filter(|&(&id, &s)| s >= RATED_MIN && kept(id))
            .filter_map(|(id, _)| self.id_index.get(id).copied())
            .filter(|&i| self.listed(i))
    }

    /// The files with the tag `name`, or any with None, in no order.
    fn tagged_iter(&self, name: Option<&str>) -> impl Iterator<Item = EntryIx> + '_ {
        let files = self.tags.files(name).into_iter().filter(|&id| kept(id));
        files.filter_map(|id| self.id_index.get(&id).copied()).filter(|&i| self.listed(i))
    }

    /// Every tag in the order the sidebar has them, with how many files the filters leave of
    /// it. The first is for the files with any.
    pub fn count_tags(&self, kind: KindFilter, orientation: Orientation) -> Vec<(Option<String>, usize)> {
        // One hidden just now is in the grid still, and in no list opened next.
        let left = |&i: &EntryIx| {
            !self.is_hidden(i)
                && self.is_kind(i, kind)
                && (orientation == Orientation::All || self.listed_as(i, orientation))
        };
        let names = self.tags.names().into_iter().map(Some);
        let names = (!self.tags.is_empty()).then_some(None).into_iter().chain(names);
        names.map(|name| (name.clone(), self.tagged_iter(name.as_deref()).filter(left).count())).collect()
    }

    /// Videos and books stopped part way, the most recently watched or
    /// read first.
    pub fn continue_entries(&self) -> Vec<EntryIx> {
        let mut v: Vec<(i64, EntryIx)> = self.continue_iter().collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.into_iter().map(|(_, i)| i).collect()
    }

    /// The entries of `continue_entries` in no order, each with when it was
    /// last watched or read.
    fn continue_iter(&self) -> impl Iterator<Item = (i64, EntryIx)> + '_ {
        self.watch
            .iter()
            .filter(|&(&id, w)| w.position > 0.0 && kept(id))
            .filter_map(|(id, w)| Some((w.at, *self.id_index.get(id)?)))
            .filter(|&(_, i)| self.listed(i))
    }

    /// `shown_matching` with nothing typed in the search box.
    #[cfg(test)]
    pub(super) fn shown(
        &self,
        scope: &Scope,
        subfolders: Subfolders,
        kind: KindFilter,
        sort: SortBy,
        dir: Option<Dir>,
    ) -> Vec<EntryIx> {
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
    ) -> Vec<EntryIx> {
        let e = &self.entries;
        let mut shown: Vec<EntryIx> = match scope {
            Scope::All => e.numbers().filter(|&i| kept(e[i].id) && self.listed(i)).collect(),
            Scope::Favorites => self.favorite_entries(),
            Scope::Boards | Scope::Scenes => Vec::new(),
            Scope::Unfinished => e
                .numbers()
                .filter(|&i| e[i].kind != Kind::Image && !self.is_finished(i) && kept(e[i].id) && self.listed(i))
                .collect(),
            Scope::Rated => self.rated_entries(),
            Scope::Continue => self.continue_entries(),
            Scope::Tag(name) => {
                let mut v: Vec<EntryIx> = self.tagged_iter(name.as_deref()).collect();
                v.sort_unstable();
                v
            }
            Scope::Folder(p) if subfolders == Subfolders::Included => {
                let mut v: Vec<EntryIx> = self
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
                let mut v: Vec<EntryIx> = self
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

    /// The tiles of `list`, before one of them stands for others.
    pub fn list(&self, list: &ListOf) -> Vec<EntryIx> {
        let ListOf { scope, subfolders, kind, orientation, sort, dir, query } = list;
        self.shown_matching(scope, *subfolders, (*kind, *orientation), *sort, *dir, query)
    }

    /// Whether the filters and the search of `list` let entry `i` through.
    pub fn fits(&self, i: EntryIx, list: &ListOf) -> bool {
        let mut found = vec![i];
        self.search(&mut found, &list.query);
        let shape = list.orientation == Orientation::All || self.listed_as(i, list.orientation);
        !found.is_empty() && shape && self.is_kind(i, list.kind)
    }

    /// Keeps the files of `shown` that match `query`, in their order.
    pub(super) fn search(&self, shown: &mut Vec<EntryIx>, query: &crate::query::Query) {
        if query.is_empty() {
            return;
        }
        if self.prompts.is_empty() {
            shown.retain(|&i| self.keys.get(i.row()).is_some_and(|k| query.matches(k)));
            return;
        }
        shown.retain(|&i| {
            let prompt = self.entries.get(i).and_then(|e| self.prompts.get(&e.id)).map_or("", |p| p);
            self.keys.get(i.row()).is_some_and(|k| query.matches_either(k, prompt))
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

    /// The folder or book entry `i` counts as when it is opened. A book is
    /// itself, any other file its folder. None for a file only looked at.
    pub fn opened_as(&self, i: EntryIx) -> Option<&Path> {
        let e = self.entries.get(i).filter(|e| kept(e.id))?;
        if e.kind == Kind::Book { Some(&e.path) } else { e.path.parent() }
    }

    /// The files that stand for `path`, a folder or book opened before. They
    /// are the first `n` directly in the folder, or the book. Empty when it is
    /// not in the library now (hidden, or on a drive that is out).
    pub fn stand_for(&self, path: &Path, n: usize) -> Vec<EntryIx> {
        if let Some(files) = self.dirs.get(path) {
            return files.iter().copied().filter(|&i| self.listed(i)).take(n).collect();
        }
        self.find(path).filter(|&i| self.listed(i)).into_iter().collect()
    }

    /// Files directly in `dir`, not in its subfolders, in natural order. One no
    /// scan lists, which was asked for by itself, is not among them.
    fn own_files(&self, dir: &Path) -> Vec<EntryIx> {
        let of_scans = |i: EntryIx| kept(self.entries[i].id) || !media::dot_name(&self.entries[i].path);
        self.dirs.get(dir).map_or_default(|v| v.iter().copied().filter(|&i| self.listed(i) && of_scans(i)).collect())
    }

    /// When entry `i` was taken, or else when it was last modified, both as
    /// a clock where it happened showed it.
    fn taken_or_modified(&self, i: EntryIx) -> i64 {
        let e = &self.entries[i];
        self.taken
            .get(&e.id)
            .copied()
            .filter(|&t| t != 0)
            .unwrap_or_else(|| rosier_media::camera::on_local_clock(e.mtime as i64))
    }

    /// The time entry `i` is sorted by, as a clock where it happened showed it.
    /// None when `sort` is not by a date.
    pub fn dated(&self, i: EntryIx, sort: SortBy) -> Option<i64> {
        match sort {
            SortBy::Taken => Some(self.taken_or_modified(i)),
            SortBy::Date => Some(rosier_media::camera::on_local_clock(self.entries[i].mtime as i64)),
            SortBy::Name | SortBy::Size => None,
        }
    }
}

// How many keys the sorts on this thread took, for the tests.
#[cfg(test)]
std::thread_local! { pub(super) static SORT_KEYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
