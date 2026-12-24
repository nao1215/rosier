//! Pictures turned by the user (Ctrl+R), a quarter at a time. The turns are
//! kept in the library database and applied as each picture is decoded, never
//! written to the file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use crate::pixels::Bgra;

static TURNS: RwLock<Option<HashMap<PathBuf, u8>>> = RwLock::new(None);

/// Quarter turns clockwise (0 to 3) the picture at `path` is shown with.
pub fn of(path: &Path) -> u8 {
    TURNS.read().ok().and_then(|t| t.as_ref()?.get(path).copied()).unwrap_or(0)
}

/// Adds the turned pictures the library database has to those known.
pub fn load(turns: HashMap<PathBuf, u8>) {
    if let Ok(mut t) = TURNS.write() {
        t.get_or_insert_with(HashMap::new).extend(turns);
    }
}

/// Forgets the turn of the picture at `path` (a new file under its name).
pub fn forget(path: &Path) {
    if let Ok(mut t) = TURNS.write()
        && let Some(map) = t.as_mut()
    {
        map.remove(path);
    }
}

/// Moves the turn of the picture at `from` to `to` (renamed).
pub fn rename(from: &Path, to: &Path) {
    if let Ok(mut t) = TURNS.write()
        && let Some(map) = t.as_mut()
        && let Some(q) = map.remove(from)
    {
        map.insert(to.to_path_buf(), q);
    }
}

/// Turns the picture at `path` `quarters` more clockwise (3 for one back).
/// Returns its new turn.
pub fn turn(path: &Path, quarters: u8) -> u8 {
    let Ok(mut t) = TURNS.write() else { return 0 };
    let map = t.get_or_insert_with(HashMap::new);
    let q = (map.get(path).copied().unwrap_or(0) + quarters) % 4;
    if q == 0 {
        map.remove(path);
    } else {
        map.insert(path.to_path_buf(), q);
    }
    q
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
