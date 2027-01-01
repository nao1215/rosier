//! The lists that the panes go through, as the library's change.
//!
//! A pane follows the list it was opened from for as long as it has the same files. What it shows
//! stays. Other pages may belong side by side then, and a `Check` tells the caller to look.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::panes::Panes;
use crate::entries::EntryIx;
use crate::features::Features;
use crate::flows::lists::Favorites;
use crate::library::{Library, ListOf, Replaced, Scope};
use crate::lists::{NewOrders, OldOrders};
use crate::pane::{Pane, PaneSource};

/// Has pane `p` go through the folder of its file where it goes through a feature turned off:
/// the list of the stars, of the hearts or of a tag, or the hearts themselves. It stays on its
/// file. Returns whether it did.
pub(crate) fn leave_features_off(p: &mut Pane, lib: &Library, features: Features) -> bool {
    let Some(source) = p.source.clone().filter(|s| features.leaves_pane(s, p.opened_from.as_ref())) else {
        return false;
    };
    let on = p.current();
    let folder = || Some(lib.path(on?)?.parent()?.to_path_buf());
    let Some((source, _)) = features.pane(source, None, folder) else { return false };
    // Its files were given, and it keeps them.
    if p.given {
        let listed = p.listed;
        p.list_mut().list_is_from(Some(source), listed);
        return true;
    }
    let mut items = lib.items_for(&source);
    // A hidden file is not in its folder's list, which is in the order of the files.
    if let Some(i) = on
        && let Err(at) = items.binary_search(&i)
    {
        items.insert(at, i);
    }
    if items.is_empty() {
        return false;
    }
    let pos = on.and_then(|i| items.iter().position(|&k| k == i)).unwrap_or(0);
    p.list_mut().open_again(source, items, pos, None);
    true
}

/// Where a pane is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seat {
    /// On screen, by its number there.
    Shown(usize),
    /// Set aside, by its key there.
    Aside(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Follows {
    /// It has the files of its list, in an order of its own that it keeps.
    Files,
    /// The order too.
    InOrder,
}

/// Which panes go through the lists they were opened from, settled before those change.
#[derive(Default)]
pub(crate) struct Following(Vec<(Seat, Follows)>);

impl Following {
    fn of(&self, seat: Seat) -> Option<Follows> {
        self.0.iter().find(|(at, _)| *at == seat).map(|(_, follows)| *follows)
    }
}

/// A pane on screen whose list changed, and the pages it showed side by side before.
pub(crate) struct Check {
    pub(crate) ix: usize,
    pub(crate) before: Option<Vec<PathBuf>>,
}

/// What became of the file on screen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Became {
    Stays,
    /// Another file that stands for it.
    Another,
    /// It is not in the list any more, and the pane went on.
    Gone,
}

/// The files of `list` and of `queue` without those that only one of them has as more was learned
/// of them since.
fn as_before(lib: &Library, list: &[EntryIx], queue: &[EntryIx]) -> (Vec<EntryIx>, Vec<EntryIx>) {
    let without = |of: &[EntryIx], other: &[EntryIx]| -> Vec<EntryIx> {
        let other: HashSet<EntryIx> = other.iter().copied().collect();
        of.iter().copied().filter(|&i| other.contains(&i) || !lib.learned_of(i)).collect()
    };
    (without(list, queue), without(queue, list))
}

/// The RAW files of `items` whose JPEG stands for them in `list`, each with that JPEG. It may have
/// come later.
fn stood_for(lib: &Library, items: &[EntryIx], list: &[EntryIx]) -> HashMap<EntryIx, EntryIx> {
    let jpegs: Vec<_> = items.iter().filter_map(|&k| Some((k, lib.jpeg_beside(k)?))).collect();
    if jpegs.is_empty() {
        return HashMap::new();
    }
    let listed: HashSet<EntryIx> = list.iter().copied().collect();
    jpegs.into_iter().filter(|(k, jpeg)| !listed.contains(k) && listed.contains(jpeg)).collect()
}

impl Panes {
    /// The lists that the panes were opened from.
    pub(crate) fn lists(&self) -> impl Iterator<Item = &ListOf> {
        self.all().filter_map(|p| p.list())
    }

    /// Those of the panes `following`.
    pub(crate) fn lists_of<'a>(&'a self, following: &'a Following) -> impl Iterator<Item = &'a ListOf> {
        self.seats().filter(|(seat, _)| following.of(*seat).is_some()).filter_map(|(_, p)| p.list())
    }

    /// The panes that go through one of the lists `before`.
    pub(crate) fn following(&self, lib: &Library, before: &OldOrders) -> Following {
        let follows = |p: &Pane| {
            let (files, own) = (before.files(p.list()?)?, p.queue.own_order());
            if files == own {
                return Some(Follows::InOrder);
            }
            // A file may be in the list only since its prompt or shape is known, or be out of it.
            let (files, own) = as_before(lib, files, own);
            if files == own {
                return Some(Follows::InOrder);
            }
            let same = files.len() == own.len() && files.iter().collect::<HashSet<_>>() == own.iter().collect();
            same.then_some(Follows::Files)
        };
        Following(self.seats().filter_map(|(seat, p)| Some((seat, follows(p)?))).collect())
    }

    /// Has `edit` change the lists of the panes. It says whether it changed the one it was given.
    fn edit_lists(&mut self, lib: &Library, mut edit: impl FnMut(Seat, &mut Pane) -> bool) -> Vec<Check> {
        let mut checks = Vec::new();
        for (seat, p) in self.seats_mut() {
            let Seat::Shown(ix) = seat else {
                edit(seat, p);
                continue;
            };
            let before = p.pages(lib).pair_shown();
            if edit(seat, p) {
                checks.push(Check { ix, before });
            }
        }
        checks
    }

    /// Has the panes that go through one of the lists `now` take its order.
    pub(crate) fn order_lists(&mut self, lib: &Library, now: &NewOrders) -> Vec<Check> {
        self.edit_lists(lib, |_, p| {
            p.list().and_then(|list| now.files(list)).is_some_and(|files| p.list_mut().queue_mut().order_as(files))
        })
    }

    /// Takes the files that `goes` picks out of the lists. The file each pane is on stays.
    fn drop_from_lists(&mut self, lib: &Library, goes: impl Fn(Seat, &Pane, EntryIx) -> bool) -> Vec<Check> {
        self.edit_lists(lib, |seat, p| {
            let gone = |&k: &EntryIx| p.current() != Some(k) && goes(seat, p, k);
            let gone: HashSet<EntryIx> = p.items.iter().copied().filter(gone).collect();
            if !gone.is_empty() {
                let before = p.list_mut().queue_mut().retain(|i| !gone.contains(&i));
                p.list_mut().go_to(before);
            }
            !gone.is_empty()
        })
    }

    /// Takes out the hidden files. A pane that goes through those keeps them.
    pub(crate) fn drop_hidden(&mut self, lib: &Library) -> Vec<Check> {
        let keeps = |p: &Pane| p.given || p.list().is_some_and(|list| list.scope == Scope::Hidden);
        self.drop_from_lists(lib, |_, p, k| !keeps(p) && lib.is_hidden(k))
    }

    /// Has the panes `following` leave out the files that the search and the filters of their
    /// lists let through only until more was known of them.
    pub(crate) fn drop_unfit(&mut self, lib: &Library, following: &Following) -> Vec<Check> {
        let unfit = |p: &Pane, k| p.list().is_some_and(|list| !lib.fits(k, list));
        self.drop_from_lists(lib, |seat, p, k| following.of(seat).is_some() && unfit(p, k))
    }

    /// Has the JPEG in the lists `now` stand for the RAW file that the panes `following` have.
    pub(crate) fn stand_in(&mut self, lib: &Library, now: &NewOrders, following: &Following) -> Vec<(Check, Became)> {
        let mut became = Vec::new();
        let checks = self.edit_lists(lib, |seat, p| {
            let files = p.list().filter(|_| following.of(seat).is_some()).and_then(|list| now.files(list));
            let Some(files) = files else { return false };
            let to = stood_for(lib, &p.items, files);
            let another = p.current().is_some_and(|i| to.contains_key(&i));
            if !to.is_empty() {
                p.list_mut().queue_mut().swap(|k| to.get(&k).copied());
            }
            if let Seat::Shown(_) = seat {
                became.push(if another { Became::Another } else { Became::Stays });
            }
            true
        });
        checks.into_iter().zip(became).collect()
    }

    /// Has the panes `following` take in the files of the lists `now` that are new to them.
    pub(crate) fn take_in(&mut self, lib: &Library, now: &NewOrders, following: &Following) -> Vec<Check> {
        self.edit_lists(lib, |seat, p| {
            let Some(follows) = following.of(seat) else { return false };
            let Some(list) = p.list().and_then(|list| now.files(list)) else { return false };
            let files = p.items.len();
            p.list_mut().queue_mut().take_in(list);
            let moved = follows == Follows::InOrder && p.list_mut().queue_mut().order_as(list);
            moved || p.items.len() != files
        })
    }

    /// Has the panes that go through the favorites take in what `changed` and leave out what is
    /// none any more. `now` has their lists.
    pub(crate) fn take_favorites(
        &mut self,
        lib: &Library,
        now: &NewOrders,
        changed: &Favorites,
    ) -> Vec<(Check, Became)> {
        let mut became = Vec::new();
        let checks = self.edit_lists(lib, |seat, p| {
            if p.source != Some(PaneSource::Favorites) {
                return false;
            }
            let list = p.list().and_then(|list| now.files(list));
            match seat {
                Seat::Shown(_) => became.push(change_favorites(p, lib, list, changed)),
                Seat::Aside(_) => favorites_aside(p, list, changed),
            }
            true
        });
        checks.into_iter().zip(became).collect()
    }

    /// Has the panes stay in the folders `renamed` under their new names.
    pub(crate) fn follow_folders(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        for p in self.all_mut() {
            p.list_mut().folder_renamed(|dir| folder_now(dir, renamed));
            if let Some(list) = p.list_mut().opened_from_mut() {
                scope_renamed(&mut list.scope, renamed);
            }
        }
    }
}

/// What the favorites as they `changed` mean for a pane that goes through `items`, or through `list`
/// of them. Gives which file stands for another of its files now, and those new to it.
fn changed_for(
    items: &[EntryIx],
    list: Option<&[EntryIx]>,
    changed: &Favorites,
) -> (HashMap<EntryIx, EntryIx>, Vec<EntryIx>) {
    let mut known: HashSet<EntryIx> = items.iter().copied().collect();
    let Some(list) = list else {
        return (HashMap::new(), changed.joined.iter().copied().filter(|i| known.insert(*i)).collect());
    };
    let listed: HashSet<EntryIx> = list.iter().copied().collect();
    let mut to = HashMap::new();
    let mut new: Vec<EntryIx> = Vec::new();
    // A photo with several RAW files gets all of them back, the first in the place of its JPEG.
    for &(was, now) in changed.stands.iter().filter(|(was, now)| !listed.contains(was) && listed.contains(now)) {
        if known.contains(&was) && !to.contains_key(&was) {
            to.insert(was, now);
            known.insert(now);
        } else if known.insert(now) {
            new.push(now);
        }
    }
    new.extend(changed.joined.iter().copied().filter(|i| listed.contains(i) && known.insert(*i)));
    (to, new)
}

/// A pane on screen that goes through the favorites, or through `list` of them. It keeps the filter
/// and the order it was opened with. One put back comes last, unless the list has a place for it.
fn change_favorites(p: &mut Pane, lib: &Library, list: Option<&[EntryIx]>, changed: &Favorites) -> Became {
    let was = p.current();
    let (to, mut new) = if p.listed { changed_for(&p.items, list, changed) } else { Default::default() };
    let now = |i: EntryIx| to.get(&i).copied().unwrap_or(i);
    let all = if p.listed { Vec::new() } else { lib.items_for(&PaneSource::Favorites) };
    let still: HashSet<EntryIx> = all.iter().copied().collect();
    let stays = |i: EntryIx| if p.listed { lib.is_favorite(i) } else { still.contains(&i) };
    let kept = |of: &[EntryIx]| -> Vec<EntryIx> {
        let mut seen = HashSet::new();
        of.iter().map(|&i| now(i)).filter(|&i| stays(i) && seen.insert(i)).collect()
    };
    let mut items = kept(&p.items);
    if !p.listed {
        let known: HashSet<EntryIx> = items.iter().copied().collect();
        new = all.iter().copied().filter(|i| !known.contains(i)).collect();
    }
    // Read as pages in a random order, it keeps that and the way back.
    let mut order = p.unshuffled.as_deref().map(kept);
    items.extend(&new);
    order.iter_mut().for_each(|order| order.extend(&new));
    let own = order.as_mut().unwrap_or(&mut items);
    if !p.listed {
        *own = all;
    } else if let Some(list) = list
        && list.len() == own.len()
        && list.iter().collect::<HashSet<_>>() == own.iter().collect()
    {
        *own = list.to_vec();
    }
    let place = |i: EntryIx| items.iter().position(|&k| k == i);
    let found = was.and_then(|i| place(now(i)));
    if found.is_none() {
        let there: HashSet<EntryIx> = items.iter().copied().collect();
        let next = p.items.iter().skip(p.pos).map(|&i| now(i)).find(|i| there.contains(i));
        p.list_mut().go_to(next.and_then(place).unwrap_or(items.len().saturating_sub(1)));
    }
    if p.replace_items(items, order, found, was.is_some(), |i| Some(now(i))) {
        Became::Gone
    } else if was.is_some_and(|i| to.contains_key(&i)) {
        Became::Another
    } else {
        Became::Stays
    }
}

/// The same for one set aside. It leaves out what is no favorite only once it is back, as that may
/// be one again by then. So one taken out and added again goes to the end, though it is still here.
fn favorites_aside(p: &mut Pane, list: Option<&[EntryIx]>, changed: &Favorites) {
    let Some(list) = list else { return };
    let joined: HashSet<EntryIx> = changed.joined.iter().copied().collect();
    let others: Vec<EntryIx> = p.items.iter().copied().filter(|i| !joined.contains(i)).collect();
    let (to, new) = changed_for(&others, Some(list), changed);
    let queue = p.list_mut().queue_mut();
    if !to.is_empty() {
        queue.swap(|k| to.get(&k).copied());
    }
    queue.put_last(&new);
    queue.order_as(list);
}

/// Where `dir` is now that the folders `renamed` have other names.
pub(crate) fn folder_now(dir: &Path, renamed: &[(PathBuf, PathBuf)]) -> Option<PathBuf> {
    // The one next to it says most.
    let at = renamed.iter().filter(|(from, _)| dir.starts_with(from)).max_by_key(|(from, _)| from.as_os_str().len());
    let (from, to) = at?;
    let rest = dir.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) })
}

/// Has `scope` be of the same folder as before `renamed`.
pub(crate) fn scope_renamed(scope: &mut Scope, renamed: &[(PathBuf, PathBuf)]) {
    if let Scope::Folder(dir) = scope
        && let Some(now) = folder_now(dir, renamed)
    {
        *dir = now;
    }
}

/// Where file `i`, in the list of `p`, is now. With `raw_with_jpeg` a RAW file takes over from its
/// JPEG that went.
pub(super) fn went_to(p: &Pane, to: &Replaced, i: EntryIx, raw_with_jpeg: bool) -> Option<EntryIx> {
    let lib = to.lib;
    // Not among files given together, nor where it is no favorite itself or was searched away.
    let fits = |k: EntryIx| p.list().is_none_or(|list| lib.fits(k, list));
    let of_it = |k: &EntryIx| fits(*k) && (p.source != Some(PaneSource::Favorites) || lib.is_favorite(*k));
    to.now(i).or_else(|| lib.moved_or_raw(to.old, i).filter(|_| raw_with_jpeg && !p.given).filter(of_it))
}

/// The list of a pane on screen from before the library changed, with its files by their places now.
pub(super) struct Went {
    /// The name now of the file it was on (it may have been renamed).
    pub(super) current: Option<PathBuf>,
    /// Where it goes on when its file went, at the next one still there.
    next: Option<EntryIx>,
    /// The library's list it goes through.
    kept: Option<Vec<EntryIx>>,
    /// The random order of a pane going through its folder, which is made again
    /// from the folder.
    random: Option<Vec<EntryIx>>,
    /// A shuffled list's own order, to go back to with shuffle off.
    unshuffled: Option<Vec<EntryIx>>,
    /// Where the files are that shuffle went through.
    way: HashMap<EntryIx, EntryIx>,
}

impl Went {
    /// Of pane `p`, which was on the file at `wanted`.
    pub(super) fn of(p: &Pane, wanted: Option<&Path>, to: &Replaced, raw_with_jpeg: bool) -> Self {
        let went = |i: EntryIx| went_to(p, to, i, raw_with_jpeg);
        let once = |of: &[EntryIx]| -> Vec<EntryIx> {
            let mut seen = HashSet::new();
            of.iter().filter_map(|&i| went(i)).filter(|&k| seen.insert(k)).collect()
        };
        let now = p.current().and_then(|i| to.now(i)).and_then(|k| to.lib.path(k));
        let way = p.shuffle_back.iter().chain(&p.shuffle_ahead).filter_map(|&at| p.items.get(at).copied());
        Self {
            current: now.or(wanted).map(PathBuf::from),
            next: p.items.get(p.pos..).and_then(|rest| rest.iter().find_map(|&i| went(i))),
            way: way.filter_map(|i| Some((i, went(i)?))).collect(),
            kept: p.listed.then(|| once(&p.items)),
            random: (!p.listed && p.unshuffled.is_some()).then(|| once(&p.items)),
            unshuffled: p.unshuffled.as_deref().filter(|_| p.listed).map(once),
        }
    }
}

impl Panes {
    /// Lists the files of pane `ix` again after the library changed. Returns whether the pane now
    /// shows another file.
    ///
    /// The list comes from its source, or for a list opened from the library from the files still
    /// there. The pane stays on its file. When that is gone it goes to the first file after it that
    /// is still there, or to what took its place.
    pub(super) fn list_again(&mut self, lib: &Library, ix: usize, went: Went) -> bool {
        let Went { current, next, kept, random, unshuffled, way } = went;
        let p = &mut self.list[ix];
        let Some(source) = p.source.clone() else { return false };
        let items = kept.unwrap_or_else(|| {
            let mut items = lib.items_for(&source);
            // A hidden file opened from outside, which the folder leaves out.
            if let Some(i) = p.asked.as_ref().and_then(|f| lib.find(f))
                && let Err(at) = items.binary_search(&i)
            {
                items.insert(at, i);
            }
            items
        });
        let found = current.as_ref().and_then(|p| items.iter().position(|&k| lib.entries()[k].path == *p));
        if let Some(at) = next.filter(|_| found.is_none()).and_then(|n| items.iter().position(|&k| k == n)) {
            p.list_mut().go_to(at);
        }
        let moved = p.replace_items(items, None, found, current.is_some(), |i| way.get(&i).copied());
        if let Some(order) = &random {
            // The order made stays, the files new to the folder at its
            // end; shuffle off goes back to the folder's order now.
            p.list_mut().queue_mut().keep_order(order);
        }
        if let Some(order) = unshuffled {
            p.list_mut().queue_mut().set_unshuffled(order);
        }
        moved
    }
}
