//! The scenes of videos played one after another, as if they were one video.
//!
//! A scene is an A-B loop, or a part watched again and again. What plays them
//! is `viewer::scenes`.

/// A part watched has to be this many times as long watched as it is.
const AGAIN: f32 = 1.8;
/// And at least this much as often as the part of its video watched most.
const OF_MOST: f32 = 0.5;
/// A part watched is this long at least, in seconds. A loop can be shorter.
const SHORTEST: f64 = 1.0;

/// A part of the video `item` (its id), in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    pub item: i64,
    pub from: f64,
    pub to: f64,
}

impl Scene {
    pub fn long(&self) -> f64 {
        self.to - self.from
    }
}

/// Averages each stretch with its neighbors.
///
/// Playback is sampled a few times a second, so one stretch can get a sample
/// of the next one's.
pub fn smoothed(bins: &[f32]) -> Vec<f32> {
    let near = |k: usize| &bins[k.saturating_sub(1)..(k + 2).min(bins.len())];
    (0..bins.len()).map(|k| near(k).iter().sum::<f32>() / near(k).len() as f32).collect()
}

/// The most of `smooth`, when that part was watched about twice. A video
/// watched once through is flat and has none.
pub fn watched_most(smooth: &[f32], per_bin: f32) -> Option<f32> {
    let most = smooth.iter().copied().fold(0.0, f32::max);
    (per_bin > 0.0 && most >= AGAIN * per_bin).then_some(most)
}

/// The scenes of one video as (from, to), in their order.
///
/// `bins` has the seconds watched in each stretch of its `long` seconds. A part
/// watched that the loop reaches into is the loop's, which was chosen by hand.
pub fn of_video(ab: Option<(f64, f64)>, bins: &[f32], long: Option<f64>) -> Vec<(f64, f64)> {
    let whole = |(a, b): (f64, f64)| long.is_some_and(|long| a <= 0.05 && b >= long - 0.05);
    // It may be of the file before an edit that made it shorter.
    let ab = ab.map(|(a, b)| (a, long.map_or(b, |long| b.min(long)))).filter(|&(a, b)| a < b && !whole((a, b)));
    let mut out: Vec<(f64, f64)> = ab.into_iter().collect();
    if let Some(long) = long.filter(|_| !bins.is_empty()) {
        let per_bin = long / bins.len() as f64;
        let smooth = smoothed(bins);
        if let Some(most) = watched_most(&smooth, per_bin as f32) {
            let least = (AGAIN * per_bin as f32).max(OF_MOST * most);
            let mut k = 0;
            for run in smooth.chunk_by(|x, y| (*x >= least) == (*y >= least)) {
                let (from, to) = (k as f64 * per_bin, (k + run.len()) as f64 * per_bin);
                k += run.len();
                let taken = ab.is_some_and(|(a, b)| from < b && a < to);
                if run[0] >= least && to - from >= SHORTEST && !taken && !whole((from, to)) {
                    out.push((from, to));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Scenes in a row and which of them plays. There is always one.
#[derive(Clone, Debug, PartialEq)]
pub struct Reel {
    scenes: Vec<Scene>,
    at: usize,
}

impl Reel {
    pub fn new(scenes: Vec<Scene>) -> Option<Self> {
        (!scenes.is_empty()).then_some(Self { scenes, at: 0 })
    }

    pub fn len(&self) -> usize {
        self.scenes.len()
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn scene(&self) -> Scene {
        self.scenes[self.at]
    }

    /// The video scene `k` is of.
    pub fn item(&self, k: usize) -> i64 {
        self.scenes[k].item
    }

    /// The scene after the one that plays. After the last it is the first again
    /// when they go `round`.
    pub fn next(&self, round: bool) -> Option<Scene> {
        self.scenes.get(self.at + 1).or_else(|| self.scenes.first().filter(|_| round)).copied()
    }

    /// Goes to scene `k`, leaving out those whose video is not `there`. The one
    /// after it comes in its place. Returns whether any is left.
    pub fn go_among(&mut self, k: usize, there: impl Fn(i64) -> bool) -> bool {
        let before = self.scenes.iter().take(k).filter(|s| there(s.item)).count();
        self.scenes.retain(|s| there(s.item));
        self.at = before.min(self.scenes.len().saturating_sub(1));
        !self.scenes.is_empty()
    }

    /// Leaves out the one it is on, for the next. Returns whether any is left.
    pub fn leave_out(&mut self) -> bool {
        self.scenes.remove(self.at);
        self.at = if self.at < self.scenes.len() { self.at } else { 0 };
        !self.scenes.is_empty()
    }

    /// Goes to a scene of the video `item`, unless one plays. Returns whether it
    /// has one.
    pub fn meet(&mut self, item: i64) -> bool {
        let of_it = |s: &Scene| s.item == item;
        if self.scenes.get(self.at).is_some_and(of_it) {
            return true;
        }
        let Some(at) = self.scenes.iter().position(of_it) else { return false };
        self.at = at;
        true
    }

    /// How long all of them are.
    pub fn long(&self) -> f64 {
        self.scenes.iter().map(Scene::long).sum()
    }

    /// Where scene `k` begins among them.
    fn begins(&self, k: usize) -> f64 {
        self.scenes[..k].iter().map(Scene::long).sum()
    }

    /// Where each but the first begins.
    pub fn cuts(&self) -> Vec<f64> {
        (1..self.scenes.len()).map(|k| self.begins(k)).collect()
    }

    /// Where the scene that plays is among them all, `pos` into its video.
    pub fn place(&self, pos: f64) -> f64 {
        let s = self.scene();
        self.begins(self.at) + (pos - s.from).clamp(0.0, s.long())
    }

    /// The scene at `secs` of them all, and how far into its video that is.
    pub fn find(&self, secs: f64) -> (usize, f64) {
        let mut left = secs.max(0.0);
        for (k, s) in self.scenes.iter().enumerate() {
            if left < s.long() {
                return (k, s.from + left);
            }
            left -= s.long();
        }
        let last = self.scenes.len() - 1;
        (last, self.scenes[last].to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 100 stretches of 2 s, watched once but for `again`.
    fn watched(again: &[(std::ops::Range<usize>, f32)]) -> Vec<f32> {
        let mut bins = vec![2.0; 100];
        for (at, times) in again {
            bins[at.clone()].fill(2.0 * times);
        }
        bins
    }

    #[test]
    fn a_video_watched_once_has_no_scene() {
        assert_eq!(of_video(None, &watched(&[]), Some(200.0)), []);
        assert_eq!(of_video(None, &[], Some(200.0)), []);
        // Without its length nothing says where a part is.
        assert_eq!(of_video(None, &watched(&[(20..30, 4.0)]), None), []);
    }

    #[test]
    fn a_part_watched_again_is_a_scene() {
        let scenes = of_video(None, &watched(&[(20..30, 4.0), (60..65, 4.0)]), Some(200.0));
        assert_eq!(scenes.len(), 2, "{scenes:?}");
        for ((from, to), (a, b)) in scenes.iter().zip([(40.0, 60.0), (120.0, 130.0)]) {
            assert!((from - a).abs() <= 2.0 && (to - b).abs() <= 2.0, "{scenes:?}");
        }
        // Next to one watched ten times, one watched twice is not among them.
        assert_eq!(of_video(None, &watched(&[(20..30, 10.0), (60..65, 2.0)]), Some(200.0)).len(), 1);
        // Watched whole again and again, no part stands out.
        assert_eq!(of_video(None, &watched(&[(0..100, 3.0)]), Some(200.0)), []);
    }

    #[test]
    fn a_loop_is_a_scene_and_takes_the_part_it_is_in() {
        let bins = watched(&[(20..30, 9.0), (60..65, 9.0)]);
        let scenes = of_video(Some((45.5, 50.25)), &bins, Some(200.0));
        assert_eq!(scenes.len(), 2, "{scenes:?}");
        assert_eq!(scenes[0], (45.5, 50.25));
        // Before a part watched or after it, they are in the video's order.
        assert_eq!(of_video(Some((180.0, 181.0)), &bins, Some(200.0))[2], (180.0, 181.0));
        // A loop just made goes over the whole video.
        assert_eq!(of_video(Some((0.0, 200.0)), &[], Some(200.0)), []);
        assert_eq!(of_video(Some((3.0, 4.0)), &[], None), [(3.0, 4.0)]);
        assert_eq!(of_video(Some((4.0, 4.0)), &[], None), []);
        // Of a file that is shorter now.
        assert_eq!(of_video(Some((3.0, 9.0)), &[], Some(7.0)), [(3.0, 7.0)]);
        assert_eq!(of_video(Some((8.0, 9.0)), &[], Some(7.0)), []);
    }

    fn reel(parts: &[(i64, f64, f64)]) -> Reel {
        Reel::new(parts.iter().map(|&(item, from, to)| Scene { item, from, to }).collect()).unwrap()
    }

    #[test]
    fn a_place_among_the_scenes_and_in_the_video_are_the_same() {
        let mut r = reel(&[(1, 10.0, 14.0), (1, 30.0, 31.0), (2, 0.0, 5.0)]);
        assert_eq!((r.long(), r.cuts()), (10.0, vec![4.0, 5.0]));
        for tenth in 0..100 {
            let secs = f64::from(tenth) / 10.0;
            let (k, pos) = r.find(secs);
            assert!(r.go_among(k, |_| true));
            assert!((r.place(pos) - secs).abs() < 1e-9, "{secs} is {pos} of scene {k}");
        }
        assert_eq!((r.find(4.0), r.find(-3.0), r.find(99.0)), ((1, 30.0), (0, 10.0), (2, 5.0)));
        // Before the seek is done, the video says it is elsewhere.
        r.go_among(1, |_| true);
        assert_eq!((r.place(0.0), r.place(70.0)), (4.0, 5.0));
        r.go_among(9, |_| true);
        assert_eq!((r.at(), r.next(false), r.next(true).map(|s| s.from)), (2, None, Some(10.0)));
    }

    #[test]
    fn a_video_that_went_takes_its_scenes() {
        let all = reel(&[(1, 0.0, 1.0), (2, 0.0, 1.0), (2, 5.0, 6.0), (3, 0.0, 1.0)]);
        for (k, then) in [(0, 1), (1, 3), (2, 3), (3, 3)] {
            let mut r = all.clone();
            assert!(r.go_among(k, |item| item != 2));
            assert_eq!((r.len(), r.scene().item), (2, then), "from scene {k}");
        }
        assert!(!all.clone().go_among(1, |_| false));
        // Its last scene went, so the one before plays.
        let mut r = all;
        assert!(r.go_among(3, |item| item != 3));
        assert_eq!(r.scene().from, 5.0);
    }

    #[test]
    fn a_video_stepped_to_begins_with_its_first_scene() {
        let mut r = reel(&[(1, 0.0, 1.0), (2, 0.0, 1.0), (2, 5.0, 6.0)]);
        r.go_among(2, |_| true);
        assert!(r.meet(2));
        assert_eq!(r.at(), 2, "it plays already");
        assert!(r.meet(1) && r.at() == 0);
        assert!(r.meet(2) && r.at() == 1);
        assert!(!r.meet(7));
    }
}
