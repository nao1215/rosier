//! What the user marked, and where they stopped watching or reading.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::index::kept;
use super::since::Touched;
use super::{HEAT_BINS, Library, Mark, Marked, RESUME_MARGIN, note_end};
use crate::db::Watch;
use crate::entries::EntryIx;
use crate::tags::Tags;
use rosier_media::media::Kind;

/// What the user marked files with and how far each was seen, by item id.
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
    /// Length and stopping point of videos, and page count and page
    /// reached of books, by item id.
    pub(super) watch: HashMap<i64, Watch>,
    /// Seconds watched in each of `HEAT_BINS` stretches of a video, by item id.
    /// Parts watched again stand out.
    pub(super) heat: HashMap<i64, Vec<f32>>,
}

impl Marks {
    /// The files hidden or shown again until now need not stay where they are.
    pub fn settle_hidden(&mut self) {
        self.lingering.clear();
    }

    /// Notes a video's length or a book's page count read in the background.
    pub fn set_duration(&mut self, id: i64, dur: f64) {
        self.watch.entry(id).or_default().duration = Some(dur);
    }

    pub fn tags(&self) -> &Tags {
        &self.tags
    }
}

/// Whether a video of `dur` seconds is watched to its end at `pos`. The credits
/// need not be.
///
/// `RESUME_MARGIN` does not count here, or a clip of a few seconds would be
/// finished as soon as it opened.
pub fn at_video_end(pos: f64, dur: f64) -> bool {
    dur > 0.0 && pos >= dur * 0.95
}

impl Library {
    /// Hides entry `i` from the library, or shows it again. It stays where
    /// it is (see `lingering`).
    #[must_use]
    pub fn toggle_hidden(&mut self, i: EntryIx) -> Option<Marked> {
        let id = self.files.entries.get(i)?.id;
        self.since.changed.marks.insert((Touched::Hidden, id));
        let on = self.marks.hidden.insert(id);
        if !on {
            self.marks.hidden.remove(&id);
        }
        self.marks.lingering.insert(id);
        self.files.count(i, !on);
        Some(self.marked(Mark::Hidden(id, on)))
    }

    pub fn is_favorite(&self, i: EntryIx) -> bool {
        self.files.entries.get(i).is_some_and(|e| self.marks.favorite_set.contains(&e.id))
    }

    /// The file at `i`, hidden just now, leaves the lists at once.
    pub fn leaves_now(&mut self, i: EntryIx) {
        if let Some(e) = self.files.entries.get(i) {
            self.marks.lingering.remove(&e.id);
        }
    }

    /// Makes entry `i` a favorite, or takes it out. None when it is so already.
    #[must_use]
    pub fn set_favorite(&mut self, i: EntryIx, on: bool) -> Option<Marked> {
        if self.is_favorite(i) == on {
            return None;
        }
        let id = self.files.entries.get(i)?.id;
        self.since.changed.marks.insert((Touched::Favorite, id));
        if on {
            self.marks.favorite_set.insert(id);
            self.marks.favorites.push(id);
        } else {
            self.marks.favorite_set.remove(&id);
            self.marks.favorites.retain(|&f| f != id);
        }
        Some(self.marked(Mark::Favorite(id, on)))
    }

    /// Entry `i`'s stars, 0 when it has none.
    pub fn rating(&self, i: EntryIx) -> u8 {
        self.files.entries.get(i).and_then(|e| self.marks.ratings.get(&e.id)).copied().unwrap_or(0)
    }

    /// Gives entry `i` `stars` (0 to 5, where 0 takes the rating away).
    #[must_use]
    pub fn set_rating(&mut self, i: EntryIx, stars: u8) -> Option<Marked> {
        let id = self.files.entries.get(i)?.id;
        self.since.changed.marks.insert((Touched::Rating, id));
        let stars = stars.min(5);
        if stars == 0 {
            self.marks.ratings.remove(&id);
        } else {
            self.marks.ratings.insert(id, stars);
        }
        Some(self.marked(Mark::Rating(id, stars)))
    }

    /// The A-B loop kept for the video at entry `i`.
    pub fn loop_of(&self, i: EntryIx) -> Option<(f64, f64)> {
        self.marks.loops.get(&self.files.entries.get(i)?.id).copied()
    }

    /// Keeps the A-B loop of the video at entry `i`, or forgets it (None). None when that changed
    /// nothing.
    #[must_use]
    pub fn set_loop(&mut self, i: EntryIx, ab: Option<(f64, f64)>) -> Option<Marked> {
        let id = self.files.entries.get(i)?.id;
        let before = match ab {
            Some(ab) => self.marks.loops.insert(id, ab),
            None => self.marks.loops.remove(&id),
        };
        (before != ab).then(|| self.since.changed.marks.insert((Touched::Loop, id)))?;
        Some(self.marked(Mark::Loop(id, ab)))
    }

    /// The video's length in seconds, or the book's page count, once known.
    pub fn duration(&self, i: EntryIx) -> Option<f64> {
        self.marks.watch.get(&self.files.entries.get(i)?.id)?.duration
    }

    /// Where to start entry `i`, which is where the user stopped, unless that
    /// was at the very start or end.
    pub fn resume_at(&self, i: EntryIx) -> Option<f64> {
        let w = self.marks.watch.get(&self.files.entries.get(i)?.id)?;
        (w.position > 0.0).then_some(w.position)
    }

    /// How far into entry `i` the user got, 0 to 1, for the tile's bar.
    pub fn progress(&self, i: EntryIx) -> Option<f32> {
        let w = self.marks.watch.get(&self.files.entries.get(i)?.id)?;
        let d = w.duration.filter(|d| *d > 0.0)?;
        (w.position > 0.0).then(|| (w.position / d).clamp(0.0, 1.0) as f32)
    }

    /// Notes that entry `i` is at `pos` of `dur` seconds. Returns the item id
    /// and what to save, when that changed.
    ///
    /// Near the start nothing is kept. Near the end it counts as watched and
    /// starts over next time. `finished` marks it as watched to its end, for
    /// good (see `at_video_end`), and what to save says whether it was now. The
    /// mark from before may have been taken off in another rosier since.
    pub fn record(&mut self, i: EntryIx, pos: f64, dur: f64, finished: bool, now: i64) -> Option<(i64, Watch)> {
        let id = self.files.entries.get(i)?.id;
        let w = self.marks.watch.entry(id).or_default();
        if dur > 0.0 {
            w.duration = Some(dur);
        }
        let near_end = dur > 0.0 && pos >= dur - RESUME_MARGIN || at_video_end(pos, dur);
        let position = if pos < RESUME_MARGIN || near_end { 0.0 } else { pos };
        w.finished |= finished;
        let ended = note_end(&mut self.since.ended, id, finished);
        if position == 0.0 && w.position == 0.0 && !ended {
            return None;
        }
        w.position = position;
        w.at = now;
        self.since.changed.places.insert(id);
        Some((id, Watch { finished, ..*w }))
    }

    /// Takes entry `i` off Continue watching by forgetting where it stopped, as
    /// when it is watched or read to its end.
    ///
    /// Its length and its watched parts stay. Returns the item id and what to
    /// save, or None when it had no place to forget.
    pub fn forget_place(&mut self, i: EntryIx) -> Option<(i64, Watch)> {
        let id = self.files.entries.get(i)?.id;
        let w = self.marks.watch.get_mut(&id).filter(|w| w.position > 0.0)?;
        w.position = 0.0;
        self.since.changed.places.insert(id);
        Some((id, Watch { finished: false, ..*w }))
    }

    /// The page to open book entry `i` at, which is where reading stopped,
    /// unless that was the first page or the book was read to its end.
    pub fn resume_book_at(&self, i: EntryIx) -> Option<f64> {
        let w = self.marks.watch.get(&self.files.entries.get(i)?.id)?;
        (w.position >= 1.0).then_some(w.position)
    }

    /// Notes that book entry `i` of `pages` pages is open at `at` (see `BackAt`). `last` says
    /// that this is its last view. Returns the item id and what to save if that changed.
    ///
    /// On the first page nothing is kept, and on the last view it opens at its
    /// start next time. `finished` marks it as read to its end, for good (what to
    /// save says it as in `record`).
    pub fn record_in_book(
        &mut self,
        i: EntryIx,
        at: f64,
        pages: usize,
        last: bool,
        finished: bool,
        now: i64,
    ) -> Option<(i64, Watch)> {
        if pages == 0 {
            return None;
        }
        let id = self.files.entries.get(i)?.id;
        let w = self.marks.watch.entry(id).or_default();
        let position = if last || at < 1.0 { 0.0 } else { at };
        w.finished |= finished;
        let ended = note_end(&mut self.since.ended, id, finished);
        if w.position == position && !ended && (position == 0.0 || w.duration == Some(pages as f64)) {
            return None;
        }
        w.duration = Some(pages as f64);
        w.position = position;
        w.at = now;
        self.since.changed.places.insert(id);
        Some((id, Watch { finished, ..*w }))
    }

    /// Whether entry `i` was watched or read to its end.
    pub fn is_finished(&self, i: EntryIx) -> bool {
        self.files.entries.get(i).and_then(|e| self.marks.watch.get(&e.id)).is_some_and(|w| w.finished)
    }

    /// Takes the mark of a finished video or book off entry `i`. Gives its place too, or None when
    /// it had no such mark.
    #[must_use]
    pub fn unfinish(&mut self, i: EntryIx) -> Option<(Marked, Watch)> {
        let id = self.files.entries.get(i)?.id;
        let w = self.marks.watch.get_mut(&id).filter(|w| w.finished)?;
        w.finished = false;
        let w = *w;
        self.since.ended.remove(&id);
        self.since.changed.places.insert(id);
        Some((self.marked(Mark::Unfinished(id)), w))
    }

    /// Adds `secs` of playback at `pos` of `dur` seconds to entry `i`'s
    /// watch profile. Returns the item id.
    pub fn add_watched(&mut self, i: EntryIx, pos: f64, dur: f64, secs: f64) -> Option<i64> {
        if dur <= 0.0 || secs <= 0.0 || !(0.0..dur).contains(&pos) {
            return None;
        }
        let id = self.files.entries.get(i)?.id;
        let bins = self.marks.heat.entry(id).or_insert_with(|| vec![0.0; HEAT_BINS]);
        let b = ((pos * HEAT_BINS as f64 / dur) as usize).min(HEAT_BINS - 1);
        bins[b] += secs as f32;
        self.since.changed.watched.insert(id);
        Some(id)
    }

    /// Entry `i`'s watch profile, smoothed over neighboring stretches and
    /// scaled to 0..=1. None until some part of it has been watched about
    /// twice, as a video watched once through is flat and shows nothing.
    pub fn heat_profile(&self, i: EntryIx) -> Option<Vec<f32>> {
        let e = self.files.entries.get(i)?;
        let bins = self.marks.heat.get(&e.id)?;
        let per_bin = (self.marks.watch.get(&e.id)?.duration? / HEAT_BINS as f64) as f32;
        let smooth = crate::scenes::smoothed(bins);
        let max = crate::scenes::watched_most(&smooth, per_bin)?;
        Some(smooth.iter().map(|b| b / max).collect())
    }

    /// The videos in the library that have scenes, in its order, with those (see
    /// `scenes::of_video`).
    pub fn scenes(&self, of: crate::prefs::ScenesOf) -> Vec<(EntryIx, Vec<crate::scenes::Scene>)> {
        let loops = self.marks.loops.keys().filter(|_| of.loops());
        let ids: BTreeSet<i64> =
            loops.chain(self.marks.heat.keys().filter(|_| of.watched())).copied().filter(|&id| kept(id)).collect();
        let of_video = |id: i64| {
            let i =
                self.files.find_id(id).filter(|&i| self.files.entries[i].kind == Kind::Video && !self.is_hidden(i))?;
            let bins = self.marks.heat.get(&id).filter(|_| of.watched()).map_or(&[][..], |bins| bins);
            let ab = self.marks.loops.get(&id).copied().filter(|_| of.loops());
            let parts = crate::scenes::of_video(ab, bins, self.duration(i));
            let scenes: Vec<_> =
                parts.into_iter().map(|(from, to)| crate::scenes::Scene { item: id, from, to }).collect();
            (!scenes.is_empty()).then_some((i, scenes))
        };
        let mut out: Vec<_> = ids.into_iter().filter_map(of_video).collect();
        out.sort_unstable_by_key(|&(i, _)| i);
        out
    }

    /// The place `w` in the video or book `id`, noted before, to be saved.
    pub fn place_to_save(&self, id: i64, w: Watch) -> Marked {
        self.marked(Mark::Watch(id, w))
    }

    /// The watched parts of the video `id`, noted before, to be saved.
    #[must_use]
    pub fn heat_to_save(&self, id: i64) -> Option<Marked> {
        Some(self.marked(Mark::Heat(id, self.marks.heat.get(&id)?.clone())))
    }
}
