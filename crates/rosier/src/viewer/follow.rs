//! The panes, the tiles and the selection follow their files when the library
//! changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::Context;

use super::order_of;
use super::work::run_for;
use crate::app::{Base, Rosier, Screen};
use crate::both::Queues;
use crate::browser::Browser;
use crate::entries::{Entries, EntryIx};
use crate::library::{Before, Fresh, Library, ListOf, Scope};
use crate::pane::{Pane, PaneSource};
use crate::render_images::drop_images;
use crate::viewer::Viewer;
use crate::viewer::jobs_on_a_pane::Follower;
use rosier_media::media::{Entry, Kind};

/// Where a pane is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seat {
    /// On screen, by its number there.
    Shown(usize),
    /// Set aside, by its key there.
    Aside(usize),
}

/// Which panes go through the library's lists they were opened from (see `Queues::following`).
#[derive(Default)]
pub(crate) struct Following {
    seats: Vec<Seat>,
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

impl Viewer {
    /// Has `edit` change the lists of the panes, on screen and set aside. It says whether it
    /// changed the one it was given, and the undo of a hidden file then follows that. Returns the
    /// changed ones on screen, each with the pictures it showed side by side before.
    fn relist(
        &mut self,
        lib: &Library,
        mut edit: impl FnMut(Seat, &mut Pane) -> bool,
    ) -> Vec<(usize, Option<Vec<PathBuf>>)> {
        let mut changed = Vec::new();
        for (seat, p) in self.panes.seats_mut() {
            let before = self.just_hidden.is_some().then(|| order_of(p));
            let pair = p.pages(lib).pair_shown();
            if !edit(seat, p) {
                continue;
            }
            let key = match seat {
                Seat::Shown(ix) => {
                    changed.push((ix, pair));
                    p.place
                }
                Seat::Aside(key) => key,
            };
            if let (Some(hidden), Some(before)) = (&mut self.just_hidden, before) {
                hidden.took_in(key, &before, &order_of(p));
            }
        }
        changed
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

/// The files of `list` and of `queue` without those that only one of them has as more was learned
/// of them since.
fn as_before(lib: &Library, list: &[EntryIx], queue: &[EntryIx]) -> (Vec<EntryIx>, Vec<EntryIx>) {
    let without = |of: &[EntryIx], other: &[EntryIx]| -> Vec<EntryIx> {
        let other: HashSet<EntryIx> = other.iter().copied().collect();
        of.iter().copied().filter(|&i| other.contains(&i) || !lib.learned_of(i)).collect()
    };
    (without(list, queue), without(queue, list))
}

impl Rosier {
    /// Gives the library a new list. The selection and the panes keep
    /// pointing at the same files.
    pub(crate) fn replace_library(&mut self, fresh: Fresh, cx: &mut Context<Self>) {
        self.browser.tile_player(&mut self.base).hover(None, (0, 0), cx);
        // The pages under the pointer stop, and its next move starts them again.
        self.viewer.recent.row.iter_mut().for_each(|row| row.flips = None);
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
        let old_top = self.browser.grid.anchor_at(1.0, 0.0).map(|(i, frac, _)| (i, frac));
        let old_scroll = self.browser.grid.scroll_top();
        let following = self.queues().following();
        let pairs: Vec<_> = (0..self.viewer.panes.len())
            .map(|ix| self.viewer.panes[ix].pages(&self.base.lib).pair_versions())
            .collect();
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
            self.viewer.follower_of(&mut self.base, ix).follow(&old, was, cx);
        }
        self.browser.leave_gone_folder(&mut self.base);
        self.marker().leave_gone_tag(cx);
        // The folder the keys are on may have gone, or been hidden.
        self.settle_side_cursor();
        self.browser.recompute_shown(&mut self.base);
        self.queues().take_in_new(following, cx);
        self.base.lib.learned.listed_learned();
        // Every file the viewer showed went and nothing took its place (its
        // folder is empty now): the library, not a pane loading forever.
        if self.base.screen == Screen::Split
            && showed_something
            && !found
            && self.viewer.panes.iter().all(|p| p.current().is_none())
        {
            self.screens().browse(None, cx);
        }
        // Once the library is read: before it, the list is the one picture
        // rosier was started on.
        if self.base.ingest.is_loaded() {
            self.base.ingest.try_away_again();
            self.base.probe_durations(cx);
            self.base.read_taken(cx);
            self.base.read_prompts(self.browser.listing(), cx);
            self.base.read_shapes(self.browser.listing(), self.browser.grid.is_justified(), cx);
            self.browser.colors.read_new(&mut self.base, cx);
        }
        self.open_ready(cx);
        cx.notify();
    }
}

impl Viewer {
    /// Has the panes `following` leave out the files that the search and the filters of their
    /// lists let through only until more was known of them. The one on screen stays.
    pub(crate) fn leave_out_unfit(&mut self, base: &mut Base, following: &Following, cx: &mut Context<Rosier>) {
        let unfit = |lib: &Library, p: &Pane, k| p.list().is_some_and(|list| !lib.fits(k, list));
        self.panes_leave_out(base, |lib, seat, p, k| following.seats.contains(&seat) && unfit(lib, p, k), cx);
    }

    /// Takes the files that `goes` picks out of the lists of the panes. The file each is on stays.
    pub(crate) fn panes_leave_out(
        &mut self,
        base: &mut Base,
        goes: impl Fn(&Library, Seat, &Pane, EntryIx) -> bool,
        cx: &mut Context<Rosier>,
    ) {
        let lib = &base.lib;
        let left = self.relist(lib, |seat, p| {
            let gone = |&k: &EntryIx| p.current() != Some(k) && goes(lib, seat, p, k);
            let gone: HashSet<EntryIx> = p.items.iter().copied().filter(gone).collect();
            if !gone.is_empty() {
                let before = p.list_mut().queue_mut().retain(|i| !gone.contains(&i));
                p.list_mut().go_to(before);
            }
            !gone.is_empty()
        });
        for (ix, pair) in left {
            self.opener_of(base, ix).pair_again(pair, cx);
        }
    }
}

impl Follower<'_> {
    /// Lets go of the pages of the column that were written over since `old`, so that
    /// they are read again.
    fn drop_rewritten_pages(&mut self, old: &Entries, cx: &mut Context<Rosier>) {
        let lib = &self.base.lib;
        let p = &mut self.viewer.panes[self.ix];
        let rewritten = |path: &Path| {
            let was = old.find(path);
            was.is_some_and(|i| lib.rewritten(&old[i]))
        };
        let pages: Vec<_> = p.reading.column.pages.iter().map(|s| s.path.clone()).filter(|q| rewritten(q)).collect();
        p.reading_mut().column_mut().failed.retain(|path| !rewritten(path));
        for page in &pages {
            // Of another shape now, its row is seen from the top.
            let beside = usize::from(p.reading.layout.is_some_and(|l| l.spread));
            let mut row = p.items.iter().skip(p.pos).take(1 + beside);
            if row.any(|&i| lib.entries()[i].path == *page) {
                p.reading_mut().column_mut().scroll = 0.0;
            }
            p.reading_mut().column_mut().aspects.remove(page);
        }
        p.leave_pages(|s| pages.contains(&s.path), cx);
    }

    /// Closes the book, which was written over, to open it again at the same page.
    fn open_book_again(&mut self, cx: &mut Context<Rosier>) {
        let lib = &self.base.lib;
        let place = self.viewer.panes[self.ix]
            .reading
            .resumed
            .then(|| self.viewer.panes[self.ix].pages(lib).place_shown())
            .flatten();
        let p = &mut self.viewer.panes[self.ix];
        p.reading_mut().open_book_again(place);
        // What a column had of its pages. Their shapes stay until the
        // new ones are read, for the place to be found again.
        let was = p.current().and_then(|i| lib.path(i)).map_or_default(PathBuf::from);
        p.leave_pages(|s| s.path.starts_with(&was), cx);
    }

    /// Takes note of what there is of `file`, the video that now plays, when it
    /// was written to in the last minutes and may still be growing.
    pub(crate) fn know_a_growing_file(&mut self, file: Entry, cx: &mut Context<Rosier>) {
        if crate::app::now_secs() - file.mtime as i64 > 600 {
            return;
        }
        let read = async move { rosier_media::media::tail(&file.path, file.size) };
        run_for(&self.viewer.panes[self.ix], cx, read, |this, ix, tail, cx| {
            this.viewer.panes[ix].play_mut().keep_tail(tail);
            // It may have grown by now, and a rescan found it.
            this.viewer.follower_of(&mut this.base, ix).follow_a_growing_file(cx);
        });
    }

    /// Has the video count as the file listed now, if that is the
    /// same one with more written to it (copied or recorded while it plays).
    fn follow_a_growing_file(&mut self, cx: &mut Context<Rosier>) {
        let lib = &self.base.lib;
        let p = &mut self.viewer.panes[self.ix];
        let now = p.current().and_then(|i| lib.entries().get(i));
        let (Some(was), Some(now), Some(tail)) = (&p.play.video_of, now, p.play.video_tail) else { return };
        if was.same_version(now) {
            return;
        }
        // Renamed in case only and written over at once, it counts as another.
        if was.path != now.path || now.size < tail.size {
            p.play_mut().forget_ab_marks();
            return;
        }
        let now = now.clone();
        let path = now.path.clone();
        run_for(
            &self.viewer.panes[self.ix],
            cx,
            async move { rosier_media::media::tail(&path, tail.size) },
            move |this, ix, same, _| {
                let p = &mut this.viewer.panes[ix];
                if same != Some(tail) {
                    p.play_mut().forget_ab_marks();
                    return;
                }
                p.video_grew(now);
                // The scan let go of the loop and the place noted before. In the
                // library nothing notes them again.
                this.viewer.film_of(&mut this.base, ix).keep_loop();
                this.viewer.panes.note_video_place(&mut this.base, ix, crate::app::now_secs());
            },
        );
    }

    /// Has the pane follow its files after the library changed from `old`. A file
    /// that went gives way to the next, and one written over is read again.
    fn follow(&mut self, old: &Before, was: PaneBefore, cx: &mut Context<Rosier>) {
        let PaneBefore { wanted, current, kept, next, random, unshuffled, pair } = was;
        let shown = self.viewer.panes[self.ix].screen.shown.and_then(|i| old.get(i)).cloned();
        // Given at the start, it was shown before anything was known of its folder.
        let given = wanted.as_ref().is_some_and(|e| !crate::library::kept(e.id));
        self.pane().clear_ready(cx);
        // The files shuffle went through, by their new places.
        let p = &self.viewer.panes[self.ix];
        let ways = p.shuffle_back.iter().chain(&p.shuffle_ahead).filter_map(|&at| p.items.get(at).copied());
        let ways = ways.filter_map(|i| Some((i, self.base.lib.moved(old, i)?))).collect();
        let book_was = p.reading.book.as_ref().and_then(|b| old.get(b.entry)).cloned();
        self.viewer.panes[self.ix].follow(&old.replaced(&self.base.lib));
        let moved = self.viewer.refresh_pane_items(&self.base.lib, self.ix, current, next, kept, &ways);
        if let Some(order) = &random {
            // The order made stays, the files new to the folder at its
            // end; shuffle off goes back to the folder's order now.
            self.pane().list_mut().queue_mut().keep_order(order);
        }
        if let Some(order) = unshuffled {
            self.pane().list_mut().queue_mut().set_unshuffled(order);
        }
        let p = &mut self.viewer.panes[self.ix];
        // Its last file went (the other panes may still show theirs):
        // the pane is empty, not left on that file's picture.
        if p.source.is_some() && p.items.is_empty() {
            p.clear(cx);
            return;
        }
        // Replaced since the last session, the video plays from where the old one was left.
        let of =
            |e: &Entry, path: &Path| e.path == path && p.play.video_of.as_ref().is_some_and(|was| !was.same_version(e));
        let now = p.current().and_then(|i| self.base.lib.entries().get(i));
        if let Some(file) = self.viewer.came_back.files.get(&p.place)
            && now.is_some_and(|e| of(e, file))
        {
            let p = &mut self.viewer.panes[self.ix];
            p.reading_mut().forget_place();
            p.screen_mut().forget_shown();
            self.viewer.opener_of(self.base, self.ix).load(cx);
            return;
        }
        let p = &mut self.viewer.panes[self.ix];
        // Renamed, the file that plays has its place kept under its
        // new name.
        if let Some(now) = p.current().and_then(|i| self.base.lib.entries().get(i)) {
            p.play_mut().video_is_of(now);
        }
        self.follow_a_growing_file(cx);
        self.drop_rewritten_pages(old, cx);
        let p = &mut self.viewer.panes[self.ix];
        // The picture shown was written over (another size or time): the
        // new one shows. Not a video, which a recorder may still be
        // writing to: it would start over at every rescan.
        let rewritten = shown.zip(p.screen.shown).is_some_and(|(was, i)| {
            let now = &self.base.lib.entries()[i];
            now.kind != Kind::Video && !now.same_version(&was)
        });
        // The file shown went: show what took its place. Otherwise the
        // pictures decoded ahead were dropped with the old list; the
        // next one is decoded again.
        // A file that could not be opened (still being copied in, say)
        // and is complete now: opened again.
        // One renamed as it was opened, too.
        let repaired = p.notes.error.is_some()
            && wanted.zip(p.current()).is_some_and(|(was, i)| {
                let now = &self.base.lib.entries()[i];
                if now.path == was.path { !now.same_version(&was) } else { now.id == was.id }
            });
        // The open book was written over: its pages are listed anew, and it
        // stays at the page it was on if there still is one.
        let book_again = p.reading.book.as_ref().zip(book_was).is_some_and(|(b, was)| {
            let now = &self.base.lib.entries()[b.entry];
            now.path == was.path && !now.same_version(&was)
        });
        if book_again {
            self.open_book_again(cx);
        }
        // The second of two side by side went, moved or was written over.
        let pair_changed = pair.is_some() && self.viewer.panes[self.ix].pages(&self.base.lib).pair_versions() != pair;
        let as_pages = given && self.viewer.panes[self.ix].pages(&self.base.lib).reads_as_pages_after_all();
        let p = &mut self.viewer.panes[self.ix];
        if moved {
            // One the user is shown now, in the mode it is now.
            p.screen_mut().forget_shown();
            self.viewer.opener_of(self.base, self.ix).load(cx);
        } else if book_again || repaired || pair_changed || as_pages || (rewritten && p.screen.shown == p.current()) {
            self.viewer.opener_of(self.base, self.ix).reload(cx);
        } else if self.viewer.panes[self.ix].screen.shown.is_some() {
            self.viewer.stepper_of(self.base, self.ix).prefetch(cx);
        }
        // Pages skipped, or shown again, in another rosier.
        if self.viewer.panes[self.ix].reading.book.is_some()
            && !self.viewer.panes[self.ix].pages(&self.base.lib).is_cut_as_set()
        {
            self.viewer.reader_of(self.base, self.ix).cut_again_in_place(cx);
        }
        // Those that could not be read are tried again too.
        if self.viewer.panes.in_column(&self.base.lib, self.ix) {
            self.viewer.strip_of(self.base, self.ix).fill(cx);
        }
    }
}

impl Queues<'_> {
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
        for p in self.viewer.panes.all_mut() {
            p.list_mut().folder_renamed(|dir| folder_now(dir, renamed));
            p.list_mut().opened_from_mut().map(|list| &mut list.scope).into_iter().for_each(rename);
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
            let files = lists.of(self.base, self.browser, list);
            if *files == *p.queue.own_order() {
                in_order.push(p.place);
                return true;
            }
            // A file may be in the list only since its prompt or shape is known, or be out of it.
            let (files, order) = as_before(&self.base.lib, &files, p.queue.own_order());
            if files == order {
                in_order.push(p.place);
            }
            files.len() == order.len() && files.iter().collect::<HashSet<_>>() == order.iter().collect()
        };
        let seats = self.viewer.panes.seats().filter(|(_, p)| follows(p)).map(|(seat, _)| seat).collect();
        Following { seats, in_order }
    }

    /// Has the panes that went through their lists take in the files new to them. What each
    /// shows stays.
    pub(crate) fn take_in_new(&mut self, following: Following, cx: &mut Context<Rosier>) {
        // A camera's JPEG that came after its RAW file stands for it now.
        let swaps = |lib: &Library, p: &Pane, list: &[EntryIx]| -> HashMap<EntryIx, EntryIx> {
            let jpegs: Vec<_> = p.items.iter().filter_map(|&k| Some((k, lib.jpeg_beside(k)?))).collect();
            if jpegs.is_empty() {
                return HashMap::new();
            }
            let listed: HashSet<EntryIx> = list.iter().copied().collect();
            jpegs.into_iter().filter(|(k, jpeg)| !listed.contains(k) && listed.contains(jpeg)).collect()
        };
        let mut lists = Lists::default();
        for &seat in &following.seats {
            let Some((_, p)) = self.viewer.panes.seats().find(|(at, _)| *at == seat) else { continue };
            let Some(list) = p.list() else { continue };
            let to = swaps(&self.base.lib, p, &lists.of(self.base, self.browser, list));
            let swapped = p.current().is_some_and(|i| to.contains_key(&i));
            let pair = p.pages(&self.base.lib).pair_shown();
            for (_, p) in self.viewer.panes.seats_mut().filter(|(at, _)| *at == seat) {
                p.list_mut().queue_mut().swap(|k| to.get(&k).copied());
            }
            match seat {
                Seat::Shown(ix) if swapped => self.viewer.opener_of(self.base, ix).reload(cx),
                Seat::Shown(ix) => _ = self.viewer.opener_of(self.base, ix).pair_again(pair, cx),
                Seat::Aside(_) => {}
            }
        }
        let (base, browser) = (&*self.base, &*self.browser);
        let grown = self.viewer.relist(&base.lib, |seat, p| {
            let Some(list) = p.list().filter(|_| following.seats.contains(&seat)) else { return false };
            let (list, files) = (lists.of(base, browser, list), p.items.len());
            let in_order = following.in_order.contains(&p.place);
            p.list_mut().queue_mut().take_in(&list);
            let moved = in_order && p.list_mut().queue_mut().order_as(&list);
            moved || p.items.len() != files
        });
        for (ix, pair) in grown {
            if self.viewer.opener_of(self.base, ix).pair_again(pair, cx) {
                continue;
            }
            if !self.viewer.panes[ix].pages(&self.base.lib).starts_a_view() {
                self.viewer.opener_of(self.base, ix).reload(cx);
                continue;
            }
            if self.viewer.panes.in_column(&self.base.lib, ix) {
                self.viewer.strip_of(self.base, ix).fill(cx);
            } else if self.viewer.panes[ix].screen.shown.is_some() {
                self.viewer.stepper_of(self.base, ix).prefetch(cx);
            }
        }
    }

    /// Has the panes that go through what the library lists now do so in the order it has, as
    /// stars or favorites given meanwhile changed that.
    pub(crate) fn go_on_as_listed(&mut self, cx: &mut Context<Rosier>) {
        let shown = self.browser.listing().clone();
        self.order(|list| *list == shown, cx);
    }

    /// Has the panes that go through the lists `of` picks take the order these have now.
    pub(crate) fn order(&mut self, of: impl Fn(&ListOf) -> bool, cx: &mut Context<Rosier>) {
        let mut lists = Lists::default();
        let (base, browser) = (&*self.base, &*self.browser);
        let moved = self.viewer.relist(&base.lib, |_, p| {
            let Some(list) = p.list().filter(|list| of(list)) else { return false };
            let list = lists.of(base, browser, list);
            p.list_mut().queue_mut().order_as(&list)
        });
        for (ix, pair) in moved {
            if !self.viewer.opener_of(self.base, ix).pair_again(pair, cx) {
                self.viewer.stepper_of(self.base, ix).prefetch(cx);
            }
        }
    }
}
