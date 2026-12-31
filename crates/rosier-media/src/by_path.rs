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
    /// Changed here since the database read under way began, which may not have
    /// them.
    changed: HashSet<PathBuf>,
    /// Set here at all, which a read does not forget. Only what was set here is let go of (see
    /// `let_go`); what a read brought stays.
    here: HashSet<PathBuf>,
}

impl<V> Default for ByPath<V> {
    fn default() -> Self {
        ByPath { kept: HashMap::new(), changed: HashSet::new(), here: HashSet::new() }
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
        self.here.insert(path.to_path_buf());
        match value {
            Some(v) => self.kept.insert(path.to_path_buf(), v),
            None => self.kept.remove(path),
        };
    }

    /// Lets go of what was set here for `path`, also of that it was set. A read gives it what the
    /// database has then. What a read brought stays.
    pub fn let_go(&mut self, path: &Path) {
        self.changed.remove(path);
        if self.here.remove(path) {
            self.kept.remove(path);
        }
    }

    /// The file `from` has the name `to` now. What it had goes over what an
    /// earlier file of that name had, as in the database. With nothing kept for
    /// `from`, a read may have brought the new name's already.
    pub fn rename(&mut self, from: &Path, to: &Path) {
        if let Some(own) = self.kept.remove(from) {
            self.changed.insert(from.to_path_buf());
            self.set(to, Some(own));
        }
    }

    /// A database read begins, with no other under way. The changes made until
    /// now are for it to tell, once they are saved. Returns whether there were
    /// any.
    pub fn read_began(&mut self) -> bool {
        !std::mem::take(&mut self.changed).is_empty()
    }

    /// Takes what the database had when it was `read`. Of the paths `outside`
    /// every library folder it knows nothing, and what is here stays. So does
    /// what was changed here since. That stays noted until the next read begins:
    /// another one under way may be from before it, and it may not be saved yet.
    pub fn take_read(&mut self, read: HashMap<PathBuf, V>, outside: impl Fn(&Path) -> bool) {
        self.kept.retain(|p, _| self.changed.contains(p) || outside(p));
        for (p, v) in read {
            if !self.changed.contains(&p) {
                self.kept.entry(p).or_insert(v);
            }
        }
    }

    /// Takes what the database had, and leaves what it says nothing of.
    pub fn add_read(&mut self, read: HashMap<PathBuf, V>) {
        let read = read.into_iter().filter(|(p, _)| !self.changed.contains(p));
        self.kept.extend(read);
    }
}

#[cfg(any(test, feature = "testing"))]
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
        for _ in 0..2 {
            m.take_read(before.clone(), outside);
            assert_eq!(*m, read(&[("/a/set", 7), ("/out/seen", 1)]));
        }
        // They may not be saved yet, and the next read waits for that.
        assert!(m.read_began());
        m.take_read(read(&[("/a/set", 3)]), outside);
        assert_eq!(*m, read(&[("/a/set", 3), ("/out/seen", 1)]));
    }

    /// A read that begins once a change is saved tells what another rosier made
    /// of it since.
    #[test]
    fn a_change_from_before_a_read_gives_way_to_it() {
        let mut m = ByPath::default();
        m.set(&p("/a/x"), Some(1));
        assert!(m.read_began());
        m.take_read(read(&[("/a/x", 2)]), |_| false);
        assert_eq!(*m, read(&[("/a/x", 2)]));
        assert!(!m.read_began());
    }

    /// The renamed file keeps its own setting. One read under its new name
    /// already stays.
    #[test]
    fn a_renamed_file_takes_its_setting_along() {
        let mut m = ByPath::default();
        m.extend(read(&[("/a/x", 1), ("/a/X", 2), ("/a/Y", 3)]));
        m.rename(&p("/a/x"), &p("/a/X"));
        m.rename(&p("/a/y"), &p("/a/Y"));
        assert_eq!(*m, read(&[("/a/X", 1), ("/a/Y", 3)]));
    }
}
