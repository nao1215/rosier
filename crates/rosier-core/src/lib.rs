//! Values shared by the local library and its readers. No filesystem access is needed.

pub mod access;
pub mod browse;
use std::path::PathBuf;

/// A library keeps its identity across renames and backups.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LibraryId(pub [u8; 16]);

impl std::fmt::Display for LibraryId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// A persistent file number within a library. A replacement gets a fresh number.
pub type ItemId = i64;
/// A persistent folder number within a library.
pub type SourceId = i64;

/// A folder indexed by the library owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub id: SourceId,
    pub path: PathBuf,
}

/// How many recent folders and books survive a restart.
pub const RECENT_LIMIT: usize = 200;

/// The heart on an item is membership in the ordered favorites list.
pub type Favorites = Vec<ItemId>;

/// Zero clears a rating. Larger inputs follow the desktop's five-star limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stars(u8);

impl Stars {
    pub fn new(value: u8) -> Self {
        Self(value.min(5))
    }

    pub fn value(self) -> u8 {
        self.0
    }
}

/// A change to the tags, as it is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagChange {
    /// A new one. Made in private mode, it goes with the mode unless a file that stays
    /// has it.
    New {
        name: String,
        private: bool,
    },
    Rename {
        from: String,
        to: String,
    },
    Delete(String),
    /// File `id` has the tag, or no more.
    Put {
        id: ItemId,
        name: String,
        on: bool,
    },
}

/// Where the user is in a video or a book.
///
/// For a video, `duration` is its length and `position` where playback stopped,
/// in seconds. For a book they are its page count and the page reading stopped
/// at (counted from 0). `position` 0 means from the start (never watched or
/// read, or finished).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Watch {
    pub duration: Option<f64>,
    pub position: f64,
    pub at: i64,
    /// Watched or read to its end, also while it is seen again.
    pub finished: bool,
}

impl Watch {
    /// Where to start a video, which is where the user stopped, unless that
    /// was at the very start or end.
    pub fn resume_at(&self) -> Option<f64> {
        (self.position > 0.0).then_some(self.position)
    }

    /// The page to open a book at, which is where reading stopped,
    /// unless that was the first page or the book was read to its end.
    pub fn resume_page_at(&self) -> Option<f64> {
        (self.position >= 1.0).then_some(self.position)
    }

    /// How far the user got, 0 to 1, for the tile's bar.
    pub fn progress(&self) -> Option<f32> {
        let d = self.duration.filter(|d| *d > 0.0)?;
        (self.position > 0.0).then(|| (self.position / d).clamp(0.0, 1.0) as f32)
    }
}

/// Independently replaceable item properties in API v1.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum MarkKind {
    Stars = 0,
    Position = 1,
    Favorite = 2,
}

#[derive(Clone, Copy, Debug)]
pub enum MarkUpdate {
    Stars(Stars),
    Position(Watch),
    Unfinished,
    Favorite(bool),
}

impl MarkUpdate {
    pub fn kind(self) -> MarkKind {
        match self {
            Self::Stars(_) => MarkKind::Stars,
            Self::Position(_) | Self::Unfinished => MarkKind::Position,
            Self::Favorite(_) => MarkKind::Favorite,
        }
    }
}

/// A precondition belongs to one library, file, content and property.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MarkVersion {
    pub library: LibraryId,
    pub item: ItemId,
    pub size: u64,
    pub mtime: u64,
    pub mtime_ns: u32,
    pub kind: MarkKind,
    pub revision: i64,
}

#[derive(Debug)]
pub struct Conflict {
    /// None if the item has gone away.
    pub current: Option<MarkVersion>,
}

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.current {
            Some(v) => write!(f, "item {} changed (revision {}), refresh the library", v.item, v.revision),
            None => f.write_str("item no longer in library"),
        }
    }
}

impl std::error::Error for Conflict {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars_include_unrated_and_stop_at_five() {
        for n in 0..=5 {
            assert_eq!(Stars::new(n).value(), n);
        }
        assert_eq!(Stars::new(255).value(), 5);
    }

    #[test]
    fn library_ids_keep_leading_zeroes() {
        assert_eq!(LibraryId([10; 16]).to_string(), "0a".repeat(16));
    }
}
