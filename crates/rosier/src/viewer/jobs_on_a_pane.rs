//! What is done with one pane, with a type for each job. Such a type borrows the viewer and the
//! owners it uses for as long as the job takes. It has no way to the library screen, the boards or
//! the menus.

use super::Viewer;
use crate::home::Home;
use crate::ingest::Ingest;
use crate::input::Input;
use crate::library::Library;
use crate::navigation::Navigation;
use crate::pane::{Pages, Pane};
use crate::prefs::Settings;
use crate::record::Record;
use crate::tagging::Tagging;
use crate::window::MainWindow;

macro_rules! job {
    ($(#[$doc:meta])* $name:ident<$a:lifetime>, $(#[$wide:meta])? $of:ident, { $($field:ident: $ty:ty,)* }) => {
        $(#[$doc])*
        pub(crate) struct $name<$a> {
            pub(super) viewer: &$a mut Viewer,
            $(pub(super) $field: $ty,)*
            pub(super) ix: usize,
        }

        impl $name<'_> {
            pub(super) fn pane(&mut self) -> &mut Pane {
                &mut self.viewer.panes[self.ix]
            }
        }

        impl Viewer {
            $(#[$wide])?
            pub(crate) fn $of<$a>(&$a mut self, $($field: $ty,)* ix: usize) -> $name<$a> {
                $name { viewer: self, $($field,)* ix }
            }
        }
    };
}

macro_rules! reads_pages {
    ($($name:ident)*) => {$(
        impl $name<'_> {
            pub(super) fn pages(&self) -> Pages<'_> {
                self.viewer.panes[self.ix].pages(self.lib)
            }
        }
    )*};
}

reads_pages!(Strip Reader Sight Stepper Opener);

job!(
    /// The column of pages in vertical scroll.
    Strip<'a>,
    strip_of,
    {
        lib: &'a Library,
        settings: &'a Settings,
        record: &'a Record,
        nav: &'a Navigation,
    }
);

job!(
    /// The book in it, or its folder read as pages.
    Reader<'a>,
    reader_of,
    {
        lib: &'a mut Library,
        settings: &'a Settings,
        record: &'a mut Record,
        nav: &'a Navigation,
        ingest: &'a Ingest,
    }
);

job!(
    /// How close it shows its picture, and which way it looks in one of 360°.
    Sight<'a>,
    sight_of,
    {
        lib: &'a Library,
        settings: &'a Settings,
    }
);

job!(
    /// Its steps to another item, page or scene.
    Stepper<'a>,
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    stepper_of,
    {
        lib: &'a mut Library,
        settings: &'a Settings,
        record: &'a mut Record,
        nav: &'a Navigation,
        ingest: &'a mut Ingest,
        home: &'a Home,
        window: &'a mut MainWindow,
        tagging: &'a mut Tagging,
    }
);

job!(
    /// What it opens, from the read of the file until it shows.
    Opener<'a>,
    opener_of,
    {
        lib: &'a Library,
        settings: &'a Settings,
        record: &'a Record,
        nav: &'a Navigation,
    }
);

job!(
    /// The video it plays.
    Film<'a>,
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    film_of,
    {
        lib: &'a mut Library,
        settings: &'a Settings,
        record: &'a mut Record,
        nav: &'a Navigation,
        ingest: &'a mut Ingest,
        home: &'a Home,
        window: &'a mut MainWindow,
        tagging: &'a mut Tagging,
        input: &'a mut Input,
    }
);

job!(
    /// What the wheel and the keys do to it.
    Hand<'a>,
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    hand_of,
    {
        lib: &'a mut Library,
        settings: &'a Settings,
        record: &'a mut Record,
        nav: &'a Navigation,
        ingest: &'a mut Ingest,
        home: &'a Home,
        window: &'a mut MainWindow,
        tagging: &'a mut Tagging,
        input: &'a mut Input,
    }
);

job!(
    /// What it does as the library or its file changes under it.
    Follower<'a>,
    follower_of,
    {
        lib: &'a Library,
        settings: &'a Settings,
        record: &'a Record,
        nav: &'a Navigation,
    }
);
