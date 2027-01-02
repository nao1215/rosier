//! What the user changed in the library, on its way to be saved and to the parts that list it.

use std::path::{Path, PathBuf};

use super::index::kept;
use super::{BookShift, Library};
use crate::db::Watch;
use rosier_core::{MarkUpdate, MarkVersion, Stars};
use rosier_media::media::Version;

/// A change of what is kept about a file, a folder or the lists.
#[derive(Clone, Debug)]
pub enum Mark {
    Rating(i64, u8),
    Favorite(i64, bool),
    Hidden(i64, bool),
    Tag(crate::tags::Change),
    Search(crate::saved::Change),
    /// Where a video stopped, and how long it is.
    Watch(i64, Watch),
    /// A video or book is not finished after all.
    Unfinished(i64),
    /// Which parts of a video were watched, and for how long.
    Heat(i64, Vec<f32>),
    /// The A-B loop of a video, or none any more.
    Loop(i64, Option<(f64, f64)>),
    /// A picture turned by the user, in quarters (0: as the file has it).
    Turn(PathBuf, u8),
    /// Pages of a book bookmarked (true) or not any more, in one change.
    Bookmarks(PathBuf, Vec<(usize, bool)>),
    /// The pages of a book set alone in a spread (Shift+B)
    /// or skipped, as they were and as they are now.
    Shift(PathBuf, BookShift, BookShift),
    /// The book view of a folder or book (None: one item at a time).
    Layout(PathBuf, Option<i64>),
    /// Whether the margins of a book are cropped.
    Crop(PathBuf, bool),
    /// A folder or book opened, and when in ms since 1970 (None: taken off the
    /// list).
    Recent(PathBuf, Option<i64>),
}

/// What a mark is about.
enum About<'a> {
    /// A file of the library, by its number there.
    File(i64),
    /// The contents of that file. The mark is dropped if another file was written over it.
    Content(i64),
    /// A file or folder, by its path.
    Path(&'a Path),
    /// No file. The mark is always saved.
    Nothing,
}

/// What a mark leaves behind, for private mode to decide on (see `private_mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trace {
    /// Where the user was and what was watched or opened.
    History,
    /// What the user gave a file of the library or a list on purpose.
    Edit,
    /// A name the user typed for a kept search.
    Name,
}

impl Mark {
    fn update(&self) -> Option<MarkUpdate> {
        Some(match *self {
            Mark::Rating(_, stars) => MarkUpdate::Stars(Stars::new(stars)),
            Mark::Favorite(_, on) => MarkUpdate::Favorite(on),
            Mark::Watch(_, w) => MarkUpdate::Position(w),
            Mark::Unfinished(_) => MarkUpdate::Unfinished,
            _ => return None,
        })
    }

    /// What it leaves behind. The match has no catch-all arm, so a new kind of mark has to say.
    pub fn trace(&self) -> Trace {
        use crate::saved::Change as Kept;
        match self {
            Self::Watch(..) | Self::Unfinished(_) | Self::Heat(..) | Self::Recent(..) => Trace::History,
            Self::Search(Kept::Used(..)) => Trace::History,
            Self::Search(Kept::New(_) | Kept::Rename { .. }) => Trace::Name,
            Self::Search(Kept::Delete(_)) => Trace::Edit,
            Self::Rating(..)
            | Self::Favorite(..)
            | Self::Hidden(..)
            | Self::Tag(_)
            | Self::Loop(..)
            | Self::Turn(..)
            | Self::Bookmarks(..)
            | Self::Shift(..)
            | Self::Layout(..)
            | Self::Crop(..) => Trace::Edit,
        }
    }
}

impl Mark {
    /// What the mark is about. The match has no catch-all arm, so a new kind of mark has to be
    /// placed here.
    fn about(&self) -> About<'_> {
        match self {
            Self::Watch(id, _) | Self::Unfinished(id) | Self::Heat(id, _) | Self::Loop(id, _) => About::Content(*id),
            Self::Rating(id, _)
            | Self::Favorite(id, _)
            | Self::Hidden(id, _)
            | Self::Tag(crate::tags::Change::Put { id, .. }) => About::File(*id),
            Self::Turn(p, _)
            | Self::Bookmarks(p, _)
            | Self::Shift(p, ..)
            | Self::Layout(p, _)
            | Self::Crop(p, _)
            | Self::Recent(p, _) => About::Path(p),
            Self::Tag(_) | Self::Search(_) => About::Nothing,
        }
    }
}

impl Mark {
    /// The path of the file or folder it is kept by.
    fn path_mut(&mut self) -> Option<&mut PathBuf> {
        match self {
            Self::Turn(p, _)
            | Self::Bookmarks(p, _)
            | Self::Shift(p, ..)
            | Self::Layout(p, _)
            | Self::Crop(p, _)
            | Self::Recent(p, _) => Some(p),
            _ => None,
        }
    }
}

/// How often the lists of the library were changed. What shows them keeps the number they were made
/// at, and makes them again when the number is another.
#[derive(Default)]
pub struct Revisions {
    lists: u64,
    hidden: u64,
}

impl Revisions {
    /// Counts what `mark` changes.
    pub fn count(&mut self, mark: &Mark) {
        let moves = match mark {
            Mark::Rating(..) | Mark::Favorite(..) | Mark::Hidden(..) | Mark::Tag(_) => true,
            // Files begun or finished do, and a loop is a scene.
            Mark::Watch(..) | Mark::Unfinished(_) | Mark::Loop(..) => true,
            Mark::Search(_)
            | Mark::Heat(..)
            | Mark::Turn(..)
            | Mark::Bookmarks(..)
            | Mark::Shift(..)
            | Mark::Layout(..)
            | Mark::Crop(..)
            | Mark::Recent(..) => false,
        };
        self.lists += u64::from(moves);
        self.hidden += u64::from(matches!(mark, Mark::Hidden(..)));
    }

    /// Files may have been hidden or shown again, as they were listed anew.
    pub fn listed_anew(&mut self) {
        self.hidden += 1;
    }

    /// How often a mark may have moved a file from one list to another.
    pub fn lists(&self) -> u64 {
        self.lists
    }

    /// How often a file may have been hidden or shown again.
    pub fn hidden(&self) -> u64 {
        self.hidden
    }
}

/// A mark the library has taken. Only the library makes one, so nothing is saved that it does
/// not have.
#[derive(Clone, Debug)]
#[must_use = "it has to be saved (see `Base::keep`)"]
pub struct Marked {
    expected: Option<MarkVersion>,
    pub(crate) observed: Option<std::time::SystemTime>,
    mark: Mark,
    /// The version of the file it was given to, for one kept by the file's number.
    file: Option<Version>,
    /// The number of the file it was given to, for one kept by the file's path.
    named: Option<i64>,
    /// It is about something in the library, and is saved. What is only looked at leaves
    /// nothing behind.
    lasts: bool,
    /// It takes a trace away (off Continue watching, off the recent ones, the end of a file
    /// seen), so private mode does not keep it from being saved.
    erases: bool,
}

impl Marked {
    pub fn conditional(&self) -> Option<(MarkVersion, MarkUpdate)> {
        Some((self.expected?, self.mark.update()?))
    }

    /// The file and the kind of mark whose revision a save of it moves, for one that has one.
    pub fn revised(&self) -> Option<(i64, rosier_core::MarkKind)> {
        let kind = self.mark.update()?.kind();
        let (Mark::Rating(id, _) | Mark::Favorite(id, _) | Mark::Watch(id, _) | Mark::Unfinished(id)) = self.mark
        else {
            return None;
        };
        Some((id, kind))
    }

    pub fn mark(&self) -> &Mark {
        &self.mark
    }

    /// The same, as one that takes a trace away.
    pub fn erasing(self) -> Self {
        Self { erases: true, ..self }
    }

    pub fn erases(&self) -> bool {
        self.erases
    }

    pub fn lasts(&self) -> bool {
        self.lasts
    }

    /// The number of the file it is about.
    pub fn file(&self) -> Option<i64> {
        self.file?;
        match self.mark.about() {
            About::File(id) | About::Content(id) => Some(id),
            About::Path(_) | About::Nothing => None,
        }
    }

    /// Whether it still goes to its file, which has the version `now`. One that left the library
    /// takes nothing. One written over takes nothing that was about the contents it had before.
    pub fn fits(&self, now: Option<Version>) -> bool {
        let content = matches!(self.mark.about(), About::Content(_));
        now.is_some_and(|now| !content || self.file.is_none_or(|was| now.same_as(was)))
    }

    /// The file or folder it is about, if it is about one.
    pub fn path_in<'a>(&'a self, lib: &'a super::Library) -> Option<&'a Path> {
        match self.mark.about() {
            About::File(id) | About::Content(id) => lib.find_id(id).and_then(|i| lib.path(i)),
            About::Path(path) => Some(path),
            About::Nothing => None,
        }
    }

    /// The number of the file it was given to, for one kept by the file's path.
    pub fn named(&self) -> Option<i64> {
        self.named
    }

    /// The path it is kept by, when that is a folder or a file with no number in the library.
    pub fn unnumbered(&self) -> Option<&Path> {
        match self.mark.about() {
            About::Path(path) if self.named.is_none() => Some(path),
            _ => None,
        }
    }

    /// The mark, kept by the path `now`, as the file was renamed before it is saved.
    pub fn renamed(&self, now: PathBuf) -> Mark {
        let mut mark = self.mark.clone();
        mark.path_mut().into_iter().for_each(|path| path.clone_from(&now));
        mark
    }

    /// The same, given to the version `of` the file.
    pub(super) fn of_version(mut self, of: Version) -> Self {
        self.file = self.file.map(|_| of);
        self
    }

    /// The same, kept only while rosier runs.
    pub(super) fn only_here(self) -> Self {
        Self { lasts: false, ..self }
    }

    #[cfg(test)]
    pub fn of_no_library(mark: Mark, file: Option<Version>) -> Self {
        Self { mark, expected: None, observed: None, file, named: None, lasts: true, erases: false }
    }
}

/// Where the user is in a video or book. It knows the version of the file from the moment it is
/// noted, as another file may have the name by the time it is saved.
#[derive(Clone, Debug)]
#[must_use = "it has to be saved (see `Saver::note`)"]
pub struct Place {
    expected: Option<MarkVersion>,
    pub(crate) observed: Option<std::time::SystemTime>,
    id: i64,
    watch: Watch,
    file: Option<Version>,
    lasts: bool,
}

impl Place {
    /// The number of the file.
    pub fn id(&self) -> i64 {
        self.id
    }

    pub fn watch(&self) -> Watch {
        self.watch
    }

    /// The same, but seen to its end if `earlier` was. That is a place noted before and not saved,
    /// which only counts for the same version.
    pub fn after(mut self, earlier: Option<&Self>) -> Self {
        let same = |was: &&Self| was.file.zip(self.file).is_some_and(|(was, now)| was.same_as(now));
        self.watch.finished |= earlier.filter(same).is_some_and(|was| was.watch.finished);
        self
    }
}

impl From<Place> for Marked {
    fn from(Place { id, watch, file, lasts, expected, observed }: Place) -> Self {
        Self { mark: Mark::Watch(id, watch), expected, observed, file, named: None, lasts, erases: false }
    }
}

impl Library {
    /// The place `watch` in file `id` as that is now.
    pub(super) fn place(&self, id: i64, watch: Watch) -> Place {
        let Marked { file, lasts, expected, observed, .. } = self.marked(Mark::Watch(id, watch));
        Place { id, watch, file, lasts, expected, observed }
    }

    /// `mark` as it is to be saved.
    pub(super) fn marked(&self, mark: Mark) -> Marked {
        // A file in a library folder may be only looked at too, as in a hidden
        // folder there.
        let held = |p: &Path| {
            let visited = self.files.find(p).is_some_and(|i| !kept(self.files.entries[i].id));
            !visited && self.files.sources.iter().any(|s| p.starts_with(&s.path))
        };
        let of = |p: &Path| self.files.find(p).map(|i| self.files.entries[i].id).filter(|&id| kept(id));
        let (lasts, id, named) = match mark.about() {
            About::File(id) | About::Content(id) => (kept(id), Some(id), None),
            About::Path(p) => (held(p), None, of(p)),
            About::Nothing => (true, None, None),
        };
        let file = id.and_then(|id| self.files.find_id(id)).and_then(|i| self.files.entries.get(i));
        let file = file.map(|e| e.version());
        // Nothing is kept of a file that left the library.
        let lasts = lasts && (id.is_none() || file.is_some());
        let expected = self.library_id.and_then(|library| {
            let kind = mark.update()?.kind();
            let item = id?;
            let Version { size, mtime, mtime_ns } = file?;
            let revision = self.versions.get(&(item, kind)).copied().unwrap_or_default();
            Some(MarkVersion { library, item, kind, size, mtime, mtime_ns, revision })
        });
        let observed = matches!(mark, Mark::Watch(..) | Mark::Unfinished(_)).then(std::time::SystemTime::now);
        Marked { mark, expected, observed, file, named, lasts, erases: false }
    }

    /// As if the user had made `mark`, for the tests of what is saved.
    #[cfg(test)]
    pub fn as_marked(&self, mark: Mark) -> Marked {
        self.marked(mark)
    }
}
