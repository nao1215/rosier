//! Delete in the viewer hides the file on screen, and Ctrl+Z brings it back.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::Context;

use crate::app::{Rosier, Screen};
use crate::entries::EntryIx;
use crate::jobs;
use crate::library::{Library, PaneSource, Scope};
use crate::pane::{BackAt, Pane};
use crate::reel::Playing;
use crate::render_images::drop_images;
use rosier_media::media::Entry;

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

/// The files a pane goes through, and their order from before a shuffle.
pub(crate) type Order = (Vec<EntryIx>, Option<Vec<EntryIx>>);

pub(crate) fn order_of(p: &Pane) -> Order {
    (p.items.clone(), p.unshuffled.clone())
}

/// What Delete hid last in the viewer.
pub(crate) struct JustHidden {
    /// The file, and the RAW files that went with it.
    files: Vec<PathBuf>,
    /// The lists they were in, that of the pane it was on screen in first.
    queues: Vec<Queue>,
    /// Where the pane was in the file, as that was then.
    place: Option<(Entry, BackAt)>,
    at: Instant,
}

impl JustHidden {
    /// Has the undo find the files under the names `renamed` gave them.
    pub(crate) fn renamed(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        for file in &mut self.files {
            if let Some((_, to)) = renamed.iter().find(|(from, _)| from == file) {
                file.clone_from(to);
            }
        }
    }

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
}

/// Where the hidden files were in the list of a pane.
struct Queue {
    /// The pane's place in the split (see `Pane::place`), as its number changes
    /// when the split does.
    place: usize,
    /// What it played. With something else in it since, the list is another.
    source: Option<PaneSource>,
    listed: bool,
    /// The places in the list, and in the order from before a shuffle, each
    /// with the number of the file in `JustHidden::files`.
    places: Vec<(usize, usize)>,
    unshuffled: Option<Vec<(usize, usize)>>,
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

/// `places` in a list that was `before` and took files in or let some go since, as `after`.
/// Each stays behind the file it was behind.
fn moved_along(places: &mut [(usize, usize)], before: &[EntryIx], after: &[EntryIx]) {
    for (n, (place, _)) in places.iter_mut().enumerate() {
        // Those hidden with it came before it and are not in the lists.
        let rest = place.saturating_sub(n);
        // The one right before it may be gone, and then it is the next one up.
        let behind = before.iter().take(rest).rev().find_map(|file| after.iter().position(|k| k == file));
        let at = behind.map_or(0, |k| k + 1);
        *place = at + n;
    }
}

impl JustHidden {
    /// Takes note that the pane at `place` took files in or let some go. Its list, and the
    /// order from before a shuffle, went from `before` to `after`.
    pub(crate) fn took_in(&mut self, place: usize, before: &Order, after: &Order) {
        for queue in self.queues.iter_mut().filter(|q| q.place == place) {
            moved_along(&mut queue.places, &before.0, &after.0);
            if let (Some(places), Some(was), Some(now)) = (&mut queue.unshuffled, &before.1, &after.1) {
                moved_along(places, was, now);
            }
        }
    }

    /// Takes note that the pane at `place` goes through another list now.
    pub(crate) fn leave(&mut self, place: usize) {
        for queue in self.queues.iter_mut().filter(|q| q.place == place) {
            queue.left = true;
        }
    }
}

/// Where in `list` each of `files` is.
fn places(list: &[EntryIx], files: &[EntryIx]) -> Vec<(usize, usize)> {
    let of = |(at, i)| files.iter().position(|f| f == i).map(|k| (at, k));
    list.iter().enumerate().filter_map(of).collect()
}

/// Puts `files` back in `list` at `places`, in the order they were taken out.
fn put_back(list: &mut Vec<EntryIx>, places: &[(usize, usize)], files: &[Option<EntryIx>]) {
    for &(at, k) in places {
        if let Some(i) = files[k].filter(|i| !list.contains(i)) {
            list.insert(at.min(list.len()), i);
        }
    }
}

/// Takes `files` out of the list of pane `p`, which stays on what it shows or
/// goes to the next. None when it has none of them.
fn take_out(p: &mut Pane, files: &[EntryIx]) -> Option<Queue> {
    let places_in = places(&p.items, files);
    if places_in.is_empty() {
        return None;
    }
    let without = |list: &[EntryIx]| list.iter().copied().filter(|k| !files.contains(k)).collect::<Vec<_>>();
    let items = without(&p.items);
    let queue = Queue {
        place: p.place,
        source: p.source.clone(),
        listed: p.listed,
        unshuffled: p.unshuffled.as_deref().map(|order| places(order, files)),
        emptied: items.is_empty(),
        left: false,
        lent: false,
        paired: None,
        reel: p.reel.as_ref().map(Playing::parked),
        private: p.opened_private,
        quiet_at: p.noted.quiet_at,
        places: places_in,
    };
    // Those before it that go too bring the next one forward.
    let before = queue.places.iter().filter(|(at, _)| *at < p.pos).count();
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
        (Some(order), Some(places)) => {
            put_back(order, places, files);
            put_back(&mut items, &queue.places, files);
        }
        // The shuffle ended since, or began.
        (None, Some(places)) => put_back(&mut items, places, files),
        (Some(order), None) => {
            put_back(order, &queue.places, files);
            put_back(&mut items, &queue.places, files);
        }
        (None, None) => put_back(&mut items, &queue.places, files),
    }
    (items, order)
}

impl crate::viewer::Viewer {
    /// The pictures of a folder read as pages on screen in pane `ix`, two side by side
    /// or one. None when it shows
    /// something else.
    pub(crate) fn pair_shown(&self, lib: &Library, ix: usize) -> Option<Vec<PathBuf>> {
        Some(self.pair_versions(lib, ix)?.into_iter().map(|e| e.path).collect())
    }

    /// The same, as the files are now.
    pub(crate) fn pair_versions(&self, lib: &Library, ix: usize) -> Option<Vec<rosier_media::media::Entry>> {
        let p = &self.panes[ix];
        let kind = |i: EntryIx| lib.entries().get(i).map(|e| e.kind);
        let picture = p.current().and_then(kind) == Some(rosier_media::media::Kind::Image);
        let pairs = picture && p.book.is_none() && p.layout.is_some_and(|l| !l.vertical);
        let (pages, _) = self.book_view(lib, ix).filter(|_| pairs)?;
        Some(pages)
    }

    /// The pane the file hidden last was on screen in.
    pub(crate) fn hidden_from(&self) -> Option<usize> {
        self.pane_with(self.just_hidden.as_ref()?.queues.first()?)
    }
}

impl Rosier {
    /// Has the panes go past the files hidden in the library, once its list is without them. The
    /// one on screen stays, and a pane that goes through the hidden files keeps them.
    pub(crate) fn panes_leave_out_hidden(&mut self, cx: &mut Context<Self>) {
        let lib = &self.base.lib;
        let hidden = |p: &Pane| -> HashSet<EntryIx> {
            if p.given || p.list().is_some_and(|list| list.scope == Scope::Hidden) {
                return HashSet::new();
            }
            p.items.iter().copied().filter(|&i| lib.is_hidden(i) && p.current() != Some(i)).collect()
        };
        let aside = self.viewer.set_aside.iter().map(|(key, a)| (*key, hidden(&a.pane))).collect();
        let panes = self.viewer.panes.iter().enumerate().map(|(ix, p)| (ix, hidden(p))).collect();
        self.panes_let_go(aside, panes, cx);
    }

    /// Hides the picture or video on screen in pane `ix`, which goes on to the
    /// next file. A page of a book is left alone, and so are a file only looked
    /// at, which the library does not hold, and one that is hidden already.
    pub(crate) fn hide_shown(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(i) = self.viewer.mark_target(&self.base.lib, ix).filter(|_| self.viewer.panes[ix].book.is_none())
        else {
            return;
        };
        if self.base.lib.is_hidden(i) || !self.base.lib.entries().get(i).is_some_and(|e| crate::library::kept(e.id)) {
            return;
        }
        // Where a video stopped is kept with it.
        self.viewer.note_video_places(&mut self.base);
        let file = self.base.lib.entries()[i].clone();
        // An old video that plays on after its file was written over has its own place.
        let of_it = crate::app::marks::plays_listed(&self.base.lib, &self.viewer.panes[ix], i);
        let place =
            self.viewer.panes[ix].place_in(Some(file.path.clone())).filter(|_| of_it).map(|place| (file, place));
        let mut files: Vec<EntryIx> =
            self.base.lib.raws_beside(i).into_iter().filter(|&raw| !self.base.lib.is_hidden(raw)).collect();
        self.toggle_hidden(i, cx);
        files.retain(|&raw| self.base.lib.is_hidden(raw));
        files.insert(0, i);
        // They leave the library's lists at once. A tile hidden there stays
        // until another list is chosen, but this one is not on show.
        for &k in &files {
            self.base.lib.leaves_now(k);
        }
        self.reshow();
        let mut queues = Vec::new();
        // The other panes go past them too, but for one that has one on screen.
        let others = (0..self.viewer.panes.len()).filter(|&k| k != ix);
        for k in std::iter::once(ix).chain(others) {
            let pair = self.viewer.pair_shown(&self.base.lib, k);
            let here = self.viewer.panes[k].current();
            if k != ix && here.is_some_and(|i| files.contains(&i)) {
                continue;
            }
            let Some(mut queue) = take_out(&mut self.viewer.panes[k], &files) else { continue };
            if k != ix && self.pair_again(k, pair, cx) {
                let path = |i: Option<EntryIx>| Some(self.base.lib.path(i?)?.to_path_buf());
                queue.paired = path(here).zip(path(self.viewer.panes[k].current()));
            }
            if k == ix && self.base.saver.private() {
                queue.quiet_at = place.as_ref().map(|(_, place)| place.at);
            }
            queues.push(queue);
        }
        for (key, aside) in &mut self.viewer.set_aside {
            let was = aside.pane.current();
            let Some(mut queue) = take_out(&mut aside.pane, &files) else { continue };
            // It keeps its source while it is away.
            queue.emptied = false;
            queue.lent = *key != aside.pane.place;
            if aside.pane.current() != was {
                aside.pane.forget_place();
                aside.moved_on = true;
            }
            queues.push(queue);
        }
        let p = &mut self.viewer.panes[ix];
        p.forget_shown();
        if p.items.is_empty() {
            drop_images(p.clear(), cx);
        } else {
            self.load_current(ix, cx);
        }
        // Gone while the note shows.
        self.viewer.let_go_of_strip();
        let at = Instant::now();
        let files = files.into_iter().map(|k| self.base.lib.entries()[k].path.clone()).collect();
        self.viewer.just_hidden = Some(JustHidden { files, queues, place, at });
        jobs::later(cx, undo_time(), move |this, cx| {
            if this.viewer.just_hidden.as_ref().is_some_and(|h| h.at == at) {
                this.viewer.just_hidden = None;
                cx.notify();
            }
        });
        if self.base.screen == Screen::Split && self.viewer.panes.iter().all(|p| p.current().is_none()) {
            self.go_browse(None, cx);
        }
        cx.notify();
    }

    /// Reads the two pages side by side in pane `ix` again when they are no
    /// longer those of `before`, as its list changed and with it what goes
    /// beside what. Returns whether they are others. A column gets the pages it
    /// lacks.
    pub(crate) fn pair_again(&mut self, ix: usize, before: Option<Vec<PathBuf>>, cx: &mut Context<Self>) -> bool {
        let others = before.is_some() && self.viewer.pair_shown(&self.base.lib, ix) != before;
        if others {
            self.reload_current(ix, cx);
        } else if self.viewer.strip_at(&self.base.lib, ix).is_some() {
            // Pages that moved up in a column.
            self.viewer.fill_strip(&mut self.base, ix, cx);
        }
        others
    }

    /// Shows what was hidden last again, in the lists and places it had. In the
    /// library it is selected.
    pub(crate) fn unhide_last(&mut self, cx: &mut Context<Self>) {
        let Some(last) = self.viewer.just_hidden.take() else { return };
        // One shown again by other means meanwhile is left as it is.
        let files: Vec<Option<EntryIx>> =
            last.files.iter().map(|f| self.base.lib.find(f).filter(|&i| self.base.lib.is_hidden(i))).collect();
        for &i in files.iter().flatten() {
            self.show_again(i);
        }
        self.reshow();
        let tile = files[0].and_then(|i| self.browser.listed_tile_of(i));
        if let Some(i) = tile.filter(|_| self.base.screen == Screen::Browse) {
            self.browser.select(i);
        }
        for (k, queue) in last.queues.iter().enumerate() {
            // One taken out of the favorites meanwhile is in their list no more.
            let of_it = |i: &EntryIx| queue.source != Some(PaneSource::Favorites) || self.base.lib.is_favorite(*i);
            let files: Vec<Option<EntryIx>> = files.iter().map(|f| f.filter(of_it)).collect();
            // Another pane of the same list may have its place while it is lent.
            let away = queue.lent && self.viewer.lent_from(queue.place).is_some_and(|p| queue.is_of(p));
            let Some(ix) = self.viewer.pane_with(queue).filter(|_| !away) else {
                // Set aside since, it has the list it comes back with.
                if let Some(aside) = self.viewer.aside_from(queue.place, queue.lent, |p| queue.is_of(p)) {
                    let p = &mut aside.pane;
                    let (items, order) = with_back(p, queue, &files);
                    let at = p.current().and_then(|i| items.iter().position(|&k| k == i));
                    p.replace_items(items, order, at.or(Some(p.pos)), true, Some);
                }
                continue;
            };
            // Behind the library the lists get it back, and what each shows
            // stays. A pane it left empty stays that.
            let back = k == 0 && self.base.screen == Screen::Split;
            if queue.emptied && !back {
                continue;
            }
            let pair = self.viewer.pair_shown(&self.base.lib, ix);
            let p = &mut self.viewer.panes[ix];
            let mut here = p.current();
            // Still where the pairing took it, it goes back to what it showed.
            if let Some((showed, went)) = &queue.paired
                && here.and_then(|i| self.base.lib.path(i)) == Some(went.as_path())
            {
                here = self.base.lib.find(showed).or(here);
            }
            let (items, order) = with_back(p, queue, &files);
            // The pane it was on screen in shows it again.
            let to = files[0].filter(|_| back).or(here);
            let at = to.and_then(|i| items.iter().position(|&k| k == i));
            p.list_is_from(queue.source.clone(), queue.listed);
            p.replace_items(items, order, at, true, Some);
            if let (Some(playing), Some(was)) = (p.reel_mut(), &queue.reel) {
                playing.reel.restore(&was.reel);
            } else if back {
                p.play_scenes(queue.reel.as_ref().map(Playing::parked));
            }
            if back && files[0].is_some() {
                p.forget_shown();
                let now = files[0].and_then(|i| self.base.lib.entries().get(i));
                let place = last.place.as_ref().zip(now).filter(|((was, _), now)| was.same_version(now));
                p.come_back_to(place.map(|((_, place), now)| BackAt { path: now.path.clone(), ..place.clone() }));
                now.into_iter().for_each(|now| p.meet_in_reel(now.id));
                self.load_current(ix, cx);
                self.viewer.panes[ix].also_seen_in(queue.private);
                self.viewer.panes[ix].noted_mut().quiet(queue.quiet_at);
            } else {
                let _ = self.pair_again(ix, pair, cx);
            }
        }
        cx.notify();
    }
}

impl crate::viewer::Viewer {
    /// The pane that still has the list `queue` is about.
    fn pane_with(&self, queue: &Queue) -> Option<usize> {
        self.panes.iter().position(|p| queue.is_of(p))
    }
}
