//! What waits to be saved, and whether private mode keeps it back.

use std::path::PathBuf;
use std::sync::Arc;

use crate::library::Marked;
use crate::note::{Note, Said};
use crate::private_mode::Cleared;
use crate::session::{self, Session};

mod given;
mod places;
mod session_file;
mod writer;

pub(crate) use given::{Given, Moment, UpTo};
pub(crate) use places::noted_for;
use session_file::SessionFile;
#[cfg(test)]
pub(crate) use writer::BUSY;
use writer::Part;
pub(crate) use writer::{Saving, Writer};

/// What the one writer saves, in the order given.
#[derive(Clone, Debug)]
pub(crate) enum Order {
    /// The number is the one it has among all marks given (see `Given`).
    Mark(u64, Arc<Marked>),
    /// What lies on a board.
    Board(i64, Arc<crate::board::Board>, Arc<Saving>),
    /// How a board is looked at, alone.
    BoardView(i64, crate::board::View, Arc<Saving>),
    BoardName(i64, String, Arc<Saving>),
    BoardGone(i64, Arc<Saving>),
    /// A board was shown, at that time in ms. The one shown last opens first.
    BoardShown(i64, i64, Arc<Saving>),
    /// One that was deleted is there again.
    BoardBack(i64, String, Arc<crate::board::Board>, Arc<Saving>),
    /// The folders added and the tags made in private mode, forgotten as rosier quits.
    ForgetPrivate(Vec<PathBuf>, Vec<String>),
    /// Every prompt kept for the search.
    ForgetPrompts,
    /// Takes deleted rows that are still in the database file out of it (see `db::clean`).
    Clean,
    /// Nothing to save. Says once all given before it was tried, and whether none of it has to
    /// be tried again.
    Saved(async_channel::Sender<bool>),
    /// Nothing to save. Has those that failed tried again.
    Again,
}

impl Order {
    /// Who waits for it to be saved, and what it is of which board.
    pub(super) fn saving(&self) -> Option<(&Saving, (i64, Part))> {
        let (saving, id, part) = match self {
            Self::Board(id, _, saving) => (saving, id, Part::Items),
            Self::BoardView(id, _, saving) => (saving, id, Part::View),
            Self::BoardName(id, _, saving) => (saving, id, Part::Name),
            Self::BoardShown(id, _, saving) => (saving, id, Part::Shown),
            Self::BoardGone(id, saving) | Self::BoardBack(id, _, _, saving) => (saving, id, Part::Whole),
            _ => return None,
        };
        Some((saving, (*id, part)))
    }
}

pub(crate) struct Saver {
    /// What the user marked or set, for the one writer that saves it in the
    /// order given (see `start_marks`).
    orders: async_channel::Sender<Order>,
    /// The last save that failed, shown for a while over the viewer too.
    save_error: Note,
    unsaved: places::Unsaved,
    given: given::Given,
    /// The session as last given to be written, so it is written only when it changes.
    session: String,
    session_file: Arc<SessionFile>,
    session_calls: async_channel::Sender<()>,
}

/// Has `file` written in the background each time the sender says so.
fn write_sessions(file: Arc<SessionFile>, cx: &gpui::App) -> async_channel::Sender<()> {
    let (call, calls) = async_channel::bounded(1);
    let write = async move {
        while calls.recv().await.is_ok() {
            file.write();
        }
    };
    cx.background_executor().spawn(write).detach();
    call
}

impl Saver {
    pub(super) fn new(
        home: &crate::home::Home,
        (orders, saved): (async_channel::Sender<Order>, Arc<UpTo>),
        cx: &gpui::App,
    ) -> Self {
        let session_file = Arc::new(SessionFile::new(home));
        Self {
            orders,
            save_error: Note::default(),
            unsaved: Default::default(),
            given: given::Given::new(saved),
            session: String::new(),
            session_calls: write_sessions(session_file.clone(), cx),
            session_file,
        }
    }

    pub(crate) fn save_error(&self) -> Option<&String> {
        self.save_error.text()
    }

    /// Tells that a save failed, until it is taken back.
    pub(crate) fn say_save_error(&mut self, text: String) -> Said {
        self.save_error.say(text)
    }

    /// Takes back what was `said` of a failed save, unless something was said since.
    pub(crate) fn take_back_save_error(&mut self, said: Said) -> bool {
        self.save_error.take_back(said)
    }

    /// The session as last given to be written, with `now` for what it does not say.
    pub(crate) fn last_session(&self, now: Session) -> Session {
        Session::parse(&self.session, now)
    }

    /// The session was read as `text`.
    pub(crate) fn session_was(&mut self, text: String) {
        self.session_file.was(text.clone());
        self.session = text;
    }

    pub(crate) fn has_session(&self) -> bool {
        !self.session.is_empty()
    }

    /// Writes only what the settings window sets, from `now`, over what the file has then.
    pub(crate) fn write_settings(&mut self, now: &Session) {
        self.give_session(session::with_settings(&self.session, now), true);
    }

    pub(crate) fn write_session(&mut self, text: String) {
        self.give_session(text, false);
    }

    fn give_session(&mut self, text: String, only_settings: bool) {
        // One that failed is tried again.
        if text == self.session && !self.session_file.owes() {
            return;
        }
        self.session.clone_from(&text);
        self.session_file.give(text, only_settings);
        // It takes the last one given, so one call is enough for all that wait.
        let _ = self.session_calls.try_send(());
    }

    /// Writes the session here and now if that is still to be done, as rosier quits.
    pub(crate) fn finish_session(&self) {
        self.session_file.write();
    }

    /// Saves a change of the library that private mode let through.
    pub(super) fn save(&mut self, marked: Cleared<Marked>) {
        let (number, marked) = self.given.give(marked.into_inner());
        self.order(Order::Mark(number, marked));
    }

    pub(crate) fn given(&mut self) -> &mut given::Given {
        &mut self.given
    }

    pub(super) fn order(&self, order: Order) {
        let _ = self.orders.try_send(order);
    }

    /// Tells once all given to be saved until now was tried. False when some waits for the
    /// database, and may come after what is done next.
    pub(crate) fn saved(&self) -> async_channel::Receiver<bool> {
        let (tell, told) = async_channel::bounded(1);
        self.order(Order::Saved(tell));
        told
    }
}

/// Reads what `Saver::saved` told: done only when all given until then is in the
/// database. When the writer is gone, nothing told it was saved.
pub(crate) fn all_saved(told: Result<bool, async_channel::RecvError>) -> anyhow::Result<()> {
    match told {
        Ok(true) => Ok(()),
        Ok(false) => anyhow::bail!("earlier changes wait to be saved"),
        Err(_) => anyhow::bail!("earlier changes were not saved"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_writer_that_said_saved_lets_the_next_change_go() {
        assert!(all_saved(Ok(true)).is_ok());
        assert!(all_saved(Ok(false)).is_err());
        let (tell, told) = async_channel::bounded::<bool>(1);
        drop(tell);
        assert!(all_saved(told.recv_blocking()).is_err(), "a writer gone before it told");
    }
}
