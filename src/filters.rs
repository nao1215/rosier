//! What narrows the lists of the library, the kind of file and its orientation.

use rosier_media::media::Kind;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KindFilter {
    All,
    Photos,
    Videos,
    Books,
}

impl KindFilter {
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
