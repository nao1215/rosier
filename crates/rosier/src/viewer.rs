//! The panes, and how the pictures, videos and books in them are shown.
//!
//! `load` decodes what a pane shows, and the other modules keep the next one ready, zoom, pan,
//! read the sharper pictures that zooming in needs, and draw it all.

mod around;
mod asked;
pub(crate) mod books;
mod clock;
mod column;
mod controls;
mod crisp;
pub(crate) mod decode;
mod details;
mod early;
mod follow;
mod frames;
mod hidden;
mod hide;
mod jobs_on_a_pane;
mod keys;
mod little_window;
mod load;
mod loops;
pub(crate) mod loupe;
pub(crate) mod pages;
mod panes;
mod places;
mod playing;
#[cfg(test)]
mod probe;
mod recent;
mod resize;
pub(crate) mod routes;
mod scenes;
mod session;
mod split;
mod steps;
mod sync;
pub(crate) mod ui;
mod work;
mod zoom;

pub(crate) use asked::Look;
#[cfg(test)]
pub(crate) use clock::video_moved;
pub(crate) use controls::PaneMenu;
pub(crate) use controls::Slider;
pub(crate) use early::{Early, EarlyPage};
pub(crate) use frames::show_waiting_frame_later;
pub(crate) use hidden::{Again, JustHidden, Regroup};
pub(crate) use load::{NOTE_TIME, PRESS_HELD, cannot_open, page_long, view_long};
pub(crate) use panes::Panes;
pub(crate) use playing::Asked;
pub(crate) use recent::{Fan, RecentRow};
pub(crate) use routes::Check;
pub(crate) use split::Lent;

use crate::library::Replaced;
use crate::pane::Pane;
use crate::queue::Rng;
use crate::session::Session;

pub(crate) struct Viewer {
    pub(crate) panes: Panes,
    pub(crate) came_back: session::CameBack,
    /// Slideshow pictures cross-fade into the next one (a toggle in the
    /// controls).
    fade: bool,
    pub(crate) details: details::Details,
    pub(crate) books: books::Books,
    /// Split pane waiting for the user to pick something in the grid.
    picking_for: Option<usize>,
    /// The user asked to pick for it, from the pane. Otherwise it is only the
    /// first empty one.
    pick_asked: bool,
    pub(crate) magnifier: loupe::Magnifier,
    /// The picture being made sharp.
    crisping: Option<crate::viewer::crisp::Making>,
    /// The command line's picture, decoding since startup (see `Early`).
    early: Option<crate::viewer::Early>,
    /// The first page of the book opened from it, until the book shows.
    early_page: Option<crate::viewer::EarlyPage>,
    pub(crate) strip: ui::filmstrip::Filmstrip,
    pub(crate) controls: controls::Controls,
    rng: Rng,
    pub(crate) recent: recent::Recent,
    pub(crate) pip: little_window::Pip,
    /// The file hidden last from the viewer, while it can be brought back.
    just_hidden: Option<JustHidden>,
}

impl Viewer {
    /// Whether the panes are on a screen: the player's, or picture in picture's.
    pub(crate) fn panes_show(&self, nav: &crate::navigation::Navigation) -> bool {
        nav.in_player() || self.pip.is_open()
    }

    /// Lays the panes out as in the last session, empty until the library is read.
    pub(crate) fn restore(&mut self, s: &Session) {
        self.fade = s.fade;
        (self.books.crop_margins, self.books.split_wide) = (s.crop_margins, s.split_wide);
        self.came_back.before =
            s.panes.iter().cloned().enumerate().filter_map(|(k, state)| Some((k, state?))).collect();
        self.panes.restore(s);
    }

    /// Has the panes on screen that go through a feature turned off go through the folders of
    /// their files. Those set aside do as they come back. Returns whether one did.
    pub(crate) fn leave_features_off(
        &mut self,
        lib: &crate::library::Library,
        features: crate::features::Features,
    ) -> bool {
        let mut left = false;
        for p in self.panes.all_mut() {
            left |= routes::leave_features_off(p, lib, features);
        }
        left
    }

    /// Has pane `ix` wait for a file to be picked in the library. It was `asked` for from the
    /// pane, or else is only the first empty one.
    pub(crate) fn pick_for(&mut self, ix: Option<usize>, asked: bool) {
        (self.picking_for, self.pick_asked) = (ix, asked);
    }

    pub(crate) fn stop_picking(&mut self) {
        self.picking_for = None;
    }

    pub(crate) fn new(early: Option<crate::viewer::Early>) -> Self {
        Self {
            panes: Default::default(),
            came_back: Default::default(),
            fade: true,
            details: Default::default(),
            books: Default::default(),
            picking_for: None,
            pick_asked: false,
            magnifier: Default::default(),
            crisping: None,
            early,
            early_page: None,
            strip: Default::default(),
            controls: Default::default(),
            rng: Rng::seeded(),
            recent: Default::default(),
            pip: Default::default(),
            just_hidden: None,
        }
    }

    /// Points the panes set aside at the same files after the library was replaced, and lets go of
    /// the pictures of books written over.
    pub(crate) fn follow(&mut self, to: &Replaced, raw_with_jpeg: bool) {
        let Self {
            panes,
            early,
            // These hold no number of a file.
            came_back: _,
            fade: _,
            details: _,
            books,
            picking_for: _,
            pick_asked: _,
            magnifier: _,
            crisping: _,
            early_page: _,
            strip: _,
            controls: _,
            rng: _,
            recent: _,
            pip: _,
            just_hidden,
        } = self;
        // What was decoded early is known by its file.
        let _ = early;
        panes.follow(to, raw_with_jpeg);
        books.follow(to);
        just_hidden.iter_mut().for_each(|hidden| hidden.follow(to));
    }
}
