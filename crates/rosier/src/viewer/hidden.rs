//! Takes hidden files out of the lists of the panes, and puts them back.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::panes::Panes;
use crate::entries::EntryIx;
use crate::library::{Library, PaneSource, Replaced};
use crate::pane::{BackAt, Pane};
use crate::reel::Playing;
use rosier_media::media::Entry;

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
    at: Instant,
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
    fn is_of(&self, p: &Pane) -> bool {
        !self.left
            && p.place == self.place
            && if self.emptied { p.source.is_none() } else { p.source == self.source && p.listed == self.listed }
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
fn take_out(p: &mut Pane, files: &[EntryIx]) -> Option<Queue> {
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
        Self { files, ids, queues, place, at: Instant::now() }
    }

    pub(crate) fn at(&self) -> Instant {
        self.at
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

    /// Takes note that the pane of `regroup` went on to the file `went` as its pages were put
    /// together anew.
    pub(crate) fn went_on(&mut self, regroup: Regroup, went: Option<PathBuf>) {
        self.queues[regroup.queue].paired = regroup.showed.zip(went);
    }
}

impl Panes {
    /// The pane that still has the list `queue` is about.
    fn with_list(&self, queue: &Queue) -> Option<usize> {
        self.list.iter().position(|p| queue.is_of(p))
    }

    /// The pane the file hidden last was on screen in.
    pub(crate) fn hidden_from(&self, last: &JustHidden) -> Option<usize> {
        self.with_list(last.queues.first()?)
    }

    /// Takes `files` out of the lists of all panes, from that of pane `ix` first. Another pane that
    /// has one of them on screen keeps them. Gives the lists as they were, and the panes whose
    /// pages may go together otherwise now.
    pub(crate) fn leave_out(&mut self, lib: &Library, ix: usize, files: &[EntryIx]) -> (Vec<Queue>, Vec<Regroup>) {
        let (mut queues, mut regroup) = (Vec::new(), Vec::new());
        let others = (0..self.list.len()).filter(|&k| k != ix);
        for k in std::iter::once(ix).chain(others) {
            let p = &mut self.list[k];
            let here = p.current();
            if k != ix && here.is_some_and(|i| files.contains(&i)) {
                continue;
            }
            let before = p.pages(lib).pair_shown();
            let Some(queue) = take_out(p, files) else { continue };
            if k != ix {
                let showed = here.and_then(|i| lib.path(i)).map(Path::to_path_buf);
                regroup.push(Regroup { ix: k, before, showed, queue: queues.len() });
            }
            queues.push(queue);
        }
        for (key, aside) in &mut self.set_aside {
            let was = aside.pane.current();
            let Some(mut queue) = take_out(&mut aside.pane, files) else { continue };
            // It keeps its source while it is away.
            queue.emptied = false;
            queue.lent = *key != aside.pane.place;
            if aside.pane.current() != was {
                aside.pane.reading_mut().forget_place();
                aside.moved_on = true;
            }
            queues.push(queue);
        }
        (queues, regroup)
    }

    /// Puts what was hidden `last` back in the `k`th list it was in, as `files` are its files now.
    /// With `viewing` the pane it was on screen in goes back to it. Gives what a pane does then.
    ///
    /// Do that before the next list. Two of them can be of one pane by now, and what it does moves
    /// that pane.
    pub(crate) fn put_back(
        &mut self,
        lib: &Library,
        last: &JustHidden,
        k: usize,
        files: &[Option<EntryIx>],
        viewing: bool,
    ) -> Option<(usize, Again)> {
        let queue = &last.queues[k];
        // One taken out of the favorites meanwhile is in their list no more.
        let of_it = |i: &EntryIx| queue.source != Some(PaneSource::Favorites) || lib.is_favorite(*i);
        let files: Vec<Option<EntryIx>> = files.iter().map(|f| f.filter(of_it)).collect();
        // Another pane of the same list may have its place while it is lent.
        let away = queue.lent && self.lent_from(queue.place).is_some_and(|p| queue.is_of(p));
        let Some(ix) = self.with_list(queue).filter(|_| !away) else {
            // Set aside since, it has the list it comes back with.
            if let Some(aside) = self.aside_from(queue.place, queue.lent, |p| queue.is_of(p)) {
                let p = &mut aside.pane;
                let (items, order) = with_back(p, queue, &files);
                let at = p.current().and_then(|i| items.iter().position(|&k| k == i));
                p.replace_items(items, order, at.or(Some(p.pos)), true, Some);
            }
            return None;
        };
        // Behind the library the lists get it back, and what each shows
        // stays. A pane it left empty stays that.
        let back = k == 0 && viewing;
        if queue.emptied && !back {
            return None;
        }
        let p = &mut self.list[ix];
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
            return Some((ix, Again::Regroup(pair)));
        };
        p.screen_mut().forget_shown();
        let place = last.place.as_ref().filter(|(was, _)| was.same_version(now));
        p.reading_mut().come_back_to(place.map(|(_, place)| BackAt { path: now.path.clone(), ..place.clone() }));
        p.meet_in_reel(now.id);
        Some((ix, Again::Load { private: queue.private, quiet_at: queue.quiet_at }))
    }
}
