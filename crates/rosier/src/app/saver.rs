//! What waits to be saved, and whether private mode keeps it back.

use std::path::PathBuf;
use std::sync::Arc;

use super::{marks, writer};
use crate::library::{Marked, Scope};

/// What the one writer saves, in the order given.
#[derive(Clone, Debug)]
pub(crate) enum Order {
    Mark(Box<Marked>),
    /// What lies on a board.
    Board(i64, Arc<crate::board::Board>, Arc<writer::Saving>),
    /// How a board is looked at, alone.
    BoardView(i64, crate::board::View, Arc<writer::Saving>),
    BoardName(i64, String),
    BoardGone(i64),
    /// One that was deleted is there again.
    BoardBack(i64, String, Arc<crate::board::Board>, Arc<writer::Saving>),
    /// The folders added and the tags made in private mode, forgotten as rosier quits.
    ForgetPrivate(Vec<PathBuf>, Vec<String>),
    /// Every prompt kept for the search.
    ForgetPrompts,
    /// Nothing to save. Says that all given before it is, or failed.
    Saved(async_channel::Sender<()>),
    /// Nothing to save. Has those that failed tried again.
    Again,
}

impl Order {
    /// Who waits for it to be saved, and whether it is all of a board.
    pub(super) fn saving(&self) -> Option<(&writer::Saving, bool)> {
        match self {
            Self::Board(_, _, saving) | Self::BoardBack(_, _, _, saving) => Some((saving, true)),
            Self::BoardView(_, _, saving) => Some((saving, false)),
            _ => None,
        }
    }
}

pub(crate) struct Saver {
    pub(crate) db_path: PathBuf,
    /// What the user marked or set, for the one writer that saves it in the
    /// order given (see `start_marks`).
    orders: async_channel::Sender<Order>,
    /// The last save that failed, shown for a while over the viewer too.
    pub(crate) save_error: Option<String>,
    pub(crate) unsaved: marks::Unsaved,
    /// Private mode (Ctrl+Shift+N): nothing watched or read is remembered,
    /// and the session is not written. Off at every start.
    pub(crate) private: bool,
    /// The library list open when private mode came on.
    ///
    /// The session keeps it, not a folder looked at in private mode, until the
    /// list is changed with private mode off.
    pub(super) public_scope: Option<Scope>,
    /// The session as last written, so it is written only when it changes.
    pub(super) saved_session: String,
}

impl Saver {
    pub(super) fn new(db_path: PathBuf, orders: async_channel::Sender<Order>) -> Self {
        Self {
            db_path,
            orders,
            save_error: None,
            unsaved: Default::default(),
            private: false,
            public_scope: None,
            saved_session: String::new(),
        }
    }

    /// Saves a change of the library, unless it is of what is only looked at (opened from outside
    /// the library), which leaves nothing behind.
    pub(super) fn save(&self, marked: Marked) {
        if marked.lasts() {
            self.order(Order::Mark(Box::new(marked)));
        }
    }

    pub(super) fn order(&self, order: Order) {
        let _ = self.orders.try_send(order);
    }

    /// Tells once all given to be saved until now is.
    pub(crate) fn saved(&self) -> async_channel::Receiver<()> {
        let (tell, told) = async_channel::bounded(1);
        self.order(Order::Saved(tell));
        told
    }
}
