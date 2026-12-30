//! What a pane goes through, and where that list is from.

use std::path::{Path, PathBuf};

use super::parts::read_through;
use super::{PanePreferences, PaneSource, PlayOrder};
use crate::entries::EntryIx;
use crate::library::ListOf;
use crate::queue::{Queue, Rng};

/// The files a pane goes through, in what order, and where the list is from. It derefs to the
/// `Queue`, so `items` and `pos` can be read directly.
pub struct List {
    pub(super) s: ListState,
}

pub struct ListState {
    pub source: Option<PaneSource>,
    /// The items to step through and the current one. It derefs to this, so `items` and `pos` can
    /// be read directly.
    pub queue: Queue,
    /// Whether `items` is the library's list it was opened from (across
    /// folders) rather than that of `source`. It takes in what is new to that
    /// list for as long as the library lists the same.
    pub listed: bool,
    /// The list is of files given together from outside, which no other joins.
    pub given: bool,
    /// The library's list it was opened from, for `listed`. The library may show another now.
    pub opened_from: Option<crate::library::ListOf>,
    /// That list was opened in private mode. The session never has it, also once the pane is on
    /// a file seen outside that mode.
    pub private_list: bool,
    /// The hidden file it was opened with, which the list of its folder leaves out.
    pub asked: Option<PathBuf>,
    pub order: PlayOrder,
    /// The last step went back, so the next one likely does too.
    pub went_back: bool,
    /// Whether a step from one book to another (see `book_step`) went round the
    /// list. The step's caller takes it.
    pub went_round: Option<bool>,
}

read_through!(List, ListState);

impl Default for List {
    fn default() -> Self {
        let preferences = PanePreferences::default();
        let s = ListState {
            source: None,
            queue: Queue::default(),
            listed: false,
            given: false,
            opened_from: None,
            private_list: false,
            asked: None,
            order: preferences.order,
            went_back: false,
            went_round: None,
        };
        Self { s }
    }
}

impl List {
    /// Follows the folder whose files it goes through, as `now` says what it is called.
    pub fn folder_renamed(&mut self, now: impl Fn(&Path) -> Option<std::path::PathBuf>) {
        if let Some(PaneSource::Folder(dir)) = &mut self.s.source
            && let Some(now) = now(dir)
        {
            *dir = now;
        }
    }

    /// Whether the last step from one book to another went round the list, told once.
    pub fn take_went_round(&mut self) -> Option<bool> {
        self.s.went_round.take()
    }

    /// Goes through `items` of `source` again, as in the last session, or of the library's list
    /// `opened_from`.
    pub fn open_again(&mut self, source: PaneSource, items: Vec<EntryIx>, pos: usize, opened_from: Option<ListOf>) {
        self.s.queue.open(items, pos);
        self.s.source = Some(source);
        self.s.listed = opened_from.is_some();
        (self.s.opened_from, self.s.private_list) = (opened_from, false);
    }

    /// Says where its list is from, for `replace_items`.
    pub fn list_is_from(&mut self, source: Option<PaneSource>, listed: bool) {
        (self.s.source, self.s.listed) = (source, listed);
    }

    /// The file it was opened with is in the lists as any other now.
    pub fn no_longer_asked(&mut self) {
        self.s.asked = None;
    }

    /// Goes to `pos`, and notes whether that was round the end of the list.
    pub fn go_round_to(&mut self, pos: usize, round: bool) {
        self.go_to(pos);
        self.s.went_round = Some(round);
    }

    pub fn queue_mut(&mut self) -> &mut crate::queue::Queue {
        &mut self.s.queue
    }

    /// The library's list it goes through, or None when its files are others.
    pub fn list(&self) -> Option<&crate::library::ListOf> {
        self.opened_from.as_ref().filter(|_| self.listed && !self.given && self.source.is_some())
    }

    /// The list it was opened from, for a folder or a tag that has another name now.
    pub fn opened_from_mut(&mut self) -> Option<&mut crate::library::ListOf> {
        self.s.opened_from.as_mut()
    }

    /// Whether it goes through `list`, which it was opened from.
    pub fn goes_through(&self, list: &[EntryIx]) -> bool {
        self.listed && !self.given && self.source.is_some() && self.queue.is_of(list)
    }

    /// Goes to `pos`, a place in the list that follows from the one before (a
    /// spread, a row of a column, an end of the folder).
    pub fn go_to(&mut self, pos: usize) {
        self.s.queue.pos = pos;
    }

    /// Which play order the pane is in, for a video on screen (`video`) or a
    /// picture. For a picture, one again and again counts as round and round.
    pub fn mode(&self, video: bool) -> PlayOrder {
        match self.order {
            PlayOrder::RepeatOne if !video => PlayOrder::Loop,
            order => order,
        }
    }

    pub fn shuffled(&self) -> bool {
        self.order == PlayOrder::Shuffle
    }

    /// Whether a step picks the next item at random. It does when shuffle is on
    /// and the items are not already in a random order (see `unshuffled`).
    pub fn steps_at_random(&self) -> bool {
        self.queue.at_random(self.shuffled())
    }

    /// See `Queue::step`.
    pub fn step(&mut self, delta: isize, rng: &mut Rng) {
        self.s.queue.step(delta, self.shuffled(), rng);
    }

    /// The position the next step will most likely go to, which is on in the
    /// way of the last one. Going back, the one just left is still kept.
    pub fn peek(&mut self, rng: &mut Rng) -> Option<usize> {
        if !self.went_back {
            return self.peek_next(rng);
        }
        self.queue.previous(self.shuffled())
    }

    /// The position one step forward will go to.
    pub(super) fn peek_next(&mut self, rng: &mut Rng) -> Option<usize> {
        self.s.queue.next(self.shuffled(), rng)
    }
}

impl std::ops::Deref for ListState {
    type Target = Queue;

    fn deref(&self) -> &Queue {
        &self.queue
    }
}

/// What becomes of each field as the pane goes on, which is settled for all of them here.
impl List {
    /// The caller has the queue follow, and nothing else here holds the number of a file. Nor does any
    /// of it change as an item goes or comes.
    pub(super) fn follow(&self) {
        let ListState {
            source: _,
            queue: _,
            listed: _,
            given: _,
            opened_from: _,
            private_list: _,
            asked: _,
            order: _,
            went_back: _,
            went_round: _,
        } = &self.s;
    }
}
