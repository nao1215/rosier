//! The panes, the tiles and the selection follow their files when the library
//! changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui::Context;

use super::hide::order_of;
use super::{Rosier, Screen};
use crate::entries::{Entries, EntryIx};
use crate::library::{Library, Scope};
use crate::media::{Entry, Kind};
use crate::pane::{Pane, PaneSource};
use crate::render_images::drop_images;

/// Which panes go through what the library lists (see `Rosier::following`).
#[derive(Default)]
pub(super) struct Following {
    /// What it listed then.
    scope: Option<Scope>,
    panes: Vec<usize>,
    aside: Vec<usize>,
    /// Those of them, by `Pane::place`, that had the order of that list. They keep to it.
    in_order: Vec<usize>,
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
pub(super) fn went_to(p: &Pane, lib: &Library, old: &Entries, i: EntryIx, raw_with_jpeg: bool) -> Option<EntryIx> {
    // Not among files given together, nor where it is no favorite itself.
    let of_it = |k: &EntryIx| p.source != Some(PaneSource::Favorites) || lib.is_favorite(*k);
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

/// Where `dir` is now that the folders `renamed` have other names.
fn folder_now(dir: &Path, renamed: &[(PathBuf, PathBuf)]) -> Option<PathBuf> {
    // The one next to it says most.
    let at = renamed.iter().filter(|(from, _)| dir.starts_with(from)).max_by_key(|(from, _)| from.as_os_str().len());
    let (from, to) = at?;
    let rest = dir.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) })
}

impl Rosier {
    /// Has the library and the panes stay in the folders `renamed` under their new names.
    pub(super) fn follow_folders(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        if renamed.is_empty() {
            return;
        }
        for scope in std::iter::once(&mut self.browser.scope).chain(&mut self.saver.public_scope) {
            if let Scope::Folder(dir) = scope
                && let Some(now) = folder_now(dir, renamed)
            {
                *dir = now;
            }
        }
        for source in self.viewer.panes.iter_mut().chain(self.viewer.set_aside.values_mut().map(|a| &mut a.pane)) {
            if let Some(PaneSource::Folder(dir)) = &mut source.source
                && let Some(now) = folder_now(dir, renamed)
            {
                *dir = now;
            }
        }
        if let Some(hidden) = &mut self.browser.just_hidden {
            hidden.folders_renamed(|dir| folder_now(dir, renamed));
        }
    }

    /// The panes that go through what the library lists now, and the places of
    /// those set aside that do.
    pub(super) fn following(&self) -> Following {
        if !self.viewer.panes.iter().any(|p| p.listed) && self.viewer.set_aside.is_empty() {
            return Following::default();
        }
        let list = self.browser.stacks.opened(&self.browser.shown);
        // The favorites stay that, whatever lists the same files.
        let favorites = self.browser.scope == Scope::Favorites;
        let of_it = |p: &Pane| (p.source == Some(PaneSource::Favorites)) == favorites && p.goes_through(&list);
        let panes = (0..self.viewer.panes.len()).filter(|&ix| of_it(&self.viewer.panes[ix])).collect();
        let aside = self.viewer.set_aside.iter().filter(|(_, a)| of_it(&a.pane)).map(|(place, _)| *place).collect();
        let all = self.viewer.panes.iter().chain(self.viewer.set_aside.values().map(|a| &a.pane));
        let in_order = all.filter(|p| p.queue.is_in_order_of(&list)).map(|p| p.place).collect();
        Following { scope: Some(self.browser.scope.clone()), panes, aside, in_order }
    }

    /// Whether pane `ix` is on the first picture of those it shows side by side. A
    /// file new before it moves the pairs along.
    fn starts_a_view(&self, ix: usize) -> bool {
        let p = &self.viewer.panes[ix];
        let pairs = p.layout.filter(|l| l.spread && !l.vertical && p.book.is_none() && !p.steps_at_random());
        pairs.is_none_or(|l| l.view_start_in(p.pos, &self.alone(ix)) == p.pos)
    }

    /// Has the panes that went through the library's list take in the files new
    /// to it. What each shows stays.
    pub(super) fn take_in_new(&mut self, following: Following, cx: &mut Context<Self>) {
        // Its folder went, and the library lists another.
        if following.scope.as_ref() != Some(&self.browser.scope) {
            return;
        }
        let list = self.browser.stacks.opened(&self.browser.shown);
        // A camera's JPEG that came after its RAW file stands for it now.
        let listed: HashSet<EntryIx> = list.iter().copied().collect();
        let gives_way =
            |k: EntryIx| self.lib.jpeg_beside(k).filter(|jpeg| !listed.contains(&k) && listed.contains(jpeg));
        let in_panes = following.panes.iter().filter_map(|&ix| self.viewer.panes.get(ix));
        let in_aside = following.aside.iter().filter_map(|place| self.viewer.set_aside.get(place)).map(|a| &a.pane);
        let swaps: HashMap<EntryIx, EntryIx> =
            in_panes.chain(in_aside).flat_map(|p| &p.items).filter_map(|&k| Some((k, gives_way(k)?))).collect();
        for place in following.aside {
            if let Some(aside) = self.viewer.set_aside.get_mut(&place) {
                aside.pane.queue.swap(|k| swaps.get(&k).copied());
                let before = order_of(&aside.pane);
                aside.pane.queue.take_in(&list);
                if following.in_order.contains(&aside.pane.place) {
                    aside.pane.queue.order_as(&list);
                }
                if let Some(hidden) = &mut self.browser.just_hidden {
                    hidden.took_in(place, &before, &order_of(&aside.pane));
                }
            }
        }
        for ix in following.panes {
            let p = &self.viewer.panes[ix];
            if !p.listed || p.source.is_none() {
                continue;
            }
            let swapped = p.current().is_some_and(|i| swaps.contains_key(&i));
            let pair = self.pair_shown(ix);
            self.viewer.panes[ix].queue.swap(|k| swaps.get(&k).copied());
            if swapped {
                self.reload_current(ix, cx);
            } else {
                self.pair_again(ix, pair, cx);
            }
            let p = &self.viewer.panes[ix];
            let (pair, files) = (self.pair_shown(ix), p.items.len());
            let before = self.browser.just_hidden.is_some().then(|| order_of(p));
            let p = &mut self.viewer.panes[ix];
            p.queue.take_in(&list);
            let moved = following.in_order.contains(&p.place) && p.queue.order_as(&list);
            if let (Some(hidden), Some(before)) = (&mut self.browser.just_hidden, before) {
                hidden.took_in(p.place, &before, &order_of(p));
            }
            if self.viewer.panes[ix].items.len() == files && !moved || self.pair_again(ix, pair, cx) {
                continue;
            }
            if !self.starts_a_view(ix) {
                self.reload_current(ix, cx);
                continue;
            }
            if self.strip_at(ix).is_some() {
                self.fill_strip(ix, cx);
            } else if self.viewer.panes[ix].shown.is_some() {
                self.prefetch(ix, cx);
            }
        }
    }

    /// Applies `update` to the library. The selection and the panes keep
    /// pointing at the same files.
    pub(crate) fn replace_library(&mut self, update: impl FnOnce(&mut Library), cx: &mut Context<Self>) {
        self.hover_tile(None, (0, 0), cx);
        // The file each pane is on, as it was, to tell one written over.
        let old_wanted: Vec<Option<Entry>> =
            self.viewer.panes.iter().map(|p| p.current().and_then(|i| self.lib.entries.get(i)).cloned()).collect();
        // The tile at the top of the grid, so a rescan landing mid-scroll
        // (Page Down through a folder still being read) leaves the view
        // where it was instead of back at the top.
        let old_top = self.anchor_at(1.0, 0.0).map(|(i, frac, _)| (i, frac));
        let old_scroll = self.scroll_top();
        let old = self.lib.entries.clone();
        let following = self.following();
        let pairs: Vec<_> = (0..self.viewer.panes.len()).map(|ix| self.pair_versions(ix)).collect();
        update(&mut self.lib);
        self.browser.packing.of_old_list = true;
        let pairs_raw = self.settings.raw_with_jpeg;
        let before: Vec<PaneBefore> = self
            .viewer
            .panes
            .iter()
            .zip(old_wanted)
            .map(|(p, was)| PaneBefore::of(p, was, &self.lib, &old, pairs_raw))
            .collect();
        let before = before.into_iter().zip(pairs).map(|(was, pair)| PaneBefore { pair, ..was }).collect::<Vec<_>>();
        for aside in self.viewer.set_aside.values_mut() {
            aside.follow(&self.lib, &old, pairs_raw);
        }
        // The tile to keep in place: the one tiles were just resized around,
        // if the rows are still to be built for that, or the topmost.
        self.browser.packing.anchor = self.browser.packing.anchor.or(old_top.map(|(i, frac)| (i, frac, 0.0)));
        self.browser.packing.follow(|i| self.lib.moved(&old, i));
        if self.browser.packing.anchor.is_none() {
            self.browser.packing.scroll_keep = Some(old_scroll);
        }
        // Thumbnails follow their files to their new places; a file that
        // changed on disk gets a new one.
        let lib = &self.lib;
        let to = |i: EntryIx| {
            let k = lib.moved(&old, i)?;
            lib.entries[k].same_version(&old[i]).then_some(k)
        };
        drop_images(self.pictures.strip_thumbs.remap(to), cx);
        let gone = self.pictures.thumbs.remap(to);
        log::info!("thumbnails: rescan let {} go", gone.len());
        drop_images(gone, cx);
        // So do the small pictures of a book's pages.
        let written_over = |page: &PathBuf| {
            let was = |book: &Path| old.find(book);
            page.ancestors().skip(1).find_map(was).is_some_and(|i| to(i).is_none())
        };
        let pages = self.viewer.bookmark_thumbs.extract_if(|page, _| written_over(page)).filter_map(|(_, image)| image);
        drop_images(pages.collect(), cx);
        let gone = self.browser.moving_tiles.remap(to);
        drop_images(gone, cx);
        self.browser.selected = self.browser.selected.and_then(|i| self.lib.moved(&old, i));
        // The tiles picked are known by their paths.
        let now = |p: &Path| {
            let i = old.find(p)?;
            self.lib.path(self.lib.moved(&old, i)?).map(Path::to_path_buf)
        };
        let picked = self.browser.picks.files.iter().filter_map(|p| now(p)).collect();
        let from = self.browser.picks.from.as_deref().and_then(now);
        (self.browser.picks.files, self.browser.picks.from) = (picked, from);
        let found = self.ingest.opening.iter().any(|o| o.found(&self.lib).is_some());
        let showed_something = before.iter().any(|was| was.current.is_some());
        for (ix, was) in before.into_iter().enumerate() {
            self.follow_in_pane(ix, &old, was, cx);
        }
        self.leave_gone_folder();
        self.leave_gone_tag();
        // The folder the keys are on may have gone, or been hidden.
        self.settle_side_cursor();
        self.recompute_shown();
        self.take_in_new(following, cx);
        // Every file the viewer showed went and nothing took its place (its
        // folder is empty now): the library, not a pane loading forever.
        if self.screen == Screen::Split
            && showed_something
            && !found
            && self.viewer.panes.iter().all(|p| p.current().is_none())
        {
            self.go_browse(None, cx);
        }
        // Once the library is read: before it, the list is the one picture
        // rosier was started on.
        if self.ingest.loaded {
            self.ingest.reading.failed.try_away_again();
            self.probe_durations(cx);
            self.read_taken(cx);
            self.read_prompts(cx);
            self.read_shapes(cx);
            self.read_new_folder_colors(cx);
        }
        // Each in its own pane, and the one given last has the keys.
        let (ready, waiting) =
            std::mem::take(&mut self.ingest.opening).into_iter().partition(|o| o.found(&self.lib).is_some());
        self.ingest.opening = waiting;
        for o in ready {
            if let Some(files) = o.found(&self.lib) {
                self.viewer.comparing = o.compared;
                self.play_files(o.pane.min(self.viewer.panes.len() - 1), files, o.several, cx);
            }
        }
        cx.notify();
    }

    /// Takes note of what there is of `file`, the video pane `ix` now plays, when it
    /// was written to in the last minutes and may still be growing.
    pub(crate) fn know_a_growing_file(&mut self, ix: usize, file: Entry, cx: &mut Context<Self>) {
        if super::now_secs() - file.mtime as i64 > 600 {
            return;
        }
        let generation = self.viewer.panes[ix].generation;
        cx.spawn(async move |this, cx| {
            let tail = cx.background_executor().spawn(async move { crate::media::tail(&file.path, file.size) }).await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved meanwhile (one kept from a split).
                if let Some(ix) = this.pane_of(generation) {
                    this.viewer.panes[ix].video_tail = tail;
                    // It may have grown by now, and a rescan found it.
                    this.follow_a_growing_file(ix, cx);
                }
            });
        })
        .detach();
    }

    /// Has the video pane `ix` plays count as the file listed now, if that is the
    /// same one with more written to it (copied or recorded while it plays).
    fn follow_a_growing_file(&mut self, ix: usize, cx: &mut Context<Self>) {
        let p = &mut self.viewer.panes[ix];
        let now = p.current().and_then(|i| self.lib.entries.get(i));
        let (Some(was), Some(now), Some(tail)) = (&p.video_of, now, p.video_tail) else { return };
        if was.same_version(now) {
            return;
        }
        // Renamed in case only and written over at once, it counts as another.
        if was.path != now.path || now.size < tail.size {
            p.ab_off = None;
            return;
        }
        let (now, generation) = (now.clone(), p.generation);
        cx.spawn(async move |this, cx| {
            let path = now.path.clone();
            let same = cx.background_executor().spawn(async move { crate::media::tail(&path, tail.size) }).await;
            let _ = this.update(cx, |this, _| {
                let Some(ix) = this.pane_of(generation) else { return };
                let p = &mut this.viewer.panes[ix];
                if same != Some(tail) {
                    p.ab_off = None;
                    return;
                }
                (p.video_of, p.noted.place) = (Some(now), None);
                // The scan let go of the loop and the place noted before. In the
                // library nothing notes them again.
                this.keep_loop(ix);
                this.note_video_place(ix, super::now_secs());
            });
        })
        .detach();
    }

    /// Whether the picture pane `ix` shows by itself is in a folder that was set to be read as
    /// pages.
    fn reads_as_pages_after_all(&self, ix: usize) -> bool {
        let p = &self.viewer.panes[ix];
        let now = p.current().and_then(|i| self.lib.entries.get(i));
        now.filter(|e| e.kind == Kind::Image && crate::library::kept(e.id))
            .and_then(|e| self.lib.layouts.get(e.path.parent()?))
            .is_some()
            && p.layout.is_none()
            && p.folder_layout.is_none()
            && !self.compared(ix).is_some_and(|c| c.alone)
    }

    /// Lets go of the pages of pane `ix`'s column that were written over since `old`, so that
    /// they are read again.
    fn drop_rewritten_pages(&mut self, ix: usize, old: &Entries, cx: &mut Context<Self>) {
        let p = &mut self.viewer.panes[ix];
        let rewritten = |path: &Path| {
            let was = old.find(path);
            was.is_some_and(|i| self.lib.rewritten(&old[i]))
        };
        let pages: Vec<_> = p.column.pages.extract_if(.., |s| rewritten(&s.path)).collect();
        p.column.failed.retain(|path| !rewritten(path));
        for page in pages {
            // Of another shape now, its row is seen from the top.
            let beside = usize::from(p.layout.is_some_and(|l| l.spread));
            let mut row = p.items.iter().skip(p.pos).take(1 + beside);
            if row.any(|&i| self.lib.entries[i].path == page.path) {
                p.column.scroll = 0.0;
            }
            p.column.aspects.remove(&page.path);
            drop_images(vec![page.image], cx);
        }
    }

    /// Closes the book in pane `ix`, which was written over, to open it again at the same page.
    fn open_book_again(&mut self, ix: usize, cx: &mut Context<Self>) {
        let place = self.viewer.panes[ix].resumed.then(|| self.place_shown(ix)).flatten();
        let p = &mut self.viewer.panes[ix];
        p.close_book();
        if place.is_some() {
            p.back_at = place;
            p.page = 0;
        }
        // What a column had of its pages. Their shapes stay until the
        // new ones are read, for the place to be found again.
        let was = p.current().and_then(|i| self.lib.path(i)).map_or_default(PathBuf::from);
        let pages = p.column.pages.extract_if(.., |s| s.path.starts_with(&was)).map(|s| s.image).collect();
        drop_images(pages, cx);
    }

    /// Has pane `ix` follow its files after the library changed from `old`. A file
    /// that went gives way to the next, and one written over is read again.
    fn follow_in_pane(&mut self, ix: usize, old: &Entries, was: PaneBefore, cx: &mut Context<Self>) {
        let PaneBefore { wanted, current, kept, next, random, unshuffled, pair } = was;
        let shown = self.viewer.panes[ix].shown.and_then(|i| old.get(i)).cloned();
        // Given at the start, it was shown before anything was known of its folder.
        let given = wanted.as_ref().is_some_and(|e| !crate::library::kept(e.id));
        drop_images(self.viewer.panes[ix].clear_ready(), cx);
        // The files shuffle went through, by their new places.
        let p = &self.viewer.panes[ix];
        let ways = p.shuffle_back.iter().chain(&p.shuffle_ahead).filter_map(|&at| p.items.get(at).copied());
        let ways = ways.filter_map(|i| Some((i, self.lib.moved(old, i)?))).collect();
        let book_was = p.book.as_ref().and_then(|b| old.get(b.entry)).cloned();
        // The note over the picture follows its file.
        if let Some(note) = &mut self.viewer.panes[ix].note {
            note.over.0 = note.over.0.and_then(|i| self.lib.moved(old, i));
        }
        let moved = self.refresh_pane_items(ix, current, next, kept, &ways);
        if let Some(order) = &random {
            // The order made stays, the files new to the folder at its
            // end; shuffle off goes back to the folder's order now.
            self.viewer.panes[ix].queue.keep_order(order);
        }
        if let Some(order) = unshuffled {
            self.viewer.panes[ix].queue.set_unshuffled(order);
        }
        let p = &mut self.viewer.panes[ix];
        // Its last file went (the other panes may still show theirs):
        // the pane is empty, not left on that file's picture.
        if p.source.is_some() && p.items.is_empty() {
            drop_images(p.clear(), cx);
            return;
        }
        // Renamed, the file that plays has its place kept under its
        // new name.
        let on = p.current().and_then(|i| self.lib.entries.get(i));
        if let (Some(was), Some(now)) = (&mut p.video_of, on)
            && was.id == now.id
            && was.same_version(now)
        {
            was.path.clone_from(&now.path);
        }
        self.follow_a_growing_file(ix, cx);
        self.drop_rewritten_pages(ix, old, cx);
        let p = &mut self.viewer.panes[ix];
        p.shown = p.shown.and_then(|i| self.lib.moved(old, i));
        // Its full-size picture too: decoded again, it took a second and
        // hundreds of MB beside the one it had.
        let same = |i: EntryIx| self.lib.same_file(old.get(i)?);
        p.sharp.whole = p.sharp.whole.take().and_then(|(i, full)| Some((same(i)?, full)));
        p.sharp.loading = p.sharp.loading.and_then(same);
        // The info panel's details follow their file to its new place;
        // left at the old one, another file there showed them.
        p.info = p.info.take().and_then(|(i, info)| Some((same(i)?, info)));
        // The picture shown was written over (another size or time): the
        // new one shows. Not a video, which a recorder may still be
        // writing to: it would start over at every rescan.
        let rewritten = shown.zip(p.shown).is_some_and(|(was, i)| {
            let now = &self.lib.entries[i];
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
                let now = &self.lib.entries[i];
                if now.path == was.path { !now.same_version(&was) } else { now.id == was.id }
            });
        // The open book was written over: its pages are listed anew, and it
        // stays at the page it was on if there still is one.
        let book_again = p.book.as_ref().zip(book_was).is_some_and(|(b, was)| {
            let now = &self.lib.entries[b.entry];
            now.path == was.path && !now.same_version(&was)
        });
        if book_again {
            self.open_book_again(ix, cx);
        }
        // The second of two side by side went, moved or was written over.
        let pair_changed = pair.is_some() && self.pair_versions(ix) != pair;
        let as_pages = given && self.reads_as_pages_after_all(ix);
        let p = &mut self.viewer.panes[ix];
        if moved {
            // One the user is shown now, in the mode it is now.
            p.shown = None;
            self.load_current(ix, cx);
        } else if book_again || repaired || pair_changed || as_pages || (rewritten && p.shown == p.current()) {
            self.reload_current(ix, cx);
        } else if self.viewer.panes[ix].shown.is_some() {
            self.prefetch(ix, cx);
        }
        // Pages skipped, or shown again, in another rosier.
        if self.viewer.panes[ix].book.is_some() && !self.is_cut_as_set(ix) {
            self.cut_again_in_place(ix, cx);
        }
        // Those that could not be read are tried again too.
        if self.strip_at(ix).is_some() {
            self.fill_strip(ix, cx);
        }
    }
}
