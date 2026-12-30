//! The panes, and how the pictures, videos and books in them are shown.
//!
//! `load` decodes what a pane shows, and the other modules keep the next one ready, zoom, pan,
//! read the sharper pictures that zooming in needs, and draw it all.

mod around;
mod asked;
mod clock;
mod column;
mod controls;
mod crisp;
pub(crate) mod decode;
mod details;
mod early;
pub(crate) mod follow;
mod frames;
mod hide;
mod keys;
mod little_window;
mod load;
mod loops;
pub(crate) mod loupe;
pub(crate) mod pages;
mod places;
mod playing;
#[cfg(test)]
mod probe;
mod recent;
mod resize;
mod scenes;
mod session;
mod split;
mod steps;
mod sync;
pub(crate) mod ui;
mod work;
mod zoom;

#[cfg(test)]
pub(crate) use clock::video_moved;
pub(crate) use controls::Slider;
pub(crate) use early::{Early, EarlyPage};
pub(crate) use hide::order_of;
pub(crate) use load::{Failure, NOTE_TIME, PRESS_HELD, cannot_open, page_long, view_long};
pub(crate) use recent::{Fan, RecentRow};
pub(crate) use split::Lent;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use gpui::RenderImage;

use crate::library::Replaced;
use crate::pane::Pane;
use crate::pip;
use crate::queue::Rng;
use crate::session::Session;

pub(crate) struct Viewer {
    panes: Vec<Pane>,
    focused: usize,
    /// The panes taken away by a smaller split, by their place in it. They come
    /// back when there are that many again, and are forgotten on quit.
    set_aside: BTreeMap<usize, split::SetAside>,
    /// What each pane showed, by its place, before a file only looked at.
    panes_before: HashMap<usize, crate::session::PaneState>,
    /// The places of the panes that stayed empty as rosier started with a file
    /// to open, which are saved with what they showed the last time.
    not_back: HashSet<usize>,
    /// The files the last session's panes came back on, by their places. One that is gone may
    /// have been renamed since, which the first read of its folder tells.
    came_back_on: HashMap<usize, std::path::PathBuf>,
    /// Slideshow pictures cross-fade into the next one (a toggle in the
    /// controls).
    fade: bool,
    /// The info panel (I) is open in every pane showing a picture.
    show_info: bool,
    /// O shows red over the clipped highlights of the picture on screen and
    /// blue over its clipped shadows. Off each time rosier starts.
    show_clipping: bool,
    /// The book's own page the filmstrip's menu is for, and where it was opened,
    /// in the strip's area.
    menu_page: (usize, f32),
    /// How far the open table of contents is scrolled.
    contents_scroll: gpui::ScrollHandle,
    /// Small pictures of pages for the bookmarks and the table of contents, by page path.
    bookmark_thumbs: HashMap<PathBuf, Option<Arc<RenderImage>>>,
    /// Zooming or panning one pane does the same in the others showing a
    /// picture (Y, or the link in the toolbar), to compare them side by side.
    sync_view: bool,
    /// What is set for one pane goes to all. `settings_shared` is what they
    /// last shared.
    sync_settings: bool,
    settings_shared: Option<crate::prefs::PanePreferences>,
    /// Book pages are shown without their margins (the book menu).
    crop_margins: bool,
    /// Wide book pages are shown as their two halves (the book menu).
    split_wide: bool,
    /// Split pane waiting for the user to pick something in the grid.
    picking_for: Option<usize>,
    /// The user asked to pick for it, from the pane. Otherwise it is only the
    /// first empty one.
    pick_asked: bool,
    /// The magnifier, while the right button or X holds it up. `loupe_zoom` is
    /// how much larger it shows things.
    loupe: Option<crate::viewer::loupe::Loupe>,
    loupe_zoom: f32,
    /// The picture being made sharp.
    crisping: Option<crate::viewer::crisp::Making>,
    /// The command line's picture, decoding since startup (see `Early`).
    early: Option<crate::viewer::Early>,
    /// The first page of the book opened from it, until the book shows.
    early_page: Option<crate::viewer::EarlyPage>,
    /// What the file opened next is compared as, from the board.
    comparing: Option<crate::pane::Compared>,
    /// Two panes side by side instead of stacked (stacked fits wide video better).
    split_side: bool,
    /// The user chose how many panes there are in this run.
    split_chosen: bool,
    strip: ui::filmstrip::Strip,
    controls: controls::Controls,
    rng: Rng,
    /// Since when the viewer is not on screen, nor picture in picture.
    away_since: Option<Instant>,
    /// The row of folders and books opened last, while an empty pane shows it.
    recent: Option<RecentRow>,
    /// When a click opened an item of the row, until the next click.
    recent_clicked: Option<Instant>,
    /// The line of the info panel copied last, its text and when, while it says
    /// so.
    copied: Option<(String, String, Instant)>,
    /// The picture-in-picture window, if one is open.
    pip: Option<gpui::WindowHandle<pip::PipView>>,
    /// The file hidden last from the viewer, while it can be brought back.
    just_hidden: Option<hide::JustHidden>,
    /// A PiP window is being opened.
    pip_opening: bool,
}

impl Viewer {
    /// Has the next file played be one of those compared, or none.
    pub(crate) fn compare(&mut self, with: Option<crate::pane::Compared>) {
        self.comparing = with;
    }

    pub(crate) fn pip_closed(&mut self) {
        self.pip = None;
    }

    /// Shows `row` in the empty pane.
    pub(crate) fn show_recent(&mut self, row: RecentRow) {
        self.recent = Some(row);
    }

    pub(crate) fn forget_recent_click(&mut self) {
        self.recent_clicked = None;
    }

    /// Lays the panes out as in the last session, empty until the library is read.
    pub(crate) fn restore(&mut self, s: &Session) {
        self.fade = s.fade;
        (self.sync_view, self.sync_settings) = (s.sync_view, s.sync_settings);
        (self.crop_margins, self.split_wide, self.split_side) = (s.crop_margins, s.split_wide, s.split_side);
        self.panes_before = s.panes.iter().cloned().enumerate().filter_map(|(k, state)| Some((k, state?))).collect();
        self.panes = (0..s.split).map(Pane::at_place).collect();
        self.focused = s.focused.min(s.split - 1);
    }

    /// Has pane `ix` wait for a file to be picked in the library. It was `asked` for from the
    /// pane, or else is only the first empty one.
    pub(crate) fn pick_for(&mut self, ix: Option<usize>, asked: bool) {
        (self.picking_for, self.pick_asked) = (ix, asked);
    }

    pub(crate) fn stop_picking(&mut self) {
        self.picking_for = None;
    }

    /// Puts two panes `side` by side, or one over the other.
    pub(crate) fn put_side_by_side(&mut self, side: bool) {
        self.split_side = side;
    }

    pub(crate) fn new(early: Option<crate::viewer::Early>) -> Self {
        Self {
            panes: vec![Pane::empty()],
            focused: 0,
            set_aside: Default::default(),
            panes_before: HashMap::new(),
            not_back: HashSet::new(),
            came_back_on: HashMap::new(),
            fade: true,
            show_info: false,
            show_clipping: false,
            menu_page: (0, 0.0),
            contents_scroll: gpui::ScrollHandle::new(),
            bookmark_thumbs: HashMap::new(),
            sync_view: false,
            sync_settings: false,
            settings_shared: None,
            crop_margins: false,
            split_wide: false,
            picking_for: None,
            pick_asked: false,
            loupe: None,
            loupe_zoom: crate::viewer::loupe::FIRST_ZOOM,
            crisping: None,
            early,
            early_page: None,
            comparing: None,
            split_side: false,
            split_chosen: false,
            strip: Default::default(),
            controls: Default::default(),
            rng: Rng::seeded(),
            away_since: None,
            recent: None,
            recent_clicked: None,
            copied: None,
            pip: None,
            just_hidden: None,
            pip_opening: false,
        }
    }

    /// Points the panes set aside at the same files after the library was replaced, and lets go of
    /// the pictures of books written over.
    pub(crate) fn follow(&mut self, to: &Replaced, raw_with_jpeg: bool) -> Vec<Arc<RenderImage>> {
        let Self {
            panes,
            set_aside,
            bookmark_thumbs,
            early,
            // These hold no number of a file.
            focused: _,
            panes_before: _,
            not_back: _,
            came_back_on: _,
            fade: _,
            show_info: _,
            show_clipping: _,
            menu_page: _,
            contents_scroll: _,
            sync_view: _,
            sync_settings: _,
            settings_shared: _,
            crop_margins: _,
            split_wide: _,
            picking_for: _,
            pick_asked: _,
            loupe: _,
            loupe_zoom: _,
            crisping: _,
            early_page: _,
            comparing: _,
            split_side: _,
            split_chosen: _,
            strip: _,
            controls: _,
            rng: _,
            away_since: _,
            recent: _,
            recent_clicked: _,
            copied: _,
            pip: _,
            // It follows with the lists it is of.
            just_hidden: _,
            pip_opening: _,
        } = self;
        // The panes shown follow one by one, as each may have to load another file. What was
        // decoded early is known by its file.
        let _ = (panes, early);
        for aside in set_aside.values_mut() {
            aside.follow(to, raw_with_jpeg);
        }
        // The small pictures of a book's pages go with the book.
        let written_over = |page: &Path| {
            let book = page.ancestors().skip(1).find_map(|book| to.old.find(book));
            book.is_some_and(|i| to.unchanged(i).is_none())
        };
        bookmark_thumbs.extract_if(|page, _| written_over(page)).filter_map(|(_, image)| image).collect()
    }
}
