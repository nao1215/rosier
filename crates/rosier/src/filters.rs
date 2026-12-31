//! What narrows the lists of the library, the kind of file and its orientation.

use rosier_media::media::Kind;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KindFilter {
    All,
    Photos,
    Videos,
    Books,
}

/// The files that one of several filters takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Kinds {
    photos: bool,
    videos: bool,
    books: bool,
}

impl Kinds {
    pub fn and(self, filter: KindFilter) -> Self {
        Self {
            photos: self.photos || filter.takes(Kind::Image),
            videos: self.videos || filter.takes(Kind::Video),
            books: self.books || filter.takes(Kind::Book),
        }
    }

    pub fn takes(self, kind: Kind) -> bool {
        match kind {
            Kind::Image => self.photos,
            Kind::Video => self.videos,
            Kind::Book => self.books,
        }
    }
}

impl KindFilter {
    const KEYS: [(Self, &str); 4] =
        [(Self::All, "all"), (Self::Photos, "photos"), (Self::Videos, "videos"), (Self::Books, "books")];

    /// Its name in the session file.
    pub fn key(self) -> &'static str {
        Self::KEYS.iter().find(|(kind, _)| *kind == self).map_or("all", |(_, key)| key)
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::KEYS.iter().find(|(_, k)| *k == key).map(|(kind, _)| *kind)
    }

    pub fn takes(self, kind: Kind) -> bool {
        match self {
            KindFilter::All => true,
            KindFilter::Photos => kind == Kind::Image,
            KindFilter::Videos => kind == Kind::Video,
            KindFilter::Books => kind == Kind::Book,
        }
    }
}

/// Which files the library lists by their shape.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Orientation {
    #[default]
    All,
    Tall,
    Wide,
    /// See `is_square`.
    Square,
}

impl Orientation {
    const KEYS: [(Self, &str); 4] =
        [(Self::All, "all"), (Self::Tall, "tall"), (Self::Wide, "wide"), (Self::Square, "square")];

    /// Its name in the session file.
    pub fn key(self) -> &'static str {
        Self::KEYS.iter().find(|(shape, _)| *shape == self).map_or("all", |(_, key)| key)
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::KEYS.iter().find(|(_, k)| *k == key).map(|(shape, _)| *shape)
    }
}
