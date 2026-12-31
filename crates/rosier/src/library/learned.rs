//! What is read from the files themselves, and what is known of the folders.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::{Library, Orientation, SortBy, SourceIssue, is_square};
use crate::folder_colors::Color;
use rosier_media::media::{Entry, Kind};

/// What was read in the files themselves, by item id, and the colors of folders.
#[derive(Default)]
pub struct Learned {
    /// The items whose prompt changed since the lists that go by those were last made, and those
    /// whose shape did.
    new_prompts: HashSet<i64>,
    new_shapes: HashSet<i64>,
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
        self.new_prompts.insert(id);
        self.prompts.insert(id, text.into());
    }

    pub fn forget_prompts(&mut self) {
        self.new_prompts.extend(self.prompts.keys());
        self.prompts = HashMap::default();
    }

    /// Takes note of the width and height in the header of `e`. A thumbnail may have told it
    /// meanwhile, and a header that did not say leaves that. Returns whether that changed the shape.
    pub fn learn_size(&mut self, e: &Entry, wh: (u32, u32)) -> bool {
        let before = self.shape(e);
        self.new_shapes.insert(e.id);
        let known = self.shapes.entry(e.id).or_insert(wh);
        if wh.0 > 0 {
            *known = wh;
        }
        (self.shape(e) - before).abs() > 0.01
    }

    /// Takes the shape of `e` from its whole-picture thumbnail when no
    /// header said it. Returns whether that changed its shape.
    pub(super) fn learn_shape(&mut self, e: &Entry, wh: (u32, u32)) -> bool {
        // Kept as the file has it: the thumbnail is turned as the user turned it.
        let wh = if rosier_media::turn::of(&e.path) % 2 == 1 { (wh.1, wh.0) } else { wh };
        if e.id == 0 || wh.0 == 0 || wh.1 == 0 || self.shapes.get(&e.id).is_some_and(|&(w, h)| w > 0 && h > 0) {
            return false;
        }
        self.learn_size(e, wh)
    }

    /// The width over height of `e` in the justified grid. It is what was read
    /// or learned, else a video's usual 16:9, a book's page or a square.
    pub(super) fn shape(&self, e: &Entry) -> f32 {
        match self.shapes.get(&e.id) {
            Some(&(w, h)) if w > 0 && h > 0 => {
                // A quarter turn by the user swaps the sides.
                if rosier_media::turn::of(&e.path) % 2 == 1 { h as f32 / w as f32 } else { w as f32 / h as f32 }
            }
            _ => match e.kind {
                Kind::Video => 16.0 / 9.0,
                Kind::Book => 1.0 / 1.414,
                Kind::Image => 1.0,
            },
        }
    }

    /// Whether the width and height of `e` are known. None while its header is still to be read.
    pub(super) fn lacks_size(&self, e: &Entry) -> bool {
        self.shapes.get(&e.id).map_or(e.kind != Kind::Image, |wh| wh.0 == 0 || wh.1 == 0)
    }

    /// The orientation of `e`. None while it is not known.
    pub(super) fn orientation(&self, e: &Entry) -> Option<Orientation> {
        let wh = *self.shapes.get(&e.id).filter(|wh| wh.0 > 0 && wh.1 > 0)?;
        Some(match self.shape(e) {
            _ if is_square(wh) => Orientation::Square,
            shape if shape < 1.0 => Orientation::Tall,
            _ => Orientation::Wide,
        })
    }

    /// When `e` was taken, or else when it was last modified, both as
    /// a clock where it happened showed it.
    pub(super) fn taken_or_modified(&self, e: &Entry) -> i64 {
        self.taken(e.id).unwrap_or_else(|| rosier_media::camera::on_local_clock(e.mtime as i64))
    }

    /// The time `e` is sorted by, as a clock where it happened showed it.
    /// None when `sort` is not by a date.
    pub(super) fn dated(&self, e: &Entry, sort: SortBy) -> Option<i64> {
        match sort {
            SortBy::Taken => Some(self.taken_or_modified(e)),
            SortBy::Date => Some(rosier_media::camera::on_local_clock(e.mtime as i64)),
            SortBy::Name | SortBy::Size => None,
        }
    }

    /// Forgets what was read of file `id`.
    pub(super) fn forget(&mut self, id: i64) {
        self.taken.remove(&id);
        self.prompts.remove(&id);
        self.shapes.remove(&id);
        self.new_prompts.remove(&id);
        self.new_shapes.remove(&id);
    }

    /// Whether the prompt or the shape of file `id` changed since the lists were last made. It may
    /// belong to others now.
    pub(super) fn changed(&self, id: i64) -> bool {
        self.new_prompts.contains(&id) || self.new_shapes.contains(&id)
    }

    /// Takes the prompt `text` of item `id` from the database. One read here meanwhile is newer.
    pub(super) fn take_prompt(&mut self, id: i64, text: Box<str>) {
        self.new_prompts.insert(id);
        self.prompts.entry(id).or_insert(text);
    }

    /// Notes that the lists were made with all the prompts that are known.
    pub fn listed_prompts(&mut self) {
        self.new_prompts = HashSet::new();
    }

    /// The same for the shapes.
    pub fn listed_shapes(&mut self) {
        self.new_shapes = HashSet::new();
    }

    /// Whether a shape came since then.
    pub fn has_new_shapes(&self) -> bool {
        !self.new_shapes.is_empty()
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
}
