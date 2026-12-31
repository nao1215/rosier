//! What the tests look at and put into the library by hand. The app cannot.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use super::{BookShift, Dir, Index, KindFilter, Library, ListOf, Marked, Orientation, Scope, SortBy, Subfolders};
use crate::db::{Source, Watch};
use crate::entries::EntryIx;
use crate::recent::Recent;
use crate::saved::Searches;
use crate::tags::Tags;
use rosier_media::by_path::ByPath;
use rosier_media::media::Entry;

macro_rules! inside {
    ($($part:ident.$field:ident $(, $change:ident)?: $kept:ty;)*) => {
        impl Library {
            $(
                pub fn $field(&self) -> &$kept {
                    &self.$part.$field
                }

                $(
                    pub fn $change(&mut self) -> &mut $kept {
                        &mut self.$part.$field
                    }
                )?
            )*
        }
    };
}

inside! {
    marks.favorites: Vec<i64>;
    marks.ratings: HashMap<i64, u8>;
    watched.heat, heat_mut: HashMap<i64, Vec<f32>>;
    marks.loops: HashMap<i64, (f64, f64)>;
    learned.shapes, shapes_mut: HashMap<i64, (u32, u32)>;
    learned.prompts: HashMap<i64, Box<str>>;
    kept.layouts, layouts_mut: ByPath<rosier_media::book::Layout>;
    kept.bookmarks, bookmarks_mut: ByPath<BTreeSet<usize>>;
    kept.shifts, shifts_mut: ByPath<BookShift>;
}

impl Library {
    /// A place in file `id`, as if noted.
    pub fn a_place(&self, id: i64, watch: Watch) -> super::Place {
        self.place(id, watch)
    }

    pub fn watch(&self) -> &HashMap<i64, Watch> {
        &self.watched.places
    }

    pub fn watch_mut(&mut self) -> &mut HashMap<i64, Watch> {
        &mut self.watched.places
    }

    pub fn continue_entries(&self) -> Vec<EntryIx> {
        self.all_of(&Scope::Continue)
    }

    pub fn rated_entries(&self) -> Vec<EntryIx> {
        self.all_of(&Scope::Rated)
    }

    pub fn hidden_entries(&self) -> Vec<EntryIx> {
        self.all_of(&Scope::Hidden)
    }

    /// The files of `scope`, in the order it has by itself.
    fn all_of(&self, scope: &Scope) -> Vec<EntryIx> {
        self.shown(scope, Subfolders::Included, KindFilter::All, SortBy::Name, None)
    }

    /// `list` with nothing typed in the search box.
    pub fn shown(
        &self,
        scope: &Scope,
        subfolders: Subfolders,
        kind: KindFilter,
        sort: SortBy,
        dir: Option<Dir>,
    ) -> Vec<EntryIx> {
        let (scope, orientation) = (scope.clone(), Orientation::All);
        self.list(&ListOf { scope, subfolders, kind, orientation, sort, dir, query: crate::query::Query::default() })
    }

    pub fn tags_mut(&mut self) -> &mut Tags {
        &mut self.marks.tags
    }

    pub fn searches_mut(&mut self) -> &mut Searches {
        &mut self.kept.searches
    }

    pub fn recent_kept(&self) -> &Recent {
        &self.kept.recent
    }

    pub fn sources_mut(&mut self) -> &mut Vec<Source> {
        &mut self.files.sources
    }

    pub fn toggle_favorite(&mut self, i: EntryIx) -> Option<Marked> {
        self.set_favorite(i, !self.is_favorite(i))
    }

    /// The page a book opens at.
    pub fn resume_page(&self, i: EntryIx) -> Option<usize> {
        self.resume_book_at(i).map(|at| at as usize)
    }

    pub fn record_page(
        &mut self,
        i: EntryIx,
        page: usize,
        pages: usize,
        last: bool,
        finished: bool,
        now: i64,
    ) -> Option<super::Place> {
        self.record_in_book(i, page as f64, pages, last, finished, now)
    }

    pub fn replace(&mut self, sources: Vec<Source>, index: Index, favorites: Vec<i64>, excluded: Vec<PathBuf>) {
        let _ = self.install(super::Fresh::Early { sources, index, favorites, excluded });
    }

    /// Has `files` be those of its folders, with nothing told of it.
    pub fn hold(&mut self, files: Vec<Entry>) {
        let index = Index::build(&self.files.sources, files);
        let _ = self.install(super::Fresh::Files(index));
    }
}

impl super::Place {
    pub fn parts(self) -> (i64, Watch) {
        (self.id(), self.watch())
    }
}
