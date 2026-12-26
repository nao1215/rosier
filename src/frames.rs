//! Which frame of an animated picture shows, and when the next one comes.

use std::time::{Duration, Instant};

/// Where a pane is in an animated GIF, WebP or PNG.
#[derive(Default)]
pub struct Frames {
    at: usize,
    /// When the frame at `at` came up. None while it stands still.
    since: Option<Instant>,
    /// The frame the picture before was left at, for while it fades out.
    left: usize,
}

impl Frames {
    /// The frame on screen, of `count`. A larger decode of the same file can
    /// have fewer of them.
    pub fn at(&self, count: usize) -> usize {
        self.at.min(count.saturating_sub(1))
    }

    /// The frame the picture before was left at, of `count`.
    pub fn left(&self, count: usize) -> usize {
        self.left.min(count.saturating_sub(1))
    }

    /// Starts on another picture.
    pub fn restart(&mut self) {
        *self = Frames { left: self.at, ..Frames::default() };
    }

    /// Goes to frame `to`, which shows for all of its time.
    pub fn go(&mut self, to: usize) {
        self.at = to;
        self.since = self.since.map(|_| Instant::now());
    }

    /// Moves on to the frame due at `now`, of `count` that show for `delay`
    /// each, `speed` times as fast.
    ///
    /// After a long time without a call (the window was hidden) it goes round
    /// once at most, and counts from `now`.
    pub fn play(&mut self, now: Instant, count: usize, speed: f64, delay: impl Fn(usize) -> Duration) {
        self.at = self.at(count);
        let mut since = self.since.unwrap_or(now);
        for _ in 0..count {
            let shown = delay(self.at).div_f64(speed.max(0.01));
            if now.saturating_duration_since(since) < shown {
                self.since = Some(since);
                return;
            }
            since += shown;
            self.at = (self.at + 1) % count;
        }
        self.since = Some(now);
    }

    /// Stands still. Playing on, the frame shows for all of its time again.
    pub fn stop(&mut self) {
        self.since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// Three frames of 10, 30 and 20 ms.
    fn delay(k: usize) -> Duration {
        [10, 30, 20][k] * MS
    }

    #[test]
    fn each_frame_shows_for_its_own_time() {
        let (start, mut f) = (Instant::now(), Frames::default());
        let mut seen = Vec::new();
        for ms in 0..70 {
            f.play(start + ms * MS, 3, 1.0, delay);
            seen.push(f.at(3));
        }
        let shown = |k: usize| seen.iter().filter(|&&at| at == k).count();
        assert_eq!((shown(0), shown(1), shown(2)), (20, 30, 20), "round again after 60 ms");
        assert_eq!((seen[9], seen[10], seen[39], seen[40], seen[60]), (0, 1, 1, 2, 0));
    }

    #[test]
    fn time_lost_between_calls_is_made_up() {
        let (start, mut f) = (Instant::now(), Frames::default());
        f.play(start, 3, 1.0, delay);
        f.play(start + 45 * MS, 3, 1.0, delay);
        assert_eq!(f.at(3), 2);
        f.play(start + 59 * MS, 3, 1.0, delay);
        assert_eq!(f.at(3), 2);
        f.play(start + 60 * MS, 3, 1.0, delay);
        assert_eq!(f.at(3), 0);
    }

    #[test]
    fn twice_as_fast_takes_half_the_time() {
        let (start, mut f) = (Instant::now(), Frames::default());
        f.play(start, 3, 2.0, delay);
        f.play(start + 5 * MS, 3, 2.0, delay);
        assert_eq!(f.at(3), 1);
        f.play(start + 20 * MS, 3, 2.0, delay);
        assert_eq!(f.at(3), 2);
    }

    #[test]
    fn an_hour_away_is_not_caught_up() {
        let (start, mut f) = (Instant::now(), Frames::default());
        f.play(start, 3, 1.0, delay);
        let back = start + Duration::from_secs(3600);
        f.play(back, 3, 1.0, delay);
        let at = f.at(3);
        f.play(back + 5 * MS, 3, 1.0, delay);
        assert_eq!(f.at(3), at, "it counts from the return");
    }

    #[test]
    fn stopped_and_played_on_it_goes_on_from_its_frame() {
        let (start, mut f) = (Instant::now(), Frames::default());
        f.play(start, 3, 1.0, delay);
        f.play(start + 15 * MS, 3, 1.0, delay);
        f.stop();
        f.play(start + 500 * MS, 3, 1.0, delay);
        assert_eq!(f.at(3), 1);
        f.play(start + 529 * MS, 3, 1.0, delay);
        assert_eq!(f.at(3), 1);
        f.play(start + 530 * MS, 3, 1.0, delay);
        assert_eq!(f.at(3), 2);
    }

    #[test]
    fn a_decode_with_fewer_frames_ends_on_its_last() {
        let mut f = Frames::default();
        f.go(9);
        assert_eq!(f.at(4), 3);
        f.restart();
        assert_eq!((f.at(4), f.left(20)), (0, 9));
    }
}
