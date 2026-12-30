//! What private mode brought in, which is kept out of what stays when rosier quits.

use std::path::{Path, PathBuf};

/// The folders and files of private mode alone.
#[derive(Clone, Default)]
pub(crate) struct PrivateFiles {
    /// Folders a drop added to the library, forgotten when rosier quits.
    added: Vec<PathBuf>,
    /// The folders inside those that were added for good since (see `keep`).
    kept: Vec<PathBuf>,
    /// The folders that files given are in, which are only looked at.
    looked: Vec<PathBuf>,
    /// The files given, and not in public since.
    given: Vec<PathBuf>,
    /// Set once they are forgotten, as rosier quits.
    forgotten: bool,
}

impl PrivateFiles {
    /// The folders added to the library.
    pub(super) fn added(&self) -> &[PathBuf] {
        &self.added
    }

    /// Takes note of `folders` added to the library in private mode.
    pub(super) fn add(&mut self, folders: &[PathBuf]) {
        self.added.extend_from_slice(folders);
    }

    /// Takes note of `files` given in private mode, which are in `folders`.
    pub(super) fn give(&mut self, folders: Vec<PathBuf>, files: &[PathBuf]) {
        self.looked.extend(folders);
        self.given.extend_from_slice(files);
    }

    /// Takes note of `files` given outside private mode, which are in `folders`.
    pub(super) fn give_in_public(&mut self, folders: &[PathBuf], files: &[PathBuf]) {
        self.looked.retain(|d| !folders.contains(d));
        self.given.retain(|f| !files.contains(f));
    }

    /// Makes the folders `add` the library's for good.
    ///
    /// They were added outside private mode, or picked with "Add folder". One
    /// that a private drop added is the library's now, and so is one inside
    /// them. Of a private folder around one, only that one is kept.
    pub(super) fn keep(&mut self, add: Vec<PathBuf>) {
        self.added.retain(|d| !add.iter().any(|a| d.starts_with(a)));
        let inside = |a: &PathBuf| self.added.iter().any(|d| a.starts_with(d));
        self.kept.extend(add.into_iter().filter(inside));
    }

    /// Lets go of the folders kept that `stays` says no to.
    pub(super) fn retain_kept(&mut self, stays: impl Fn(&Path) -> bool) {
        self.kept.retain(|k| stays(k));
    }

    /// Follows a folder that was renamed.
    pub(super) fn renamed(&mut self, from: &Path, to: &Path) {
        self.kept.iter_mut().filter(|k| *k == from).for_each(|k| *k = to.to_path_buf());
    }

    /// Whether they are to be forgotten now, which is so once.
    pub(super) fn forget(&mut self) -> bool {
        !std::mem::replace(&mut self.forgotten, true)
    }

    /// Whether `path` is of private mode alone. `held` says whether the library has it.
    pub(super) fn has(&self, path: &Path, held: impl FnOnce() -> bool) -> bool {
        let within = |dirs: &[PathBuf]| dirs.iter().any(|dir| path.starts_with(dir));
        // A page of a book there is not in the folder itself.
        let seen = || {
            path.ancestors().any(|p| self.given.iter().any(|f| f == p))
                || path.ancestors().skip(1).any(|dir| self.looked.iter().any(|d| d == dir))
        };
        (within(&self.added) && !within(&self.kept)) || (seen() && !held())
    }
}
