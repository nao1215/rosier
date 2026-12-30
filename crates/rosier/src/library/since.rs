//! What changed here since the database was last read. A read begun before that leaves it alone.

use std::collections::HashSet;

/// What changed here since the database was last read. A read begun before that leaves it alone.
#[derive(Default)]
pub struct Since {
    /// Files whose stars, favorite, hidden state or A-B loop changed since the last
    /// database read arrived. A read taken before the change keeps them as they
    /// are now (see `apply`).
    pub(super) touched: HashSet<i64>,
    /// Files whose place, or whether they are finished, changed since the last
    /// database read arrived.
    ///
    /// They are kept apart from `touched` because the first files show before
    /// their marks are read, so a place noted then says nothing about their
    /// stars.
    pub(super) noted: HashSet<i64>,
    /// Files at their end now that were given to save as finished. The mark here
    /// may be from before, and taken off in another rosier since.
    pub(super) ended: HashSet<i64>,
    /// How many database reads are under way.
    pub(super) reads: usize,
}

impl Since {
    /// How many database reads are under way.
    #[cfg(test)]
    pub fn reads(&self) -> usize {
        self.reads
    }

    pub fn read_ended(&mut self) {
        self.reads = self.reads.saturating_sub(1);
    }
}
