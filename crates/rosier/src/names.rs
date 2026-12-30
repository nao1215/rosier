//! File and folder names on the screen, which the settings can hide.
//!
//! A name can give away what a file is. Hidden, a file has no name anywhere but
//! in the info panel, and a folder has a number. The row of a folder under the
//! pointer still shows its name.

use std::path::Path;

use crate::db::Source;
use crate::i18n::tf;
use crate::library::Library;
use crate::prefs::Settings;
use rosier_media::media::Entry;

fn numbered(n: usize) -> String {
    tf("names.folder", &[("n", n.to_string())])
}

/// What files and folders are called on the screen now.
#[derive(Clone, Copy)]
pub(crate) struct Names<'a> {
    pub(crate) lib: &'a Library,
    pub(crate) settings: &'a Settings,
}

impl Names<'_> {
    /// The name of the file `e`. None while file names are hidden.
    pub(crate) fn file_name(self, e: &Entry) -> Option<String> {
        self.file_name_of(&e.path)
    }

    pub(crate) fn file_name_of(self, path: &Path) -> Option<String> {
        let name = path.file_name().filter(|_| !self.settings.hide_file_names)?;
        Some(name.to_string_lossy().into_owned())
    }

    /// The name of the folder `dir` with the library folder it is in, or its
    /// number while folder names are hidden.
    pub(crate) fn folder_title(self, dir: &Path) -> String {
        if self.settings.hide_folder_names {
            return numbered(self.folder_number(dir));
        }
        crate::library::folder_title(dir, self.lib.sources())
    }

    /// What stands for the folder `dir` in the sidebar in place of its name. None
    /// while folder names show.
    pub(crate) fn folder_alias(self, dir: &Path) -> Option<String> {
        self.settings.hide_folder_names.then(|| numbered(self.folder_number(dir)))
    }

    /// The name and the path of the library folder `source`. While folder names
    /// are hidden it is the number the sidebar has for it, and no path.
    pub(crate) fn source_words(self, source: &Source) -> (String, Option<String>) {
        match self.folder_alias(&source.path) {
            Some(number) => (number, None),
            None => (crate::library::source_name(source), Some(rosier_media::media::shown(&source.path))),
        }
    }

    /// What stands for the folder in row `fi` under the library folder `si`, or
    /// for that one itself.
    pub(crate) fn row_alias(self, si: usize, fi: Option<usize>) -> Option<String> {
        self.settings.hide_folder_names.then(|| numbered(self.first_number(si) + fi.map_or(0, |fi| fi + 1)))
    }

    /// The number of the library folder `si`.
    fn first_number(self, si: usize) -> usize {
        si + 1 + self.lib.side_folders().iter().take(si).map(Vec::len).sum::<usize>()
    }

    /// The number of `dir`, counting every folder of the library from the top of
    /// the sidebar down, open there or not.
    ///
    /// One the sidebar does not list, as a hidden one, goes on after them.
    fn folder_number(self, dir: &Path) -> usize {
        self.listed_number(dir).unwrap_or_else(|| {
            let hidden = self.lib.excluded().iter().position(|x| x == dir).unwrap_or(self.lib.excluded().len());
            self.first_number(self.lib.sources().len()) + hidden
        })
    }

    /// Whether the sidebar has a number for `dir`.
    pub(crate) fn numbered(self, dir: &Path) -> bool {
        self.listed_number(dir).is_some()
    }

    fn listed_number(self, dir: &Path) -> Option<usize> {
        self.lib.sources().iter().enumerate().filter(|(_, s)| dir.starts_with(&s.path)).find_map(|(si, source)| {
            if dir == source.path {
                return Some(self.first_number(si));
            }
            let fi = self.lib.side_folders().get(si)?.iter().position(|f| f.path == dir)?;
            Some(self.first_number(si) + fi + 1)
        })
    }
}
