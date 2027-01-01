//! Private mode (Ctrl+Shift+N), and what came in through it. It is the one owner of both: the
//! saver, the session and the library ask it, and none of them keeps a flag of its own.
//!
//! What private mode keeps back is history: where videos and books stopped, what was opened and
//! watched, the lists looked at, and all of the folders and files that came in through it.
//! Marks the user gives to files of the library (stars, hearts, tags, turns) are kept, and so are
//! the settings.

mod files;

use std::path::Path;

use crate::library::{Library, Scope};

pub(crate) use files::PrivateFiles;

#[derive(Default)]
pub(crate) struct PrivateMode {
    /// Off at every start.
    on: bool,
    /// How often it came on.
    spell: u64,
    /// The library list open when private mode came on.
    ///
    /// The session keeps it, not a folder looked at in private mode, until the list is changed
    /// with private mode off.
    public_scope: Option<Scope>,
    files: PrivateFiles,
    /// The tags made in private mode since the start.
    tags: Vec<String>,
}

impl PrivateMode {
    pub(crate) fn on(&self) -> bool {
        self.on
    }

    /// Which time in private mode this is. None is outside it.
    pub(crate) fn spell(&self) -> Option<u64> {
        self.on.then_some(self.spell)
    }

    /// Turns private mode on, with the library on `list`.
    pub(crate) fn go_private(&mut self, list: &Scope) {
        self.on = true;
        self.spell += 1;
        // Kept from an earlier private spell if the list has not been changed in public since.
        self.public_scope.get_or_insert_with(|| list.clone());
    }

    pub(crate) fn leave_private(&mut self) {
        self.on = false;
    }

    /// The list that was open when private mode came on, for the session.
    pub(crate) fn public_scope(&self) -> Option<&Scope> {
        self.public_scope.as_ref()
    }

    pub(crate) fn public_scope_mut(&mut self) -> Option<&mut Scope> {
        self.public_scope.as_mut()
    }

    /// The user chose another list outside private mode.
    pub(crate) fn forget_public_scope(&mut self) {
        self.public_scope = None;
    }

    pub(crate) fn files(&self) -> &PrivateFiles {
        &self.files
    }

    pub(crate) fn files_mut(&mut self) -> &mut PrivateFiles {
        &mut self.files
    }

    /// Whether `path` is known only through private mode.
    pub(crate) fn in_private_source(&self, lib: &Library, path: &Path) -> bool {
        self.files.has(path, || lib.holds(path))
    }

    /// The tags made in private mode since the start.
    pub(crate) fn tags(&self) -> &[String] {
        &self.tags
    }

    /// A tag `name` is made now. One made in private mode is remembered, to be forgotten.
    pub(crate) fn tag_made(&mut self, name: &str) {
        if self.on {
            self.tags.push(name.into());
        }
    }

    /// A tag was renamed.
    pub(crate) fn tag_renamed(&mut self, from: &str, to: &str) {
        self.tags.iter_mut().filter(|n| **n == from).for_each(|n| *n = to.into());
    }
}
