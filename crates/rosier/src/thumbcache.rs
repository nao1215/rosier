//! The grid's decoded thumbnails, with which tiles have one, which failed,
//! which the last frame asked for, and when to let old ones go.
//!
//! It is generic over the image type so the bookkeeping is tested without a
//! GPU.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::entries::{Entries, EntryIx};
use crate::thumb;
use crate::thumbpool::Job;

/// Memory budget for decoded thumbnails held for the grid. Very large tiles
/// keep at least a screen's worth (see `capacity`), which can pass it.
///
/// At 320 MB a long scroll through 23,000 pictures kept rosier at 750 MB. At 96
/// MB it stayed at 500 MB, and paging back up took as long (89 ms against 88),
/// with the thumbnails let go read back from the disk cache.
const BUDGET_BYTES: usize = 96 << 20;
/// The same while memory comes before speed.
const SMALL_BUDGET_BYTES: usize = 24 << 20;

/// Where the epochs of a cache made by `apart` begin.
const APART: u64 = 1 << 63;

/// Whether a thumbnail of `epoch` was asked for by a cache made by `apart`.
pub fn is_apart(epoch: u64) -> bool {
    epoch >= APART
}

/// The tiles a frame asks thumbnails for, nearest first, and the size and
/// epoch they are for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    pub tiles: Vec<EntryIx>,
    pub side: u32,
    pub epoch: u64,
    /// The cache's count of results taken. A finished tile that was let go
    /// at once (over budget) leaves the same tiles to ask for, so the ask
    /// still has to change.
    pub results: u64,
}

pub struct ThumbCache<T> {
    /// Whether new thumbnails go to the disk cache, which they do not in
    /// private mode.
    pub keep: bool,
    /// Whether it keeps fewer of them, as memory comes before speed.
    pub small: bool,
    /// What they are blurred to, if they are (see `set_blur`).
    blur: Option<u32>,
    images: HashMap<EntryIx, T>,
    /// Insertion order, oldest first, for eviction.
    order: VecDeque<EntryIx>,
    failed: HashSet<EntryIx>,
    /// Thumbnails of the size before the last change, kept on screen until
    /// their new ones arrive.
    stale: HashSet<EntryIx>,
    /// Tiles drawn this frame that still need a thumbnail, nearest first.
    pub wanted: VecDeque<EntryIx>,
    /// Tiles drawn this frame, which are never evicted.
    pub visible: HashSet<EntryIx>,
    /// Tiles past the screen this frame looked at, made or not. They are not
    /// evicted either (see `evict`).
    ahead: HashSet<EntryIx>,
    /// Square thumbnail size in pixels.
    side: u32,
    /// Bumped whenever the cache is emptied, so late results are dropped.
    epoch: u64,
    /// Thumbnails still being made for what is on screen (status bar).
    pub pending: usize,
    /// Results taken by `finish`, counted so that `ask` changes with each.
    results: u64,
    /// How many times a blurred one was taken to be drawn.
    #[cfg(test)]
    pub blurred_drawn: std::cell::Cell<usize>,
}

impl<T> ThumbCache<T> {
    pub fn new() -> Self {
        ThumbCache {
            keep: true,
            small: false,
            blur: None,
            images: HashMap::new(),
            order: VecDeque::new(),
            failed: HashSet::new(),
            stale: HashSet::new(),
            wanted: VecDeque::new(),
            visible: HashSet::new(),
            ahead: HashSet::new(),
            side: thumb::SQUARE_PX,
            epoch: 0,
            pending: 0,
            results: 0,
            #[cfg(test)]
            blurred_drawn: std::cell::Cell::default(),
        }
    }

    /// The thumbnail size asked for now.
    /// A cache beside another one, made by the same workers. `is_apart` tells
    /// its thumbnails from the other's.
    pub fn apart() -> Self {
        ThumbCache { epoch: APART, ..Self::new() }
    }

    pub fn side(&self) -> u32 {
        self.side
    }

    pub fn get(&self, i: EntryIx) -> Option<&T> {
        #[cfg(test)]
        self.blurred_drawn.set(self.blurred_drawn.get() + usize::from(self.blur.is_some()));
        self.images.get(&i)
    }

    pub fn failed(&self, i: EntryIx) -> bool {
        self.failed.contains(&i)
    }

    pub fn needs(&self, i: EntryIx) -> bool {
        (!self.images.contains_key(&i) || self.stale.contains(&i)) && !self.failed.contains(&i)
    }

    /// Records that tile `i` was drawn this frame.
    pub fn saw(&mut self, i: EntryIx) {
        self.visible.insert(i);
        if self.needs(i) {
            self.wanted.push_back(i);
        }
    }

    /// Asks for tile `i`, in the rows just past the screen, after the ones on
    /// screen. Returns whether there is room for more.
    ///
    /// Only as many are asked for as fit the budget with the tiles on screen.
    /// Past that, each one made let an older one go, which was asked for again,
    /// and the grid kept making thumbnails at full speed.
    pub fn want_ahead(&mut self, i: EntryIx) -> bool {
        if self.visible.len() + self.ahead.len() >= self.capacity() {
            return false;
        }
        // A tile that failed holds no thumbnail and takes no place.
        if !self.visible.contains(&i) && !self.failed.contains(&i) && self.ahead.insert(i) && self.needs(i) {
            self.wanted.push_back(i);
        }
        true
    }

    /// Starts a frame. The rows drawn next fill `visible` and `wanted` again.
    pub fn begin_frame(&mut self) {
        self.visible.clear();
        self.ahead.clear();
        self.wanted.clear();
    }

    /// Whether it holds any thumbnail or asks for one.
    pub fn in_use(&self) -> bool {
        !self.images.is_empty() || !self.wanted.is_empty()
    }

    /// Forgets every thumbnail, as the file list changed.
    pub fn clear(&mut self) {
        self.order.clear();
        self.stale.clear();
        self.failed.clear();
        self.wanted.clear();
        self.epoch += 1;
        self.images.clear();
    }

    pub fn blur(&self) -> Option<u32> {
        self.blur
    }

    /// Shows them blurred to `blur` from now on, or as they are.
    ///
    /// With the blur turned on none of the sharp ones may stay on screen. From
    /// one strength to another they stay until the new ones come.
    pub fn set_blur(&mut self, blur: Option<u32>) {
        let before = std::mem::replace(&mut self.blur, blur);
        match (before, blur) {
            _ if before == blur => {}
            (Some(_), Some(_)) => self.make_anew(),
            _ => self.clear(),
        }
    }

    /// Moves thumbnails to new entry indices after the file list changed.
    ///
    /// `to` maps an old index to its new one, or None when the file is gone or
    /// changed. Returns how many of those were let go.
    pub fn remap(&mut self, to: impl Fn(EntryIx) -> Option<EntryIx>) -> usize {
        let mut gone = 0;
        let mut images = HashMap::with_capacity(self.images.len());
        for (i, t) in self.images.drain() {
            match to(i) {
                Some(k) => _ = images.insert(k, t),
                None => gone += 1,
            }
        }
        self.images = images;
        self.order = self.order.iter().filter_map(|&i| to(i)).filter(|k| self.images.contains_key(k)).collect();
        self.failed = self.failed.iter().filter_map(|&i| to(i)).collect();
        self.stale = self.stale.iter().filter_map(|&i| to(i)).filter(|k| self.images.contains_key(k)).collect();
        self.wanted.clear();
        self.visible.clear();
        // Work in flight was for the old indices.
        self.epoch += 1;
        gone
    }

    /// Switches to thumbnails of `side` pixels.
    ///
    /// The tiles on screen keep their old thumbnails until the new ones replace
    /// them, so resizing tiles never flashes empty ones. The rest are let go.
    pub fn set_side(&mut self, side: u32) {
        if self.side != side {
            self.side = side;
            self.make_anew();
        }
    }

    fn make_anew(&mut self) {
        let keep: HashMap<EntryIx, T> = self.images.extract_if(|i, _| self.visible.contains(i)).collect();
        self.clear();
        self.stale = keep.keys().copied().collect();
        self.order = keep.keys().copied().collect();
        self.images = keep;
    }

    /// What this frame asks the workers for.
    ///
    /// It is the wanted tiles that still need a thumbnail, nearest first, with
    /// the size and epoch they are for and how many results the cache has
    /// taken. Two frames with the same ask need no new jobs.
    pub fn ask(&self) -> Ask {
        Ask {
            tiles: self.wanted.iter().copied().filter(|&i| self.needs(i)).collect(),
            side: self.side,
            epoch: self.epoch,
            results: self.results,
        }
    }

    /// The work for `ask`, nearest first.
    pub fn jobs(&mut self, ask: &Ask, entries: &Entries) -> Vec<Job> {
        let jobs: Vec<Job> = ask
            .tiles
            .iter()
            .filter_map(|&i| {
                let entry = entries.get(i)?.clone();
                Some(Job { i, entry, side: ask.side, epoch: ask.epoch, keep: self.keep, blur: self.blur })
            })
            .collect();
        self.pending = jobs.len();
        jobs
    }

    /// Takes a finished thumbnail, or `None` when the file could not be read.
    /// Returns whether it was used.
    ///
    /// Call `evict` after the last of those that came together.
    pub fn take(&mut self, i: EntryIx, side: u32, epoch: u64, image: Option<T>) -> bool {
        if epoch != self.epoch || side != self.side || self.images.contains_key(&i) && !self.stale.contains(&i) {
            return false;
        }
        self.pending = self.pending.saturating_sub(1);
        self.results += 1;
        let replaced = self.stale.remove(&i);
        let Some(image) = image else {
            self.failed.insert(i);
            self.images.remove(&i);
            return true;
        };
        self.images.insert(i, image);
        if !replaced {
            self.order.push_back(i);
        }
        true
    }

    /// How many thumbnails of the current size fit the memory budget.
    fn capacity(&self) -> usize {
        let px = thumb::px(self.side) as usize;
        // Whole pictures (justified tiles) are up to three times as wide;
        // budget twice the square.
        // Fewer kept at least for them too: 96 of the widest at 768 px
        // came to 650 MB.
        let (per, floor) = if self.side & thumb::WHOLE != 0 { (px * px * 8, 48) } else { (px * px * 4, 96) };
        if self.small { (SMALL_BUDGET_BYTES / per).max(floor / 4) } else { (BUDGET_BYTES / per).max(floor) }
    }

    /// Drops the oldest thumbnails once over budget, but none on screen, and
    /// none that the frame asked for ahead. Going back up a long list, the
    /// rows about to show were the oldest, and went first.
    pub fn evict(&mut self) {
        let max = self.capacity();
        let mut guard = self.order.len();
        while self.images.len() > max && guard > 0 {
            guard -= 1;
            let Some(i) = self.order.pop_front() else { break };
            if self.visible.contains(&i) || self.ahead.contains(&i) {
                self.order.push_back(i);
                continue;
            }
            self.images.remove(&i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::nr;
    use crate::library::tests::entry;
    use rosier_media::media::Kind;

    fn entries(n: usize) -> Entries {
        Entries::new((0..n).map(|i| entry(i as i64, &format!("/x/{i}.jpg"), Kind::Image, 1, 1)).collect())
    }

    impl<T: Copy + Ord> ThumbCache<T> {
        /// What `change` returns, and the images it let go of.
        fn let_go<R>(&mut self, new: Option<T>, change: impl FnOnce(&mut Self) -> R) -> (R, Vec<T>) {
            let mut gone: Vec<T> = self.images.values().copied().chain(new).collect();
            let result = change(self);
            gone.retain(|image| !self.images.values().any(|kept| kept == image));
            gone.sort_unstable();
            (result, gone)
        }

        /// `take` for one alone, and the images let go. One not used is not counted among them.
        fn finish(&mut self, i: EntryIx, side: u32, epoch: u64, image: Option<T>) -> (bool, Vec<T>) {
            let (used, mut gone) = self.let_go(image, |c| {
                let used = c.take(i, side, epoch, image);
                c.evict();
                used
            });
            gone.retain(|gone| used || Some(*gone) != image);
            (used, gone)
        }
    }

    fn make_jobs<T>(c: &mut ThumbCache<T>, e: &Entries) -> Vec<Job> {
        let ask = c.ask();
        c.jobs(&ask, e)
    }

    #[test]
    fn the_same_ask_twice_is_equal_and_a_finished_tile_changes_it() {
        let mut c: ThumbCache<u32> = ThumbCache::new();
        let e = entries(3);
        c.saw(nr(1));
        c.saw(nr(2));
        let first = c.ask();
        c.begin_frame();
        c.saw(nr(1));
        c.saw(nr(2));
        assert_eq!(c.ask(), first, "an unchanged frame asks for the same");
        let job = make_jobs(&mut c, &e).remove(0);
        c.finish(job.i, job.side, job.epoch, Some(1));
        assert_eq!(c.ask().tiles, vec![2], "a made tile drops out");
        assert_ne!(c.ask().results, first.results, "each result taken changes the ask");
        c.clear();
        c.saw(nr(2));
        assert_ne!(c.ask().epoch, first.epoch, "emptying the cache makes a new ask");
    }

    #[test]
    fn wanted_tiles_become_jobs_until_done_or_failed() {
        let mut c: ThumbCache<u32> = ThumbCache::new();
        let e = entries(4);
        for i in [2, 0, 3] {
            c.saw(nr(i));
        }
        let jobs = make_jobs(&mut c, &e);
        assert_eq!(jobs.iter().map(|j| j.i).collect::<Vec<_>>(), vec![2, 0, 3]);
        assert_eq!(c.pending, 3);
        assert_eq!(c.finish(nr(2), jobs[0].side, jobs[0].epoch, Some(7)), (true, vec![]));
        assert_eq!(c.finish(nr(0), jobs[1].side, jobs[1].epoch, None), (true, vec![]));
        assert_eq!(c.get(nr(2)), Some(&7));
        assert!(c.failed(nr(0)));
        assert_eq!(c.pending, 1);
        // Done and failed tiles are not asked for again.
        c.begin_frame();
        for i in [2, 0, 3] {
            c.saw(nr(i));
        }
        assert_eq!(make_jobs(&mut c, &e).iter().map(|j| j.i).collect::<Vec<_>>(), vec![3]);
    }

    #[test]
    fn late_results_from_an_old_size_or_list_are_dropped() {
        let mut c: ThumbCache<u32> = ThumbCache::new();
        c.saw(nr(0));
        let job = make_jobs(&mut c, &entries(1)).remove(0);
        assert!(c.let_go(None, |c| c.set_side(512)).1.is_empty());
        assert_eq!(c.finish(nr(0), job.side, job.epoch, Some(1)), (false, vec![]));
        let job = {
            c.saw(nr(0));
            make_jobs(&mut c, &entries(1)).remove(0)
        };
        assert_eq!(job.side, 512);
        assert!(c.finish(nr(0), job.side, job.epoch, Some(1)).0);
        // A second result for the same tile is ignored.
        assert!(!c.finish(nr(0), job.side, job.epoch, Some(2)).0);
        assert_eq!(c.let_go(None, ThumbCache::clear).1, vec![1]);
        assert!(!c.finish(nr(0), job.side, job.epoch, Some(3)).0);
        assert!(c.let_go(None, |c| c.set_side(512)).1.is_empty(), "same size: nothing to drop");
    }

    #[test]
    fn a_new_size_keeps_the_tiles_on_screen_until_replaced() {
        let mut c: ThumbCache<u32> = ThumbCache::new();
        let e = entries(2);
        c.saw(nr(0));
        c.saw(nr(1));
        for j in make_jobs(&mut c, &e) {
            c.finish(j.i, j.side, j.epoch, Some(j.i.row() as u32));
        }
        // Only tile 0 is on screen when the size changes.
        c.begin_frame();
        c.saw(nr(0));
        assert_eq!(c.let_go(None, |c| c.set_side(768)).1, vec![1], "off screen: let go");
        assert_eq!(c.get(nr(0)), Some(&0), "on screen: kept meanwhile");
        c.begin_frame();
        c.saw(nr(0));
        let job = make_jobs(&mut c, &e).remove(0);
        assert_eq!((job.i, job.side), (nr(0), 768), "and asked for again at the new size");
        assert_eq!(c.finish(nr(0), job.side, job.epoch, Some(9)), (true, vec![0]), "the old one is handed back");
        assert_eq!(c.get(nr(0)), Some(&9));
        c.begin_frame();
        c.saw(nr(0));
        assert!(make_jobs(&mut c, &e).is_empty());
    }

    #[test]
    fn remap_moves_thumbnails_to_new_places() {
        let mut c: ThumbCache<u32> = ThumbCache::new();
        let e = entries(3);
        for i in 0..3 {
            c.saw(nr(i));
        }
        let jobs = make_jobs(&mut c, &e);
        c.finish(nr(0), jobs[0].side, jobs[0].epoch, Some(10));
        c.finish(nr(1), jobs[1].side, jobs[1].epoch, Some(11));
        c.finish(nr(2), jobs[2].side, jobs[2].epoch, None);
        // A file was added in front: everything moves up one; 1 changed.
        let gone = c.let_go(None, |c| c.remap(|i| if i == 1 { None } else { Some(i + 1) }));
        assert_eq!(gone, (1, vec![11]));
        assert_eq!((c.get(nr(1)), c.get(nr(0)), c.get(nr(2))), (Some(&10), None, None));
        assert!(c.failed(nr(3)) && !c.failed(nr(2)));
        // Results started before the change are dropped.
        assert!(!c.finish(nr(2), jobs[1].side, jobs[1].epoch, Some(5)).0);
    }

    #[test]
    fn rows_ahead_beyond_the_budget_are_not_made_over_and_over() {
        // Big tiles hold few thumbnails. Asked for more tiles ahead than
        // fit, each one made let an older one go, which was asked for again,
        // and the frames never ran out of work.
        let mut c: ThumbCache<u32> = ThumbCache::new();
        c.set_side(thumb::SQUARE_PX * 3);
        let cap = c.capacity();
        let e = entries(cap * 3);
        let mut made = 0;
        for _ in 0..20 {
            c.begin_frame();
            for i in 0..10 {
                c.saw(nr(i));
            }
            for i in 10..cap * 3 {
                c.want_ahead(nr(i));
            }
            let jobs = make_jobs(&mut c, &e);
            if jobs.is_empty() {
                break;
            }
            for j in jobs {
                made += 1;
                c.finish(j.i, j.side, j.epoch, Some(j.i.row() as u32));
            }
        }
        assert!(c.ask().tiles.is_empty(), "still asking after 20 frames");
        assert!(made <= cap, "{made} thumbnails made for {cap} places");
        assert!((0..10).all(|i| c.get(nr(i)).is_some()), "the tiles on screen are kept");
    }

    #[test]
    fn tiles_that_failed_take_no_place_ahead() {
        let mut c: ThumbCache<u32> = ThumbCache::new();
        let cap = c.capacity();
        let e = entries(cap + 20);
        for i in 0..cap - 10 {
            c.saw(nr(i));
        }
        // The ten places left go to files that cannot be read.
        for i in cap - 10..cap {
            c.want_ahead(nr(i));
        }
        for j in make_jobs(&mut c, &e) {
            if j.i >= nr(cap - 10) {
                c.finish(j.i, j.side, j.epoch, None);
            }
        }
        c.begin_frame();
        for i in 0..cap - 10 {
            c.saw(nr(i));
        }
        for i in cap - 10..cap + 20 {
            c.want_ahead(nr(i));
        }
        assert!(c.ask().tiles.contains(&nr(cap)), "the readable tile past the failed ones is not asked for");
    }

    #[test]
    fn eviction_drops_the_oldest_tiles_that_are_off_screen() {
        let mut c: ThumbCache<usize> = ThumbCache::new();
        c.set_side(768);
        let max = c.capacity();
        c.visible.insert(nr(0));
        let mut evicted = Vec::new();
        for i in 0..max + 3 {
            evicted.extend(c.finish(nr(i), 768, c.epoch, Some(i)).1);
        }
        // Tile 0 is on screen, so 1, 2 and 3 go instead.
        assert_eq!(evicted, vec![1, 2, 3]);
        assert!(c.get(nr(0)).is_some());
        assert_eq!(c.images.len(), max);
    }

    /// Going back up, the rows about to show are the oldest held. They stay,
    /// and the ones left behind go.
    #[test]
    fn eviction_spares_the_tiles_asked_for_ahead() {
        let mut c: ThumbCache<usize> = ThumbCache::new();
        c.set_side(768);
        let max = c.capacity();
        for i in 0..max {
            c.finish(nr(i), 768, c.epoch, Some(i));
        }
        c.saw(nr(10));
        assert!((0..10).all(|i| c.want_ahead(nr(i))), "room for them");
        for i in max..max + 5 {
            assert_eq!(c.finish(nr(i), 768, c.epoch, Some(i)).1, vec![i - max + 11]);
        }
        assert!((0..=10).all(|i| c.get(nr(i)).is_some()));
        // Full: no more is asked for.
        for i in 11..max {
            c.want_ahead(nr(i));
        }
        assert!(!c.want_ahead(nr(max + 9)));
        assert_eq!(c.visible.len() + c.ahead.len(), max);
    }

    #[test]
    fn a_tile_let_go_as_it_arrives_is_asked_for_again() {
        // The tile ahead is asked for while there is room. By the time it
        // is made, a frame with one more tile on screen has filled the
        // budget, so it is let go at once, and it is still wanted when it
        // comes on screen.
        let mut c: ThumbCache<usize> = ThumbCache::new();
        c.set_side(768);
        let max = c.capacity();
        let e = entries(max + 1);
        for i in 0..max - 1 {
            c.saw(nr(i));
            c.finish(nr(i), 768, c.epoch, Some(i));
        }
        let b = max;
        c.want_ahead(nr(b));
        let before = c.ask();
        assert_eq!(before.tiles, vec![b]);
        let job = make_jobs(&mut c, &e).remove(0);
        c.begin_frame();
        for i in 0..max {
            c.saw(nr(i));
        }
        c.want_ahead(nr(b));
        c.finish(nr(max - 1), 768, c.epoch, Some(max - 1));
        let (_, evicted) = c.finish(job.i, job.side, job.epoch, Some(b));
        assert_eq!(evicted, vec![b], "over budget, the new tile goes");
        c.begin_frame();
        c.saw(nr(b));
        let after = c.ask();
        assert_eq!(after.tiles, vec![b], "still wanted");
        assert_ne!(after, before, "so the workers are asked again");
    }
}
