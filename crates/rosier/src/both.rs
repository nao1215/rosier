//! What is done in the library screen and the viewer together, with a type for each kind of it.
//! Such a type borrows the two and the base for as long as the work takes, and cannot reach the
//! boards or the menus.

use crate::app::{Base, Rosier};
use crate::browser::Browser;
use crate::viewer::Viewer;

macro_rules! both {
    ($(#[$doc:meta])* $name:ident, $of:ident $(, $needs:ident -> $other:ident)*) => {
        $(#[$doc])*
        pub(crate) struct $name<'a> {
            pub(crate) base: &'a mut Base,
            pub(crate) browser: &'a mut Browser,
            pub(crate) viewer: &'a mut Viewer,
        }

        impl Rosier {
            pub(crate) fn $of(&mut self) -> $name<'_> {
                $name { base: &mut self.base, browser: &mut self.browser, viewer: &mut self.viewer }
            }
        }

        impl $name<'_> {
            $(pub(crate) fn $needs(&mut self) -> $other<'_> {
                $other { base: self.base, browser: self.browser, viewer: self.viewer }
            })*
        }
    };
}

both!(
    /// Which of the two shows.
    Screens,
    screens
);

both!(
    /// Keeps the lists that the panes go through as the library has them.
    Queues,
    queues
);

both!(
    /// The favorites, stars, tags and hidden files.
    Marker,
    marker,
    screens -> Screens,
    queues -> Queues
);

both!(
    /// The folders and books opened last, as an empty pane offers them.
    Offers,
    offers
);
