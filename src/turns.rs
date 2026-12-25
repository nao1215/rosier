//! Which of the library's tiles play or flip while all of them are to move.
//!
//! Only a few move at once, however many are on screen, and the others get
//! their turn. Nothing here plays or draws.

use crate::media::Kind;

/// How long a tile moves before another waiting gets its turn, in ticks of the
/// clock (`Rosier::tick`, five a second).
pub const TURN: u32 = 30;

/// How many tiles move at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub tiles: usize,
    /// How many of them are books.
    pub books: usize,
}

impl Room {
    /// The room on a machine with `cores` threads. A careful guess until it is
    /// measured.
    pub fn on(cores: usize) -> Room {
        let tiles = (cores / 4).clamp(1, 4);
        Room { tiles, books: tiles.min(2) }
    }

    fn has(self, moving: impl Iterator<Item = Kind>) -> bool {
        let (mut tiles, mut books) = (0, 0);
        for kind in moving {
            tiles += 1;
            books += usize::from(kind == Kind::Book);
        }
        tiles <= self.tiles && books <= self.books
    }
}

/// A tile that moves, and for how many ticks it has.
#[derive(Clone, Copy, Debug)]
pub struct Moving {
    pub entry: usize,
    pub kind: Kind,
    pub ticks: u32,
}

/// The tile to stop and the one to start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Next {
    pub stop: Option<usize>,
    pub start: Option<usize>,
}

/// What changes now, one tile at most.
///
/// `tiles` are those on screen that can move, in the grid's order. `had` are
/// those that had a turn, the longest ago first. `pointed` is the one under the
/// pointer, which starts before the others and is not stopped for them.
pub fn next(tiles: &[(usize, Kind)], moving: &[Moving], had: &[usize], pointed: Option<usize>, room: Room) -> Next {
    // The one that has moved longest goes first.
    let mut leaving: Vec<&Moving> = moving.iter().filter(|m| Some(m.entry) != pointed).collect();
    leaving.sort_by_key(|m| std::cmp::Reverse(m.ticks));
    let kinds = |without: Option<usize>| moving.iter().filter(move |m| Some(m.entry) != without).map(|m| m.kind);
    if !room.has(kinds(None)) {
        // Less room than there was. A video stopped helps no books too many.
        let books = kinds(None).filter(|&k| k == Kind::Book).count();
        let stop = leaving.iter().find(|m| books <= room.books || m.kind == Kind::Book);
        return Next { stop: stop.map(|m| m.entry), start: None };
    }
    let mut waiting: Vec<(usize, Kind)> =
        tiles.iter().copied().filter(|(i, _)| moving.iter().all(|m| m.entry != *i)).collect();
    // Those that never had a turn come first. The sort keeps the grid's order.
    waiting.sort_by_key(|(i, _)| (Some(*i) != pointed, had.iter().position(|h| h == i).map_or(0, |at| at + 1)));
    let fits = |kind: Kind, without: Option<usize>| room.has(kinds(without).chain([kind]));
    if let Some(&(i, kind)) = waiting.first().filter(|(i, _)| Some(*i) == pointed) {
        if fits(kind, None) {
            return Next { stop: None, start: Some(i) };
        }
        if let Some(m) = leaving.iter().find(|m| fits(kind, Some(m.entry))) {
            return Next { stop: Some(m.entry), start: Some(i) };
        }
    }
    if let Some(&(i, _)) = waiting.iter().find(|(_, kind)| fits(*kind, None)) {
        return Next { stop: None, start: Some(i) };
    }
    for m in leaving.iter().filter(|m| m.ticks >= TURN) {
        if let Some(&(i, _)) = waiting.iter().find(|(_, kind)| fits(*kind, Some(m.entry))) {
            return Next { stop: Some(m.entry), start: Some(i) };
        }
    }
    Next::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Room = Room { tiles: 3, books: 1 };

    /// Goes on for `ticks` and returns which tiles moved, checking the room
    /// each time.
    fn run(tiles: &[(usize, Kind)], pointed: Option<usize>, ticks: u32) -> Vec<usize> {
        let (mut moving, mut had) = (Vec::<Moving>::new(), Vec::new());
        for _ in 0..ticks {
            let n = next(tiles, &moving, &had, pointed, ROOM);
            moving.retain(|m| Some(m.entry) != n.stop);
            if let Some(i) = n.start {
                let kind = tiles.iter().find(|t| t.0 == i).unwrap().1;
                moving.push(Moving { entry: i, kind, ticks: 0 });
                had.retain(|&h| h != i);
                had.push(i);
            }
            assert!(ROOM.has(moving.iter().map(|m| m.kind)), "{moving:?}");
            moving.iter_mut().for_each(|m| m.ticks += 1);
        }
        had
    }

    #[test]
    fn every_tile_gets_its_turn_and_no_more_move_than_there_is_room_for() {
        // Books first, then videos: neither waits for good for the other.
        let tiles: Vec<_> = (0..12).map(|i| (i, if i < 6 { Kind::Book } else { Kind::Video })).collect();
        let mut had = run(&tiles, None, TURN * 12);
        had.sort_unstable();
        assert_eq!(had, (0..12).collect::<Vec<_>>());
    }

    #[test]
    fn nothing_changes_while_all_of_them_move() {
        let tiles = [(4, Kind::Video), (5, Kind::Video), (6, Kind::Book)];
        let moving = tiles.map(|(entry, kind)| Moving { entry, kind, ticks: TURN * 9 });
        assert_eq!(next(&tiles, &moving, &[4, 5, 6], None, ROOM), Next::default());
    }

    #[test]
    fn the_tile_under_the_pointer_comes_first_and_stays() {
        let tiles: Vec<_> = (0..8).map(|i| (i, Kind::Video)).collect();
        let moving = [(0, 5), (1, 9), (2, 1)].map(|(entry, ticks)| Moving { entry, kind: Kind::Video, ticks });
        let n = next(&tiles, &moving, &[0, 1, 2], Some(7), ROOM);
        assert_eq!(n, Next { stop: Some(1), start: Some(7) }, "for the one that moved longest");
        let moving = [(7, 900), (0, 5), (2, 1)].map(|(entry, ticks)| Moving { entry, kind: Kind::Video, ticks });
        assert_eq!(next(&tiles, &moving, &[0, 2, 7], Some(7), ROOM), Next::default());
    }

    #[test]
    fn a_book_makes_way_for_the_book_under_the_pointer() {
        let tiles = [(0, Kind::Video), (1, Kind::Book), (2, Kind::Book)];
        let moving =
            [(0, 9, Kind::Video), (1, 3, Kind::Book)].map(|(entry, ticks, kind)| Moving { entry, kind, ticks });
        assert_eq!(next(&tiles, &moving, &[0, 1], Some(2), ROOM), Next { stop: Some(1), start: Some(2) });
    }

    #[test]
    fn tiles_stop_when_there_is_less_room() {
        let moving = [(0, 1), (1, 2), (2, 3)].map(|(entry, ticks)| Moving { entry, kind: Kind::Video, ticks });
        let room = Room { tiles: 2, books: 1 };
        assert_eq!(next(&[], &moving, &[], None, room), Next { stop: Some(2), start: None });
    }

    #[test]
    fn a_small_machine_moves_one() {
        assert_eq!(Room::on(2), Room { tiles: 1, books: 1 });
        assert_eq!(Room::on(64), Room::on(16), "more cores do not mean more for good");
    }
}
