//! How far each video and book was seen, and which parts of a video were watched.

use std::collections::{HashMap, HashSet};

use super::index::kept;
use crate::db::Watch;

/// How many stretches a video's watch profile has.
pub(super) const HEAT_BINS: usize = 100;

/// Nothing is kept this close to the start or the end of a video, in seconds.
const RESUME_MARGIN: f64 = 10.0;

/// Whether a video of `dur` seconds is watched to its end at `pos`. The credits
/// need not be.
///
/// `RESUME_MARGIN` does not count here, or a clip of a few seconds would be
/// finished as soon as it opened.
pub fn at_video_end(pos: f64, dur: f64) -> bool {
    dur > 0.0 && pos >= dur * 0.95
}

impl Watch {
    /// Where to start a video, which is where the user stopped, unless that
    /// was at the very start or end.
    pub fn resume_at(&self) -> Option<f64> {
        (self.position > 0.0).then_some(self.position)
    }

    /// The page to open a book at, which is where reading stopped,
    /// unless that was the first page or the book was read to its end.
    pub fn resume_page_at(&self) -> Option<f64> {
        (self.position >= 1.0).then_some(self.position)
    }

    /// How far the user got, 0 to 1, for the tile's bar.
    pub fn progress(&self) -> Option<f32> {
        let d = self.duration.filter(|d| *d > 0.0)?;
        (self.position > 0.0).then(|| (self.position / d).clamp(0.0, 1.0) as f32)
    }
}

/// How far each video and book was seen, by item id.
#[derive(Default)]
pub struct Watched {
    /// Length and stopping point of videos, and page count and page
    /// reached of books.
    pub(super) places: HashMap<i64, Watch>,
    /// Seconds watched in each of `HEAT_BINS` stretches of a video.
    /// Parts watched again stand out.
    pub(super) heat: HashMap<i64, Vec<f32>>,
    /// Files at their end now that were given to save as finished. The mark here
    /// may be from before, and taken off in another rosier since.
    ended: HashSet<i64>,
}

impl Watched {
    pub(super) fn of(&self, id: i64) -> Watch {
        self.places.get(&id).copied().unwrap_or_default()
    }

    /// Notes a video's length or a book's page count read in the background.
    pub fn set_duration(&mut self, id: i64, dur: f64) {
        self.places.entry(id).or_default().duration = Some(dur);
    }

    /// Notes that video `id` is at `pos` of `dur` seconds. Returns what to save, when that changed.
    ///
    /// Near the start nothing is kept. Near the end it counts as watched and
    /// starts over next time. `finished` marks it as watched to its end, for
    /// good (see `at_video_end`), and what to save says whether it was now. The
    /// mark from before may have been taken off in another rosier since.
    pub(super) fn record(&mut self, id: i64, pos: f64, dur: f64, finished: bool, now: i64) -> Option<Watch> {
        let w = self.places.entry(id).or_default();
        if dur > 0.0 {
            w.duration = Some(dur);
        }
        let near_end = dur > 0.0 && pos >= dur - RESUME_MARGIN || at_video_end(pos, dur);
        let position = if pos < RESUME_MARGIN || near_end { 0.0 } else { pos };
        w.finished |= finished;
        let ended = note_end(&mut self.ended, id, finished);
        if position == 0.0 && w.position == 0.0 && !ended {
            return None;
        }
        w.position = position;
        w.at = now;
        Some(Watch { finished, ..*w })
    }

    /// Notes that book `id` of `pages` pages is open at `at` (see `BackAt`). `last` says
    /// that this is its last view. Returns what to save if that changed.
    ///
    /// On the first page nothing is kept, and on the last view it opens at its
    /// start next time. `finished` marks it as read to its end, for good (what to
    /// save says it as in `record`).
    pub(super) fn record_in_book(
        &mut self,
        id: i64,
        at: f64,
        pages: usize,
        last: bool,
        finished: bool,
        now: i64,
    ) -> Option<Watch> {
        if pages == 0 {
            return None;
        }
        let w = self.places.entry(id).or_default();
        let position = if last || at < 1.0 { 0.0 } else { at };
        w.finished |= finished;
        let ended = note_end(&mut self.ended, id, finished);
        if w.position == position && !ended && (position == 0.0 || w.duration == Some(pages as f64)) {
            return None;
        }
        w.duration = Some(pages as f64);
        w.position = position;
        w.at = now;
        Some(Watch { finished, ..*w })
    }

    /// Takes file `id` off Continue watching by forgetting where it stopped, as
    /// when it is watched or read to its end.
    ///
    /// Its length and its watched parts stay. Returns what to
    /// save, or None when it had no place to forget. `now` is when, so that the place forgotten
    /// is not one reached earlier in another rosier.
    pub(super) fn forget_place(&mut self, id: i64, now: i64) -> Option<Watch> {
        let w = self.places.get_mut(&id).filter(|w| w.position > 0.0)?;
        w.position = 0.0;
        w.at = w.at.max(now);
        Some(Watch { finished: false, ..*w })
    }

    /// Takes the mark of a finished video or book off file `id`. Gives its place, or None when
    /// it had no such mark.
    pub(super) fn unfinish(&mut self, id: i64) -> Option<Watch> {
        let w = self.places.get_mut(&id).filter(|w| w.finished)?;
        w.finished = false;
        self.ended.remove(&id);
        Some(*w)
    }

    /// Adds `secs` of playback at `pos` of `dur` seconds to the watch profile of video `id`.
    /// Returns whether there was any.
    pub(super) fn add(&mut self, id: i64, pos: f64, dur: f64, secs: f64) -> bool {
        if dur <= 0.0 || secs <= 0.0 || !(0.0..dur).contains(&pos) {
            return false;
        }
        let bins = self.heat.entry(id).or_insert_with(|| vec![0.0; HEAT_BINS]);
        let b = ((pos * HEAT_BINS as f64 / dur) as usize).min(HEAT_BINS - 1);
        bins[b] += secs as f32;
        true
    }

    /// The watch profile of video `id`, as it is saved.
    pub(super) fn heat_of(&self, id: i64) -> Option<&[f32]> {
        self.heat.get(&id).map(Vec::as_slice)
    }

    /// The watch profile of video `id`, smoothed over neighboring stretches and
    /// scaled to 0..=1. None until some part of it has been watched about
    /// twice, as a video watched once through is flat and shows nothing.
    pub(super) fn heat_profile(&self, id: i64) -> Option<Vec<f32>> {
        let bins = self.heat.get(&id)?;
        let per_bin = (self.places.get(&id)?.duration? / HEAT_BINS as f64) as f32;
        let smooth = crate::scenes::smoothed(bins);
        let max = crate::scenes::watched_most(&smooth, per_bin)?;
        Some(smooth.iter().map(|b| b / max).collect())
    }

    /// The files watched or read to their end, in no order.
    pub(super) fn finished(&self) -> impl Iterator<Item = i64> {
        self.places.iter().filter(|(_, w)| w.finished).map(|(id, _)| *id)
    }

    /// The files stopped part way and when that was, in no order.
    pub(super) fn stopped(&self) -> impl Iterator<Item = (i64, i64)> {
        self.places.iter().filter(|(_, w)| w.position > 0.0).map(|(id, w)| (*id, w.at))
    }

    /// Takes what the database had. It knows nothing of the files only looked at, whose places
    /// stay.
    pub(super) fn take_read(&mut self, mut places: HashMap<i64, Watch>, mut heat: HashMap<i64, Vec<f32>>) {
        // A profile of another length would be written past its end as the video plays.
        heat.retain(|_, bins| bins.len() == HEAT_BINS && bins.iter().all(|b| b.is_finite() && *b >= 0.0));
        // The few kept from here move into the many that were read.
        places.extend(self.places.drain().filter(|(id, _)| !kept(*id)));
        heat.extend(self.heat.drain().filter(|(id, _)| !kept(*id)));
        (self.places, self.heat) = (places, heat);
        self.ended.retain(|id| self.places.get(id).is_some_and(|w| w.finished));
    }

    /// Forgets all of file `id`, which has other contents now.
    pub(super) fn forget(&mut self, id: i64) {
        self.places.remove(&id);
        self.heat.remove(&id);
        self.ended.remove(&id);
    }
}

/// Notes in `ended` whether file `id` is at its end. Returns true as it gets there.
fn note_end(ended: &mut HashSet<i64>, id: i64, at_end: bool) -> bool {
    if !at_end {
        ended.remove(&id);
    }
    at_end && ended.insert(id)
}
