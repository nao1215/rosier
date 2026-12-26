//! What the user set for files and folders and rosier keeps by path (turns,
//! bookmarks, a book's view, margins and pages set alone).

use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::path::{Path, PathBuf};

/// One such setting, by path. Reading it is reading the map. Every change goes
/// through the methods, which take note of it.
#[derive(Debug)]
pub struct ByPath<V> {
    kept: HashMap<PathBuf, V>,
    /// Changed here since the last database read came in. A read may have been
    /// taken before them.
    changed: HashSet<PathBuf>,
}

impl<V> Default for ByPath<V> {
    fn default() -> Self {
        ByPath { kept: HashMap::new(), changed: HashSet::new() }
    }
}

impl<V> Deref for ByPath<V> {
    type Target = HashMap<PathBuf, V>;

    fn deref(&self) -> &Self::Target {
        &self.kept
    }
}

impl<V> ByPath<V> {
    /// Sets what is kept for `path`, or nothing any more.
    pub fn set(&mut self, path: &Path, value: Option<V>) {
        self.changed.insert(path.to_path_buf());
        match value {
            Some(v) => self.kept.insert(path.to_path_buf(), v),
            None => self.kept.remove(path),
        };
    }

    /// The file `from` has the name `to` now. What an earlier file of that name
    /// had gives way, as in the database.
    pub fn rename(&mut self, from: &Path, to: &Path) {
        let own = self.kept.remove(from);
        if own.is_some() || self.kept.contains_key(to) {
            self.changed.insert(from.to_path_buf());
            self.set(to, own);
        }
    }

    /// Takes what the database had when it was `read`. Of the paths `outside`
    /// every library folder it knows nothing, and what is here stays. So does
    /// what was changed here since. `another` read under way may be from before
    /// those changes too.
    pub fn take_read(&mut self, read: HashMap<PathBuf, V>, outside: impl Fn(&Path) -> bool, another: bool) {
        let changed = if another { self.changed.clone() } else { std::mem::take(&mut self.changed) };
        self.kept.retain(|p, _| changed.contains(p) || outside(p));
        for (p, v) in read {
            if !changed.contains(&p) {
                self.kept.entry(p).or_insert(v);
            }
        }
    }
}

#[cfg(test)]
impl<V> Extend<(PathBuf, V)> for ByPath<V> {
    fn extend<T: IntoIterator<Item = (PathBuf, V)>>(&mut self, iter: T) {
        self.kept.extend(iter);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn read(of: &[(&str, u8)]) -> HashMap<PathBuf, u8> {
        of.iter().map(|&(s, v)| (p(s), v)).collect()
    }

    /// What is set or taken off while the database is read stays when the read
    /// comes in, and when a second one from before it does. The one after those
    /// tells what another rosier did.
    #[test]
    fn changes_made_during_a_read_stay() {
        let mut m = ByPath::default();
        m.extend(read(&[("/a/off", 1), ("/a/gone", 1), ("/out/seen", 1)]));
        let before = read(&[("/a/off", 1), ("/a/set", 2)]);
        m.set(&p("/a/set"), Some(7));
        m.set(&p("/a/off"), None);
        let outside = |p: &Path| !p.starts_with("/a");
        for another in [true, false] {
            m.take_read(before.clone(), outside, another);
            assert_eq!(*m, read(&[("/a/set", 7), ("/out/seen", 1)]));
        }
        m.take_read(read(&[("/a/set", 3)]), outside, false);
        assert_eq!(*m, read(&[("/a/set", 3), ("/out/seen", 1)]));
    }

    /// The renamed file keeps its own setting, or none if it had none.
    #[test]
    fn a_renamed_file_leaves_nothing_of_an_earlier_one() {
        let mut m = ByPath::default();
        m.extend(read(&[("/a/x", 1), ("/a/X", 2), ("/a/Y", 3)]));
        m.rename(&p("/a/x"), &p("/a/X"));
        m.rename(&p("/a/y"), &p("/a/Y"));
        assert_eq!(*m, read(&[("/a/X", 1)]));
    }
}
