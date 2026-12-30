//! What is read from the files themselves, and what is known of the folders.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::{Library, SourceIssue};
use crate::folder_colors::Color;

/// What was read in the files themselves, by item id, and the colors of folders.
#[derive(Default)]
pub struct Learned {
    /// The items whose prompt or shape changed since the lists that go by those were last made.
    pub(super) changed: HashSet<i64>,
    /// When pictures were taken (0: no date in the file), by item id.
    pub(super) taken: HashMap<i64, i64>,
    /// What the search compares of each picture's prompt (empty: it has none),
    /// by item id. Read once prompts are searched, not with the library.
    pub(super) prompts: HashMap<i64, Box<str>>,
    /// Width and height of pictures as shown, for the justified grid, by item
    /// id. They come from the headers, or from the whole-picture thumbnails.
    /// (0, 0) when a header could not be read.
    pub(super) shapes: HashMap<i64, (u32, u32)>,
    /// The colors of each folder the sidebar lists, once they are read. An
    /// empty list is a folder without colors.
    pub(super) folder_colors: HashMap<PathBuf, Vec<Color>>,
}

impl Learned {
    /// When the picture with the number `id` was taken, if its file says so.
    pub fn taken(&self, id: i64) -> Option<i64> {
        self.taken.get(&id).copied().filter(|&t| t != 0)
    }

    /// Takes note of when the picture was taken (0: no date in the file).
    pub fn learn_taken(&mut self, id: i64, at: i64) {
        self.taken.insert(id, at);
    }

    /// Takes note of what the search compares of a picture's prompt (empty: it has none).
    pub fn learn_prompt(&mut self, id: i64, text: String) {
        self.changed.insert(id);
        self.prompts.insert(id, text.into());
    }

    pub fn forget_prompts(&mut self) {
        self.changed.extend(self.prompts.keys());
        self.prompts = HashMap::default();
    }

    /// Takes note of the width and height in a picture's header.
    pub fn learn_size(&mut self, id: i64, wh: (u32, u32)) {
        self.changed.insert(id);
        self.shapes.insert(id, wh);
    }

    /// The same, where a thumbnail may have told it meanwhile. A header that did not say leaves that.
    pub fn learn_size_too(&mut self, id: i64, wh: (u32, u32)) {
        self.changed.insert(id);
        let known = self.shapes.entry(id).or_insert(wh);
        if wh.0 > 0 {
            *known = wh;
        }
    }

    /// Notes that the lists were made with all that is known.
    pub fn listed_learned(&mut self) {
        self.changed = HashSet::new();
    }

    /// Whether the colors of the folder `dir` were read.
    pub fn knows_colors_of(&self, dir: &Path) -> bool {
        self.folder_colors.contains_key(dir)
    }

    pub fn learn_colors(&mut self, colors: impl IntoIterator<Item = (PathBuf, Vec<Color>)>) {
        self.folder_colors.extend(colors);
    }

    /// Forgets the colors of all folders but those `listed`.
    pub fn keep_colors_of(&mut self, listed: &HashSet<PathBuf>) {
        self.folder_colors.retain(|folder, _| listed.contains(folder));
    }

    pub fn colors_of(&self, dir: &Path) -> &[Color] {
        self.folder_colors.get(dir).map_or(&[], Vec::as_slice)
    }
}

impl Library {
    pub fn found_issues(&mut self, issues: HashMap<i64, SourceIssue>) {
        self.files.source_issues = issues;
    }

    /// Whether the prompt or the shape of file `i` changed since the lists were last made. It may
    /// belong to others now.
    pub fn learned_of(&self, i: crate::entries::EntryIx) -> bool {
        self.files.entries.get(i).is_some_and(|e| self.learned.changed.contains(&e.id))
    }
}
