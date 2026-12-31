//! What the user marked.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::index::kept;
use super::{Library, Mark, RATED_MIN};
use crate::entries::EntryIx;
use crate::tags::Tags;
use rosier_media::media::Kind;

/// What the user marked files with, by item id.
#[derive(Default)]
pub struct Marks {
    /// Favorite item ids, in the order they were added.
    pub(super) favorites: Vec<i64>,
    pub(super) favorite_set: HashSet<i64>,
    /// Files hidden one by one, by item id. They stay in `entries` (the
    /// hidden list shows them) but no other list does.
    pub(super) hidden: HashSet<i64>,
    /// Files hidden or shown again since the grid last changed list. They stay
    /// where they are until then, so a tile does not vanish under the pointer.
    pub(super) lingering: HashSet<i64>,
    /// Stars (1 to 5) of rated files, by item id.
    pub(super) ratings: HashMap<i64, u8>,
    /// The user's own tags, by item id too.
    pub(super) tags: crate::tags::Tags,
    /// The A-B loop set in a video, in seconds, by item id.
    pub(super) loops: HashMap<i64, (f64, f64)>,
}

impl Marks {
    /// The files hidden or shown again until now need not stay where they are.
    pub(super) fn settle_hidden(&mut self) {
        self.lingering.clear();
    }

    pub fn tags(&self) -> &Tags {
        &self.tags
    }

    /// Makes `change` to the tags. None when it was none.
    pub(super) fn change_tags(&mut self, change: crate::tags::Change) -> Option<Mark> {
        self.tags.change(&change).then_some(Mark::Tag(change))
    }

    pub(super) fn is_favorite(&self, id: i64) -> bool {
        self.favorite_set.contains(&id)
    }

    /// Makes file `id` a favorite, or takes it out. None when it is so already.
    pub(super) fn set_favorite(&mut self, id: i64, on: bool) -> Option<Mark> {
        if self.is_favorite(id) == on {
            return None;
        }
        if on {
            self.favorite_set.insert(id);
            self.favorites.push(id);
        } else {
            self.favorite_set.remove(&id);
            self.favorites.retain(|&f| f != id);
        }
        Some(Mark::Favorite(id, on))
    }

    /// The stars of file `id`, 0 when it has none.
    pub(super) fn rating(&self, id: i64) -> u8 {
        self.ratings.get(&id).copied().unwrap_or(0)
    }

    /// The files with `RATED_MIN` stars or more, in no order.
    pub(super) fn rated(&self) -> impl Iterator<Item = i64> {
        self.ratings.iter().filter(|&(_, &stars)| stars >= RATED_MIN).map(|(id, _)| *id)
    }

    /// Gives file `id` `stars` (0 to 5, where 0 takes the rating away).
    pub(super) fn set_rating(&mut self, id: i64, stars: u8) -> Mark {
        let stars = stars.min(5);
        if stars == 0 {
            self.ratings.remove(&id);
        } else {
            self.ratings.insert(id, stars);
        }
        Mark::Rating(id, stars)
    }

    /// The A-B loop kept for video `id`.
    pub(super) fn loop_of(&self, id: i64) -> Option<(f64, f64)> {
        self.loops.get(&id).copied()
    }

    /// Keeps the A-B loop of video `id`, or forgets it (None). None when that changed
    /// nothing.
    pub(super) fn set_loop(&mut self, id: i64, ab: Option<(f64, f64)>) -> Option<Mark> {
        let before = match ab {
            Some(ab) => self.loops.insert(id, ab),
            None => self.loops.remove(&id),
        };
        (before != ab).then_some(Mark::Loop(id, ab))
    }

    /// Hides file `id`, or shows it again. It stays where it is (see `lingering`). Returns whether
    /// it is hidden now.
    pub(super) fn toggle_hidden(&mut self, id: i64) -> bool {
        let on = self.hidden.insert(id);
        if !on {
            self.hidden.remove(&id);
        }
        self.lingering.insert(id);
        on
    }

    /// Forgets all that was given to the files `ids`.
    pub(super) fn forget(&mut self, ids: &HashSet<i64>) {
        self.favorites.retain(|id| !ids.contains(id));
        self.favorite_set.retain(|id| !ids.contains(id));
        self.hidden.retain(|id| !ids.contains(id));
        self.lingering.retain(|id| !ids.contains(id));
        self.ratings.retain(|id, _| !ids.contains(id));
        self.tags.forget(ids);
    }

    /// File `id`, hidden just now, leaves the lists at once.
    pub(super) fn leaves_now(&mut self, id: i64) {
        self.lingering.remove(&id);
    }
}

impl Library {
    /// The videos in the library that have scenes, in its order, with those (see
    /// `scenes::of_video`).
    pub fn scenes(&self, of: crate::prefs::ScenesOf) -> Vec<(EntryIx, Vec<crate::scenes::Scene>)> {
        let loops = self.marks.loops.keys().filter(|_| of.loops());
        let ids: BTreeSet<i64> =
            loops.chain(self.watched.heat.keys().filter(|_| of.watched())).copied().filter(|&id| kept(id)).collect();
        let of_video = |id: i64| {
            let i =
                self.files.find_id(id).filter(|&i| self.files.entries[i].kind == Kind::Video && !self.is_hidden(i))?;
            let bins = self.watched.heat.get(&id).filter(|_| of.watched()).map_or(&[][..], |bins| bins);
            let ab = self.marks.loops.get(&id).copied().filter(|_| of.loops());
            let parts = crate::scenes::of_video(ab, bins, self.watch_of(i).duration);
            let scenes: Vec<_> =
                parts.into_iter().map(|(from, to)| crate::scenes::Scene { item: id, from, to }).collect();
            (!scenes.is_empty()).then_some((i, scenes))
        };
        let mut out: Vec<_> = ids.into_iter().filter_map(of_video).collect();
        out.sort_unstable_by_key(|&(i, _)| i);
        out
    }
}
