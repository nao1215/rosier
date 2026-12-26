//! Pictures turned by the user (Ctrl+R), a quarter at a time. The turns are
//! kept in the library database and applied as each picture is decoded, never
//! written to the file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::by_path::ByPath;
use crate::pixels::Bgra;

static TURNS: RwLock<Option<ByPath<u8>>> = RwLock::new(None);

/// Quarter turns clockwise (0 to 3) the picture at `path` is shown with.
pub fn of(path: &Path) -> u8 {
    TURNS.read().ok().and_then(|t| t.as_ref()?.get(path).copied()).unwrap_or(0)
}

/// Takes the turns the library database had when it was read. One it does not
/// have stays, as of a picture turned before the library was there to keep it.
pub fn add_read(turns: HashMap<PathBuf, u8>, another: bool) {
    change(|t| t.add_read(turns, another));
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

/// Moves the turn of the picture at `from` to `to` (renamed).
pub fn rename(from: &Path, to: &Path) {
    change(|t| t.rename(from, to));
}

/// Turns the picture at `path` `quarters` more clockwise (3 for one back).
/// Returns its new turn.
pub fn turn(path: &Path, quarters: u8) -> u8 {
    change(|t| {
        let q = (t.get(path).copied().unwrap_or(0) + quarters) % 4;
        t.set(path, (q != 0).then_some(q));
        q
    })
    .unwrap_or(0)
}

fn change<T>(f: impl FnOnce(&mut ByPath<u8>) -> T) -> Option<T> {
    TURNS.write().ok().map(|mut t| f(t.get_or_insert_with(ByPath::default)))
}

/// `b` turned `q` quarters clockwise.
pub fn apply(b: Bgra, q: u8) -> Bgra {
    // As the EXIF orientations that undo a turn the other way.
    match q % 4 {
        1 => crate::orient::apply(b, 6),
        2 => crate::orient::apply(b, 3),
        3 => crate::orient::apply(b, 8),
        _ => b,
    }
}

/// A size (width, height) after `q` quarter turns.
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
        assert_eq!(apply(two(), 4).pixels, two().pixels);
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
}
