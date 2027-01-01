//! Panes in sync. The settings of one go to all, a step by hand moves them all,
//! and zoom and pan follow each other.

use gpui::Context;

use super::view_long;
use crate::app::Rosier;
use crate::i18n;
use crate::pane::Step;
use crate::prefs::PlayOrder;
use crate::viewer::jobs_on_a_pane::{Sight, Stepper};

impl crate::viewer::Viewer {
    /// Turns on or off that zooming or panning one pane does the same in the
    /// others (Y).
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn toggle_sync_view(
        &mut self,
        lib: &mut crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        cx: &mut Context<Rosier>,
    ) {
        self.panes.sync_view = !self.panes.sync_view;
        if self.panes.sync_view {
            // The focused pane's view, unless it is fitted and another pane
            // was zoomed: that one is what to compare.
            let zoomed =
                |p: &crate::pane::Pane| p.play.video.is_none() && p.screen.frame.is_some() && p.view.zoom != 1.0;
            let from = if self.panes.get(self.panes.focused).is_some_and(zoomed) {
                self.panes.focused
            } else {
                (0..self.panes.len()).find(|&j| zoomed(&self.panes[j])).unwrap_or(self.panes.focused)
            };
            self.sight_of(lib, settings, record, nav, ingest, home, window, tagging, from).mirror_view(cx);
        }
        cx.notify();
    }
}

impl crate::viewer::panes::Panes {
    /// Whether a pane was set apart from the others since the settings were
    /// last shared. Empty panes alone have nothing to share.
    pub(crate) fn settings_differ(&self) -> bool {
        self.sync_settings
            && self.list.len() > 1
            && self.list.iter().any(|p| p.source.is_some())
            && self.list.iter().any(|p| Some(p.shared_settings()) != self.settings_shared)
    }

    /// The zoom and pan pane `ix` should take with the others when they are in
    /// sync, which are those of another pane showing a picture.
    pub(super) fn synced_view(&self, ix: usize) -> Option<(f32, (f32, f32))> {
        if !self.sync_view || self.list.len() < 2 || self.list.get(ix).is_some_and(|p| p.play.video.is_some()) {
            return None;
        }
        (0..self.list.len())
            .filter(|&j| j != ix)
            .map(|j| &self.list[j])
            .find(|p| p.play.video.is_none() && p.screen.frame.is_some())
            .map(|p| (p.view.zoom, p.view.pan))
    }

    /// The panes a step by hand in pane `ix` moves, that one, or every pane
    /// while the settings are in sync.
    fn stepped_with(&self, ix: usize) -> std::ops::Range<usize> {
        match self.sync_settings && ix < self.list.len() {
            true => 0..self.list.len(),
            false => ix..ix + 1,
        }
    }
}

impl crate::viewer::Viewer {
    /// Turns "Sync settings" on or off (in the layout menu, or E).
    ///
    /// What is set for one pane then goes to all of them, and a step by hand
    /// moves them all (see `step_by_hand`). Turned on, they take the chosen
    /// pane's settings.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn toggle_sync_settings(
        &mut self,
        lib: &mut crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        cx: &mut Context<Rosier>,
    ) {
        self.panes.sync_settings = !self.panes.sync_settings;
        self.panes.settings_shared = None;
        let on = self.panes.sync_settings;
        if self.panes.get(self.panes.focused).is_some_and(|p| p.source.is_some()) {
            let text = i18n::t(if on { "note.syncsettings" } else { "note.syncsettings-off" });
            self.note_key(self.panes.focused, text.to_string(), cx);
        }
        if on {
            self.share_settings(lib, settings, record, nav, ingest, home, window, tagging, cx);
        }
        cx.notify();
    }

    /// Gives the settings of the pane just set to the others, while the
    /// settings are in sync.
    ///
    /// The chosen pane is asked first, as it is the one set by hand. An empty
    /// pane only takes them. Chosen for the next picture, it gave its defaults
    /// to the others.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn share_settings(
        &mut self,
        lib: &mut crate::library::Library,
        chosen: &crate::prefs::Settings,
        record: &mut crate::record::Record,
        nav: &crate::navigation::Navigation,
        ingest: &mut crate::ingest::Ingest,
        home: &crate::home::Home,
        window: &mut crate::window::MainWindow,
        tagging: &mut crate::tagging::Tagging,
        cx: &mut Context<Rosier>,
    ) {
        if !self.panes.settings_differ() {
            return;
        }
        let set = |p: &crate::pane::Pane| p.source.is_some() && Some(p.shared_settings()) != self.panes.settings_shared;
        let focused = self.panes.focused;
        let from = if set(&self.panes[focused]) { Some(focused) } else { self.panes.iter().position(set) };
        let Some(settings) = from.map(|ix| self.panes[ix].shared_settings()).or(self.panes.settings_shared) else {
            return;
        };
        self.panes.settings_shared = Some(settings);
        for ix in (0..self.panes.len()).filter(|&ix| Some(ix) != from) {
            let p = &mut self.panes[ix];
            let before = p.shared_settings();
            if before == settings {
                continue;
            }
            p.take_settings(settings);
            let filled = p.current().is_some();
            // Pages side by side come in the new order (see
            // `cycle_play_order`).
            if filled && (before.order == PlayOrder::Shuffle) != (settings.order == PlayOrder::Shuffle) {
                self.stepper_of(lib, chosen, record, nav, ingest, home, window, tagging, ix).order_changed(cx);
            }
            if before.fit != settings.fit {
                self.sight_of(lib, chosen, record, nav, ingest, home, window, tagging, ix).set_fit(settings.fit, cx);
            }
        }
        cx.notify();
    }
}

impl Sight<'_> {
    /// With the views in sync, gives every other pane showing a picture
    /// the zoom and pan of the pane, decoding each as sharp as it needs.
    pub(crate) fn mirror_view(&mut self, cx: &mut Context<Rosier>) {
        if !self.viewer.panes.sync_view || self.viewer.panes.len() < 2 {
            return;
        }
        let Some(src) = self.viewer.panes.get(self.ix).filter(|p| p.play.video.is_none() && p.screen.frame.is_some())
        else {
            return;
        };
        let (zoom, pan) = (src.view.zoom, src.view.pan);
        for j in 0..self.viewer.panes.len() {
            let p = &mut self.viewer.panes[j];
            if j == self.ix
                || p.play.video.is_some()
                || p.screen.frame.is_none()
                || (p.view.zoom, p.view.pan) == (zoom, pan)
            {
                continue;
            }
            p.view_mut().set((zoom, pan));
            // The same pan, as far as this picture reaches.
            p.view_mut().keep_in_view();
            let need = ((view_long(p) as f32) * zoom).min(crate::pane::WHOLE_MAX as f32) as u32;
            if zoom > 1.0 && p.screen_mut().request_sharper(need) {
                self.viewer.sharpen(self.lib, j, need, cx);
            }
            self.viewer
                .sight_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    j,
                )
                .update_detail(cx);
        }
    }
}

impl Stepper<'_> {
    /// Takes a step of the user in the pane, with a key, the wheel or a
    /// button.
    ///
    /// In sync, every pane goes on (or back) by one of its own steps, whichever
    /// way its book reads. The slideshow and a video played to its end call
    /// `advance`, as each pane keeps its own time.
    pub(crate) fn by_hand(&mut self, delta: isize, cx: &mut Context<Rosier>) {
        for i in self.viewer.panes.stepped_with(self.ix) {
            self.viewer
                .stepper_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    i,
                )
                .advance(Step::by_hand(delta), cx);
        }
    }

    /// Steps to what is on the left or right of what the pane shows. A book read right to left
    /// has its next page on the left.
    pub(crate) fn sideways(&mut self, right: bool, cx: &mut Context<Rosier>) {
        let Some(step) = self.viewer.panes.pages(self.lib, self.ix).map(|p| p.screen_step(right)) else { return };
        self.by_hand(step, cx);
    }

    /// Goes to an end of what the pane shows (Home and End), or in every pane
    /// while in sync.
    pub(crate) fn end_by_hand(&mut self, end: bool, cx: &mut Context<Rosier>) {
        for i in self.viewer.panes.stepped_with(self.ix) {
            self.viewer
                .stepper_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    i,
                )
                .go_to_end(end, cx);
        }
    }
}
