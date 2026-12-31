//! Adds what a read of the database does not have yet.

use super::{BookShift, Mark, Marked, Snapshot};
use crate::db::Watch;

impl Snapshot {
    /// Adds the mark `given`, which was not saved when the database was read. The result is what the
    /// database has once it is saved (see `saver::writer`).
    pub fn give(&mut self, given: &Marked) {
        let mut mark = given.mark().clone();
        // A file that left the library takes nothing, and neither does another that has its number.
        // One written over takes nothing that was about the contents it had before.
        let another = |now: &rosier_media::media::Entry, (path, was): &(std::path::PathBuf, _), content| {
            crate::db::are_two((&now.path, now.version()), (path, *was), content)
        };
        if let Some((id, was, content)) = given.file()
            && self.index.by_id(id).is_none_or(|now| another(now, was, content))
        {
            return;
        }
        if let Some(id) = given.named() {
            let Some(now) = self.index.by_id(id) else { return };
            mark = given.renamed(now.path.clone());
        }
        match mark {
            Mark::Rating(id, 0) => _ = self.ratings.remove(&id),
            Mark::Rating(id, stars) => _ = self.ratings.insert(id, stars),
            Mark::Favorite(id, true) if self.favorites.contains(&id) => {}
            Mark::Favorite(id, true) => self.favorites.push(id),
            Mark::Favorite(id, false) => self.favorites.retain(|&f| f != id),
            Mark::Hidden(id, true) => _ = self.hidden.insert(id),
            Mark::Hidden(id, false) => _ = self.hidden.remove(&id),
            Mark::Tag(change) => _ = crate::tags::make(&mut self.tags, &change),
            Mark::Search(change) => crate::saved::make(&mut self.searches, &change),
            Mark::Watch(id, now) => {
                let read = self.watch.entry(id).or_default();
                let (duration, finished) = (now.duration.or(read.duration), now.finished || read.finished);
                *read = Watch { duration, finished, ..now };
            }
            Mark::Unfinished(id) => self.watch.get_mut(&id).into_iter().for_each(|w| w.finished = false),
            Mark::Heat(id, now) => {
                let read = self.heat.remove(&id);
                self.heat.insert(id, crate::db::most_watched(read.as_deref(), &now));
            }
            Mark::Loop(id, Some(ab)) => _ = self.loops.insert(id, ab),
            Mark::Loop(id, None) => _ = self.loops.remove(&id),
            Mark::Turn(path, 0) => _ = self.turns.remove(&path),
            Mark::Turn(path, turn) => _ = self.turns.insert(path, turn),
            Mark::Bookmarks(path, changes) => {
                let pages = self.bookmarks.entry(path.clone()).or_default();
                changes
                    .into_iter()
                    .for_each(|(page, on)| _ = if on { pages.insert(page) } else { pages.remove(&page) });
                if pages.is_empty() {
                    self.bookmarks.remove(&path);
                }
            }
            // The book was written over, and what is kept is for the new one.
            Mark::Shift(_, _, now)
                if given.named().and_then(|id| self.index.by_id(id)).is_some_and(|e| !now.is_for(e)) => {}
            Mark::Shift(path, was, now) => {
                let kept = self.shifts.remove(&path).unwrap_or_else(|| BookShift::with_nothing_of(&now));
                let kept = kept.changed(&was, &now);
                if !kept.is_empty() {
                    self.shifts.insert(path, kept);
                }
            }
            Mark::Layout(path, Some(bits)) => _ = self.layouts.insert(path, bits),
            Mark::Layout(path, None) => _ = self.layouts.remove(&path),
            Mark::Crop(path, crop) => _ = self.crops.insert(path, crop),
            // `Recent::merge` joins the two lists by the time each was opened.
            Mark::Recent(..) => {}
        }
    }
}
