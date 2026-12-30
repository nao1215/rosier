//! Which of the library's tiles play or flip while all of them are to move.
//!
//! All of them do as long as there is room, and take turns past that. Nothing
//! here plays or draws.

use crate::entries::EntryIx;

/// How long a tile moves before another waiting gets its turn, and how long it
/// then waits itself, in ticks of the clock (`Rosier::tick`, five a second).
pub const TURN: u32 = 30;

/// The pixels a video of `bytes` and `seconds` is taken to have until it plays.
///
/// 1080p, or 4K when it holds more than 25 Mbit a second. A screen of 4K videos
/// all taken for 1080p started four times as many as there is room for.
pub fn pixels_until_known(bytes: u64, seconds: Option<f64>) -> u64 {
    let large = seconds.is_some_and(|s| s > 0.0 && bytes as f64 * 8.0 / s > 25e6);
    if large { 3840 * 2160 } else { 1920 * 1080 }
}

/// What a playing video holds in memory for each pixel of its frame.
const BYTES_A_PIXEL: u64 = 24;
/// The room a solid archive takes among the books. It is unpacked again when
/// it was closed meanwhile, and only a few archives stay open (`book`).
pub const SOLID: u64 = 3;

/// How much moves at once.
///
/// Decoding costs a video's pixels, and hardly depends on how many videos they
/// are in. A screen of ordinary videos plays whole, and 4K ones take turns.
/// Books cost next to nothing once they were read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    /// The pixels in a frame of all videos together.
    pub pixels: u64,
    pub books: u64,
}

impl Room {
    /// The room on a machine with `threads` threads and `memory` bytes.
    ///
    /// Sixty 1080p videos at 30 frames a second took 9 of 32 threads and 2.6 GB
    /// (see `video::LIGHT`). A third of the threads is what this comes to at
    /// most, and an eighth of the memory.
    pub fn on(threads: usize, memory: u64) -> Room {
        let decoded = threads as u64 * (5 << 20);
        let held = memory / 8 / BYTES_A_PIXEL;
        Room { pixels: decoded.min(held).max(8 << 20), books: 12 }
    }

    /// The room while memory comes before speed, on any machine. Six 1080p videos
    /// play at once, or a dozen and a half small ones, and the others wait for their
    /// turn.
    pub fn small(self) -> Room {
        Room { pixels: self.pixels.min(12 << 20), books: self.books.min(4) }
    }
}

/// A tile that moves.
#[derive(Clone, Copy, Debug)]
pub struct Moving {
    pub entry: EntryIx,
    /// The part of the room it takes.
    pub takes: u64,
    /// For how many ticks it has moved.
    pub ticks: u32,
}

/// A tile that could move.
#[derive(Clone, Copy, Debug)]
pub struct Waiting {
    pub entry: EntryIx,
    pub takes: u64,
    /// How many ticks ago its last turn ended. None when it had none yet.
    pub since: Option<u32>,
}

/// The tiles to stop and the one to start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Next {
    pub stop: Vec<EntryIx>,
    pub start: Option<EntryIx>,
}

/// What changes now among the tiles that share `room`, the videos or the books.
/// One starts at most.
///
/// `waiting` is in the grid's order. `pointed` is the tile under the pointer,
/// which starts before the others and is not stopped for them.
pub fn next(waiting: &[Waiting], moving: &[Moving], pointed: Option<EntryIx>, room: u64) -> Next {
    let fits = |all: &[&Moving], more: u64| {
        let count = all.len() + usize::from(more > 0);
        count <= 1 || all.iter().map(|m| m.takes).sum::<u64>() + more <= room
    };
    // Which of `leaving` stop, the first of them first, for `more` to fit.
    let making_room = |leaving: &[&Moving], more: u64| {
        let stops = |n: usize| leaving[..n].iter().map(|m| m.entry).collect::<Vec<_>>();
        (0..=leaving.len()).map(stops).find(|stop| {
            let stay: Vec<&Moving> = moving.iter().filter(|m| !stop.contains(&m.entry)).collect();
            fits(&stay, more)
        })
    };
    // The one that has moved longest goes first.
    let mut leaving: Vec<&Moving> = moving.iter().filter(|m| Some(m.entry) != pointed).collect();
    leaving.sort_by_key(|m| std::cmp::Reverse(m.ticks));
    // Past the room, as one turned out larger than it was taken to be.
    match making_room(&leaving, 0) {
        Some(stop) if stop.is_empty() => {}
        stop => return Next { stop: stop.unwrap_or_default(), start: None },
    }
    // One that does not fit beside the tile under the pointer waits until that is
    // left, and holds up no other.
    let stays = moving.iter().find(|m| Some(m.entry) == pointed);
    let waiting: Vec<&Waiting> = waiting.iter().filter(|w| stays.is_none_or(|m| fits(&[m], w.takes))).collect();
    // Those that had no turn come first, then the one that waited longest. No
    // smaller one goes ahead of it, or a large one would wait for good.
    let first = waiting.iter().find(|w| Some(w.entry) == pointed);
    let first = first.or_else(|| waiting.iter().min_by_key(|w| w.since.map_or((0, 0), |since| (1, u32::MAX - since))));
    let Some(w) = first.copied() else { return Next::default() };
    if Some(w.entry) != pointed {
        leaving.retain(|m| m.ticks >= TURN && w.since.is_none_or(|since| since >= TURN));
    }
    match making_room(&leaving, w.takes) {
        Some(stop) => Next { stop, start: Some(w.entry) },
        None => Next::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::nr;

    const HD: u64 = 1280 * 720;
    const UHD: u64 = 3840 * 2160;
    const ROOM: u64 = 16_000_000;

    fn moving(of: &[(usize, u64, u32)]) -> Vec<Moving> {
        of.iter().map(|&(entry, takes, ticks)| Moving { entry: nr(entry), takes, ticks }).collect()
    }

    fn new(of: &[(usize, u64)]) -> Vec<Waiting> {
        of.iter().map(|&(entry, takes)| Waiting { entry: nr(entry), takes, since: None }).collect()
    }

    /// A tile too large to move beside the one under the pointer does not keep the
    /// others still.
    #[test]
    fn a_small_tile_moves_beside_the_pointed_one_when_a_large_one_cannot() {
        let on = moving(&[(0, UHD, 5)]);
        assert_eq!(next(&new(&[(1, UHD), (2, HD)]), &on, Some(nr(0)), UHD + 2 * HD).start, Some(nr(2)));
        assert_eq!(next(&new(&[(1, UHD), (2, HD)]), &on, None, UHD + 2 * HD).start, None, "the large one is next");
    }

    /// Goes on for `ticks` with tiles that take `sizes`. Returns how often each
    /// started, checking the room each time.
    fn run(sizes: &[u64], room: u64, ticks: u32) -> Vec<u32> {
        let mut on = Vec::<Moving>::new();
        let mut ended = vec![None; sizes.len()];
        let mut starts = vec![0; sizes.len()];
        for now in 0..ticks {
            let waiting: Vec<_> = (0..sizes.len())
                .filter(|i| on.iter().all(|m| m.entry != *i))
                .map(|i| Waiting { entry: nr(i), takes: sizes[i], since: ended[i].map(|at: u32| now - at) })
                .collect();
            let n = next(&waiting, &on, None, room);
            on.retain(|m| !n.stop.contains(&m.entry));
            n.stop.iter().for_each(|&i| ended[i.row()] = Some(now));
            if let Some(i) = n.start {
                on.push(Moving { entry: i, takes: sizes[i.row()], ticks: 0 });
                starts[i.row()] += 1;
            }
            assert!(on.len() == 1 || on.iter().map(|m| m.takes).sum::<u64>() <= room, "{on:?}");
            on.iter_mut().for_each(|m| m.ticks += 1);
        }
        starts
    }

    #[test]
    fn a_video_of_many_bits_is_taken_for_4k() {
        let minute = Some(60.0);
        assert_eq!(pixels_until_known(75_000_000, minute), 1920 * 1080, "10 Mbit a second");
        assert_eq!(pixels_until_known(375_000_000, minute), 3840 * 2160, "50 Mbit a second");
        assert_eq!(pixels_until_known(375_000_000, None), 1920 * 1080);
    }

    /// More videos do not take more memory then, also where there is plenty.
    #[test]
    fn little_memory_is_the_same_room_everywhere() {
        let (small, large) = (Room::on(8, 8 << 30).small(), Room::on(64, 256 << 30).small());
        assert_eq!(small, large);
        assert_eq!(small.pixels / (1920 * 1088), 6);
        let starts = run(&[1920 * 1088; 20], small.pixels, TURN * 20);
        assert!(starts.iter().all(|&n| n >= 2), "each has its turn: {starts:?}");
        assert_eq!(Room { pixels: 0, books: 2 }.small(), Room { pixels: 0, books: 2 });
    }

    #[test]
    fn small_videos_all_play_on() {
        assert_eq!(run(&[HD; 17], ROOM, TURN * 20), [1; 17]);
    }

    #[test]
    fn large_videos_among_small_ones_take_turns() {
        let starts = run(&[HD, UHD, HD, UHD, HD, UHD, HD, HD], ROOM, TURN * 20);
        assert!(starts.iter().all(|&n| n >= 2), "none waits for good: {starts:?}");
        assert!(starts.iter().all(|&n| n <= 10), "none starts over all the time: {starts:?}");
    }

    #[test]
    fn a_video_past_all_the_room_plays_alone() {
        assert_eq!(run(&[UHD * 4], ROOM, TURN * 3), [1]);
        assert!(run(&[UHD * 4, HD, HD], ROOM, TURN * 12).iter().all(|&n| n >= 2));
    }

    #[test]
    fn one_too_many_is_not_a_reason_to_start_all_over() {
        // Each time one waits its turn out, not every one in a row.
        let starts: u32 = run(&[1; 13], 12, TURN * 10).iter().sum();
        assert!((13 + 7..=13 + 10).contains(&starts), "{starts}");
    }

    #[test]
    fn the_longest_playing_stop_when_a_video_turns_out_large() {
        let on = moving(&[(0, HD, 9), (1, UHD, 1), (2, UHD, 8), (3, HD, 2)]);
        assert_eq!(next(&[], &on, None, ROOM), Next { stop: vec![nr(0), nr(2)], start: None });
        assert_eq!(next(&[], &on, Some(nr(0)), ROOM), Next { stop: vec![nr(2)], start: None }, "not the pointer's");
    }

    #[test]
    fn the_tile_under_the_pointer_comes_at_once_and_stays() {
        let on = moving(&[(0, HD, 5), (1, UHD, 2), (2, HD, 9), (3, HD, 1)]);
        let n = next(&new(&[(6, HD), (7, UHD)]), &on, Some(nr(7)), ROOM);
        assert_eq!(n, Next { stop: vec![nr(2), nr(0), nr(1)], start: Some(nr(7)) });
        let on = moving(&[(7, UHD, 900), (0, HD, 5)]);
        assert_eq!(next(&new(&[(1, UHD)]), &on, Some(nr(7)), ROOM), Next::default());
    }

    #[test]
    fn more_threads_give_more_room_within_bounds() {
        const GB: u64 = 1 << 30;
        let room = |threads, gb: u64| Room::on(threads, gb * GB).pixels >> 20;
        assert_eq!([room(1, 64), room(8, 64), room(32, 64)], [8, 40, 160]);
        // Little memory, whatever the processor.
        assert_eq!([room(32, 2), room(32, 8), room(32, 16)], [10, 42, 85]);
    }
}
