//! What changed here since the database was last read. A read begun before that leaves it alone.

use std::collections::HashSet;

/// A mark that is kept as it is here when a read from before it arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Touched {
    Rating,
    Favorite,
    Hidden,
    Loop,
}

/// What changed here since the database was last read, by the files' numbers.
#[derive(Clone, Default)]
pub(super) struct Changed {
    /// A read has the other marks of such a file, which another rosier may have made.
    pub(super) marks: HashSet<(Touched, i64)>,
    /// Files whose place, or whether they are finished, changed.
    ///
    /// They are kept apart from `marks` because the first files show before
    /// their marks are read, so a place noted then says nothing about their
    /// stars.
    pub(super) places: HashSet<i64>,
    /// Videos of which more was watched.
    pub(super) watched: HashSet<i64>,
}

/// What changed here since the database was last read. A read begun before that leaves it alone.
#[derive(Default)]
pub struct Since {
    pub(super) changed: Changed,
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

    /// Takes what changed, as a read arrived. With another under way it stays noted too, as that
    /// one may be from before the changes as well.
    pub(super) fn take(&mut self) -> Changed {
        if self.reads > 0 { self.changed.clone() } else { std::mem::take(&mut self.changed) }
    }

    /// Lets go of what is noted of the files `ids`.
    pub(super) fn forget(&mut self, ids: &HashSet<i64>) {
        let Changed { marks, places, watched } = &mut self.changed;
        marks.retain(|(_, id)| !ids.contains(id));
        places.retain(|id| !ids.contains(id));
        watched.retain(|id| !ids.contains(id));
    }
}
