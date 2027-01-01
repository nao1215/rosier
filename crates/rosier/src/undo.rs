//! What the last step that can be undone was, for a while after it: a file that was hidden, or a
//! board that was deleted. Each owner brings its own back.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::board::Board;
use crate::entries::EntryIx;
use crate::library::{Library, PaneSource, Replaced};
use crate::pane::{BackAt, Pane};
use crate::reel::Playing;
use rosier_media::media::Entry;

/// How long a deleted board can be brought back.
const REGRET: Duration = Duration::from_secs(8);

/// How long the note about a hidden file stays, and Ctrl+Z brings it back. In a
/// devtools build it is ROSIER_UNDO_MS, for a screenshot test to find it there
/// on a slow runner.
fn undo_time() -> Duration {
    #[cfg(feature = "devtools")]
    if let Some(ms) = std::env::var("ROSIER_UNDO_MS").ok().and_then(|v| v.parse().ok()) {
        return Duration::from_millis(ms);
    }
    Duration::from_secs(5)
}

/// The last step of each kind that can be undone, while it can. A file hidden and a board deleted
/// do not take the place of each other.
#[derive(Default)]
pub(crate) struct Undo {
    hidden: Option<JustHidden>,
    board: Option<DeletedBoard>,
    /// Counts the steps kept of each kind, for each to be let go of at its own time.
    kept: [u64; 2],
}

/// A step that can be undone.
pub(crate) enum Undoable {
    Hidden(JustHidden),
    BoardDeleted(DeletedBoard),
}

/// Which kind of step is undone. Ctrl+Z in the viewer brings back a file, and the board's button a
/// board.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Hidden,
    BoardDeleted,
}

/// A board that was deleted, with its number and name.
pub(crate) struct DeletedBoard {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) board: Board,
}

impl Undoable {
    fn kind(&self) -> Kind {
        match self {
            Self::Hidden(_) => Kind::Hidden,
            Self::BoardDeleted(_) => Kind::BoardDeleted,
        }
    }

    /// How long it can be undone.
    fn lasts(&self) -> Duration {
        match self {
            Self::Hidden(_) => undo_time(),
            Self::BoardDeleted(_) => REGRET,
        }
    }
}

/// What lets a step go once its time is up (see `Undo::expire`).
#[derive(Clone, Copy)]
pub(crate) struct Kept {
    kind: Kind,
    n: u64,
}

impl Undo {
    /// Keeps `step` to be undone, in place of the one before of its kind. Gives how long it can
    /// be, and what lets it go then.
    pub(crate) fn keep(&mut self, step: Undoable) -> (Duration, Kept) {
        let (kind, lasts) = (step.kind(), step.lasts());
        self.kept[kind as usize] += 1;
        match step {
            Undoable::Hidden(hidden) => self.hidden = Some(hidden),
            Undoable::BoardDeleted(board) => self.board = Some(board),
        }
        (lasts, Kept { kind, n: self.kept[kind as usize] })
    }

    /// Lets go of the step `kept` is of, unless another of its kind was kept since. Returns
    /// whether it did.
    pub(crate) fn expire(&mut self, kept: Kept) -> bool {
        self.kept[kept.kind as usize] == kept.n && self.take(kept.kind).is_some()
    }

    /// The step of `kind` to undo. It is undone by whom it belongs to.
    pub(crate) fn take(&mut self, kind: Kind) -> Option<Undoable> {
        match kind {
            Kind::Hidden => self.hidden.take().map(Undoable::Hidden),
            Kind::BoardDeleted => self.board.take().map(Undoable::BoardDeleted),
        }
    }

    /// What private mode coming or going does to the steps. A hidden file can still be brought
    /// back, and knows whether it was opened in private mode (see `Queue::private`). A deleted
    /// board is forgotten, as the mode has boards of its own.
    pub(crate) fn went_private(&mut self, _: crate::private_mode::Turned) {
        self.board = None;
    }

    pub(crate) fn hidden(&self) -> Option<&JustHidden> {
        self.hidden.as_ref()
    }

    pub(crate) fn hidden_mut(&mut self) -> Option<&mut JustHidden> {
        self.hidden.as_mut()
    }

    pub(crate) fn board(&self) -> Option<&DeletedBoard> {
        self.board.as_ref()
    }

    pub(crate) fn board_mut(&mut self) -> Option<&mut DeletedBoard> {
        self.board.as_mut()
    }

    /// Has a hidden file follow the library, which was replaced.
    pub(crate) fn follow(&mut self, to: &Replaced) {
        self.hidden_mut().into_iter().for_each(|hidden| hidden.follow(to));
    }
}

/// What Delete hid last in the viewer.
pub(crate) struct JustHidden {
    /// The file, and the RAW files that went with it.
    files: Vec<PathBuf>,
    /// The numbers they had. Another file may have the name of one that was deleted.
    ids: Vec<i64>,
    /// The lists they were in, that of the pane it was on screen in first.
    queues: Vec<Queue>,
    /// Where the pane was in the file, as that was then.
    place: Option<(Entry, BackAt)>,
}

impl JustHidden {
    /// Has the undo find the lists of folders where they are `now`.
    pub(crate) fn folders_renamed(&mut self, now: impl Fn(&Path) -> Option<PathBuf>) {
        for queue in &mut self.queues {
            if let Some(PaneSource::Folder(dir)) = &mut queue.source
                && let Some(now) = now(dir)
            {
                *dir = now;
            }
        }
    }

    /// Has the undo know the hidden files and those around them after the library was replaced.
    pub(crate) fn follow(&mut self, to: &Replaced) {
        let paired = self.queues.iter_mut().filter_map(|q| q.paired.as_mut()).flat_map(|(a, b)| [a, b]);
        for file in self.files.iter_mut().chain(paired) {
            if let Some(now) = to.path(file) {
                *file = now;
            }
        }
        for queue in &mut self.queues {
            queue.was.follow(to);
            queue.unshuffled.iter_mut().for_each(|was| was.follow(to));
        }
    }
}

/// One in a list that files were hidden from.
#[derive(Clone, Copy, PartialEq)]
enum Was {
    /// The file of this number in `JustHidden::files`.
    Hidden(usize),
    /// One that stayed.
    Beside(EntryIx),
}

/// A list as it was before files were hidden from it. A hidden file comes back behind the one it
/// was behind, whatever has joined or left the list since.
struct Before(Vec<Was>);

impl Before {
    /// `list`, from which `files` go.
    fn of(list: &[EntryIx], files: &[EntryIx]) -> Self {
        let was = |i: &EntryIx| files.iter().position(|f| f == i).map_or(Was::Beside(*i), Was::Hidden);
        Self(list.iter().map(was).collect())
    }

    fn follow(&mut self, to: &Replaced) {
        self.0.retain_mut(|was| match was {
            Was::Hidden(_) => true,
            Was::Beside(i) => to.now(*i).map(|now| *i = now).is_some(),
        });
    }

    /// Where the hidden files were in it.
    fn hidden(&self) -> impl Iterator<Item = (usize, usize)> {
        self.0.iter().enumerate().filter_map(|(at, was)| match was {
            Was::Hidden(k) => Some((at, *k)),
            Was::Beside(_) => None,
        })
    }

    /// Puts the hidden ones, which are `files` now, back in `list`.
    fn put_back(&self, list: &mut Vec<EntryIx>, files: &[Option<EntryIx>]) {
        for (at, k) in self.hidden() {
            let Some(i) = files[k].filter(|i| !list.contains(i)) else { continue };
            // The one right before it may be gone, and then it is the next one up.
            let behind = self.0[..at].iter().rev().find_map(|was| {
                let before = match was {
                    Was::Hidden(k) => files[*k],
                    Was::Beside(i) => Some(*i),
                };
                list.iter().position(|k| Some(*k) == before)
            });
            list.insert(behind.map_or(0, |k| k + 1), i);
        }
    }
}

/// Where the hidden files were in the list of a pane.
pub(crate) struct Queue {
    /// The pane's place in the split (see `Pane::place`), as its number changes
    /// when the split does.
    place: usize,
    /// What it played. With something else in it since, the list is another.
    source: Option<PaneSource>,
    listed: bool,
    /// The list, and the order from before a shuffle.
    was: Before,
    unshuffled: Option<Before>,
    /// Nothing was left in it.
    emptied: bool,
    /// The pane was given another list since, if of the same folder.
    left: bool,
    /// The pane was away, as pictures of the board had its place.
    lent: bool,
    /// What it showed, and what it went to as it was paired anew.
    paired: Option<(PathBuf, PathBuf)>,
    /// The scenes it played.
    reel: Option<Playing>,
    /// The file was opened in private mode, which it still is when it comes
    /// back.
    private: bool,
    /// Where private mode left the video, which is not noted (see `Noted::quiet_at`).
    quiet_at: Option<f64>,
}

impl Queue {
    /// Whether pane `p` still has the list this is about.
    pub(crate) fn is_of(&self, p: &Pane) -> bool {
        !self.left
            && p.place == self.place
            && if self.emptied { p.source.is_none() } else { p.source == self.source && p.listed == self.listed }
    }

    /// The pane's place in the split, and whether the pictures of the board had it.
    pub(crate) fn place(&self) -> (usize, bool) {
        (self.place, self.lent)
    }

    /// Takes note that the pane was set aside, and was `lent` to the pictures of the board. It
    /// keeps its source while it is away.
    pub(crate) fn set_aside(&mut self, lent: bool) {
        self.emptied = false;
        self.lent = lent;
    }
}

impl JustHidden {
    /// Takes note that pane `p` is about to go through another list.
    pub(crate) fn leave(&mut self, p: &Pane) {
        for queue in &mut self.queues {
            queue.left |= queue.is_of(p);
        }
    }
}

/// Takes `files` out of the list of pane `p`, which stays on what it shows or
/// goes to the next. None when it has none of them.
pub(crate) fn take_out(p: &mut Pane, files: &[EntryIx]) -> Option<Queue> {
    let was = Before::of(&p.items, files);
    // Those before it that go too bring the next one forward.
    let before = was.hidden().filter(|(at, _)| *at < p.pos).count();
    was.hidden().next()?;
    let without = |list: &[EntryIx]| list.iter().copied().filter(|k| !files.contains(k)).collect::<Vec<_>>();
    let items = without(&p.items);
    let queue = Queue {
        place: p.place,
        source: p.source.clone(),
        listed: p.listed,
        unshuffled: p.unshuffled.as_deref().map(|order| Before::of(order, files)),
        emptied: items.is_empty(),
        left: false,
        lent: false,
        paired: None,
        reel: p.play.reel.as_ref().map(Playing::parked),
        private: p.opened_private,
        quiet_at: p.reading.noted.quiet_at,
        was,
    };
    let order = p.unshuffled.as_deref().map(without);
    // Past the last one it is the one before.
    let next = (p.pos - before).min(items.len().saturating_sub(1));
    p.replace_items(items, order, Some(next), true, Some);
    Some(queue)
}

/// The list of pane `p`, and its order from before a shuffle, with `files` back
/// where `queue` has them.
fn with_back(p: &Pane, queue: &Queue, files: &[Option<EntryIx>]) -> (Vec<EntryIx>, Option<Vec<EntryIx>>) {
    let mut items = p.items.clone();
    let mut order = p.unshuffled.clone();
    match (&mut order, &queue.unshuffled) {
        (Some(order), Some(was)) => {
            was.put_back(order, files);
            queue.was.put_back(&mut items, files);
        }
        // The shuffle ended since, or began.
        (None, Some(was)) => was.put_back(&mut items, files),
        (Some(order), None) => {
            queue.was.put_back(order, files);
            queue.was.put_back(&mut items, files);
        }
        (None, None) => queue.was.put_back(&mut items, files),
    }
    (items, order)
}

/// A pane that lost files from its list. If it shows two pages side by side, others may belong
/// together now.
pub(crate) struct Regroup {
    pub(crate) ix: usize,
    /// The pages it showed side by side.
    pub(crate) before: Option<Vec<PathBuf>>,
    /// The file it was on, and which of `JustHidden::queues` is of it.
    showed: Option<PathBuf>,
    queue: usize,
}

impl Regroup {
    /// Pane `ix`, which showed `before` side by side and the file `showed`, and lost files from
    /// the list that is the `queue`th.
    pub(crate) fn new(ix: usize, before: Option<Vec<PathBuf>>, showed: Option<PathBuf>, queue: usize) -> Self {
        Self { ix, before, showed, queue }
    }
}

/// What a pane does once the hidden files are back in its list.
pub(crate) enum Again {
    /// It shows the file again, in the mode and at the place it was in.
    Load { private: bool, quiet_at: Option<f64> },
    /// It stays on its file. These pages were side by side.
    Regroup(Option<Vec<PathBuf>>),
}

impl JustHidden {
    /// `files` were hidden, and went from `queues`. The first was at `place` in a pane that is in
    /// private mode if `private`.
    pub(crate) fn of(
        files: Vec<&Entry>,
        mut queues: Vec<Queue>,
        place: Option<(Entry, BackAt)>,
        private: bool,
    ) -> Self {
        if let Some(first) = queues.first_mut().filter(|_| private) {
            first.quiet_at = place.as_ref().map(|(_, place)| place.at);
        }
        let (files, ids) = files.into_iter().map(|e| (e.path.clone(), e.id)).unzip();
        Self { files, ids, queues, place }
    }

    /// Where they are in the library now, if they still are.
    pub(crate) fn found(&self, lib: &Library) -> Vec<Option<EntryIx>> {
        // What is only looked at gets other numbers.
        let same = |i: EntryIx, id: i64| !crate::library::kept(id) || lib.entries()[i].id == id;
        self.files.iter().zip(&self.ids).map(|(f, id)| lib.find(f).filter(|&i| same(i, *id))).collect()
    }

    /// How many lists they were in.
    pub(crate) fn lists(&self) -> usize {
        self.queues.len()
    }

    /// The `k`th list they were in, the first that of the pane the file was on screen in.
    pub(crate) fn queue(&self, k: usize) -> Option<&Queue> {
        self.queues.get(k)
    }

    /// Takes note that the pane of `regroup` went on to the file `went` as its pages were put
    /// together anew.
    pub(crate) fn went_on(&mut self, regroup: Regroup, went: Option<PathBuf>) {
        self.queues[regroup.queue].paired = regroup.showed.zip(went);
    }

    /// `files` as the `k`th list has them. One taken out of the favorites meanwhile is in their
    /// list no more.
    fn in_list(&self, lib: &Library, k: usize, files: &[Option<EntryIx>]) -> Vec<Option<EntryIx>> {
        let queue = &self.queues[k];
        let of_it = |i: &EntryIx| queue.source != Some(PaneSource::Favorites) || lib.is_favorite(*i);
        files.iter().map(|f| f.filter(of_it)).collect()
    }

    /// Puts them back in the `k`th list, which pane `p` has while it is set aside, as `files` are
    /// their files now.
    pub(crate) fn put_back_aside(&self, lib: &Library, k: usize, p: &mut Pane, files: &[Option<EntryIx>]) {
        let files = self.in_list(lib, k, files);
        let (items, order) = with_back(p, &self.queues[k], &files);
        let at = p.current().and_then(|i| items.iter().position(|&k| k == i));
        p.replace_items(items, order, at.or(Some(p.pos)), true, Some);
    }

    /// Puts them back in the `k`th list, which pane `p` has, as `files` are their files now. With
    /// `viewing` the pane it was on screen in goes back to it. Gives what the pane does then.
    pub(crate) fn put_back(
        &self,
        lib: &Library,
        k: usize,
        p: &mut Pane,
        files: &[Option<EntryIx>],
        viewing: bool,
    ) -> Option<Again> {
        let queue = &self.queues[k];
        let files = self.in_list(lib, k, files);
        // Behind the library the lists get it back, and what each shows
        // stays. A pane it left empty stays that.
        let back = k == 0 && viewing;
        if queue.emptied && !back {
            return None;
        }
        let pair = p.pages(lib).pair_shown();
        let mut here = p.current();
        // Still where the pairing took it, it goes back to what it showed.
        if let Some((showed, went)) = &queue.paired
            && here.and_then(|i| lib.path(i)) == Some(went.as_path())
        {
            here = lib.find(showed).or(here);
        }
        let (items, order) = with_back(p, queue, &files);
        // The pane it was on screen in shows it again.
        let to = files[0].filter(|_| back).or(here);
        let at = to.and_then(|i| items.iter().position(|&k| k == i));
        p.list_mut().list_is_from(queue.source.clone(), queue.listed);
        p.replace_items(items, order, at, true, Some);
        if let (Some(playing), Some(was)) = (p.play_mut().reel_mut(), &queue.reel) {
            playing.reel.restore(&was.reel);
        } else if back {
            p.play_mut().play_scenes(queue.reel.as_ref().map(Playing::parked));
        }
        let Some(now) = files[0].filter(|_| back).and_then(|i| lib.entries().get(i)) else {
            return Some(Again::Regroup(pair));
        };
        p.screen_mut().forget_shown();
        let place = self.place.as_ref().filter(|(was, _)| was.same_version(now));
        p.reading_mut().come_back_to(place.map(|(_, place)| BackAt { path: now.path.clone(), ..place.clone() }));
        p.meet_in_reel(now.id);
        Some(Again::Load { private: queue.private, quiet_at: queue.quiet_at })
    }
}
