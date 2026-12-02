//! What the library holds and what each view of it shows: the indexed
//! files, favorites, hidden folders, the sidebar counts, and the filters
//! that pick and order the files for the grid and the panes.
//!
//! Nothing here touches the UI or the disk, so the rules are tested here
//! directly.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::db::Source;
use crate::media::{self, Entry, Kind};
use crate::pane::PaneSource;

/// What part of the library the grid shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Scope {
    All,
    Favorites,
    /// A source or a folder inside one (includes subfolders).
    Folder(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KindFilter {
    All,
    Photos,
    Videos,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortBy {
    Name,
    Date,
    Size,
}

/// Sidebar entry for a folder directly under a source.
#[derive(Debug, PartialEq, Eq)]
pub struct SideFolder {
    pub name: String,
    pub path: PathBuf,
    pub count: usize,
}

#[derive(Default)]
pub struct Library {
    pub sources: Vec<Source>,
    /// Every file in natural path order. Shared with background work.
    pub entries: Arc<Vec<Entry>>,
    id_index: HashMap<i64, usize>,
    /// Favorite item ids, in the order they were added.
    pub favorites: Vec<i64>,
    favorite_set: HashSet<i64>,
    /// Folders hidden from the library (and their subfolders).
    pub excluded: Vec<PathBuf>,
    /// Files per source, and the folders right under each, for the sidebar.
    pub source_counts: Vec<usize>,
    pub side_folders: Vec<Vec<SideFolder>>,
}

impl Library {
    /// Replaces everything with a fresh read of the index.
    pub fn replace(&mut self, sources: Vec<Source>, items: Vec<Entry>, favorites: Vec<i64>, excluded: Vec<PathBuf>) {
        self.sources = sources;
        self.favorites = favorites;
        self.excluded = excluded;
        self.set_entries(items);
    }

    /// Replaces the file list, keeping sources and favorites.
    pub fn set_entries(&mut self, items: Vec<Entry>) {
        self.entries = Arc::new(items);
        self.id_index = self.entries.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
        self.favorite_set = self.favorites.iter().copied().collect();
        self.rebuild_sidebar();
    }

    /// Index of the entry at `path`, if it is in the library.
    pub fn find(&self, path: &Path) -> Option<usize> {
        // Entries are sorted with `natural_cmp`, so a binary search finds it.
        self.entries.binary_search_by(|e| media::natural_cmp(&e.path, path)).ok()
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
        let on = self.favorite_set.insert(id);
        if on {
            self.favorites.push(id);
        } else {
            self.favorite_set.remove(&id);
            self.favorites.retain(|&f| f != id);
        }
        Some((id, on))
    }

    /// Favorites that are in the library now, in the order they were added.
    pub fn favorite_entries(&self) -> Vec<usize> {
        self.favorites.iter().filter_map(|id| self.id_index.get(id).copied()).collect()
    }

    /// Which files the grid shows for `scope` and `kind`, in `sort` order.
    pub fn shown(&self, scope: &Scope, kind: KindFilter, sort: SortBy) -> Vec<usize> {
        let e = &self.entries;
        let mut shown: Vec<usize> = match scope {
            Scope::All => (0..e.len()).collect(),
            Scope::Favorites => self.favorite_entries(),
            Scope::Folder(p) => (0..e.len()).filter(|&i| e[i].path.starts_with(p)).collect(),
        };
        shown.retain(|&i| match kind {
            KindFilter::All => true,
            KindFilter::Photos => e[i].kind == Kind::Image,
            KindFilter::Videos => e[i].kind == Kind::Video,
        });
        match sort {
            // Entries are already in natural path order; favorites stay in
            // the order they were added.
            SortBy::Name if *scope != Scope::Favorites => shown.sort_unstable(),
            SortBy::Name => {}
            SortBy::Date => shown.sort_by_key(|&i| std::cmp::Reverse(e[i].mtime)),
            SortBy::Size => shown.sort_by_key(|&i| std::cmp::Reverse(e[i].size)),
        }
        shown
    }

    /// Files a pane plays for `source`, in order. A folder plays only its
    /// own files, not its subfolders'.
    pub fn items_for(&self, source: &PaneSource) -> Vec<usize> {
        match source {
            PaneSource::Favorites => self.favorite_entries(),
            PaneSource::Folder(dir) => {
                (0..self.entries.len()).filter(|&k| self.entries[k].path.parent() == Some(dir.as_path())).collect()
            }
        }
    }

    fn rebuild_sidebar(&mut self) {
        let mut counts = vec![0usize; self.sources.len()];
        let mut folders: Vec<HashMap<String, usize>> = vec![HashMap::new(); self.sources.len()];
        for e in self.entries.iter() {
            let Some((si, rel)) = self.sources.iter().enumerate().find_map(|(si, s)| {
                let rel = e.path.strip_prefix(&s.path).ok()?;
                Some((si, rel))
            }) else {
                continue;
            };
            counts[si] += 1;
            let mut comps = rel.components();
            if let (Some(first), Some(_)) = (comps.next(), comps.next()) {
                *folders[si].entry(first.as_os_str().to_string_lossy().into_owned()).or_default() += 1;
            }
        }
        self.source_counts = counts;
        self.side_folders = folders
            .into_iter()
            .zip(&self.sources)
            .map(|(m, src)| {
                let mut v: Vec<SideFolder> =
                    m.into_iter().map(|(name, count)| SideFolder { path: src.path.join(&name), name, count }).collect();
                v.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
                v
            })
            .collect();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn entry(id: i64, path: &str, kind: Kind, size: u64, mtime: u64) -> Entry {
        Entry { id, path: PathBuf::from(path), kind, size, mtime }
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
        let mut lib = Library::default();
        lib.replace(
            vec![Source { id: 1, path: "/p".into() }, Source { id: 2, path: "/v".into() }],
            items,
            vec![5, 2],
            Vec::new(),
        );
        lib
    }

    fn ids(lib: &Library, v: &[usize]) -> Vec<i64> {
        v.iter().map(|&i| lib.entries[i].id).collect()
    }

    #[test]
    fn scope_kind_and_sort_pick_the_grid() {
        let lib = sample();
        let all = lib.shown(&Scope::All, KindFilter::All, SortBy::Name);
        assert_eq!(ids(&lib, &all), vec![1, 2, 3, 4, 5]);
        let trip = lib.shown(&Scope::Folder("/p/trip".into()), KindFilter::All, SortBy::Name);
        assert_eq!(ids(&lib, &trip), vec![2, 3, 4], "a folder includes its subfolders");
        let videos = lib.shown(&Scope::All, KindFilter::Videos, SortBy::Name);
        assert_eq!(ids(&lib, &videos), vec![3, 5]);
        let photos = lib.shown(&Scope::All, KindFilter::Photos, SortBy::Size);
        assert_eq!(ids(&lib, &photos), vec![2, 1, 4], "largest first");
        let newest = lib.shown(&Scope::All, KindFilter::All, SortBy::Date);
        assert_eq!(ids(&lib, &newest), vec![4, 5, 1, 3, 2], "newest first");
        let favs = lib.shown(&Scope::Favorites, KindFilter::All, SortBy::Name);
        assert_eq!(ids(&lib, &favs), vec![5, 2], "favorites keep the order they were added");
    }

    #[test]
    fn a_folder_pane_plays_only_that_folder() {
        let lib = sample();
        let items = lib.items_for(&PaneSource::Folder("/p/trip".into()));
        assert_eq!(ids(&lib, &items), vec![2, 3]);
        assert_eq!(ids(&lib, &lib.items_for(&PaneSource::Favorites)), vec![5, 2]);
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
        lib.set_entries(kept);
        assert_eq!(ids(&lib, &lib.favorite_entries()), vec![2]);
        assert_eq!(lib.favorites, vec![5, 2]);
    }

    #[test]
    fn sidebar_counts_files_per_source_and_top_folder() {
        let lib = sample();
        assert_eq!(lib.source_counts, vec![4, 1]);
        assert_eq!(lib.side_folders[0], vec![SideFolder { name: "trip".into(), path: "/p/trip".into(), count: 3 }]);
        assert!(lib.side_folders[1].is_empty(), "files at a source's root make no folder row");
    }

    #[test]
    fn find_locates_entries_by_path() {
        let lib = sample();
        assert_eq!(lib.path(lib.find(Path::new("/p/trip/c.mp4")).unwrap()), Some(Path::new("/p/trip/c.mp4")));
        assert_eq!(lib.find(Path::new("/p/zzz.jpg")), None);
        assert_eq!(lib.path(99), None);
    }
}
