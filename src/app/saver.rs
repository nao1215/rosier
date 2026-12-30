//! What waits to be saved, and whether private mode keeps it back.

use std::path::PathBuf;

use super::marks;
use super::writer::Given;
use crate::library::Scope;

pub(crate) struct Saver {
    pub(crate) db_path: PathBuf,
    /// What the user marked or set, for the one writer that saves it in the
    /// order given (see `start_marks`).
    pub(super) marks: async_channel::Sender<Given>,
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
    pub(super) fn new(db_path: PathBuf, marks: async_channel::Sender<Given>) -> Self {
        Self {
            db_path,
            marks,
            save_error: None,
            unsaved: Default::default(),
            private: false,
            public_scope: None,
            saved_session: String::new(),
        }
    }
}
