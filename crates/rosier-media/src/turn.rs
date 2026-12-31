//! Pictures turned by the user (Ctrl+R), a quarter at a time, or mirrored
//! (Shift+H). The turns are kept in the library database and applied as each
//! picture is decoded, never written to the file.
//!
//! A turn is a number from 0 to 7. Its lower two bits are the quarters clockwise,
//! and `MIRROR` is set when the picture is mirrored left to right after that.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::by_path::ByPath;
use crate::pixels::Bgra;

static TURNS: RwLock<Option<ByPath<u8>>> = RwLock::new(None);

/// Mirrored left to right.
pub const MIRROR: u8 = 4;
/// How many turns there are.
pub const ALL: u8 = 8;

/// The turn that shows a picture as `first` and `next` after it do.
pub fn then(first: u8, next: u8) -> u8 {
    // Behind a mirror, clockwise is the other way.
    let quarters = if first & MIRROR == 0 { first + next % 4 } else { first + 4 - next % 4 };
    ((first ^ next) & MIRROR) | (quarters % 4)
}

/// The turn that comes after `from` to make `to`.
pub fn between(from: u8, to: u8) -> u8 {
    (0..ALL).find(|&by| then(from, by) == to).unwrap_or(0)
}

/// The turn (0 to 7) the picture at `path` is shown with.
pub fn of(path: &Path) -> u8 {
    TURNS.read().ok().and_then(|t| t.as_ref()?.get(path).copied()).unwrap_or(0)
}

/// Takes the turns the library database had when it was read. One it does not
/// have stays, as of a picture turned before the library was there to keep it.
pub fn add_read(turns: HashMap<PathBuf, u8>) {
    change(|t| t.add_read(turns));
}

/// See `ByPath::read_began`.
pub fn read_began() -> bool {
    change(ByPath::read_began).unwrap_or(false)
}

/// Forgets the turns of the pictures in the folder `dir`, which was added in
/// private mode.
pub fn forget_in(dir: &Path) {
    change(|t| {
        let there: Vec<PathBuf> = t.keys().filter(|p| p.starts_with(dir)).cloned().collect();
        there.iter().for_each(|p| t.set(p, None));
    });
}

/// Forgets the turn of the picture at `path` (a new file under its name).
pub fn forget(path: &Path) {
    change(|t| t.set(path, None));
}

/// Lets go of the turn of the picture at `path`, so that the next read gives it the one the
/// database has (see `ByPath::let_go`).
pub fn let_go(path: &Path) {
    change(|t| t.let_go(path));
}

/// Moves the turn of the picture at `from` to `to` (renamed).
pub fn rename(from: &Path, to: &Path) {
    change(|t| t.rename(from, to));
}

/// Turns the picture at `path` by `by` more. That is 1 for a quarter clockwise, 3
/// for one back and `MIRROR`. Returns its new turn.
pub fn turn(path: &Path, by: u8) -> u8 {
    change(|t| {
        let q = then(t.get(path).copied().unwrap_or(0), by);
        t.set(path, (q != 0).then_some(q));
        q
    })
    .unwrap_or(0)
}

fn change<T>(f: impl FnOnce(&mut ByPath<u8>) -> T) -> Option<T> {
    TURNS.write().ok().map(|mut t| f(t.get_or_insert_with(ByPath::default)))
}

/// `b` with the turn `q`.
pub fn apply(b: Bgra, q: u8) -> Bgra {
    crate::orient::apply(b, orientation(q))
}

/// The BGRA `pixels` of a picture of size `wh` with the turn `q`.
pub fn turned(pixels: &[u8], wh: (u32, u32), q: u8) -> Bgra {
    crate::orient::turned(pixels, wh, orientation(q))
}

/// The EXIF orientation that asks for the turn `q`.
fn orientation(q: u8) -> u8 {
    [1, 6, 3, 8, 2, 5, 4, 7][usize::from(q % ALL)]
}

/// A size (width, height) after the turn `q`.
pub fn size(s: (u32, u32), q: u8) -> (u32, u32) {
    if q % 2 == 1 { (s.1, s.0) } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2 x 1: red, then blue (BGRA).
    fn two() -> Bgra {
        Bgra { width: 2, height: 1, pixels: vec![0, 0, 255, 255, 255, 0, 0, 255] }
    }

    #[test]
    fn a_quarter_clockwise_puts_the_left_on_top() {
        let b = apply(two(), 1);
        assert_eq!((b.width, b.height), (1, 2));
        assert_eq!(&b.pixels[..4], &[0, 0, 255, 255], "red on top");
        let b = apply(two(), 3);
        assert_eq!(&b.pixels[..4], &[255, 0, 0, 255], "blue on top");
        let b = apply(two(), 2);
        assert_eq!(&b.pixels[..4], &[255, 0, 0, 255], "blue on the left");
        assert_eq!(apply(two(), 0).pixels, two().pixels);
        assert_eq!(size((40, 30), 1), (30, 40));
        assert_eq!(size((40, 30), 2), (40, 30));
    }

    #[test]
    fn turns_add_up_and_four_are_none() {
        let p = Path::new("/turn-test/a.jpg");
        assert_eq!(of(p), 0);
        assert_eq!(turn(p, 1), 1);
        assert_eq!(turn(p, 1), 2);
        assert_eq!(turn(p, 3), 1, "one back");
        assert_eq!(turn(p, 3), 0);
        assert_eq!(of(p), 0);
    }

    /// Any two turns after each other show what the one of both does, and there is one
    /// back from each.
    #[test]
    fn turns_go_together_as_the_pictures_do() {
        let b = Bgra { width: 3, height: 2, pixels: (0..24).collect() };
        let same = |a: &Bgra, b: &Bgra| (a.width, a.height, &a.pixels) == (b.width, b.height, &b.pixels);
        for first in 0..ALL {
            for next in 0..ALL {
                let two = apply(apply(b.clone(), first), next);
                assert!(same(&two, &apply(b.clone(), then(first, next))), "{first} then {next}");
                assert_eq!(then(first, between(first, next)), next);
            }
            assert_eq!(size((3, 2), first), (apply(b.clone(), first).width, apply(b.clone(), first).height));
        }
        // Mirrored, the first pixel of a row is the last.
        assert_eq!(apply(b.clone(), MIRROR).pixels[8..12], b.pixels[0..4]);
    }
}
