//! What is done with one pane, with a type for each job. Such a type borrows the viewer and the
//! base for as long as the job takes. It has no way to the library screen, the boards or the menus.

use super::Viewer;
use crate::app::Base;
use crate::pane::{Pages, Pane};

macro_rules! job {
    ($(#[$doc:meta])* $name:ident, $of:ident) => {
        $(#[$doc])*
        pub(crate) struct $name<'a> {
            pub(super) viewer: &'a mut Viewer,
            pub(super) base: &'a mut Base,
            pub(super) ix: usize,
        }

        impl $name<'_> {
            pub(super) fn pane(&mut self) -> &mut Pane {
                &mut self.viewer.panes[self.ix]
            }
        }

        impl Viewer {
            pub(crate) fn $of<'a>(&'a mut self, base: &'a mut Base, ix: usize) -> $name<'a> {
                $name { viewer: self, base, ix }
            }
        }
    };
}

macro_rules! reads_pages {
    ($($name:ident)*) => {$(
        impl $name<'_> {
            pub(super) fn pages(&self) -> Pages<'_> {
                self.viewer.panes[self.ix].pages(&self.base.lib)
            }
        }
    )*};
}

reads_pages!(Strip Reader Sight Stepper Opener);

job!(
    /// The column of pages in vertical scroll.
    Strip,
    strip_of
);

job!(
    /// The book in it, or its folder read as pages.
    Reader,
    reader_of
);

job!(
    /// How close it shows its picture, and which way it looks in one of 360°.
    Sight,
    sight_of
);

job!(
    /// Its steps to another item, page or scene.
    Stepper,
    stepper_of
);

job!(
    /// What it opens, from the read of the file until it shows.
    Opener,
    opener_of
);

job!(
    /// The video it plays.
    Film,
    film_of
);

job!(
    /// What the wheel and the keys do to it.
    Hand,
    hand_of
);

job!(
    /// What it does as the library or its file changes under it.
    Follower,
    follower_of
);
