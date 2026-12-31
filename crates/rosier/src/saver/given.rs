//! The marks given to be saved, kept until the database is known to have them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use crate::library::{Marked, Snapshot};

/// How far the writer is. The writer locks it while it saves a mark, and a read of the database
/// locks it as it begins, so the read knows which marks the database had.
#[derive(Debug, Default)]
pub(crate) struct UpTo(Mutex<Moment>);

/// When a read or a scan looked at the database.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Moment {
    /// The number of the last mark that was saved or given up, with all before it.
    has: u64,
    /// How many reads and scans had looked by then. One with more saw the database later.
    pub(crate) nth: u64,
}

impl UpTo {
    /// Runs `save` for the mark `number`. When it returns true, that mark is done with.
    pub(super) fn save(&self, number: u64, save: impl FnOnce() -> bool) {
        let mut upto = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if save() {
            upto.has = number;
        }
    }

    /// Runs `begin` while nothing is saved, and says when that was.
    pub(crate) fn while_at<T>(&self, begin: impl FnOnce() -> T) -> (Moment, T) {
        let mut upto = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        upto.nth += 1;
        (*upto, begin())
    }
}

/// The marks given, in order.
///
/// A read of the database lacks those that were not saved as it began, however long ago they were
/// given. They are added to what it read (see `Snapshot::give`). So nothing the user did goes from
/// the screen, and what another rosier did still comes in.
pub(crate) struct Given {
    saved: Arc<UpTo>,
    last: u64,
    marks: VecDeque<(u64, Arc<Marked>)>,
}

impl Given {
    pub(super) fn new(saved: Arc<UpTo>) -> Self {
        Self { saved, last: 0, marks: VecDeque::new() }
    }

    pub(super) fn give(&mut self, marked: Marked) -> (u64, Arc<Marked>) {
        self.last += 1;
        let marked = Arc::new(marked);
        self.marks.push_back((self.last, marked.clone()));
        (self.last, marked)
    }

    /// What a read asks to know which marks it has.
    pub(crate) fn saved(&self) -> Arc<UpTo> {
        self.saved.clone()
    }

    /// Adds to `read`, which began at `moment`, the marks it lacks. They are kept, as another read
    /// may lack more.
    pub(crate) fn complete(&self, read: &mut Snapshot, moment: Moment) {
        self.marks.iter().filter(|(number, _)| *number > moment.has).for_each(|(_, marked)| read.give(marked));
    }

    /// Lets go of the saved ones. Only call it with no read under way, as one may lack them.
    /// How many marks it holds.
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.marks.len()
    }

    pub(crate) fn let_go_of_saved(&mut self) {
        // When one is being saved, which may take a while, they go the next time.
        let upto = self.saved.0.try_lock().map_or(0, |upto| upto.has);
        while self.marks.front().is_some_and(|(number, _)| *number <= upto) {
            self.marks.pop_front();
        }
    }
}
