//! What the tests look at behind the methods of `Viewer`, and what they set up.

use super::*;
use crate::pip;
use crate::render_images::Drawable;
use crate::viewer::Viewer;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::Instant;

impl Panes {
    pub(crate) fn of(list: impl IntoIterator<Item = Pane>) -> Self {
        Self { list: list.into_iter().collect(), ..Self::default() }
    }
}

impl Viewer {
    pub(crate) fn early_page(&self) -> Option<&crate::viewer::EarlyPage> {
        self.early_page.as_ref()
    }

    pub(crate) fn strip(&self) -> &ui::filmstrip::Filmstrip {
        &self.strip
    }

    pub(crate) fn crisping(&self) -> Option<&crate::viewer::crisp::Making> {
        self.crisping.as_ref()
    }

    pub(crate) fn fade(&self) -> bool {
        self.fade
    }

    pub(crate) fn strip_mut(&mut self) -> &mut ui::filmstrip::Filmstrip {
        &mut self.strip
    }

    pub(crate) fn set_picking_for(&mut self, picking_for: Option<usize>) {
        self.picking_for = picking_for;
    }

    pub(crate) fn set_early(&mut self, early: Option<crate::viewer::Early>) {
        self.early = early;
    }

    pub(crate) fn set_fade(&mut self, fade: bool) {
        self.fade = fade;
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn set_rng(&mut self, rng: Rng) {
        self.rng = rng;
    }
}

impl Panes {
    pub(crate) fn add(&mut self, pane: Pane) {
        self.list.push(pane);
    }

    pub(crate) fn sync_settings(&self) -> bool {
        self.sync_settings
    }

    pub(crate) fn set_aside(&self) -> &BTreeMap<usize, split::SetAside> {
        &self.set_aside
    }

    pub(crate) fn split_side(&self) -> bool {
        self.split_side
    }

    pub(crate) fn sync_view(&self) -> bool {
        self.sync_view
    }

    pub(crate) fn set_sync_settings(&mut self, sync_settings: bool) {
        self.sync_settings = sync_settings;
    }

    pub(crate) fn set_settings_shared(&mut self, settings_shared: Option<crate::prefs::PanePreferences>) {
        self.settings_shared = settings_shared;
    }
}

impl crate::viewer::little_window::Pip {
    pub(crate) fn window(&self) -> Option<gpui::WindowHandle<pip::PipView>> {
        self.window
    }

    pub(crate) fn opening(&self) -> bool {
        self.opening
    }

    pub(crate) fn away_since(&self) -> Option<Instant> {
        self.away_since
    }

    pub(crate) fn set_away_since(&mut self, away_since: Option<Instant>) {
        self.away_since = away_since;
    }
}

impl crate::viewer::loupe::Magnifier {
    pub(crate) fn loupe(&self) -> Option<&crate::viewer::loupe::Loupe> {
        self.loupe.as_ref()
    }

    pub(crate) fn zoom(&self) -> f32 {
        self.zoom
    }

    pub(crate) fn set_zoom(&mut self, loupe_zoom: f32) {
        self.zoom = loupe_zoom;
    }
}

impl crate::viewer::details::Details {
    pub(crate) fn copied(&self) -> Option<&(String, String, Instant)> {
        self.copied.as_ref()
    }

    pub(crate) fn set_show_info(&mut self, show_info: bool) {
        self.show_info = show_info;
    }

    /// Only the tables of keys and changes ask for it, which are tested on Linux.
    #[cfg(target_os = "linux")]
    pub(crate) fn show_clipping(&self) -> bool {
        self.show_clipping
    }
}

impl crate::viewer::books::Books {
    pub(crate) fn crop_margins(&self) -> bool {
        self.crop_margins
    }

    pub(crate) fn menu_page(&self) -> (usize, f32) {
        self.menu_page
    }

    pub(crate) fn split_wide(&self) -> bool {
        self.split_wide
    }

    pub(crate) fn thumbs(&self) -> &HashMap<PathBuf, Option<Drawable>> {
        &self.thumbs
    }

    pub(crate) fn set_split_wide(&mut self, split_wide: bool) {
        self.split_wide = split_wide;
    }
}

impl crate::viewer::recent::Recent {
    pub(crate) fn row(&self) -> Option<&RecentRow> {
        self.row.as_ref()
    }

    pub(crate) fn set_row(&mut self, recent: Option<RecentRow>) {
        self.row = recent;
    }
}

impl controls::Controls {
    pub(crate) fn pane(&self) -> Option<usize> {
        self.pane
    }

    pub(crate) fn shown(&self) -> bool {
        self.shown
    }

    pub(crate) fn on_bar(&self) -> Option<usize> {
        self.on_bar
    }

    pub(crate) fn stars(&self) -> Option<usize> {
        self.stars
    }

    pub(crate) fn volume(&self) -> Option<usize> {
        self.volume
    }

    pub(crate) fn slider(&self) -> Option<Slider> {
        self.slider
    }

    pub(crate) fn let_go_at(&self) -> Option<Instant> {
        self.let_go_at
    }

    pub(crate) fn interval(&self) -> Option<(usize, i32, Instant)> {
        self.interval
    }

    pub(crate) fn interval_repeated(&self) -> bool {
        self.interval_repeated
    }

    pub(crate) fn set_pane(&mut self, pane: Option<usize>) {
        self.pane = pane;
    }

    pub(crate) fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
    }

    pub(crate) fn set_stars(&mut self, stars: Option<usize>) {
        self.stars = stars;
    }

    pub(crate) fn set_volume(&mut self, volume: Option<usize>) {
        self.volume = volume;
    }

    pub(crate) fn set_slider(&mut self, slider: Option<Slider>) {
        self.slider = slider;
    }

    pub(crate) fn set_let_go_at(&mut self, let_go_at: Option<Instant>) {
        self.let_go_at = let_go_at;
    }

    pub(crate) fn set_interval(&mut self, interval: Option<(usize, i32, Instant)>) {
        self.interval = interval;
    }

    pub(crate) fn set_moved_at(&mut self, moved_at: Instant) {
        self.moved_at = moved_at;
    }
}
