//! Where the user stopped watching and reading, until it is saved.

use std::collections::{HashMap, HashSet};

use super::Saver;
use crate::app::marks::only_looked_into;
use crate::entries::EntryIx;
use crate::library::{Library, Place};
use crate::pane::{Pane, plays_listed};
use rosier_media::media::Version;

/// Whether item `id`, taken off Continue watching at a place kept in `dropped`,
/// still stands there at `at`, not `apart` from it (a second, or half a page).
///
/// Its place is not noted again while it does. Once it moved on, it counts
/// again and the kept place is let go.
fn still_dropped(dropped: &mut HashMap<i64, f64>, id: Option<i64>, at: f64, apart: f64) -> bool {
    let Some(id) = id else { return false };
    let Some(&kept) = dropped.get(&id) else { return false };
    if (at - kept).abs() < apart {
        return true;
    }
    dropped.remove(&id);
    false
}

/// The file in pane `p` whose place, end, loop and watched parts may be noted. None in `private`
/// mode, for a file opened in it, and for one written over while the old one plays on.
pub(crate) fn noted_for(lib: &Library, p: &Pane, private: bool) -> Option<EntryIx> {
    p.current().filter(|&i| !private && !p.opened_private && plays_listed(lib, p, i))
}

/// Notes in `lib` where the video in pane `p` is now, `pos` of `dur` seconds
/// in, and gives the place to save.
///
/// None when nothing is to be saved. That is so while it stands where it was
/// noted last (paused, as another rosier may have saved a later place since) or where it was
/// taken off Continue watching (`dropped`) or left in private mode, while it reads 0 on its way to the
/// point it resumes at (which must not wipe that point), and when the file was
/// written over while the old one plays on (see `plays_listed`).
fn note_place(
    lib: &mut Library,
    dropped: &mut HashMap<i64, f64>,
    p: &mut Pane,
    (pos, dur): (f64, f64),
    now: i64,
) -> Option<Place> {
    let finished = p.reading_mut().video_finished(pos, dur);
    // The caller notes nothing in private mode.
    let i = noted_for(lib, p, false)?;
    if pos <= crate::pane::START && !p.reading.noted.sought_start || only_looked_into(lib, p, i) {
        return None;
    }
    // Stepped to and started from its beginning: where it was left stays until it plays on past
    // the margin. From then on its place is saved as any other, also one sought back to.
    if pos >= crate::library::watched::RESUME_MARGIN {
        p.reading_mut().noted_mut().keeps_left = false;
    }
    let noted = &p.reading.noted;
    if noted.keeps_left && !noted.sought_start {
        return None;
    }
    if !p.reading_mut().noted_mut().is_at(pos, finished)
        || still_dropped(dropped, lib.entries().get(i).map(|e| e.id), pos, 1.0)
    {
        return None;
    }
    lib.record(i, pos, dur, finished, now)
}

/// Watching and reading not saved yet.
#[derive(Default)]
pub(super) struct Unsaved {
    /// Places in videos and books, by item id.
    watch: HashMap<i64, Place>,
    /// Videos whose watch profile changed, with the version of the file that was watched.
    heat: HashMap<i64, Version>,
    /// Videos and books taken off Continue watching while a pane holds
    /// them, by item id, with where they stood (seconds, or the book's
    /// page). Their place is not noted again until they move on from there.
    dropped: HashMap<i64, f64>,
}

impl Unsaved {
    /// Adds what was `noted`. A file seen to its end since the last save stays finished, wherever
    /// it is now.
    fn note(&mut self, place: Place) {
        let id = place.id();
        self.watch.insert(id, place.after(self.watch.get(&id)));
    }

    /// Forgets everything about the files `ids`.
    fn forget(&mut self, ids: &HashSet<i64>) {
        self.watch.retain(|id, _| !ids.contains(id));
        self.heat.retain(|id, _| !ids.contains(id));
        self.dropped.retain(|id, _| !ids.contains(id));
    }
}

impl Saver {
    /// Takes note of where the video in pane `p` is, `at` of its length (see `note_place`).
    pub(crate) fn note_video(&mut self, lib: &mut Library, p: &mut Pane, at: (f64, f64), now: i64) {
        if let Some(noted) = note_place(lib, &mut self.unsaved.dropped, p, at, now) {
            self.note(noted);
        }
    }

    #[cfg(test)]
    pub(crate) fn note_any(&mut self, noted: Option<Place>) {
        noted.into_iter().for_each(|noted| self.note(noted));
    }

    /// Takes note of a place, to be saved.
    pub(crate) fn note(&mut self, place: Place) {
        self.unsaved.note(place);
    }

    /// Takes note that more of the video `id` was watched, whose file is `of` that version.
    pub(crate) fn note_watched(&mut self, (id, of): (i64, Version)) {
        self.unsaved.heat.insert(id, of);
    }

    /// Whether item `id` still stands where it was taken off Continue watching (see
    /// `still_dropped`).
    pub(crate) fn still_dropped(&mut self, id: Option<i64>, at: f64, apart: f64) -> bool {
        still_dropped(&mut self.unsaved.dropped, id, at, apart)
    }

    /// Item `id` was taken off Continue watching where a pane holds it, `at`.
    pub(crate) fn dropped_at(&mut self, id: i64, at: f64) {
        self.unsaved.dropped.insert(id, at);
    }

    /// The places and the videos watched since the last save.
    pub(crate) fn take_places(&mut self) -> (HashMap<i64, Place>, HashMap<i64, Version>) {
        (std::mem::take(&mut self.unsaved.watch), std::mem::take(&mut self.unsaved.heat))
    }

    /// Takes back the place of `id` that is not saved yet.
    pub(crate) fn take_place(&mut self, id: i64) -> Option<Place> {
        self.unsaved.watch.remove(&id)
    }

    /// Forgets everything about the files `ids`.
    pub(crate) fn forget_files(&mut self, ids: &HashSet<i64>) {
        self.unsaved.forget(ids);
    }
}

#[cfg(test)]
impl Saver {
    pub(crate) fn places(&self) -> HashMap<i64, crate::db::Watch> {
        self.unsaved.watch.iter().map(|(id, place)| (*id, place.watch())).collect()
    }

    pub(crate) fn watched(&self) -> HashSet<i64> {
        self.unsaved.heat.keys().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place taken off Continue watching goes with the file it was in.
    #[test]
    fn nothing_noted_of_a_file_outlives_it() {
        let lib = crate::library::tests::photos(&[("/a.jpg", 0), ("/b.jpg", 0)]);
        let watch = crate::db::Watch { position: 7.0, ..Default::default() };
        let mut unsaved = Unsaved::default();
        for id in [1, 2] {
            unsaved.note(lib.a_place(id, watch));
            unsaved.heat.insert(id, lib.entries()[crate::entries::nr(0)].version());
            unsaved.dropped.insert(id, 7.0);
        }
        unsaved.forget(&HashSet::from([1]));
        assert!(!unsaved.watch.contains_key(&1) && !unsaved.heat.contains_key(&1));
        assert_eq!(unsaved.dropped.keys().collect::<Vec<_>>(), [&2]);
        assert!(unsaved.watch.contains_key(&2) && unsaved.heat.contains_key(&2));
    }
}
