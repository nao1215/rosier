//! The folders and books opened last, newest first. Kept in memory while
//! rosier runs and in the database for the next start.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How many a pane offers.
pub const SHOWN: usize = 30;
/// How many are kept. More than are shown, as those on a drive that is out
/// are kept but not shown.
pub const KEPT: usize = 200;

#[derive(Default)]
pub struct Recent {
    /// Newest first, each with when it was opened (milliseconds since 1970).
    opened: Vec<(PathBuf, i64)>,
    /// Those taken off, and when, so that a database read from before does not
    /// bring them back.
    dropped: HashMap<PathBuf, i64>,
}

impl Recent {
    /// Takes note that `path` was opened at `at`, and gives the time to save it
    /// with. None when it is the newest already, as on every page turned in a
    /// book.
    pub fn open(&mut self, path: &Path, at: i64) -> Option<i64> {
        let newest = self.opened.first();
        if newest.is_some_and(|(p, _)| p == path) {
            return None;
        }
        // After the one before it, even when the clock was set back.
        let at = newest.map_or(at, |(_, last)| at.max(last + 1));
        self.opened.retain(|(p, _)| p != path);
        self.opened.insert(0, (path.to_path_buf(), at));
        self.opened.truncate(KEPT);
        self.dropped.remove(path);
        Some(at)
    }

    /// Takes `path` off, at the time `at`.
    pub fn forget(&mut self, path: &Path, at: i64) {
        let last = self.opened.iter().find(|(p, _)| p == path).map_or(at, |(_, last)| at.max(*last));
        self.opened.retain(|(p, _)| p != path);
        self.dropped.insert(path.to_path_buf(), last);
    }

    /// Takes off `dir`, a folder taken out of the library, and all in it.
    pub fn forget_under(&mut self, dir: &Path, at: i64) {
        let gone: Vec<_> = self.opened.iter().filter(|(p, _)| p.starts_with(dir)).map(|(p, _)| p.clone()).collect();
        for p in gone {
            self.forget(&p, at);
        }
    }

    /// The file `from` has the name `to` now, and with it maybe its folder.
    pub fn rename(&mut self, from: &Path, to: &Path) {
        for (from, to) in renamed(from, to) {
            let Some(k) = self.opened.iter().position(|(p, _)| p == from) else { continue };
            self.opened[k].0 = to.to_path_buf();
            let mut seen = false;
            self.opened.retain(|(p, _)| p != to || !std::mem::replace(&mut seen, true));
        }
    }

    /// Takes in what the database has, another rosier's too.
    pub fn merge(&mut self, read: Vec<(PathBuf, i64)>) {
        for (path, at) in read {
            if self.dropped.get(&path).is_some_and(|&dropped| at <= dropped) {
                continue;
            }
            match self.opened.iter_mut().find(|(p, _)| *p == path) {
                Some((_, known)) => *known = at.max(*known),
                None => self.opened.push((path, at)),
            }
        }
        self.opened.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        self.opened.truncate(KEPT);
    }

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.opened.iter().map(|(p, _)| p.as_path())
    }
}

/// What a file renamed from `from` to `to` renames here. That is the file (a
/// book is kept by its own path) and, when that is what changed, its folder.
pub fn renamed<'a>(from: &'a Path, to: &'a Path) -> impl Iterator<Item = (&'a Path, &'a Path)> {
    let folder = from.parent().zip(to.parent()).filter(|(a, b)| a != b);
    std::iter::once((from, to)).chain(folder)
}

/// The folders a file renamed from `from` to `to` in case only is in, by their
/// names before and now, those with a new name.
pub fn renamed_folders<'a>(from: &'a Path, to: &'a Path) -> impl Iterator<Item = (&'a Path, &'a Path)> {
    from.ancestors().zip(to.ancestors()).skip(1).take_while(|(a, b)| a != b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(r: &Recent) -> Vec<&str> {
        r.paths().map(|p| p.to_str().unwrap()).collect()
    }

    #[test]
    fn the_last_opened_comes_first_and_once() {
        let mut r = Recent::default();
        assert_eq!(r.open(Path::new("/a"), 10), Some(10));
        assert_eq!(r.open(Path::new("/b"), 11), Some(11));
        assert_eq!(r.open(Path::new("/b"), 12), None, "still in the same folder");
        assert_eq!(r.open(Path::new("/a"), 5), Some(12), "after /b, though the clock went back");
        assert_eq!(names(&r), ["/a", "/b"]);
    }

    #[test]
    fn a_read_adds_what_is_not_known_and_keeps_what_is_newer() {
        let mut r = Recent::default();
        r.open(Path::new("/a"), 10);
        r.open(Path::new("/b"), 20);
        r.merge(vec![("/c".into(), 15), ("/a".into(), 9), ("/b".into(), 3)]);
        assert_eq!(names(&r), ["/b", "/c", "/a"]);
        // Opened in another rosier since.
        r.merge(vec![("/a".into(), 30)]);
        assert_eq!(names(&r), ["/a", "/b", "/c"]);
    }

    #[test]
    fn one_taken_off_comes_back_only_when_opened_again() {
        let mut r = Recent::default();
        r.open(Path::new("/lib/a"), 10);
        r.open(Path::new("/lib/b"), 11);
        r.open(Path::new("/library"), 12);
        r.forget(Path::new("/lib/a"), 20);
        r.merge(vec![("/lib/a".into(), 10)]);
        assert_eq!(names(&r), ["/library", "/lib/b"]);
        r.open(Path::new("/lib/a"), 21);
        assert_eq!(names(&r)[0], "/lib/a");
        r.forget_under(Path::new("/lib"), 30);
        assert_eq!(names(&r), ["/library"], "a name that only starts the same stays");
    }

    #[test]
    fn a_renamed_one_keeps_its_place_and_the_oldest_go() {
        let mut r = Recent::default();
        for i in 0..KEPT as i64 + 5 {
            r.open(Path::new(&format!("/{i}")), i);
        }
        assert_eq!(r.paths().count(), KEPT);
        r.rename(Path::new("/203"), Path::new("/B"));
        assert_eq!(names(&r)[..2], ["/204", "/B"]);
        // A folder renamed is told by the files in it.
        r.open(Path::new("/lib/trip"), 900);
        for file in ["a.jpg", "b.jpg"] {
            r.rename(&Path::new("/lib/trip").join(file), &Path::new("/lib/Trip").join(file));
        }
        assert_eq!(names(&r)[..2], ["/lib/Trip", "/204"]);
        // Opened under both names, it is there once.
        r.open(Path::new("/lib/trip"), 901);
        r.rename(Path::new("/lib/trip/a.jpg"), Path::new("/lib/Trip/a.jpg"));
        assert_eq!(names(&r)[..2], ["/lib/Trip", "/204"]);
    }
}
