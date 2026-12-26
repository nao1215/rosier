//! File and folder names on the screen, which the settings can hide.
//!
//! A name can give away what a file is. Hidden, a file has no name anywhere but
//! in the info panel, and a folder has a number. The row of a folder under the
//! pointer still shows its name.

use std::path::Path;

use super::Rosier;
use crate::grid;
use crate::i18n::tf;
use crate::media::Entry;

fn numbered(n: usize) -> String {
    tf("names.folder", &[("n", n.to_string())])
}

impl Rosier {
    /// The name of the file `e`. None while file names are hidden.
    pub(crate) fn file_name(&self, e: &Entry) -> Option<String> {
        self.file_name_of(&e.path)
    }

    pub(crate) fn file_name_of(&self, path: &Path) -> Option<String> {
        let name = path.file_name().filter(|_| !self.settings.hide_file_names)?;
        Some(name.to_string_lossy().into_owned())
    }

    /// The name of the folder `dir` with the library folder it is in, or its
    /// number while folder names are hidden.
    pub(crate) fn folder_title(&self, dir: &Path) -> String {
        if self.settings.hide_folder_names {
            return numbered(self.folder_number(dir));
        }
        grid::folder_title(dir, &self.lib.sources)
    }

    /// What stands for the folder `dir` in the sidebar in place of its name. None
    /// while folder names show.
    pub(crate) fn folder_alias(&self, dir: &Path) -> Option<String> {
        self.settings.hide_folder_names.then(|| numbered(self.folder_number(dir)))
    }

    /// What stands for the folder in row `fi` under the library folder `si`, or
    /// for that one itself.
    pub(crate) fn row_alias(&self, si: usize, fi: Option<usize>) -> Option<String> {
        self.settings.hide_folder_names.then(|| numbered(self.first_number(si) + fi.map_or(0, |fi| fi + 1)))
    }

    /// The number of the library folder `si`.
    fn first_number(&self, si: usize) -> usize {
        si + 1 + self.lib.side_folders.iter().take(si).map(Vec::len).sum::<usize>()
    }

    /// The number of `dir`, counting every folder of the library from the top of
    /// the sidebar down, open there or not.
    ///
    /// One the sidebar does not list, as a hidden one, goes on after them.
    fn folder_number(&self, dir: &Path) -> usize {
        for (si, source) in self.lib.sources.iter().enumerate().filter(|(_, s)| dir.starts_with(&s.path)) {
            if dir == source.path {
                return self.first_number(si);
            }
            let folders = self.lib.side_folders.get(si);
            if let Some(fi) = folders.and_then(|f| f.iter().position(|f| f.path == dir)) {
                return self.first_number(si) + fi + 1;
            }
        }
        let hidden = self.lib.excluded.iter().position(|x| x == dir).unwrap_or(self.lib.excluded.len());
        self.first_number(self.lib.sources.len()) + hidden
    }
}
