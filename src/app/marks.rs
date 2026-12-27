//! What the user marks and where they stop. Stars, favorites, hidden files, the
//! place in a video and the page of a book are saved in the order given.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::Context;

use super::{Mark, NOTE_SHOWN, Rosier, Screen, now_secs};
use crate::library::Scope;
use crate::pane::PaneSource;
use crate::render_images::drop_images;
use crate::{db, i18n};

/// Whether the video pane `p` plays is still the file entry `i` lists, so where
/// it is in it can be kept for that file.
///
/// When the file was written over (a new export under its name), the old one
/// plays on and its place is not the new file's.
pub(super) fn plays_listed(lib: &crate::library::Library, p: &crate::pane::Pane, i: usize) -> bool {
    match (&p.video_of, lib.entries.get(i)) {
        (Some(was), Some(now)) => was.path == now.path && was.same_version(now),
        _ => true,
    }
}

/// The first page of the last spread or page of a book of `n` pages laid
/// out as `l` (with the pages `alone` says stand alone).
pub(super) fn book_last(l: crate::book::Layout, n: usize, alone: &dyn Fn(usize) -> bool) -> usize {
    l.view_start_in(n.saturating_sub(1), alone)
}

/// Whether item `id`, taken off Continue watching at a place kept in `dropped`,
/// still stands there at `at` (within a second, or on the same page).
///
/// Its place is not noted again while it does. Once it moved on, it counts
/// again and the kept place is let go.
pub(super) fn still_dropped(dropped: &mut HashMap<i64, f64>, id: Option<i64>, at: f64) -> bool {
    let Some(id) = id else { return false };
    let Some(&kept) = dropped.get(&id) else { return false };
    if (at - kept).abs() < 1.0 {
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
    let i = p.current().filter(|&i| pos > 0.5 && !p.opened_private && plays_listed(lib, p, i))?;
    // A seek settles some milliseconds from where it was sent.
    if p.noted_place.is_some_and(|(at, was)| (at - pos).abs() < 0.1 && was == finished) {
        return None;
    }
    p.noted_place = Some((pos, finished));
    if p.quiet_at.is_some_and(|at| (at - pos).abs() < 1.0) {
        return None;
    }
    p.quiet_at = None;
    if still_dropped(dropped, lib.entries.get(i).map(|e| e.id), pos) {
        return None;
    }
    lib.record(i, pos, dur, finished, now)
}

impl Rosier {
    /// Gives the writer the places and watched parts not saved yet, after the
    /// stars and favorites given before them.
    ///
    /// A save that fails says so like theirs. Returns whether the grid lists
    /// them in a new order.
    pub(crate) fn save_watch(&mut self) -> bool {
        if self.watch_unsaved.is_empty() && self.heat_unsaved.is_empty() {
            return false;
        }
        let saved = std::mem::take(&mut self.watch_unsaved);
        // Files begun or finished move between the lists the sidebar counts.
        self.narrowed_stale |= !saved.is_empty();
        // Not finished loses the files seen to their end, and the places in
        // the others change nothing in it.
        let listed = match self.scope {
            Scope::Continue => true,
            Scope::Unfinished => {
                let id = |&i: &usize| self.lib.entries.get(i).map(|e| e.id);
                saved.iter().any(|(k, w)| w.finished && self.shown.iter().any(|i| id(i) == Some(*k)))
            }
            _ => false,
        };
        for (id, w) in saved {
            self.save(Mark::Watch(id, w));
        }
        for id in std::mem::take(&mut self.heat_unsaved) {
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
        if self.screen == Screen::Split || self.pip.is_some() {
            self.note_video_places();
        }
        self.save_watch();
    }

    /// Takes note of where each video is now, as the next tick would. For
    /// leaving the player, quitting or the save on the timer, which cannot wait
    /// for that tick.
    pub(crate) fn note_video_places(&mut self) {
        if self.private {
            return;
        }
        let now = now_secs();
        for p in &mut self.panes {
            let Some((pos, dur, _)) = p.video.as_ref().map(|v| v.status()) else { continue };
            self.watch_unsaved.extend(note_place(&mut self.lib, &mut self.dropped_places, p, (pos, dur), now));
        }
        self.note_book_pages(now);
    }

    /// Takes note of the page each open book is at, to open it there next time.
    /// Returns whether anything changed, which the library's tiles may show.
    ///
    /// A book counts only once its remembered page was applied, so that page is
    /// not lost before it shows.
    pub(crate) fn note_book_pages(&mut self, now: i64) -> bool {
        if self.private {
            return false;
        }
        let mut noted = false;
        for ix in 0..self.panes.len() {
            let p = &self.panes[ix];
            let (Some(book), Some(l)) = (&p.book, p.layout) else { continue };
            if !p.resumed || p.opened_private {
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
            let (page, n) = (p.orig_page(page), p.orig_count());
            if still_dropped(&mut self.dropped_places, self.lib.entries.get(b).map(|e| e.id), page as f64) {
                continue;
            }
            self.panes[ix].end_seen &= read;
            let finished = read && !self.panes[ix].end_seen && self.last_page_shows(ix);
            let last = if read { page } else { usize::MAX };
            if self.panes[ix].noted_page.replace((page, read, finished)) == Some((page, read, finished)) {
                continue;
            }
            if let Some((id, w)) = self.lib.record_page(b, page, n, last, finished, now) {
                self.watch_unsaved.insert(id, w);
                noted = true;
            }
        }
        noted
    }

    /// Whether the last pages of the book in pane `ix`, which it is at, are on
    /// screen, all of them. One that cannot be read is not.
    fn last_page_shows(&self, ix: usize) -> bool {
        let p = &self.panes[ix];
        if p.layout.is_some_and(|l| l.vertical) {
            let last = p.book.as_ref().and_then(|b| {
                let page = b.own_pages().get(b.own_page(b.len().checked_sub(1)?))?;
                Some(self.lib.path(b.entry)?.join(page))
            });
            return last.is_some_and(|last| p.strip.iter().any(|s| s.path == last));
        }
        p.on_screen() && p.error.is_none() && !p.page_missing
    }

    pub(crate) fn set_rating(&mut self, i: usize, stars: u8, cx: &mut Context<Self>) {
        let Some((id, stars)) = self.lib.set_rating(i, stars) else { return };
        for raw in self.raws_with(i) {
            if let Some((raw, stars)) = self.lib.set_rating(raw, stars) {
                self.save(Mark::Rating(raw, stars));
            }
        }
        if self.scope == Scope::Rated {
            self.recompute_keeping_place();
        }
        self.save(Mark::Rating(id, stars));
        self.narrowed_stale = true;
        cx.notify();
    }

    /// The RAW files of the JPEG at `i` while they are one tile. What is marked
    /// is the photo, so it goes to all of them.
    fn raws_with(&self, i: usize) -> Vec<usize> {
        if self.settings.raw_with_jpeg { self.lib.raws_beside(i) } else { Vec::new() }
    }

    /// Keeps the A-B loop of the video in pane `ix` with its file, as its marks
    /// are now. One over the whole video is none. Nothing is kept in private
    /// mode.
    pub(crate) fn keep_loop(&mut self, ix: usize) {
        let Some(p) = self.panes.get(ix) else { return };
        let Some(i) = p.current().filter(|&i| !self.private && !p.opened_private && plays_listed(&self.lib, p, i))
        else {
            return;
        };
        // Nothing was dragged yet, and any loop looks like the whole of it.
        if p.video_length() <= 0.0 {
            return;
        }
        let ab = p.ab_marks().filter(|&ab| !p.is_whole(ab));
        if let Some(id) = self.lib.set_loop(i, ab) {
            self.save(Mark::Loop(id, ab));
        }
    }

    /// The file that stars and favorites given in pane `ix` go to, which is the
    /// one on screen.
    ///
    /// None while the item stepped to has not shown yet. A key pressed then
    /// would mark a file not seen.
    pub(crate) fn mark_target(&self, ix: usize) -> Option<usize> {
        // Of a pair whose first picture cannot be read, only the other shows.
        let seen = |p: &&crate::pane::Pane| p.book.is_some() || !p.first_missing;
        self.mark_ready(ix).then(|| self.panes.get(ix).filter(seen)?.current()).flatten()
    }

    /// Starts the one writer of what the user marks or sets: stars, favorites,
    /// hidden files, where videos stopped, turns, bookmarks, book views and
    /// what was opened last.
    ///
    /// It saves them one after another in the order they were made, so a quick
    /// change of mind ends with the last one saved. A save that fails says so
    /// in the status bar instead of going unnoticed.
    pub(super) fn start_marks(
        db_path: PathBuf,
        cx: &mut Context<Self>,
    ) -> async_channel::Sender<(Mark, Option<PathBuf>)> {
        let (tx, rx) = async_channel::unbounded::<(Mark, Option<PathBuf>)>();
        let (err_tx, err_rx) = async_channel::unbounded::<String>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        cx.background_executor()
            .spawn(async move {
                let _done = done_tx;
                let mut conn: Option<rusqlite::Connection> = None;
                while let Ok((mark, file)) = rx.recv().await {
                    let saved = (|| -> anyhow::Result<()> {
                        if conn.is_none() {
                            conn = Some(db::open(&db_path)?);
                        }
                        let c = conn.as_ref().expect("opened above");
                        // Another rosier may have taken the file out of the
                        // library, and its number may be another's now.
                        if let (Some(id), Some(file)) = (mark.id(), &file)
                            && db::is_another(c, id, file)?
                        {
                            return Ok(());
                        }
                        match mark {
                            Mark::Rating(id, stars) => db::set_rating(c, id, stars),
                            Mark::Favorite(id, on) => db::set_favorite(c, id, on),
                            Mark::Hidden(id, on) => db::set_hidden_item(c, id, on),
                            Mark::Watch(id, w) => db::set_position(c, id, &w),
                            Mark::Unfinished(id) => db::set_unfinished(c, id),
                            Mark::Heat(id, bins) => db::set_heat(c, id, &bins),
                            Mark::Loop(id, ab) => db::set_loop(c, id, ab),
                            Mark::Turn(path, q) => db::set_turn(c, &path, q),
                            Mark::Bookmarks(path, changes) => {
                                changes.into_iter().try_for_each(|(k, on)| db::set_bookmark(c, &path, k, on))
                            }
                            Mark::Shift(path, was, now) => db::change_shift(c, &path, &was, &now),
                            Mark::Layout(path, bits) => db::set_layout(c, &path, bits),
                            Mark::Crop(path, crop) => db::set_crop(c, &path, crop),
                            Mark::Recent(path, at) => db::set_recent(c, &path, at),
                            Mark::ForgetPrivate(dirs) => dirs.iter().try_for_each(|d| db::forget_private_source(c, d)),
                            Mark::ForgetPrompts => db::forget_prompts(c),
                            Mark::Saved(tell) => {
                                let _ = tell.try_send(());
                                Ok(())
                            }
                        }
                    })();
                    if let Err(e) = saved {
                        // Also on stderr: a save made while quitting has no
                        // status bar left to show it.
                        eprintln!("saving to the library failed: {e:#}");
                        // Opened again for the next one: the database may
                        // have been busy, or moved.
                        conn = None;
                        let _ = err_tx.send(format!("{e:#}")).await;
                    }
                }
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
        cx.on_app_quit(|this, _| {
            this.save_video_places();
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
        // (Not in tests: their background tasks only run between steps.)
        let marks = tx.clone();
        #[cfg(not(test))]
        {
            let app: &mut gpui::App = cx;
            app.on_app_quit(move |_| {
                marks.close();
                let _ = done_rx.recv_timeout(std::time::Duration::from_secs(5));
                async {}
            })
            .detach();
        }
        #[cfg(test)]
        let _ = (marks, done_rx);
        tx
    }

    /// Says that a save failed, in the library's status bar and over the
    /// viewer.
    pub(super) fn save_failed(&mut self, note: String, cx: &mut Context<Self>) {
        self.save_error = Some(note.clone());
        self.flash_note(note.clone(), cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTE_SHOWN).await;
            let _ = this.update(cx, |this, cx| {
                if this.save_error.as_ref() == Some(&note) {
                    this.save_error = None;
                    cx.notify();
                }
            });
        })
        .detach();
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
        let id = mark.id();
        let keep = match &mark {
            _ if id.is_some() => id.is_some_and(crate::library::kept),
            Mark::Turn(p, _)
            | Mark::Bookmarks(p, _)
            | Mark::Shift(p, ..)
            | Mark::Layout(p, _)
            | Mark::Crop(p, _)
            | Mark::Recent(p, _) => held(p),
            _ => true,
        };
        if keep {
            let file = id.and_then(|id| self.lib.path_of(id)).map(PathBuf::from);
            let _ = self.marks.try_send((mark, file));
        }
    }

    /// Tells once all given to be saved until now is.
    pub(crate) fn saved(&self) -> async_channel::Receiver<()> {
        let (tell, told) = async_channel::bounded(1);
        self.save(Mark::Saved(tell));
        told
    }

    pub(crate) fn toggle_favorite(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, on)) = self.lib.toggle_favorite(i) else { return };
        // Saved in the order they were added, which is the list's own.
        self.save(Mark::Favorite(id, on));
        for raw in self.raws_with(i) {
            if self.lib.is_favorite(raw) != on
                && let Some((raw, on)) = self.lib.toggle_favorite(raw)
            {
                self.save(Mark::Favorite(raw, on));
            }
        }
        if self.scope == Scope::Favorites {
            self.recompute_keeping_place();
        }
        self.narrowed_stale = true;
        let entry_kind = self.lib.entries.get(i).map(|e| e.kind);
        let joins = |p: &crate::pane::Pane| entry_kind.is_some_and(|kind| p.kinds.takes(kind));
        if on && crate::library::kept(id) {
            for aside in self.set_aside.values_mut().filter(|a| joins(&a.pane)) {
                aside.made_favorite(i);
            }
        }
        for ix in 0..self.panes.len() {
            if self.panes[ix].source == Some(PaneSource::Favorites) {
                let cur = self.current_path(&self.panes[ix]);
                // Opened from the grid, the pane keeps the grid's filter and
                // order: a favorite taken out leaves it, one put back comes
                // last, as it does in the favorites.
                let kept = self.panes[ix].listed.then(|| {
                    let pane = &self.panes[ix];
                    let mut keep: Vec<usize> =
                        pane.items.iter().copied().filter(|&k| self.lib.is_favorite(k)).collect();
                    // Not a file only looked at, which the favorites leave out.
                    if on && crate::library::kept(id) && joins(pane) && !keep.contains(&i) {
                        keep.push(i);
                    }
                    keep
                });
                let same = self.panes[ix].items.iter().map(|&i| (i, i)).collect();
                let pair = self.pair_shown(ix);
                if self.refresh_pane_items(ix, cur, None, kept, &same) {
                    self.panes[ix].shown = None;
                    self.load_current(ix, cx);
                } else {
                    self.pair_again(ix, pair, cx);
                }
                // The last favorite taken out: nothing is left to show, and
                // its picture does not stay on as if still listed.
                if self.panes[ix].items.is_empty() {
                    drop_images(self.panes[ix].clear(), cx);
                }
            }
        }
        if self.screen == Screen::Split && self.panes.iter().all(|p| p.current().is_none()) {
            self.go_browse(None, cx);
        }
        cx.notify();
    }

    /// Hides tile `i` from the library, or shows it again. The tile stays
    /// where it is until the grid changes list.
    pub(crate) fn toggle_hidden(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, on)) = self.lib.toggle_hidden(i) else { return };
        self.save(Mark::Hidden(id, on));
        // A pane it was asked for in while hidden has it as any other now.
        let path = self.lib.path(i).filter(|_| crate::library::kept(id));
        let panes = self.panes.iter_mut().chain(self.set_aside.values_mut().map(|a| &mut a.pane));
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
        self.narrowed_stale = true;
        cx.notify();
    }

    /// Hides all that the tile of entry `i` stands for, or shows it again.
    pub(crate) fn toggle_tile_hidden(&mut self, i: usize, cx: &mut Context<Self>) {
        let hide = !self.lib.is_hidden(i);
        for k in self.stacks.opened(&[i]) {
            if self.lib.is_hidden(k) != hide {
                self.toggle_hidden(k, cx);
            }
        }
    }

    /// Shows entry `i` again if it is hidden, and nothing with it.
    pub(crate) fn show_again(&mut self, i: usize) {
        if self.lib.is_hidden(i)
            && let Some((id, on)) = self.lib.toggle_hidden(i)
        {
            self.save(Mark::Hidden(id, on));
        }
    }

    /// Takes entry `i` off Continue watching (its button on the tile). The list
    /// shows without it at once.
    pub(crate) fn drop_from_continue(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, w)) = self.lib.forget_place(i) else { return };
        self.watch_unsaved.remove(&id);
        self.narrowed_stale = true;
        // Where the panes holding it stand, so none of those places is noted again.
        for p in self.panes.iter_mut().filter(|p| p.current() == Some(i)) {
            p.quiet_at = p.video.as_ref().map(|v| v.status().0);
        }
        let book = self.panes.iter().find(|p| p.book.as_ref().is_some_and(|b| b.entry == i));
        if let Some(p) = book {
            self.dropped_places.insert(id, p.orig_page(p.page) as f64);
        }
        for aside in self.set_aside.values_mut() {
            aside.dropped(i);
        }
        self.save(Mark::Watch(id, w));
        if self.scope == Scope::Continue {
            self.reshow();
        }
        cx.notify();
    }

    /// Takes the mark of a finished video or book off file `i`. The panes
    /// that show it do not put it back until another part of it is seen
    /// there, or it is opened again.
    pub(crate) fn unfinish(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, w)) = self.lib.unfinish(i) else { return };
        self.watch_unsaved.remove(&id);
        self.narrowed_stale = true;
        for p in
            self.panes.iter_mut().filter(|p| p.current() == Some(i) || p.book.as_ref().is_some_and(|b| b.entry == i))
        {
            p.end_seen = true;
        }
        self.save(Mark::Watch(id, w));
        self.save(Mark::Unfinished(id));
        if self.scope == Scope::Unfinished {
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
        let db_path = self.db_path.clone();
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
                        this.sync_note = Some(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]));
                    }
                }
                this.load_library(Vec::new(), cx);
            });
        })
        .detach();
    }

    /// Hides a folder inside a source from the library, or shows it again.
    pub(crate) fn set_hidden(&mut self, path: PathBuf, hidden: bool, cx: &mut Context<Self>) {
        if hidden && matches!(&self.scope, Scope::Folder(p) if p.starts_with(&path)) {
            self.scope = Scope::All;
        }
        self.change_db(move |conn| db::set_excluded(conn, &path, hidden), |_, ()| (), cx);
    }
}
