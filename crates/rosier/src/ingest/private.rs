//! The files and folders that came in through private mode, which rosier forgets when it quits.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The folders and files of private mode alone.
#[derive(Clone, Default)]
pub(crate) struct PrivateFiles {
    /// Folders a drop added to the library, forgotten when rosier quits.
    added: Vec<PathBuf>,
    /// Folders inside those that were since added for good (see `keep`).
    kept: Vec<PathBuf>,
    /// The folders of the files in `given`. They are looked at, not added. A set, as each file of
    /// thousands dropped at once is looked up.
    looked: HashSet<PathBuf>,
    /// Files opened in private mode, and not outside it since.
    given: HashSet<PathBuf>,
    /// Set once they are forgotten, as rosier quits.
    forgotten: bool,
}

impl PrivateFiles {
    /// The folders added to the library.
    pub(crate) fn added(&self) -> &[PathBuf] {
        &self.added
    }

    /// Records `folders` added to the library in private mode.
    pub(crate) fn add(&mut self, folders: &[PathBuf]) {
        self.added.extend_from_slice(folders);
    }

    /// Records `files` opened in private mode, and the `folders` they are in.
    pub(crate) fn give(&mut self, folders: Vec<PathBuf>, files: &[PathBuf]) {
        self.looked.extend(folders);
        self.given.extend(files.iter().cloned());
    }

    /// Forgets `files`, and the `folders` they are in, once they are opened outside private mode.
    pub(crate) fn give_in_public(&mut self, folders: &[PathBuf], files: &[PathBuf]) {
        for d in folders {
            self.looked.remove(d);
        }
        for f in files {
            self.given.remove(f);
        }
    }

    /// Makes the folders `add` the library's for good.
    ///
    /// They were added outside private mode, or picked with "Add folder". One
    /// that a private drop added is the library's now, and so is one inside
    /// them. Of a private folder around one, only that one is kept.
    pub(crate) fn keep(&mut self, add: Vec<PathBuf>) {
        self.added.retain(|d| !add.iter().any(|a| d.starts_with(a)));
        let inside = |a: &PathBuf| self.added.iter().any(|d| a.starts_with(d));
        self.kept.extend(add.into_iter().filter(inside));
    }

    /// Keeps only the `kept` folders for which `stays` is true.
    pub(crate) fn retain_kept(&mut self, stays: impl Fn(&Path) -> bool) {
        self.kept.retain(|k| stays(k));
    }

    /// Follows a folder that was renamed.
    pub(crate) fn renamed(&mut self, from: &Path, to: &Path) {
        self.kept.iter_mut().filter(|k| *k == from).for_each(|k| *k = to.to_path_buf());
    }

    /// Returns true the first time only, so that they are forgotten once.
    pub(crate) fn forget(&mut self) -> bool {
        !std::mem::replace(&mut self.forgotten, true)
    }

    /// Whether `path` is known only through private mode. `held` says whether the library has it.
    pub(crate) fn has(&self, path: &Path, held: impl FnOnce() -> bool) -> bool {
        let within = |dirs: &[PathBuf]| dirs.iter().any(|dir| path.starts_with(dir));
        // A page of a book there is not in the folder itself.
        let seen = || {
            path.ancestors().any(|p| self.given.contains(p))
                || path.ancestors().skip(1).any(|dir| self.looked.contains(dir))
        };
        (within(&self.added) && !within(&self.kept)) || (seen() && !held())
    }
}
