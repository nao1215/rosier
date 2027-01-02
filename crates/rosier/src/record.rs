//! What rosier keeps of what the user did: the marks in the database, the
//! places in the videos, the boards and the session. Whether a thing may be
//! kept is private mode's to say, so the two are held together here, and the
//! saver is reached through nothing else.

use crate::library::{Library, Marked, Place, Revisions};
use crate::private_mode::{PrivateMode, Turned};
use crate::saver::{Given, Order, Saver};
use crate::session::Session;
use rosier_media::media::Version;
use std::collections::{HashMap, HashSet};

pub(crate) struct Record {
    private: PrivateMode,
    saver: Saver,
    revisions: Revisions,
    /// How many reads of the database are under way. Each is given the marks saved while it reads.
    reads: usize,
}

impl Record {
    pub(crate) fn new(saver: Saver) -> Self {
        Self { private: PrivateMode::default(), saver, revisions: Revisions::default(), reads: 0 }
    }

    pub(crate) fn private(&self) -> &PrivateMode {
        &self.private
    }

    /// Turns private mode on, with the library on `list`, or off.
    pub(crate) fn turn(&mut self, list: &crate::library::Scope) -> Turned {
        self.private.turn(list)
    }

    pub(crate) fn private_mut(&mut self) -> &mut PrivateMode {
        &mut self.private
    }

    /// What tells that a save failed, while it is not taken back.
    pub(crate) fn save_error(&self) -> Option<&String> {
        self.saver.save_error()
    }

    /// What was saved and what waits, to read.
    pub(crate) fn saver(&self) -> &Saver {
        &self.saver
    }

    pub(crate) fn revisions(&self) -> &Revisions {
        &self.revisions
    }

    /// Counts a new listing of the grid's files.
    pub(crate) fn listed_anew(&mut self) {
        self.revisions.listed_anew();
    }

    /// Has what the library just changed saved, as far as private mode lets it,
    /// and counted for those that list it.
    pub(crate) fn keep(&mut self, lib: &Library, marked: impl IntoIterator<Item = Marked>) {
        for marked in marked {
            self.revisions.count(marked.mark());
            // Given in private mode to a file only looked at, however it was reached: private mode's
            // own, so the library does not take it along when the file joins it later.
            if !marked.lasts()
                && self.private.on()
                && let Some(path) = marked.path_in(lib)
            {
                self.private.files_mut().give(Vec::new(), &[path.to_path_buf()]);
            }
            if let Some(cleared) = self.private.clear(marked, lib) {
                self.saver.save(cleared);
            }
        }
        self.let_go_of_saved();
    }

    /// Makes `mark` without the library having it, as if another rosier had.
    #[cfg(test)]
    pub(crate) fn save(&mut self, lib: &Library, mark: crate::library::Mark) {
        let marked = lib.as_marked(mark);
        self.keep(lib, [marked]);
    }

    /// Whether the library is being read from the database.
    pub(crate) fn reads_library(&self) -> bool {
        self.reads > 0
    }

    /// A read of the database begins.
    pub(crate) fn begin_read(&mut self) {
        self.reads += 1;
    }

    /// A read of the database ends. What was saved meanwhile is no longer given to the next.
    pub(crate) fn end_read(&mut self) {
        self.reads = self.reads.saturating_sub(1);
        self.let_go_of_saved();
    }

    /// How many reads of the database are under way.
    #[cfg(test)]
    pub(crate) fn reads(&self) -> usize {
        self.reads
    }

    /// Lets go of the marks saved, unless a read under way still needs them.
    fn let_go_of_saved(&mut self) {
        if self.reads == 0 {
            self.saver.given().let_go_of_saved();
        }
    }

    /// What the reads of the database are given of the marks not saved yet.
    pub(crate) fn given(&mut self) -> &mut Given {
        self.saver.given()
    }

    /// Has a change of a board saved, in the order given: one of the `Order::Board*`.
    pub(crate) fn board(&self, order: Order) {
        debug_assert!(!matches!(
            order,
            Order::Mark(..) | Order::ForgetPrivate(..) | Order::ForgetPrompts | Order::Clean
        ));
        self.saver.order(order);
    }

    /// Has the folders and tags that came in through private mode forgotten, once, as rosier
    /// quits (see `dropped`).
    ///
    /// The writer of the marks does it, after the marks given before. A bookmark made just before
    /// is kept by path, and stayed when it was saved after the folder went.
    ///
    /// The list of them stays, as the session is written once more after this and leaves them out.
    pub(crate) fn forget_private_sources(&mut self) {
        let any = !self.private.files_mut().added().is_empty() || !self.private.tags().is_empty();
        if any && self.private.files_mut().forget() {
            let (dirs, tags) = (self.private.files_mut().added().to_vec(), self.private.tags().to_vec());
            self.saver.order(Order::ForgetPrivate(dirs, tags));
        }
    }

    /// Has the database cleaned of what nothing uses any more.
    pub(crate) fn clean(&self) {
        self.saver.order(Order::Clean);
    }

    /// Has the prompts read from the files forgotten, to be read again.
    pub(crate) fn forget_prompts(&self) {
        self.saver.order(Order::ForgetPrompts);
    }

    /// Has the writer go round once more, for a test to wait for it.
    #[cfg(test)]
    pub(crate) fn again(&self) {
        self.saver.order(Order::Again);
    }

    pub(crate) fn note(&mut self, place: Place) {
        self.saver.note(place);
    }

    #[cfg(test)]
    pub(crate) fn note_any(&mut self, noted: Option<Place>) {
        self.saver.note_any(noted);
    }

    pub(crate) fn note_watched(&mut self, watched: (i64, Version)) {
        self.saver.note_watched(watched);
    }

    pub(crate) fn note_video(&mut self, lib: &mut Library, p: &mut crate::pane::Pane, at: (f64, f64), now: i64) {
        self.saver.note_video(lib, p, at, now);
    }

    pub(crate) fn still_dropped(&mut self, id: Option<i64>, at: f64, apart: f64) -> bool {
        self.saver.still_dropped(id, at, apart)
    }

    pub(crate) fn dropped_at(&mut self, id: i64, at: f64) {
        self.saver.dropped_at(id, at);
    }

    pub(crate) fn take_places(&mut self) -> (HashMap<i64, Place>, HashMap<i64, Version>) {
        self.saver.take_places()
    }

    pub(crate) fn take_place(&mut self, id: i64) -> Option<Place> {
        self.saver.take_place(id)
    }

    pub(crate) fn forget_files(&mut self, ids: &HashSet<i64>) {
        self.saver.forget_files(ids);
    }

    pub(crate) fn write_session(&mut self, text: String) {
        self.saver.write_session(text);
    }

    pub(crate) fn session_was(&mut self, text: String) {
        self.saver.session_was(text);
    }

    pub(crate) fn write_settings(&mut self, now: &Session) {
        self.saver.write_settings(now);
    }

    /// Tells that a save failed, until it is taken back.
    pub(crate) fn say_save_error(&mut self, text: String) -> crate::note::Said {
        self.saver.say_save_error(text)
    }

    /// Takes back what was `said` of a failed save, unless something was said since.
    pub(crate) fn take_back_save_error(&mut self, said: crate::note::Said) -> bool {
        self.saver.take_back_save_error(said)
    }
}
