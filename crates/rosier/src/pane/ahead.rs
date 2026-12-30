//! The pictures a pane has decoded ahead.

use super::parts::read_through;
use super::{BookKey, Ready};
use crate::entries::EntryIx;

/// The pictures and book views ready to step to.
pub struct Ahead {
    pub(super) s: AheadState,
}

#[derive(Default)]
pub struct AheadState {
    /// Pictures decoded ahead (and the last one shown), oldest first.
    pub ready: Vec<Ready>,
    /// Book views decoded ahead, at most two.
    pub book_ready: Vec<(BookKey, Ready)>,
}

read_through!(Ahead, AheadState);

impl Default for Ahead {
    fn default() -> Self {
        let s = AheadState { ready: Vec::new(), book_ready: Vec::new() };
        Self { s }
    }
}

impl Ahead {
    /// Takes the ready picture of `entry` if it was decoded at `long` or
    /// sharper.
    pub fn take_ready(&mut self, entry: EntryIx, long: u32) -> Option<Ready> {
        let k = self.ready.iter().position(|r| r.entry == Some(entry) && r.long >= long)?;
        Some(self.s.ready.remove(k))
    }

    /// Takes the book view decoded ahead for `key`, if there is one.
    pub fn take_book_ready(&mut self, key: &BookKey) -> Option<Ready> {
        let k = self.book_ready.iter().position(|(k2, _)| k2 == key)?;
        Some(self.s.book_ready.remove(k).1)
    }

    /// Whether the book view for `key` is decoded already. It is wanted now, so
    /// the others go first when another comes.
    pub fn still_wants_book(&mut self, key: &BookKey) -> bool {
        let Some(k) = self.book_ready.iter().position(|(k2, _)| k2 == key) else { return false };
        let wanted = self.s.book_ready.remove(k);
        self.s.book_ready.push(wanted);
        true
    }

    pub fn is_ready(&self, entry: EntryIx) -> bool {
        self.ready.iter().any(|r| r.entry == Some(entry))
    }
}
