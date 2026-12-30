//! The panes, the tiles and the selection follow their files when the library
//! changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::Context;

use super::hide::JustHidden;
use super::order_of;
use crate::app::{Base, Rosier, Screen};
use crate::browser::Browser;
use crate::entries::{Entries, EntryIx};
use crate::library::{Before, Fresh, Library, ListOf, Scope};
use crate::pane::{Pane, PaneSource};
use crate::render_images::drop_images;
use rosier_media::media::{Entry, Kind};

/// Which panes go through the library's lists they were opened from (see `Rosier::following`).
#[derive(Default)]
pub(crate) struct Following {
    panes: Vec<usize>,
    /// The keys of those set aside.
    aside: Vec<usize>,
    /// Those of them, by `Pane::place`, that had the order of their list. They keep to it.
    in_order: Vec<usize>,
}

/// The files of the lists that panes were opened from. Two panes often have the same one.
#[derive(Default)]
struct Lists(Vec<(ListOf, Rc<[EntryIx]>)>);

impl Lists {
    fn of(&mut self, base: &Base, browser: &Browser, list: &ListOf) -> Rc<[EntryIx]> {
        if let Some((_, files)) = self.0.iter().find(|(known, _)| known == list) {
            return files.clone();
        }
        let files: Rc<[EntryIx]> = browser.files_of_list(&base.lib, &base.settings, list).into();
        self.0.push((list.clone(), files.clone()));
        files
    }
}

/// What a pane had before the library changed, with its files by their places
/// now.
struct PaneBefore {
    /// The file it was on, to tell one written over.
    wanted: Option<Entry>,
    /// Its name now (it may have been renamed).
    current: Option<PathBuf>,
    /// The library's list it goes through.
    kept: Option<Vec<EntryIx>>,
    /// Where it goes on when its file went, at the next one still there.
    next: Option<EntryIx>,
    /// The random order of a pane going through its folder, which is made again
    /// from the folder.
    random: Option<Vec<EntryIx>>,
    /// A shuffled list's own order, to go back to with shuffle off.
    unshuffled: Option<Vec<EntryIx>>,
    /// The pictures of a folder it shows side by side.
    pair: Option<Vec<Entry>>,
}

/// Where file `i` of `old`, in the list of `p`, is in `lib` now. With
/// `raw_with_jpeg` a RAW file takes over from its JPEG that went.
pub(crate) fn went_to(p: &Pane, lib: &Library, old: &Entries, i: EntryIx, raw_with_jpeg: bool) -> Option<EntryIx> {
    // Not among files given together, nor where it is no favorite itself or was searched away.
    let fits = |k: EntryIx| p.list().is_none_or(|list| lib.fits(k, list));
    let of_it = |k: &EntryIx| fits(*k) && (p.source != Some(PaneSource::Favorites) || lib.is_favorite(*k));
    lib.moved(old, i).or_else(|| lib.moved_or_raw(old, i).filter(|_| raw_with_jpeg && !p.given).filter(of_it))
}

impl PaneBefore {
    /// Of pane `p`, which was on `wanted`, now that the library changed from
    /// `old`. With `raw_with_jpeg`, a RAW file takes over from its JPEG that went.
    fn of(p: &Pane, wanted: Option<Entry>, lib: &Library, old: &Entries, raw_with_jpeg: bool) -> Self {
        let went = |i: EntryIx| went_to(p, lib, old, i, raw_with_jpeg);
        let moved = |v: &[EntryIx]| -> Vec<EntryIx> {
            let mut seen = HashSet::new();
            v.iter().filter_map(|&i| went(i)).filter(|&k| seen.insert(k)).collect()
        };
        let now = p.current().and_then(|i| lib.moved(old, i)).and_then(|k| lib.path(k));
        PaneBefore {
            current: now.map(PathBuf::from).or_else(|| wanted.as_ref().map(|e| e.path.clone())),
            wanted,
            kept: p.listed.then(|| moved(&p.items)),
            next: p.items.get(p.pos..).and_then(|rest| rest.iter().find_map(|&i| went(i))),
            random: (!p.listed && p.unshuffled.is_some()).then(|| moved(&p.items)),
            unshuffled: p.unshuffled.as_ref().filter(|_| p.listed).map(|order| moved(order)),
            pair: None,
        }
    }
}

/// Puts pane `p`, number `key`, in the order of `list`. What was `hidden` last goes back behind
/// the same file there. Returns whether the order changed.
fn order_as(p: &mut Pane, key: usize, list: &[EntryIx], hidden: &mut Option<JustHidden>) -> bool {
    let was = order_of(p);
    let changed = p.queue_mut().order_as(list);
    if let Some(hidden) = hidden {
        hidden.took_in(key, &was, &order_of(p));
    }
    changed
}

/// Where `dir` is now that the folders `renamed` have other names.
fn folder_now(dir: &Path, renamed: &[(PathBuf, PathBuf)]) -> Option<PathBuf> {
    // The one next to it says most.
    let at = renamed.iter().filter(|(from, _)| dir.starts_with(from)).max_by_key(|(from, _)| from.as_os_str().len());
    let (from, to) = at?;
    let rest = dir.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) })
}

/// The files of `list` and of `queue` without those that only one of them has as more was learned
/// of them since.
fn as_before(lib: &Library, list: &[EntryIx], queue: &[EntryIx]) -> (Vec<EntryIx>, Vec<EntryIx>) {
    if list == queue {
        return (list.to_vec(), queue.to_vec());
    }
    let without = |of: &[EntryIx], other: &[EntryIx]| -> Vec<EntryIx> {
        let other: HashSet<EntryIx> = other.iter().copied().collect();
        of.iter().copied().filter(|&i| other.contains(&i) || !lib.learned_of(i)).collect()
    };
    (without(list, queue), without(queue, list))
}

impl crate::viewer::Viewer {
    /// Whether pane `ix` is on the first picture of those it shows side by side. A
    /// file new before it moves the pairs along.
    fn starts_a_view(&self, lib: &Library, ix: usize) -> bool {
        let p = &self.panes[ix];
        let pairs = p.layout.filter(|l| l.spread && !l.vertical && p.book.is_none() && !p.steps_at_random());
        pairs.is_none_or(|l| l.view_start_in(p.pos, &self.alone(lib, ix)) == p.pos)
    }

    /// Whether the picture pane `ix` shows by itself is in a folder that was set to be read as
    /// pages.
    fn reads_as_pages_after_all(&self, lib: &Library, ix: usize) -> bool {
        let p = &self.panes[ix];
        let now = p.current().and_then(|i| lib.entries().get(i));
        now.filter(|e| e.kind == Kind::Image && crate::library::kept(e.id))
            .and_then(|e| lib.layout_of(e.path.parent()?))
            .is_some()
            && p.layout.is_none()
            && p.folder_layout.is_none()
            && !self.compared(lib, ix).is_some_and(|c| c.alone)
    }
}

impl crate::viewer::Viewer {
    /// Lets go of the pages of pane `ix`'s column that were written over since `old`, so that
    /// they are read again.
    fn drop_rewritten_pages(&mut self, lib: &Library, ix: usize, old: &Entries, cx: &mut Context<Rosier>) {
        let p = &mut self.panes[ix];
        let rewritten = |path: &Path| {
            let was = old.find(path);
            was.is_some_and(|i| lib.rewritten(&old[i]))
        };
        let pages: Vec<_> = p.column_mut().pages.extract_if(.., |s| rewritten(&s.path)).collect();
        p.column_mut().failed.retain(|path| !rewritten(path));
        for page in pages {
            // Of another shape now, its row is seen from the top.
            let beside = usize::from(p.layout.is_some_and(|l| l.spread));
            let mut row = p.items.iter().skip(p.pos).take(1 + beside);
            if row.any(|&i| lib.entries()[i].path == page.path) {
                p.column_mut().scroll_to(0.0);
            }
            p.column_mut().aspects.remove(&page.path);
            drop_images(vec![page.image], cx);
        }
    }

    /// Closes the book in pane `ix`, which was written over, to open it again at the same page.
    fn open_book_again(&mut self, lib: &Library, ix: usize, cx: &mut Context<Rosier>) {
        let place = self.panes[ix].resumed.then(|| self.place_shown(lib, ix)).flatten();
        let p = &mut self.panes[ix];
        p.open_book_again(place);
        // What a column had of its pages. Their shapes stay until the
        // new ones are read, for the place to be found again.
        let was = p.current().and_then(|i| lib.path(i)).map_or_default(PathBuf::from);
        let pages = p.column_mut().pages.extract_if(.., |s| s.path.starts_with(&was)).map(|s| s.image).collect();
        drop_images(pages, cx);
    }
}

impl crate::viewer::Viewer {
    /// Takes note of what there is of `file`, the video pane `ix` now plays, when it
    /// was written to in the last minutes and may still be growing.
    pub(crate) fn know_a_growing_file(&mut self, ix: usize, file: Entry, cx: &mut Context<Rosier>) {
        if crate::app::now_secs() - file.mtime as i64 > 600 {
            return;
        }
        let read = async move { rosier_media::media::tail(&file.path, file.size) };
        self.run_for_pane(ix, cx, read, |this, ix, tail, cx| {
            this.viewer.panes[ix].keep_tail(tail);
            // It may have grown by now, and a rescan found it.
            this.viewer.follow_a_growing_file(&this.base.lib, ix, cx);
        });
    }

    /// Has the video pane `ix` plays count as the file listed now, if that is the
    /// same one with more written to it (copied or recorded while it plays).
    fn follow_a_growing_file(&mut self, lib: &Library, ix: usize, cx: &mut Context<Rosier>) {
        let p = &mut self.panes[ix];
        let now = p.current().and_then(|i| lib.entries().get(i));
        let (Some(was), Some(now), Some(tail)) = (&p.video_of, now, p.video_tail) else { return };
        if was.same_version(now) {
            return;
        }
        // Renamed in case only and written over at once, it counts as another.
        if was.path != now.path || now.size < tail.size {
            p.forget_ab_marks();
            return;
        }
        let now = now.clone();
        let path = now.path.clone();
        self.run_for_pane(
            ix,
            cx,
            async move { rosier_media::media::tail(&path, tail.size) },
            move |this, ix, same, _| {
                let p = &mut this.viewer.panes[ix];
                if same != Some(tail) {
                    p.forget_ab_marks();
                    return;
                }
                p.video_grew(now);
                // The scan let go of the loop and the place noted before. In the
                // library nothing notes them again.
                this.keep_loop(ix);
                this.viewer.note_video_place(&mut this.base, ix, crate::app::now_secs());
            },
        );
    }
}

impl Rosier {
    /// Has the library and the panes stay in the folders `renamed` under their new names.
    pub(crate) fn follow_folders(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        if renamed.is_empty() {
            return;
        }
        let rename = |scope: &mut Scope| {
            if let Scope::Folder(dir) = scope
                && let Some(now) = folder_now(dir, renamed)
            {
                *dir = now;
            }
        };
        self.browser.rename_scope(rename);
        self.base.saver.public_scope_mut().into_iter().for_each(rename);
        for p in self.viewer.all_panes_mut() {
            p.folder_renamed(|dir| folder_now(dir, renamed));
            p.list_mut().map(|list| &mut list.scope).into_iter().for_each(rename);
        }
        if let Some(hidden) = &mut self.viewer.just_hidden {
            hidden.folders_renamed(|dir| folder_now(dir, renamed));
        }
    }

    /// The panes that go through the library's lists they were opened from. The library may
    /// show another by now.
    pub(crate) fn following(&self) -> Following {
        let mut lists = Lists::default();
        let mut in_order = Vec::new();
        let mut follows = |p: &Pane| {
            let Some(list) = p.list() else { return false };
            let files = lists.of(&self.base, &self.browser, list);
            // A file may be in the list only since its prompt or shape is known, or be out of it.
            let (files, order) = as_before(&self.base.lib, &files, p.queue.own_order());
            if files == order {
                in_order.push(p.place);
            }
            files.len() == order.len() && files.iter().collect::<HashSet<_>>() == order.iter().collect()
        };
        let panes = (0..self.viewer.panes.len()).filter(|&ix| follows(&self.viewer.panes[ix])).collect();
        let aside = self.viewer.set_aside.iter().filter(|(_, a)| follows(&a.pane)).map(|(key, _)| *key).collect();
        Following { panes, aside, in_order }
    }

    /// Has the panes `following` leave out the files that the search and the filters of their
    /// lists let through only until more was known of them. The one on screen stays.
    pub(crate) fn leave_out_unfit(&mut self, following: &Following, cx: &mut Context<Self>) {
        let lib = &self.base.lib;
        let unfit = |p: &Pane| -> HashSet<EntryIx> {
            let Some(list) = p.list() else { return HashSet::new() };
            p.items.iter().copied().filter(|&k| p.current() != Some(k) && !lib.fits(k, list)).collect()
        };
        let aside: Vec<_> = following
            .aside
            .iter()
            .filter_map(|key| Some((*key, unfit(&self.viewer.set_aside.get(key)?.pane))))
            .collect();
        let panes: Vec<_> =
            following.panes.iter().filter_map(|&ix| Some((ix, unfit(self.viewer.panes.get(ix)?)))).collect();
        self.panes_let_go(aside, panes, cx);
    }

    /// Takes files out of the panes set aside with these keys and out of `panes`. None of them
    /// is the file its pane is on.
    pub(crate) fn panes_let_go(
        &mut self,
        aside: Vec<(usize, HashSet<EntryIx>)>,
        panes: Vec<(usize, HashSet<EntryIx>)>,
        cx: &mut Context<Self>,
    ) {
        fn let_go(p: &mut Pane, key: usize, files: &HashSet<EntryIx>, hidden: &mut Option<JustHidden>) {
            let was = order_of(p);
            let before = p.queue_mut().retain(|i| !files.contains(&i));
            p.go_to(before);
            if let Some(hidden) = hidden {
                hidden.took_in(key, &was, &order_of(p));
            }
        }
        for (key, files) in aside.into_iter().filter(|(_, files)| !files.is_empty()) {
            if let Some(aside) = self.viewer.set_aside.get_mut(&key) {
                let_go(&mut aside.pane, key, &files, &mut self.viewer.just_hidden);
            }
        }
        for (ix, files) in panes.into_iter().filter(|(_, files)| !files.is_empty()) {
            let pair = self.viewer.pair_shown(&self.base.lib, ix);
            let p = &mut self.viewer.panes[ix];
            let place = p.place;
            let_go(p, place, &files, &mut self.viewer.just_hidden);
            self.pair_again(ix, pair, cx);
        }
    }

    /// Has the panes that went through their lists take in the files new to them. What each
    /// shows stays.
    pub(crate) fn take_in_new(&mut self, following: Following, cx: &mut Context<Self>) {
        let mut lists = Lists::default();
        let mut list_of = |p: &Pane| p.list().map(|list| lists.of(&self.base, &self.browser, list));
        let aside: Vec<_> =
            following.aside.iter().filter_map(|k| Some((*k, list_of(&self.viewer.set_aside.get(k)?.pane)?))).collect();
        let panes: Vec<_> =
            following.panes.iter().filter_map(|&ix| Some((ix, list_of(self.viewer.panes.get(ix)?)?))).collect();
        // A camera's JPEG that came after its RAW file stands for it now.
        let swaps = |lib: &Library, p: &Pane, list: &[EntryIx]| -> HashMap<EntryIx, EntryIx> {
            let jpegs: Vec<_> = p.items.iter().filter_map(|&k| Some((k, lib.jpeg_beside(k)?))).collect();
            if jpegs.is_empty() {
                return HashMap::new();
            }
            let listed: HashSet<EntryIx> = list.iter().copied().collect();
            jpegs.into_iter().filter(|(k, jpeg)| !listed.contains(k) && listed.contains(jpeg)).collect()
        };
        for (key, list) in aside {
            if let Some(aside) = self.viewer.set_aside.get_mut(&key) {
                let to = swaps(&self.base.lib, &aside.pane, &list);
                aside.pane.queue_mut().swap(|k| to.get(&k).copied());
                let before = order_of(&aside.pane);
                aside.pane.queue_mut().take_in(&list);
                if following.in_order.contains(&aside.pane.place) {
                    aside.pane.queue_mut().order_as(&list);
                }
                if let Some(hidden) = &mut self.viewer.just_hidden {
                    hidden.took_in(key, &before, &order_of(&aside.pane));
                }
            }
        }
        for (ix, list) in panes {
            let p = &self.viewer.panes[ix];
            if p.list().is_none() {
                continue;
            }
            let swaps = swaps(&self.base.lib, p, &list);
            let swapped = p.current().is_some_and(|i| swaps.contains_key(&i));
            let pair = self.viewer.pair_shown(&self.base.lib, ix);
            self.viewer.panes[ix].queue_mut().swap(|k| swaps.get(&k).copied());
            if swapped {
                self.reload_current(ix, cx);
            } else {
                self.pair_again(ix, pair, cx);
            }
            let p = &self.viewer.panes[ix];
            let (pair, files) = (self.viewer.pair_shown(&self.base.lib, ix), p.items.len());
            let before = self.viewer.just_hidden.is_some().then(|| order_of(p));
            let p = &mut self.viewer.panes[ix];
            p.queue_mut().take_in(&list);
            let moved = following.in_order.contains(&p.place) && p.queue_mut().order_as(&list);
            if let (Some(hidden), Some(before)) = (&mut self.viewer.just_hidden, before) {
                hidden.took_in(p.place, &before, &order_of(p));
            }
            if self.viewer.panes[ix].items.len() == files && !moved || self.pair_again(ix, pair, cx) {
                continue;
            }
            if !self.viewer.starts_a_view(&self.base.lib, ix) {
                self.reload_current(ix, cx);
                continue;
            }
            if self.viewer.strip_at(&self.base.lib, ix).is_some() {
                self.viewer.fill_strip(&mut self.base, ix, cx);
            } else if self.viewer.panes[ix].shown.is_some() {
                self.viewer.prefetch(&mut self.base, ix, cx);
            }
        }
    }

    /// Has the panes that go through what the library lists now do so in the order it has, as
    /// stars or favorites given meanwhile changed that.
    pub(crate) fn go_on_as_listed(&mut self, cx: &mut Context<Self>) {
        let shown = self.browser.list_shown().clone();
        self.order_panes(|list| *list == shown, cx);
    }

    /// Has the panes that go through the lists `of` picks take the order these have now.
    pub(crate) fn order_panes(&mut self, of: impl Fn(&ListOf) -> bool, cx: &mut Context<Self>) {
        let mut lists = Lists::default();
        let mut list_of =
            |p: &Pane| p.list().filter(|list| of(list)).map(|list| lists.of(&self.base, &self.browser, list));
        let aside: Vec<_> =
            self.viewer.set_aside.iter().filter_map(|(key, a)| Some((*key, list_of(&a.pane)?))).collect();
        let panes: Vec<_> =
            self.viewer.panes.iter().enumerate().filter_map(|(ix, p)| Some((ix, list_of(p)?))).collect();
        for (key, list) in aside {
            if let Some(aside) = self.viewer.set_aside.get_mut(&key) {
                order_as(&mut aside.pane, key, &list, &mut self.viewer.just_hidden);
            }
        }
        for (ix, list) in panes {
            let pair = self.viewer.pair_shown(&self.base.lib, ix);
            let p = &mut self.viewer.panes[ix];
            let place = p.place;
            if order_as(p, place, &list, &mut self.viewer.just_hidden) && !self.pair_again(ix, pair, cx) {
                self.viewer.prefetch(&mut self.base, ix, cx);
            }
        }
    }

    /// Gives the library a new list. The selection and the panes keep
    /// pointing at the same files.
    pub(crate) fn replace_library(&mut self, fresh: Fresh, cx: &mut Context<Self>) {
        self.hover_tile(None, (0, 0), cx);
        self.viewer.recent.iter_mut().for_each(super::recent::RecentRow::flips_stopped);
        // The file each pane is on, as it was, to tell one written over.
        let old_wanted: Vec<Option<Entry>> = self
            .viewer
            .panes
            .iter()
            .map(|p| p.current().and_then(|i| self.base.lib.entries().get(i)).cloned())
            .collect();
        // The tile at the top of the grid, so a rescan landing mid-scroll
        // (Page Down through a folder still being read) leaves the view
        // where it was instead of back at the top.
        let old_top = self.browser.anchor_at(1.0, 0.0).map(|(i, frac, _)| (i, frac));
        let old_scroll = self.browser.scroll_top();
        let following = self.following();
        let pairs: Vec<_> =
            (0..self.viewer.panes.len()).map(|ix| self.viewer.pair_versions(&self.base.lib, ix)).collect();
        let old = self.base.lib.install(fresh);
        let pairs_raw = self.base.settings.raw_with_jpeg;
        let before: Vec<PaneBefore> = self
            .viewer
            .panes
            .iter()
            .zip(old_wanted)
            .map(|(p, was)| PaneBefore::of(p, was, &self.base.lib, &old, pairs_raw))
            .collect();
        let before = before.into_iter().zip(pairs).map(|(was, pair)| PaneBefore { pair, ..was }).collect::<Vec<_>>();
        let to = old.replaced(&self.base.lib);
        let mut gone = self.viewer.follow(&to, pairs_raw);
        gone.extend(self.base.pictures.follow(&to));
        gone.extend(self.browser.follow(&to, old_top, old_scroll));
        drop_images(gone, cx);
        let found = self.base.ingest.some_ready(&self.base.lib);
        let showed_something = before.iter().any(|was| was.current.is_some());
        for (ix, was) in before.into_iter().enumerate() {
            self.follow_in_pane(ix, &old, was, cx);
        }
        self.browser.leave_gone_folder(&mut self.base);
        self.leave_gone_tag(cx);
        // The folder the keys are on may have gone, or been hidden.
        self.settle_side_cursor();
        self.recompute_shown();
        self.take_in_new(following, cx);
        self.base.lib.listed_learned();
        // Every file the viewer showed went and nothing took its place (its
        // folder is empty now): the library, not a pane loading forever.
        if self.base.screen == Screen::Split
            && showed_something
            && !found
            && self.viewer.panes.iter().all(|p| p.current().is_none())
        {
            self.go_browse(None, cx);
        }
        // Once the library is read: before it, the list is the one picture
        // rosier was started on.
        if self.base.ingest.is_loaded() {
            self.base.ingest.try_away_again();
            self.base.probe_durations(cx);
            self.base.read_taken(cx);
            self.browser.read_prompts(&mut self.base, cx);
            self.browser.read_shapes(&mut self.base, cx);
            self.browser.read_new_folder_colors(&mut self.base, cx);
        }
        self.open_ready(cx);
        cx.notify();
    }

    /// Has pane `ix` follow its files after the library changed from `old`. A file
    /// that went gives way to the next, and one written over is read again.
    fn follow_in_pane(&mut self, ix: usize, old: &Before, was: PaneBefore, cx: &mut Context<Self>) {
        let PaneBefore { wanted, current, kept, next, random, unshuffled, pair } = was;
        let shown = self.viewer.panes[ix].shown.and_then(|i| old.get(i)).cloned();
        // Given at the start, it was shown before anything was known of its folder.
        let given = wanted.as_ref().is_some_and(|e| !crate::library::kept(e.id));
        drop_images(self.viewer.panes[ix].clear_ready(), cx);
        // The files shuffle went through, by their new places.
        let p = &self.viewer.panes[ix];
        let ways = p.shuffle_back.iter().chain(&p.shuffle_ahead).filter_map(|&at| p.items.get(at).copied());
        let ways = ways.filter_map(|i| Some((i, self.base.lib.moved(old, i)?))).collect();
        let book_was = p.book.as_ref().and_then(|b| old.get(b.entry)).cloned();
        self.viewer.panes[ix].follow(&old.replaced(&self.base.lib));
        let moved = self.viewer.refresh_pane_items(&self.base.lib, ix, current, next, kept, &ways);
        if let Some(order) = &random {
            // The order made stays, the files new to the folder at its
            // end; shuffle off goes back to the folder's order now.
            self.viewer.panes[ix].queue_mut().keep_order(order);
        }
        if let Some(order) = unshuffled {
            self.viewer.panes[ix].queue_mut().set_unshuffled(order);
        }
        let p = &mut self.viewer.panes[ix];
        // Its last file went (the other panes may still show theirs):
        // the pane is empty, not left on that file's picture.
        if p.source.is_some() && p.items.is_empty() {
            drop_images(p.clear(), cx);
            return;
        }
        // Replaced since the last session, the video plays from where the old one was left.
        let of = |e: &Entry, path: &Path| e.path == path && p.video_of.as_ref().is_some_and(|was| !was.same_version(e));
        let now = p.current().and_then(|i| self.base.lib.entries().get(i));
        if let Some(file) = self.viewer.came_back_on.get(&p.place)
            && now.is_some_and(|e| of(e, file))
        {
            let p = &mut self.viewer.panes[ix];
            p.forget_place();
            p.forget_shown();
            self.load_current(ix, cx);
            return;
        }
        let p = &mut self.viewer.panes[ix];
        // Renamed, the file that plays has its place kept under its
        // new name.
        if let Some(now) = p.current().and_then(|i| self.base.lib.entries().get(i)) {
            p.video_is_of(now);
        }
        self.viewer.follow_a_growing_file(&self.base.lib, ix, cx);
        self.viewer.drop_rewritten_pages(&self.base.lib, ix, old, cx);
        let p = &mut self.viewer.panes[ix];
        // The picture shown was written over (another size or time): the
        // new one shows. Not a video, which a recorder may still be
        // writing to: it would start over at every rescan.
        let rewritten = shown.zip(p.shown).is_some_and(|(was, i)| {
            let now = &self.base.lib.entries()[i];
            now.kind != Kind::Video && !now.same_version(&was)
        });
        // The file shown went: show what took its place. Otherwise the
        // pictures decoded ahead were dropped with the old list; the
        // next one is decoded again.
        // A file that could not be opened (still being copied in, say)
        // and is complete now: opened again.
        // One renamed as it was opened, too.
        let repaired = p.error.is_some()
            && wanted.zip(p.current()).is_some_and(|(was, i)| {
                let now = &self.base.lib.entries()[i];
                if now.path == was.path { !now.same_version(&was) } else { now.id == was.id }
            });
        // The open book was written over: its pages are listed anew, and it
        // stays at the page it was on if there still is one.
        let book_again = p.book.as_ref().zip(book_was).is_some_and(|(b, was)| {
            let now = &self.base.lib.entries()[b.entry];
            now.path == was.path && !now.same_version(&was)
        });
        if book_again {
            self.viewer.open_book_again(&self.base.lib, ix, cx);
        }
        // The second of two side by side went, moved or was written over.
        let pair_changed = pair.is_some() && self.viewer.pair_versions(&self.base.lib, ix) != pair;
        let as_pages = given && self.viewer.reads_as_pages_after_all(&self.base.lib, ix);
        let p = &mut self.viewer.panes[ix];
        if moved {
            // One the user is shown now, in the mode it is now.
            p.forget_shown();
            self.load_current(ix, cx);
        } else if book_again || repaired || pair_changed || as_pages || (rewritten && p.shown == p.current()) {
            self.reload_current(ix, cx);
        } else if self.viewer.panes[ix].shown.is_some() {
            self.viewer.prefetch(&mut self.base, ix, cx);
        }
        // Pages skipped, or shown again, in another rosier.
        if self.viewer.panes[ix].book.is_some() && !self.viewer.is_cut_as_set(&self.base.lib, ix) {
            self.cut_again_in_place(ix, cx);
        }
        // Those that could not be read are tried again too.
        if self.viewer.strip_at(&self.base.lib, ix).is_some() {
            self.viewer.fill_strip(&mut self.base, ix, cx);
        }
    }
}
