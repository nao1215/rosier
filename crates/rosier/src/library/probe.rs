//! What the tests look at and put into the library by hand. The app cannot.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use super::{BookShift, Index, Library, Marked};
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
    marks.watch, watch_mut: HashMap<i64, Watch>;
    marks.heat, heat_mut: HashMap<i64, Vec<f32>>;
    marks.loops: HashMap<i64, (f64, f64)>;
    learned.shapes, shapes_mut: HashMap<i64, (u32, u32)>;
    learned.prompts: HashMap<i64, Box<str>>;
    kept.layouts, layouts_mut: ByPath<rosier_media::book::Layout>;
    kept.bookmarks, bookmarks_mut: ByPath<BTreeSet<usize>>;
    kept.shifts, shifts_mut: ByPath<BookShift>;
}

impl Library {
    pub fn tags_mut(&mut self) -> &mut Tags {
        &mut self.marks.tags
    }

    pub fn excluded_mut(&mut self) -> &mut Vec<PathBuf> {
        &mut self.files.excluded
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
    ) -> Option<(i64, Watch)> {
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
