//! What the user marks and where they stop. Stars, favorites, hidden files, the
//! place in a video and the page of a book are saved in the order given.

use crate::app::Base;
use crate::both::Marker;
use crate::browser::Browser;
use crate::prefs::Settings;
use crate::saver::UpTo;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::Context;

use super::{Order, Rosier};
use crate::entries::EntryIx;
use crate::features::{Favorites, On, Stars};
use crate::jobs;
use crate::library::{Library, Marked, Scope};
use crate::{db, i18n};

/// How long until the saves that failed are tried again.
const SAVE_AGAIN: std::time::Duration = std::time::Duration::from_secs(5);

/// How long the last saves may wait for a database another program holds, as rosier quits.
const SAVE_AT_QUIT: std::time::Duration = std::time::Duration::from_millis(4500);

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
    /// Saves where the videos are, if they show (the player, or picture in
    /// picture), as rosier quits or the window closes.
    ///
    /// In the library they were saved on the way out. Taking their place again
    /// would put back an older one than another rosier may have saved since.
    pub(crate) fn save_video_places(&mut self) {
        if self.viewer.panes_show(&self.base.nav) {
            self.viewer.panes.note_video_places(&mut self.base.lib, &mut self.base.record);
        }
        self.browser.save_watch(&mut self.base);
    }
}

impl Base {
    /// Has what the library just changed saved, and counted for those that list it.
    pub(crate) fn keep(&mut self, marked: impl IntoIterator<Item = Marked>) {
        self.record.keep(&self.lib, marked, self.ingest.reads_library());
    }

    /// A read of the database ends. What was saved meanwhile is no longer given to the next.
    pub(crate) fn end_read(&mut self) {
        self.ingest.end_read();
        self.let_go_of_saved();
    }

    /// Lets go of the marks saved, which no read under way still needs.
    fn let_go_of_saved(&mut self) {
        self.record.let_go_of_saved(self.ingest.reads_library());
    }

    /// Makes `mark` without the library having it, as if another rosier had.
    #[cfg(test)]
    pub(crate) fn save(&mut self, mark: crate::library::Mark) {
        let marked = self.lib.as_marked(mark);
        self.keep([marked]);
    }
}

/// Runs `change` on the database in the background, then reloads.
pub(crate) fn change_db<T: Send + 'static>(
    home: &crate::home::Home,
    record: &crate::record::Record,
    change: impl FnOnce(&rusqlite::Connection) -> anyhow::Result<T> + Send + 'static,
    done: impl FnOnce(&mut crate::app::Rosier, T) + 'static,
    cx: &mut Context<crate::app::Rosier>,
) {
    let db_path = home.db().to_path_buf();
    // After the marks made before it. Saved later, one would be back for a
    // folder that was taken out.
    let saved = record.saver().saved();
    let change = async move {
        crate::saver::all_saved(saved.recv().await)?;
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
            self.list(Scope::All, base.settings.features());
            base.lib.settle_hidden();
        }
        change_db(&base.home, &base.record, move |conn| db::set_excluded(conn, &path, hidden), |_, ()| (), cx);
    }
}

impl Browser {
    /// Gives the writer the places and watched parts not saved yet, after the
    /// stars and favorites given before them.
    ///
    /// A save that fails says so like theirs. Returns whether the grid lists
    /// them in a new order.
    pub(crate) fn save_watch(&mut self, base: &mut Base) -> bool {
        let (saved, watched) = base.record.take_places();
        if saved.is_empty() && watched.is_empty() {
            return false;
        }
        // Not finished loses the files seen to their end, and the places in
        // the others change nothing in it.
        let listed = match &self.listing().scope {
            Scope::Continue => true,
            Scope::Unfinished => {
                let id = |&i: &EntryIx| base.lib.entries().get(i).map(|e| e.id);
                saved
                    .iter()
                    .any(|(k, place)| place.watch().finished && self.tiles.shown().iter().any(|i| id(i) == Some(*k)))
            }
            _ => false,
        };
        base.keep(saved.into_values().map(Marked::from));
        for (id, of) in watched {
            let heat = base.lib.heat_to_save(id, of);
            base.keep(heat);
        }
        if listed {
            self.reshow(&base.lib, &base.settings, &mut base.record, &mut base.tagging);
        }
        listed
    }

    pub(crate) fn set_rating(
        &mut self,
        on: On<Stars>,
        base: &mut Base,
        i: EntryIx,
        stars: u8,
        cx: &mut Context<crate::app::Rosier>,
    ) {
        self.set_ratings(on, base, &[i], stars, cx);
    }

    /// Gives all of `files` `stars`, and the list its order once after.
    pub(crate) fn set_ratings(
        &mut self,
        _: On<Stars>,
        base: &mut Base,
        files: &[EntryIx],
        stars: u8,
        cx: &mut Context<crate::app::Rosier>,
    ) {
        self.rate_again(base, files, stars, cx);
    }

    /// Gives `files` the `stars` they had before, as the library takes them in. Also with the
    /// stars turned off, as what files have stays.
    pub(crate) fn rate_again(
        &mut self,
        base: &mut Base,
        files: &[EntryIx],
        stars: u8,
        cx: &mut Context<crate::app::Rosier>,
    ) {
        let mut rated = false;
        for &i in files {
            let Some(marked) = base.lib.set_rating(i, stars) else { continue };
            rated = true;
            base.keep([marked]);
            for raw in self.raws_with(&base.lib, &base.settings, i) {
                let marked = base.lib.set_rating(raw, stars);
                base.keep(marked);
            }
        }
        if !rated {
            return;
        }
        if self.listing().scope == Scope::Rated {
            self.recompute_keeping_place(&base.lib, &base.settings, &mut base.record, &mut base.tagging);
            self.count_again();
        }
        cx.notify();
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
pub(crate) fn start_marks(
    db_path: PathBuf,
    cx: &mut Context<crate::app::Rosier>,
) -> (async_channel::Sender<Order>, Arc<UpTo>) {
    let (tx, rx) = async_channel::unbounded::<Order>();
    let mut writer = crate::saver::Writer::new(db_path);
    let saved = writer.saved();
    let (err_tx, err_rx) = async_channel::unbounded::<String>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let timer = cx.background_executor().clone();
    // Not another sender to keep the channel open.
    let again = tx.downgrade();
    cx.background_executor()
        .spawn(async move {
            let _done = done_tx;
            let mut asked = false;
            while let Ok(given) = rx.recv().await {
                // Quitting closed the channel. What it gave last waits for a database another
                // program holds no longer than quitting does, from now on.
                if rx.is_closed() {
                    writer.quit_by(std::time::Instant::now() + SAVE_AT_QUIT);
                }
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
            // Before quitting waits no longer (see `wait_at_quit`).
            writer.finish(std::time::Instant::now() + SAVE_AT_QUIT);
        })
        .detach();
    jobs::listen(cx, err_rx, |this: &mut crate::app::Rosier, error, cx| {
        let note = i18n::tf("status.save_error", &[("error", error)]);
        crate::app::save_failed(&mut this.base.record, &mut this.base.ingest, note, cx);
        true
    });
    // Where the videos are now, given before the writer stops: here
    // while the view lives, or from `Drop` where the window went first
    // (closed from the system, as on Windows).
    cx.on_app_quit(|this, cx| {
        this.save_video_places();
        this.boards.flush_at_quit(&mut this.base.ingest, &this.base.record, &mut this.base.undo, cx);
        // The session too: it is written every second, and a change
        // made just before quitting (the file shown, the split) was lost.
        this.save_session();
        this.base.record.saver().finish_session();
        this.base.record.forget_private_sources();
        this.base.ingest.forget_prompts_at_quit(&this.base.settings, &this.base.record);
        rosier_media::loose_page::forget_ours();
        async {}
    })
    .detach();
    // Quitting then waits for what was given to be saved (a few seconds
    // at most, for a database another program keeps busy). Registered
    // after the one above, so it runs after it; and on the app, not the
    // view, so it runs even when the view is gone.
    super::wait_at_quit(tx.clone(), done_rx, cx);
    (tx, saved)
}

impl Marker<'_> {
    pub(crate) fn toggle_favorite(&mut self, on: On<Favorites>, i: EntryIx, cx: &mut Context<Rosier>) {
        self.set_favorites(on, &[i], !self.base.lib.is_favorite(i), cx);
    }

    /// Makes all of `files` favorites, or takes them out.
    pub(crate) fn set_favorites(&mut self, _: On<Favorites>, files: &[EntryIx], on: bool, cx: &mut Context<Rosier>) {
        self.favor_again(files, on, cx);
    }

    /// Makes `files` favorites as they were before, as the library takes them in. Also with the
    /// hearts turned off, as what files have stays.
    pub(crate) fn favor_again(&mut self, files: &[EntryIx], on: bool, cx: &mut Context<Rosier>) {
        let with = |&i: &EntryIx| (i, self.browser.raws_with(&self.base.lib, &self.base.settings, i));
        let files: Vec<_> = files.iter().map(with).collect();
        let mut changed = crate::flows::lists::favorites(&mut self.base.lib, &files, on);
        if changed.marked.is_empty() {
            return;
        }
        self.base.keep(std::mem::take(&mut changed.marked));
        let mut just = None;
        if self.browser.listing().scope == Scope::Favorites {
            just = Some(self.browser.recompute_keeping_place(
                &self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &mut self.base.tagging,
            ));
            self.browser.count_again();
        }
        self.queues().take_favorites(&changed, just, cx);
        if self.base.nav.in_player() && self.viewer.panes.iter().all(|p| p.current().is_none()) {
            self.screens().browse(None, cx);
        }
        cx.notify();
    }

    /// Hides tile `i` from the library, or shows it again. The tile stays
    /// where it is until the grid changes list.
    pub(crate) fn toggle_hidden(&mut self, i: EntryIx, cx: &mut Context<Rosier>) {
        let with = self.browser.raws_with(&self.base.lib, &self.base.settings, i);
        let marked = crate::flows::hide::toggle(&mut self.base.lib, &mut self.viewer.panes, i, &with);
        self.base.keep(marked);
        cx.notify();
    }

    /// Hides all that the tile of entry `i` stands for, or shows it again.
    pub(crate) fn toggle_tile_hidden(&mut self, i: EntryIx, cx: &mut Context<Rosier>) {
        self.set_tiles_hidden(&[i], !self.base.lib.is_hidden(i), cx);
    }

    /// Hides all that `tiles` stand for, or shows it again.
    pub(crate) fn set_tiles_hidden(&mut self, tiles: &[EntryIx], hide: bool, cx: &mut Context<Rosier>) {
        for k in self.browser.tiles.files_of(tiles) {
            if self.base.lib.is_hidden(k) != hide {
                self.toggle_hidden(k, cx);
            }
        }
    }

    /// Takes entry `i` off Continue watching (its button on the tile). The list
    /// shows without it at once.
    pub(crate) fn drop_from_continue(&mut self, i: EntryIx, cx: &mut Context<Rosier>) {
        let Some(place) = self.base.lib.forget_place(i, crate::app::now_secs()) else { return };
        let id = place.id();
        let place = place.after(self.base.record.take_place(id).as_ref());
        if let Some(at) = self.viewer.panes.leaves_continue(&self.base.lib, i) {
            self.base.record.dropped_at(id, at);
        }
        self.base.keep([Marked::from(place).erasing()]);
        if self.browser.listing().scope == Scope::Continue {
            self.browser.reshow(&self.base.lib, &self.base.settings, &mut self.base.record, &mut self.base.tagging);
        }
        cx.notify();
    }

    /// Takes the mark of a finished video or book off file `i`. The panes
    /// that show it do not put it back until another part of it is seen
    /// there, or it is opened again.
    pub(crate) fn unfinish(&mut self, i: EntryIx, cx: &mut Context<Rosier>) {
        let Some((unfinished, place)) = self.base.lib.unfinish(i) else { return };
        // Only a place not saved yet. Another rosier may have saved a later one.
        if self.base.record.take_place(place.id()).is_some() {
            self.base.keep([place.into()]);
        }
        self.base.keep([unfinished.erasing()]);
        self.viewer.panes.end_of_file_was_seen(i);
        if self.browser.listing().scope == Scope::Unfinished {
            self.browser.reshow(&self.base.lib, &self.base.settings, &mut self.base.record, &mut self.base.tagging);
        }
        cx.notify();
    }
}
