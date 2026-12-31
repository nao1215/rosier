//! The files of the library's lists, in the order in which a pane goes through them.
//!
//! The lists from before a change and those after it have types of their own, so that what the grid
//! still shows does not pass for what the library lists now.

use crate::entries::EntryIx;
use crate::library::{Library, ListOf};
use crate::prefs::Settings;
use crate::stacks::{Stacks, fold};

/// A list as the grid shows it.
pub(crate) struct Tiling {
    pub(crate) shown: Vec<EntryIx>,
    pub(crate) stacks: Stacks,
    pub(crate) just: JustListed,
}

/// Says that the grid was just listed, so what it shows is what the library lists. Whoever changes
/// the library after that has to have the grid list again.
#[derive(Clone, Copy)]
pub(crate) struct JustListed(());

pub(crate) fn tiling(lib: &Library, settings: &Settings, list: &ListOf) -> Tiling {
    let mut shown = lib.list(list);
    let stacks = fold(lib, &mut shown, settings);
    Tiling { shown, stacks, just: JustListed(()) }
}

/// The tiles of the grid, and the list they were made for.
#[derive(Clone, Copy)]
pub(crate) struct Tiled<'a> {
    pub(crate) list: &'a ListOf,
    pub(crate) shown: &'a [EntryIx],
    pub(crate) stacks: &'a Stacks,
}

impl Tiled<'_> {
    /// What a pane opened from it goes through.
    pub(crate) fn files(&self) -> Vec<EntryIx> {
        self.stacks.opened(self.shown)
    }
}

type Made = Vec<(ListOf, Vec<EntryIx>)>;

fn files_in<'a>(made: &'a Made, list: &ListOf) -> Option<&'a [EntryIx]> {
    made.iter().find(|(of, _)| of == list).map(|(_, files)| files.as_slice())
}

/// The files of `list`, which are those of the grid if that is made for it.
fn files_of(lib: &Library, settings: &Settings, grid: Option<Tiled>, list: &ListOf) -> Vec<EntryIx> {
    if let Some(grid) = grid.filter(|grid| grid.list == list) {
        return grid.files();
    }
    let Tiling { shown, stacks, .. } = tiling(lib, settings, list);
    stacks.opened(&shown)
}

/// Each of `lists` once, under the name that the library has it by.
fn made<'l>(
    lib: &Library,
    settings: &Settings,
    grid: Option<Tiled>,
    lists: impl Iterator<Item = &'l ListOf>,
    named: impl Fn(&ListOf) -> ListOf,
) -> Made {
    let mut made = Made::new();
    for list in lists {
        if files_in(&made, list).is_none() {
            made.push((list.clone(), files_of(lib, settings, grid, &named(list))));
        }
    }
    made
}

/// Lists from before a change, to tell which panes follow them. The grid may be from before it too.
pub(crate) struct OldOrders(Made);

impl OldOrders {
    /// Those of `lists`. The library had each under the name that `named` gives.
    pub(crate) fn of<'l>(
        lib: &Library,
        settings: &Settings,
        grid: Option<Tiled>,
        lists: impl Iterator<Item = &'l ListOf>,
        named: impl Fn(&ListOf) -> ListOf,
    ) -> Self {
        Self(made(lib, settings, grid, lists, named))
    }

    pub(crate) fn files(&self, list: &ListOf) -> Option<&[EntryIx]> {
        files_in(&self.0, list)
    }
}

/// Lists as the library has them now, for one change.
pub(crate) struct NewOrders(Made);

impl NewOrders {
    /// Those of `lists`. The `grid` saves the work for its own if it was just listed.
    pub(crate) fn of<'l>(
        lib: &Library,
        settings: &Settings,
        grid: Option<(Tiled, JustListed)>,
        lists: impl Iterator<Item = &'l ListOf>,
        named: impl Fn(&ListOf) -> ListOf,
    ) -> Self {
        Self(made(lib, settings, grid.map(|(grid, _)| grid), lists, named))
    }

    /// `list`, a tile of which the user opened. What they saw is what counts, whatever changed since.
    pub(crate) fn opened(list: &ListOf, grid: Tiled) -> Self {
        Self(vec![(list.clone(), grid.files())])
    }

    pub(crate) fn files(&self, list: &ListOf) -> Option<&[EntryIx]> {
        files_in(&self.0, list)
    }
}

/// The files that a pane opened from `list` goes through now.
pub(crate) fn opened_from(lib: &Library, settings: &Settings, list: &ListOf) -> Vec<EntryIx> {
    files_of(lib, settings, None, list)
}
