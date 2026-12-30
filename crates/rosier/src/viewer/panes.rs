//! The panes on screen, which of them is chosen, and what they have in common.

use std::collections::BTreeMap;

use super::split::SetAside;
use crate::library::Replaced;
use crate::pane::Pane;
use crate::prefs::PanePreferences;
use crate::session::Session;

/// The panes of the player, 1, 2 or 4 of them. It derefs to those on screen.
pub(crate) struct Panes {
    pub(super) list: Vec<Pane>,
    pub(super) focused: usize,
    /// The panes taken away by a smaller split, by their place in it. They come
    /// back when there are that many again, and are forgotten on quit.
    pub(super) set_aside: BTreeMap<usize, SetAside>,
    /// Two panes side by side instead of stacked (stacked fits wide video better).
    pub(super) split_side: bool,
    /// The user chose how many panes there are in this run.
    pub(super) split_chosen: bool,
    /// Zooming or panning one pane does the same in the others showing a
    /// picture (Y, or the link in the toolbar), to compare them side by side.
    pub(super) sync_view: bool,
    /// What is set for one pane goes to all. `settings_shared` is what they
    /// last shared.
    pub(super) sync_settings: bool,
    pub(super) settings_shared: Option<PanePreferences>,
}

impl Default for Panes {
    fn default() -> Self {
        Self {
            list: vec![Pane::empty()],
            focused: 0,
            set_aside: BTreeMap::new(),
            split_side: false,
            split_chosen: false,
            sync_view: false,
            sync_settings: false,
            settings_shared: None,
        }
    }
}

impl std::ops::Deref for Panes {
    type Target = [Pane];

    fn deref(&self) -> &[Pane] {
        &self.list
    }
}

impl std::ops::DerefMut for Panes {
    fn deref_mut(&mut self) -> &mut [Pane] {
        &mut self.list
    }
}

impl Panes {
    /// Lays the panes out as in the last session, empty until the library is read.
    pub(super) fn restore(&mut self, s: &Session) {
        (self.sync_view, self.sync_settings) = (s.sync_view, s.sync_settings);
        self.split_side = s.split_side;
        self.list = (0..s.split).map(Pane::at_place).collect();
        self.focused = s.focused.min(s.split - 1);
    }

    /// Puts two panes `side` by side, or one over the other.
    pub(crate) fn put_side_by_side(&mut self, side: bool) {
        self.split_side = side;
    }

    /// Points the panes set aside at the same files after the library was replaced. Those shown
    /// follow one by one, as each may have to load another file.
    pub(super) fn follow(&mut self, to: &Replaced, raw_with_jpeg: bool) {
        let Self {
            set_aside,
            list: _,
            // These hold no number of a file.
            focused: _,
            split_side: _,
            split_chosen: _,
            sync_view: _,
            sync_settings: _,
            settings_shared: _,
        } = self;
        for aside in set_aside.values_mut() {
            aside.follow(to, raw_with_jpeg);
        }
    }
}
