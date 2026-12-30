//! What the user marks and where they stop. Stars, favorites, hidden files, the
//! place in a video and the page of a book are saved in the order given.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use gpui::Context;

use super::{About, Mark, Rosier, Screen, now_secs};
use crate::entries::EntryIx;
use crate::library::Scope;
use crate::pane::PaneSource;
use crate::render_images::drop_images;
use crate::{db, i18n};

/// How long until the saves that failed are tried again.
const SAVE_AGAIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether the video pane `p` plays is still the file entry `i` lists, so where
/// it is in it can be kept for that file.
///
/// When the file was written over (a new export under its name), the old one
/// plays on and its place is not the new file's.
pub(crate) fn plays_listed(lib: &crate::library::Library, p: &crate::pane::Pane, i: EntryIx) -> bool {
    match (&p.video_of, lib.entries.get(i)) {
        (Some(was), Some(now)) => was.path == now.path && was.same_version(now),
        _ => true,
    }
}

/// Whether entry `i` is in pane `p` only to be compared, or for scenes of it. Where
/// it was left stays as it is.
pub(super) fn only_looked_into(lib: &crate::library::Library, p: &crate::pane::Pane, i: EntryIx) -> bool {
    p.reel.is_some() || lib.path(i).is_some_and(|path| p.compared.as_ref().is_some_and(|c| c.is_of(path)))
}

/// The first page of the last spread or page of a book of `n` pages laid
/// out as `l` (with the pages `alone` says stand alone).
fn book_last(l: crate::book::Layout, n: usize, alone: &dyn Fn(usize) -> bool) -> usize {
    l.view_start_in(n.saturating_sub(1), alone)
}

/// Whether item `id`, taken off Continue watching at a place kept in `dropped`,
/// still stands there at `at`, not `apart` from it (a second, or half a page).
///
/// Its place is not noted again while it does. Once it moved on, it counts
/// again and the kept place is let go.
fn still_dropped(dropped: &mut HashMap<i64, f64>, id: Option<i64>, at: f64, apart: f64) -> bool {
    let Some(id) = id else { return false };
    let Some(&kept) = dropped.get(&id) else { return false };
    if (at - kept).abs() < apart {
        return true;
    }
    dropped.remove(&id);
    false
}

/// Notes in `lib` where the video in pane `p` is now, `pos` of `dur` seconds
/// in, and gives the item and place to save.
///
/// None when nothing is to be saved. That is so while it stands where it was
/// noted last (paused, as another rosier may have saved a later place since) or where it was
/// taken off Continue watching (`dropped`) or left in private mode, while it reads 0 on its way to the
/// point it resumes at (which must not wipe that point), and when the file was
/// written over while the old one plays on (see `plays_listed`).
pub(super) fn note_place(
    lib: &mut crate::library::Library,
    dropped: &mut HashMap<i64, f64>,
    p: &mut crate::pane::Pane,
    (pos, dur): (f64, f64),
    now: i64,
) -> Option<(i64, db::Watch)> {
    let finished = p.video_finished(pos, dur);
    let i = p.current().filter(|&i| {
        (pos > crate::pane::START || p.noted.sought_start) && !p.opened_private && plays_listed(lib, p, i)
    })?;
    if only_looked_into(lib, p, i) {
        return None;
    }
    // A seek settles some milliseconds from where it was sent.
    if p.noted.place.is_some_and(|(at, was)| (at - pos).abs() < 0.1 && was == finished) {
        return None;
    }
    p.noted.place = Some((pos, finished));
    if p.noted.quiet_at.is_some_and(|at| (at - pos).abs() < 1.0) {
        return None;
    }
    p.noted.quiet_at = None;
    if still_dropped(dropped, lib.entries.get(i).map(|e| e.id), pos, 1.0) {
        return None;
    }
    lib.record(i, pos, dur, finished, now)
}

/// Watching and reading not saved yet.
#[derive(Default)]
pub(crate) struct Unsaved {
    /// Places in videos and books, by item id.
    pub(crate) watch: HashMap<i64, db::Watch>,
    /// Videos whose watch profile changed.
    pub(crate) heat: HashSet<i64>,
    /// Videos and books taken off Continue watching while a pane holds
    /// them, by item id, with where they stood (seconds, or the book's
    /// page). Their place is not noted again until they move on from there.
    pub(super) dropped: HashMap<i64, f64>,
}

impl Unsaved {
    /// Adds what was `noted`. A file seen to its end since the last save stays finished, wherever
    /// it is now.
    pub(crate) fn note(&mut self, noted: Option<(i64, db::Watch)>) {
        let Some((id, w)) = noted else { return };
        let finished = w.finished || self.watch.get(&id).is_some_and(|w| w.finished);
        self.watch.insert(id, db::Watch { finished, ..w });
    }

    /// Forgets everything about the files `ids`.
    pub(super) fn forget(&mut self, ids: &HashSet<i64>) {
        self.watch.retain(|id, _| !ids.contains(id));
        self.heat.retain(|id| !ids.contains(id));
        self.dropped.retain(|id, _| !ids.contains(id));
    }
}

impl Rosier {
    /// Gives the writer the places and watched parts not saved yet, after the
    /// stars and favorites given before them.
    ///
    /// A save that fails says so like theirs. Returns whether the grid lists
    /// them in a new order.
    pub(crate) fn save_watch(&mut self) -> bool {
        if self.saver.unsaved.watch.is_empty() && self.saver.unsaved.heat.is_empty() {
            return false;
        }
        let saved = std::mem::take(&mut self.saver.unsaved.watch);
        // Files begun or finished move between the lists the sidebar counts.
        self.browser.narrowed_stale |= !saved.is_empty();
        // Not finished loses the files seen to their end, and the places in
        // the others change nothing in it.
        let listed = match self.browser.scope {
            Scope::Continue => true,
            Scope::Unfinished => {
                let id = |&i: &EntryIx| self.lib.entries.get(i).map(|e| e.id);
                saved.iter().any(|(k, w)| w.finished && self.browser.shown.iter().any(|i| id(i) == Some(*k)))
            }
            _ => false,
        };
        for (id, w) in saved {
            self.save(Mark::Watch(id, w));
        }
        for id in std::mem::take(&mut self.saver.unsaved.heat) {
            if let Some(bins) = self.lib.heat.get(&id) {
                self.save(Mark::Heat(id, bins.clone()));
            }
        }
        if listed {
            self.reshow();
        }
        listed
    }

    /// Saves where the videos are, if they show (the player, or picture in
    /// picture), as rosier quits or the window closes.
    ///
    /// In the library they were saved on the way out. Taking their place again
    /// would put back an older one than another rosier may have saved since.
    pub(crate) fn save_video_places(&mut self) {
        if self.screen == Screen::Split || self.viewer.pip.is_some() {
            self.note_video_places();
        }
        self.save_watch();
    }

    /// Takes note of where each video is now, as the next tick would. For
    /// leaving the player, quitting or the save on the timer, which cannot wait
    /// for that tick.
    pub(crate) fn note_video_places(&mut self) {
        if self.saver.private {
            return;
        }
        let now = now_secs();
        for ix in 0..self.viewer.panes.len() {
            self.note_video_place(ix, now);
        }
        self.note_book_pages(now);
    }

    /// Takes note of where the video in pane `ix` is now.
    pub(super) fn note_video_place(&mut self, ix: usize, now: i64) {
        let Some(p) = self.viewer.panes.get_mut(ix).filter(|_| !self.saver.private) else { return };
        let Some((pos, dur, _)) = p.video.as_ref().map(|v| v.status()) else { return };
        let noted = note_place(&mut self.lib, &mut self.saver.unsaved.dropped, p, (pos, dur), now);
        self.saver.unsaved.note(noted);
    }

    /// Takes note of the page each open book is at, to open it there next time.
    /// Returns whether anything changed, which the library's tiles may show.
    ///
    /// A book counts only once its remembered page was applied, so that page is
    /// not lost before it shows.
    pub(crate) fn note_book_pages(&mut self, now: i64) -> bool {
        if self.saver.private {
            return false;
        }
        let mut noted = false;
        for ix in 0..self.viewer.panes.len() {
            let p = &self.viewer.panes[ix];
            let (Some(book), Some(l)) = (&p.book, p.layout) else { continue };
            if !p.resumed || p.opened_private || self.compared(ix).is_some() {
                continue;
            }
            let (b, n, page) = (book.entry, book.len(), p.page);
            // In vertical scroll a book is read through when its column is
            // scrolled to the end: that can leave a row before the last at
            // the top, and a last page several screens tall at the top is
            // not read yet. In the book's own page numbers (see
            // OpenBook). Otherwise it is decided on the pages shown:
            // on the first half of a wide last page, the book's last page is
            // not read yet though it is the page shown.
            let read = if l.vertical { self.strip_at_end(ix) } else { page >= book_last(l, n, &self.alone(ix)) };
            let (page, n, half) = (p.orig_page(page), p.orig_count(), p.book_at());
            if still_dropped(&mut self.saver.unsaved.dropped, self.lib.entries.get(b).map(|e| e.id), half, 0.5) {
                continue;
            }
            self.viewer.panes[ix].end_seen &= read;
            // Stepped back into from the next book, or opened there, it was not read to here.
            if read && self.viewer.panes[ix].end_seen {
                continue;
            }
            let finished = read && self.last_page_shows(ix);
            if self.viewer.panes[ix].noted.page.replace((page, read, finished)) == Some((page, read, finished)) {
                continue;
            }
            if let Some((id, w)) = self.lib.record_page(b, page, n, read, finished, now) {
                self.saver.unsaved.note(Some((id, w)));
                noted = true;
            }
        }
        noted
    }

    /// Whether the last pages of the book in pane `ix`, which it is at, are on
    /// screen, all of them. One that cannot be read is not.
    fn last_page_shows(&self, ix: usize) -> bool {
        let p = &self.viewer.panes[ix];
        if p.layout.is_some_and(|l| l.vertical) {
            let last = p.book.as_ref().and_then(|b| {
                let page = b.own_pages().get(b.own_page(b.len().checked_sub(1)?))?;
                Some(self.lib.path(b.entry)?.join(page))
            });
            return last.is_some_and(|last| p.column.pages.iter().any(|s| s.path == last));
        }
        p.on_screen() && p.error.is_none() && !p.page_missing
    }

    pub(crate) fn set_rating(&mut self, i: EntryIx, stars: u8, cx: &mut Context<Self>) {
        self.set_ratings(&[i], stars, cx);
    }

    /// Gives all of `files` `stars`, and the list its order once after.
    pub(crate) fn set_ratings(&mut self, files: &[EntryIx], stars: u8, cx: &mut Context<Self>) {
        let mut rated = false;
        for &i in files {
            let Some((id, stars)) = self.lib.set_rating(i, stars) else { continue };
            rated = true;
            self.save(Mark::Rating(id, stars));
            for raw in self.raws_with(i) {
                if let Some((raw, stars)) = self.lib.set_rating(raw, stars) {
                    self.save(Mark::Rating(raw, stars));
                }
            }
        }
        if !rated {
            return;
        }
        if self.browser.scope == Scope::Rated {
            self.recompute_keeping_place();
        }
        self.browser.narrowed_stale = true;
        cx.notify();
    }

    /// The RAW files of the JPEG at `i` while they are one tile. What is marked
    /// is the photo, so it goes to all of them. A search that finds the JPEG alone is for
    /// that file.
    pub(super) fn raws_with(&self, i: EntryIx) -> Vec<EntryIx> {
        let alone = !self.browser.query.is_empty()
            && !self.browser.stacks.has_raw(i)
            && self.browser.shown.contains(&self.browser.stacks.tile_of(i));
        if self.settings.raw_with_jpeg && !alone { self.lib.raws_beside(i) } else { Vec::new() }
    }

    /// Keeps the A-B loop of the video in pane `ix` with its file, as its marks
    /// are now. One over the whole video is none. Nothing is kept in private
    /// mode.
    pub(crate) fn keep_loop(&mut self, ix: usize) {
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let Some(i) =
            p.current().filter(|&i| !self.saver.private && !p.opened_private && plays_listed(&self.lib, p, i))
        else {
            return;
        };
        // Nothing was dragged yet, and any loop looks like the whole of it.
        if p.video_length() <= 0.0 {
            return;
        }
        let ab = p.ab_marks().filter(|&ab| !p.is_whole(ab));
        self.give_loop(i, ab);
    }

    /// Keeps `ab` as the loop of the video at entry `i`, or that it has none.
    pub(crate) fn give_loop(&mut self, i: EntryIx, ab: Option<(f64, f64)>) {
        if let Some(id) = self.lib.set_loop(i, ab) {
            self.save(Mark::Loop(id, ab));
            // It is a scene.
            self.browser.narrowed_stale = true;
        }
    }

    /// The file that stars and favorites given in pane `ix` go to, which is the
    /// one on screen.
    ///
    /// None while the item stepped to has not shown yet. A key pressed then
    /// would mark a file not seen.
    pub(crate) fn mark_target(&self, ix: usize) -> Option<EntryIx> {
        // Of a pair whose first picture cannot be read, only the other shows.
        let seen = |p: &&crate::pane::Pane| p.book.is_some() || !p.first_missing;
        self.mark_ready(ix).then(|| self.viewer.panes.get(ix).filter(seen)?.current()).flatten()
    }

    /// Starts the one writer of what the user marks or sets: stars, favorites,
    /// hidden files, where videos stopped, turns, bookmarks, book views and
    /// what was opened last.
    ///
    /// It saves them one after another in the order they were made, so a quick
    /// change of mind ends with the last one saved. A save that fails says so
    /// in the status bar instead of going unnoticed, and is tried again while the
    /// database is only out of reach (see `Writer`).
    pub(super) fn start_marks(db_path: PathBuf, cx: &mut Context<Self>) -> async_channel::Sender<super::Given> {
        let (tx, rx) = async_channel::unbounded::<super::Given>();
        let (err_tx, err_rx) = async_channel::unbounded::<String>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let timer = cx.background_executor().clone();
        // Not another sender to keep the channel open.
        let again = tx.downgrade();
        cx.background_executor()
            .spawn(async move {
                let _done = done_tx;
                let mut writer = super::writer::Writer::new(db_path);
                let mut asked = false;
                while let Ok(given) = rx.recv().await {
                    let by_itself = matches!(given.0, Mark::Again);
                    asked &= !by_itself;
                    writer.give(given);
                    for wrong in writer.save() {
                        // Said when something is given, not at every try after.
                        if !by_itself {
                            // Also on stderr: a save made while quitting has no
                            // status bar left to show it.
                            eprintln!("saving to the library failed: {wrong}");
                            let _ = err_tx.send(wrong).await;
                        }
                    }
                    if writer.owes() && !asked {
                        asked = true;
                        let (again, wait) = (again.clone(), timer.timer(SAVE_AGAIN));
                        timer
                            .spawn(async move {
                                wait.await;
                                if let Some(tx) = again.upgrade() {
                                    let _ = tx.try_send((Mark::Again, None));
                                }
                            })
                            .detach();
                    }
                }
                writer.save();
            })
            .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(error) = err_rx.recv().await {
                let note = i18n::tf("status.save_error", &[("error", error)]);
                if this.update(cx, |this, cx| this.save_failed(note, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Where the videos are now, given before the writer stops: here
        // while the view lives, or from `Drop` where the window went first
        // (closed from the system, as on Windows).
        cx.on_app_quit(|this, cx| {
            this.save_video_places();
            this.flush_boards_at_quit(cx);
            // The session too: it is written every second, and a change
            // made just before quitting (the file shown, the split) was lost.
            this.save_session();
            this.forget_private_sources();
            this.forget_prompts_at_quit();
            crate::loose_page::forget_ours();
            async {}
        })
        .detach();
        // Quitting then waits for what was given to be saved (a few seconds
        // at most, for a database another program keeps busy). Registered
        // after the one above, so it runs after it; and on the app, not the
        // view, so it runs even when the view is gone.
        super::wait_at_quit(tx.clone(), done_rx, cx);
        tx
    }

    /// Says that a save failed, in the library's status bar and over the
    /// viewer.
    pub(super) fn save_failed(&mut self, note: String, cx: &mut Context<Self>) {
        self.show_a_while(|r| &mut r.saver.save_error, note.clone(), cx);
        self.flash_note(note, cx);
    }

    /// Saves `mark`, unless it is about a file or folder only looked at
    /// (opened from outside the library), which leaves nothing behind.
    pub(crate) fn save(&self, mark: Mark) {
        // A file in a library folder may be only looked at too, as in a hidden
        // folder there.
        let held = |p: &std::path::Path| {
            let visited = self.lib.find(p).is_some_and(|i| !crate::library::kept(self.lib.entries[i].id));
            !visited && self.lib.sources.iter().any(|s| p.starts_with(&s.path))
        };
        let keep = match mark.about() {
            About::File(id) | About::Content(id) => crate::library::kept(id),
            About::Path(p) => held(p),
            About::Nothing => true,
        };
        if keep {
            let file = mark.id().and_then(|id| self.lib.find_id(id)).and_then(|i| self.lib.entries.get(i));
            let file = file.map(|e| (e.path.clone(), e.version()));
            let _ = self.saver.marks.try_send((mark, file));
        }
    }

    /// Tells once all given to be saved until now is.
    pub(crate) fn saved(&self) -> async_channel::Receiver<()> {
        let (tell, told) = async_channel::bounded(1);
        self.save(Mark::Saved(tell));
        told
    }

    pub(crate) fn toggle_favorite(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        self.set_favorites(&[i], !self.lib.is_favorite(i), cx);
    }

    /// Makes all of `files` favorites, or takes them out.
    pub(crate) fn set_favorites(&mut self, files: &[EntryIx], on: bool, cx: &mut Context<Self>) {
        let mut changed = Vec::new();
        for &i in files {
            if self.lib.is_favorite(i) == on {
                continue;
            }
            let Some((id, _)) = self.lib.toggle_favorite(i) else { continue };
            changed.push((i, id));
            // Saved in the order they were added, which is the list's own.
            self.save(Mark::Favorite(id, on));
            for raw in self.raws_with(i) {
                if self.lib.is_favorite(raw) != on
                    && let Some((raw, on)) = self.lib.toggle_favorite(raw)
                {
                    self.save(Mark::Favorite(raw, on));
                }
            }
        }
        if changed.is_empty() {
            return;
        }
        if self.browser.scope == Scope::Favorites {
            self.recompute_keeping_place();
        }
        self.browser.narrowed_stale = true;
        // Not a file only looked at, nor a hidden one, which the favorites leave out.
        let joins = |(i, id): &(EntryIx, i64)| on && crate::library::kept(*id) && !self.lib.is_hidden(*i);
        let joining: Vec<EntryIx> = changed.iter().filter(|c| joins(c)).map(|(i, _)| *i).collect();
        for &i in &joining {
            for aside in self.viewer.set_aside.values_mut().filter(|a| self.lib.fits(i, &a.pane.only)) {
                aside.made_favorite(i);
            }
        }
        for ix in 0..self.viewer.panes.len() {
            if self.viewer.panes[ix].source == Some(PaneSource::Favorites) {
                let cur = self.current_path(&self.viewer.panes[ix]);
                // Opened from the grid, the pane keeps the grid's filter and
                // order: a favorite taken out leaves it, one put back comes
                // last, as it does in the favorites.
                let kept = self.viewer.panes[ix].listed.then(|| {
                    let pane = &self.viewer.panes[ix];
                    let mut keep: Vec<EntryIx> =
                        pane.items.iter().copied().filter(|&k| self.lib.is_favorite(k)).collect();
                    for &i in &joining {
                        if self.lib.fits(i, &pane.only) && !keep.contains(&i) {
                            keep.push(i);
                        }
                    }
                    keep
                });
                let pane = &self.viewer.panes[ix];
                let way_back = pane.unshuffled.clone();
                let random = way_back.as_ref().filter(|_| !pane.listed).map(|_| pane.items.clone());
                let same = self.viewer.panes[ix].items.iter().map(|&i| (i, i)).collect();
                let pair = self.pair_shown(ix);
                if self.refresh_pane_items(ix, cur, None, kept, &same) {
                    self.viewer.panes[ix].shown = None;
                    self.load_current(ix, cx);
                } else {
                    self.pair_again(ix, pair, cx);
                }
                // Read as pages in a random order, it keeps that and the way back.
                if let Some(order) = random {
                    self.viewer.panes[ix].queue.keep_order(&order);
                }
                if let Some(mut order) = way_back {
                    order.extend(
                        self.viewer.panes[ix].items.iter().filter(|k| !order.contains(k)).copied().collect::<Vec<_>>(),
                    );
                    self.viewer.panes[ix].queue.set_unshuffled(order);
                }
                // The last favorite taken out: nothing is left to show, and
                // its picture does not stay on as if still listed.
                if self.viewer.panes[ix].items.is_empty() {
                    drop_images(self.viewer.panes[ix].clear(), cx);
                }
            }
        }
        if self.screen == Screen::Split && self.viewer.panes.iter().all(|p| p.current().is_none()) {
            self.go_browse(None, cx);
        }
        cx.notify();
    }

    /// Hides tile `i` from the library, or shows it again. The tile stays
    /// where it is until the grid changes list.
    pub(crate) fn toggle_hidden(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        let Some((id, on)) = self.lib.toggle_hidden(i) else { return };
        self.boards.library += 1;
        self.save(Mark::Hidden(id, on));
        // A pane it was asked for in while hidden has it as any other now.
        let path = self.lib.path(i).filter(|_| crate::library::kept(id));
        let panes = self.viewer.panes.iter_mut().chain(self.viewer.set_aside.values_mut().map(|a| &mut a.pane));
        for p in panes.filter(|p| path.is_some() && p.asked.as_deref() == path) {
            p.asked = None;
        }
        for raw in self.raws_with(i) {
            if self.lib.is_hidden(raw) != on
                && let Some((raw, on)) = self.lib.toggle_hidden(raw)
            {
                self.save(Mark::Hidden(raw, on));
            }
        }
        self.browser.narrowed_stale = true;
        cx.notify();
    }

    /// Hides all that the tile of entry `i` stands for, or shows it again.
    pub(crate) fn toggle_tile_hidden(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        self.set_tiles_hidden(&[i], !self.lib.is_hidden(i), cx);
    }

    /// Hides all that `tiles` stand for, or shows it again.
    pub(crate) fn set_tiles_hidden(&mut self, tiles: &[EntryIx], hide: bool, cx: &mut Context<Self>) {
        for k in self.browser.stacks.opened(tiles) {
            if self.lib.is_hidden(k) != hide {
                self.toggle_hidden(k, cx);
            }
        }
    }

    /// Shows entry `i` again if it is hidden, and nothing with it.
    pub(super) fn show_again(&mut self, i: EntryIx) {
        if self.lib.is_hidden(i)
            && let Some((id, on)) = self.lib.toggle_hidden(i)
        {
            self.boards.library += 1;
            self.save(Mark::Hidden(id, on));
        }
    }

    /// Takes entry `i` off Continue watching (its button on the tile). The list
    /// shows without it at once.
    pub(crate) fn drop_from_continue(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        let Some((id, mut w)) = self.lib.forget_place(i) else { return };
        w.finished = self.saver.unsaved.watch.remove(&id).is_some_and(|w| w.finished);
        self.browser.narrowed_stale = true;
        // Where the panes holding it stand, so none of those places is noted again.
        for p in self.viewer.panes.iter_mut().filter(|p| p.current() == Some(i)) {
            p.noted.quiet_at = p.video.as_ref().map(|v| v.status().0);
        }
        let book = self.viewer.panes.iter().find(|p| p.book.as_ref().is_some_and(|b| b.entry == i));
        if let Some(p) = book {
            self.saver.unsaved.dropped.insert(id, p.book_at());
        }
        for aside in self.viewer.set_aside.values_mut() {
            aside.dropped(i);
        }
        self.save(Mark::Watch(id, w));
        if self.browser.scope == Scope::Continue {
            self.reshow();
        }
        cx.notify();
    }

    /// Takes the mark of a finished video or book off file `i`. The panes
    /// that show it do not put it back until another part of it is seen
    /// there, or it is opened again.
    pub(crate) fn unfinish(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        let Some((id, w)) = self.lib.unfinish(i) else { return };
        // Only a place not saved yet. Another rosier may have saved a later one.
        let place = self.saver.unsaved.watch.remove(&id).map(|_| Mark::Watch(id, w));
        self.browser.narrowed_stale = true;
        for p in self
            .viewer
            .panes
            .iter_mut()
            .filter(|p| p.current() == Some(i) || p.book.as_ref().is_some_and(|b| b.entry == i))
        {
            p.end_seen = true;
        }
        place.into_iter().chain([Mark::Unfinished(id)]).for_each(|mark| self.save(mark));
        if self.browser.scope == Scope::Unfinished {
            self.reshow();
        }
        cx.notify();
    }

    /// Runs `change` on the database in the background, then reloads.
    pub(super) fn change_db<T: Send + 'static>(
        &mut self,
        change: impl FnOnce(&rusqlite::Connection) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        let db_path = self.saver.db_path.clone();
        // After the marks made before it. Saved later, one would be back for a
        // folder that was taken out.
        let saved = self.saved();
        cx.spawn(async move |this, cx| {
            let change = async move {
                let _ = saved.recv().await;
                change(&db::open(&db_path)?)
            };
            let res = cx.background_executor().spawn(change).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(told) => done(this, told),
                    Err(e) => {
                        this.ingest.sync_note = Some(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]));
                    }
                }
                this.load_library(Vec::new(), cx);
            });
        })
        .detach();
    }

    /// Hides a folder inside a source from the library, or shows it again.
    pub(crate) fn set_hidden(&mut self, path: PathBuf, hidden: bool, cx: &mut Context<Self>) {
        if hidden && matches!(&self.browser.scope, Scope::Folder(p) if p.starts_with(&path)) {
            self.browser.scope = Scope::All;
        }
        self.change_db(move |conn| db::set_excluded(conn, &path, hidden), |_, ()| (), cx);
    }
}
