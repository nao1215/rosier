//! What is said over a pane for a moment, and why it shows nothing.

use std::time::Instant;

use super::parts::read_through;
use super::{Note, PaneError};
use crate::library::Replaced;

/// The words over the pane.
pub struct Notes {
    pub(super) s: NotesState,
}

pub struct NotesState {
    /// The note up now, if one is.
    pub note: Option<Note>,
    /// What a key just did (a video's speed, volume, track or chapter),
    /// shown in the note's place while the note from the same moment is.
    pub key_note: Option<(Instant, String)>,
    pub error: Option<PaneError>,
}

read_through!(Notes, NotesState);

impl Default for Notes {
    fn default() -> Self {
        let s = NotesState { note: None, key_note: None, error: None };
        Self { s }
    }
}

impl Notes {
    pub fn fail(&mut self, error: PaneError) {
        self.s.error = Some(error);
    }

    pub fn clear_error(&mut self) {
        self.s.error = None;
    }

    pub fn end_note(&mut self) {
        self.s.note = None;
    }

    /// Has the note that is up say `text`.
    pub fn say(&mut self, text: String) {
        self.s.key_note = self.note.map(|note| (note.at, text));
    }
}

/// What becomes of each field as the pane goes on, which is settled for all of them here.
impl Notes {
    /// Points the note at the same file after the library was replaced.
    pub(super) fn follow(&mut self, to: &Replaced) {
        let NotesState { note, key_note: _, error: _ } = &mut self.s;
        if let Some(note) = note {
            note.over.0 = note.over.0.and_then(|i| to.now(i));
        }
    }

    /// Lets go of what belongs to the file on screen.
    pub(super) fn forget_item(&mut self) {
        let NotesState { note, key_note, error } = &mut self.s;
        (*error, *note, *key_note) = (None, None, None);
    }

    /// Begins with the item that loads now.
    pub(super) fn begin_item(&mut self) {
        let NotesState { note: _, key_note: _, error } = &mut self.s;
        *error = None;
    }
}
