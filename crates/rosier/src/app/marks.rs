//! What the user marks and where they stop. Stars, favorites, hidden files, the
//! place in a video and the page of a book are saved in the order given.

use crate::app::Base;
use crate::browser::Browser;
use crate::prefs::Settings;
use std::path::PathBuf;

use gpui::Context;

use super::{Order, Rosier, Screen};
use crate::entries::EntryIx;
use crate::jobs;
use crate::library::{Library, Marked, Scope};
use crate::{db, i18n};

/// How long until the saves that failed are tried again.
const SAVE_AGAIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether the video pane `p` plays is still the file entry `i` lists, so where
/// it is in it can be kept for that file.
///
/// When the file was written over (a new export under its name), the old one
/// plays on and its place is not the new file's.
pub(crate) fn plays_listed(lib: &Library, p: &crate::pane::Pane, i: EntryIx) -> bool {
    match (&p.play.video_of, lib.entries().get(i)) {
        (Some(was), Some(now)) => was.path == now.path && was.same_version(now),
        _ => true,
    }
}

/// Whether entry `i` is in pane `p` only to be compared, or for scenes of it. Where
/// it was left stays as it is.
pub(crate) fn only_looked_into(lib: &Library, p: &crate::pane::Pane, i: EntryIx) -> bool {
    p.play.reel.is_some() || lib.path(i).is_some_and(|path| p.reading.compared.as_ref().is_some_and(|c| c.is_of(path)))
}

impl Browser {
    /// The RAW files of the JPEG at `i` while they are one tile. What is marked
    /// is the photo, so it goes to all of them. A search that finds the JPEG alone is for
    /// that file.
    pub(crate) fn raws_with(&self, lib: &Library, settings: &Settings, i: EntryIx) -> Vec<EntryIx> {
        let alone =
            !self.listing().query.is_empty() && !self.tiles.has_raw(i) && self.tiles.listed_tile_of(i).is_some();
        if settings.raw_with_jpeg && !alone { lib.raws_beside(i) } else { Vec::new() }
    }
}

impl Rosier {
    /// Gives the writer the places and watched parts not saved yet, after the
    /// stars and favorites given before them.
    ///
    /// A save that fails says so like theirs. Returns whether the grid lists
    /// them in a new order.
    pub(crate) fn save_watch(&mut self) -> bool {
        let (saved, watched) = self.base.saver.take_places();
        if saved.is_empty() && watched.is_empty() {
            return false;
        }
        // Not finished loses the files seen to their end, and the places in
        // the others change nothing in it.
        let listed = match &self.browser.listing().scope {
            Scope::Continue => true,
            Scope::Unfinished => {
                let id = |&i: &EntryIx| self.base.lib.entries().get(i).map(|e| e.id);
                saved.iter().any(|(k, w)| w.finished && self.browser.tiles.shown().iter().any(|i| id(i) == Some(*k)))
            }
            _ => false,
        };
        for (id, w) in saved {
            self.marked(self.base.lib.place_to_save(id, w));
        }
        for id in watched {
            if let Some(heat) = self.base.lib.heat_to_save(id) {
                self.marked(heat);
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
        if self.base.screen == Screen::Split || self.viewer.pip.is_open() {
            self.viewer.panes.note_video_places(&mut self.base);
        }
        self.save_watch();
    }

    pub(crate) fn set_rating(&mut self, i: EntryIx, stars: u8, cx: &mut Context<Self>) {
        self.set_ratings(&[i], stars, cx);
    }

    /// Gives all of `files` `stars`, and the list its order once after.
    pub(crate) fn set_ratings(&mut self, files: &[EntryIx], stars: u8, cx: &mut Context<Self>) {
        let mut rated = false;
        for &i in files {
            let Some(marked) = self.base.lib.set_rating(i, stars) else { continue };
            rated = true;
            self.marked(marked);
            for raw in self.browser.raws_with(&self.base.lib, &self.base.settings, i) {
                if let Some(marked) = self.base.lib.set_rating(raw, stars) {
                    self.marked(marked);
                }
            }
        }
        if !rated {
            return;
        }
        if self.browser.listing().scope == Scope::Rated {
            self.recompute_keeping_place();
            self.browser.count_again();
        }
        cx.notify();
    }

    /// Keeps the A-B loop of the video in pane `ix` with its file, as its marks
    /// are now. One over the whole video is none. Nothing is kept in private
    /// mode.
    pub(crate) fn keep_loop(&mut self, ix: usize) {
        let Some(p) = self.viewer.panes.get(ix) else { return };
        let Some(i) = p
            .current()
            .filter(|&i| !self.base.saver.private() && !p.opened_private && plays_listed(&self.base.lib, p, i))
        else {
            return;
        };
        // Nothing was dragged yet, and any loop looks like the whole of it.
        if p.play.video_length() <= 0.0 {
            return;
        }
        let ab = p.play.ab_marks().filter(|&ab| !p.play.is_whole(ab));
        self.give_loop(i, ab);
    }

    /// Keeps `ab` as the loop of the video at entry `i`, or that it has none.
    pub(crate) fn give_loop(&mut self, i: EntryIx, ab: Option<(f64, f64)>) {
        if let Some(marked) = self.base.lib.set_loop(i, ab) {
            self.marked(marked);
        }
    }

    /// Starts the one writer of what the user marks or sets: stars, favorites,
    /// hidden files, where videos stopped, turns, bookmarks, book views and
    /// what was opened last.
    ///
    /// It saves them one after another in the order they were made, so a quick
    /// change of mind ends with the last one saved. A save that fails says so
    /// in the status bar instead of going unnoticed, and is tried again while the
    /// database is only out of reach (see `Writer`).
    pub(crate) fn start_marks(db_path: PathBuf, cx: &mut Context<Self>) -> async_channel::Sender<Order> {
        let (tx, rx) = async_channel::unbounded::<Order>();
        let (err_tx, err_rx) = async_channel::unbounded::<String>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let timer = cx.background_executor().clone();
        // Not another sender to keep the channel open.
        let again = tx.downgrade();
        cx.background_executor()
            .spawn(async move {
                let _done = done_tx;
                let mut writer = crate::saver::Writer::new(db_path);
                let mut asked = false;
                while let Ok(given) = rx.recv().await {
                    let by_itself = matches!(given, Order::Again);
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
                                    let _ = tx.try_send(Order::Again);
                                }
                            })
                            .detach();
                    }
                }
                writer.save();
            })
            .detach();
        jobs::listen(cx, err_rx, |this: &mut Self, error, cx| {
            this.base.save_failed(i18n::tf("status.save_error", &[("error", error)]), cx);
            true
        });
        // Where the videos are now, given before the writer stops: here
        // while the view lives, or from `Drop` where the window went first
        // (closed from the system, as on Windows).
        cx.on_app_quit(|this, cx| {
            this.save_video_places();
            this.boards.flush_at_quit(&mut this.base, cx);
            // The session too: it is written every second, and a change
            // made just before quitting (the file shown, the split) was lost.
            this.save_session();
            this.browser.tagging.forget_private_sources(&mut this.base);
            this.base.forget_prompts_at_quit();
            rosier_media::loose_page::forget_ours();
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

    /// Sends a change of the library on, to be saved and to the parts that list what it is about.
    pub(crate) fn marked(&mut self, marked: Marked) {
        self.browser.marked(&marked);
        self.boards.gallery.marked(&marked);
        self.base.saver.save(marked);
    }

    /// Makes `mark` without the library having it, as if another rosier had.
    #[cfg(test)]
    pub(crate) fn save(&mut self, mark: crate::library::Mark) {
        self.marked(self.base.lib.as_marked(mark));
    }

    pub(crate) fn toggle_favorite(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        self.set_favorites(&[i], !self.base.lib.is_favorite(i), cx);
    }

    /// Makes all of `files` favorites, or takes them out.
    pub(crate) fn set_favorites(&mut self, files: &[EntryIx], on: bool, cx: &mut Context<Self>) {
        let (mut changed, mut joining) = (false, Vec::new());
        for &i in files {
            let Some(marked) = self.base.lib.set_favorite(i, on) else { continue };
            // Not a file only looked at, nor a hidden one, which the favorites leave out.
            if on && marked.lasts() && !self.base.lib.is_hidden(i) {
                joining.push(i);
            }
            changed = true;
            // Saved in the order they were added, which is the list's own.
            self.marked(marked);
            for raw in self.browser.raws_with(&self.base.lib, &self.base.settings, i) {
                if let Some(marked) = self.base.lib.set_favorite(raw, on) {
                    self.marked(marked);
                }
            }
        }
        if !changed {
            return;
        }
        if self.browser.listing().scope == Scope::Favorites {
            self.recompute_keeping_place();
            self.browser.count_again();
        }
        self.panes_take_favorites(&joining, cx);
        if self.base.screen == Screen::Split && self.viewer.panes.iter().all(|p| p.current().is_none()) {
            self.go_browse(None, cx);
        }
        cx.notify();
    }

    /// Hides tile `i` from the library, or shows it again. The tile stays
    /// where it is until the grid changes list.
    pub(crate) fn toggle_hidden(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        let Some(marked) = self.base.lib.toggle_hidden(i) else { return };
        // A pane it was asked for in while hidden has it as any other now.
        let path = self.base.lib.path(i).filter(|_| marked.lasts());
        for p in self.viewer.panes.all_mut().filter(|p| path.is_some() && p.asked.as_deref() == path) {
            p.list_mut().no_longer_asked();
        }
        self.marked(marked);
        let on = self.base.lib.is_hidden(i);
        for raw in self.browser.raws_with(&self.base.lib, &self.base.settings, i) {
            if self.base.lib.is_hidden(raw) != on
                && let Some(marked) = self.base.lib.toggle_hidden(raw)
            {
                self.marked(marked);
            }
        }
        cx.notify();
    }

    /// Hides all that the tile of entry `i` stands for, or shows it again.
    pub(crate) fn toggle_tile_hidden(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        self.set_tiles_hidden(&[i], !self.base.lib.is_hidden(i), cx);
    }

    /// Hides all that `tiles` stand for, or shows it again.
    pub(crate) fn set_tiles_hidden(&mut self, tiles: &[EntryIx], hide: bool, cx: &mut Context<Self>) {
        for k in self.browser.tiles.files_of(tiles) {
            if self.base.lib.is_hidden(k) != hide {
                self.toggle_hidden(k, cx);
            }
        }
    }

    /// Shows entry `i` again if it is hidden, and nothing with it.
    pub(crate) fn show_again(&mut self, i: EntryIx) {
        if self.base.lib.is_hidden(i)
            && let Some(marked) = self.base.lib.toggle_hidden(i)
        {
            self.marked(marked);
        }
    }

    /// Takes entry `i` off Continue watching (its button on the tile). The list
    /// shows without it at once.
    pub(crate) fn drop_from_continue(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        let Some((id, mut w)) = self.base.lib.forget_place(i) else { return };
        w.finished = self.base.saver.take_place(id).is_some_and(|w| w.finished);
        if let Some(at) = self.viewer.panes.leaves_continue(&self.base.lib, i) {
            self.base.saver.dropped_at(id, at);
        }
        self.marked(self.base.lib.place_to_save(id, w));
        if self.browser.listing().scope == Scope::Continue {
            self.reshow();
        }
        cx.notify();
    }

    /// Takes the mark of a finished video or book off file `i`. The panes
    /// that show it do not put it back until another part of it is seen
    /// there, or it is opened again.
    pub(crate) fn unfinish(&mut self, i: EntryIx, cx: &mut Context<Self>) {
        let Some((unfinished, w)) = self.base.lib.unfinish(i) else { return };
        let id = self.base.lib.entries()[i].id;
        // Only a place not saved yet. Another rosier may have saved a later one.
        if self.base.saver.take_place(id).is_some() {
            self.marked(self.base.lib.place_to_save(id, w));
        }
        self.marked(unfinished);
        self.viewer.panes.end_of_file_was_seen(i);
        if self.browser.listing().scope == Scope::Unfinished {
            self.reshow();
        }
        cx.notify();
    }
}

impl Base {
    /// Says that a save failed, in the library's status bar and over the
    /// viewer.
    pub(crate) fn save_failed(&mut self, note: String, cx: &mut Context<crate::app::Rosier>) {
        self.show_a_while(|base| base.saver.save_error_mut(), note.clone(), cx);
        self.flash_note(note, cx);
    }
}

impl Base {
    /// Runs `change` on the database in the background, then reloads.
    pub(crate) fn change_db<T: Send + 'static>(
        &mut self,
        change: impl FnOnce(&rusqlite::Connection) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut crate::app::Rosier, T) + 'static,
        cx: &mut Context<crate::app::Rosier>,
    ) {
        let db_path = self.saver.db_path().clone();
        // After the marks made before it. Saved later, one would be back for a
        // folder that was taken out.
        let saved = self.saver.saved();
        let change = async move {
            let _ = saved.recv().await;
            change(&db::open(&db_path)?)
        };
        jobs::run(cx, change, |this: &mut crate::app::Rosier, res, cx| {
            match res {
                Ok(told) => done(this, told),
                Err(e) => {
                    this.base.ingest.say(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]));
                }
            }
            this.load_library(Vec::new(), cx);
        });
    }
}

impl Browser {
    /// Hides a folder inside a source from the library, or shows it again.
    pub(crate) fn set_hidden(
        &mut self,
        base: &mut Base,
        path: PathBuf,
        hidden: bool,
        cx: &mut Context<crate::app::Rosier>,
    ) {
        if hidden && matches!(&self.listing().scope, Scope::Folder(p) if p.starts_with(&path)) {
            self.list(Scope::All);
            base.lib.marks.settle_hidden();
        }
        base.change_db(move |conn| db::set_excluded(conn, &path, hidden), |_, ()| (), cx);
    }
}
