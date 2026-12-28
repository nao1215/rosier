//! Panes in sync. The settings of one go to all, a step by hand moves them all,
//! and zoom and pan follow each other.

use gpui::Context;

use super::view_long;
use crate::app::Rosier;
use crate::i18n;

impl Rosier {
    /// Turns "Sync settings" on or off (in the layout menu, or E).
    ///
    /// What is set for one pane then goes to all of them, and a step by hand
    /// moves them all (see `step_by_hand`). Turned on, they take the chosen
    /// pane's settings.
    pub(crate) fn toggle_sync_settings(&mut self, cx: &mut Context<Self>) {
        self.sync_settings = !self.sync_settings;
        self.settings_shared = None;
        let on = self.sync_settings;
        if self.panes.get(self.focused).is_some_and(|p| p.source.is_some()) {
            let text = i18n::t(if on { "note.syncsettings" } else { "note.syncsettings-off" });
            self.note_key(self.focused, text.to_string(), cx);
        }
        if on {
            // An empty pane chosen for the next picture only takes it.
            let filled = |p: &&crate::pane::Pane| p.source.is_some();
            let from = self.panes.get(self.focused).filter(filled).or_else(|| self.panes.iter().find(filled));
            let gray = from.is_some_and(|p| p.gray);
            self.panes.iter_mut().for_each(|p| p.gray = gray);
            self.share_settings(cx);
        }
        cx.notify();
    }

    /// Whether a pane was set apart from the others since the settings were
    /// last shared. Empty panes alone have nothing to share.
    pub(crate) fn settings_differ(&self) -> bool {
        self.sync_settings
            && self.panes.len() > 1
            && self.panes.iter().any(|p| p.source.is_some())
            && self.panes.iter().any(|p| Some(p.shared_settings()) != self.settings_shared)
    }

    /// Gives the settings of the pane just set to the others, while the
    /// settings are in sync.
    ///
    /// The chosen pane is asked first, as it is the one set by hand. An empty
    /// pane only takes them. Chosen for the next picture, it gave its defaults
    /// to the others.
    pub(crate) fn share_settings(&mut self, cx: &mut Context<Self>) {
        if !self.settings_differ() {
            return;
        }
        let set = |p: &crate::pane::Pane| p.source.is_some() && Some(p.shared_settings()) != self.settings_shared;
        let focused = self.focused;
        let from = if set(&self.panes[focused]) { Some(focused) } else { self.panes.iter().position(set) };
        let Some(settings) = from.map(|ix| self.panes[ix].shared_settings()).or(self.settings_shared) else { return };
        self.settings_shared = Some(settings);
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
            if filled && before.shuffle != settings.shuffle && p.layout.is_some() && p.book.is_none() {
                self.reload_current(ix, cx);
            }
            if before.fit != settings.fit {
                self.set_fit(ix, settings.fit, cx);
            }
        }
        cx.notify();
    }

    /// Turns on or off that zooming or panning one pane does the same in the
    /// others (Y).
    pub(crate) fn toggle_sync_view(&mut self, cx: &mut Context<Self>) {
        self.sync_view = !self.sync_view;
        if self.sync_view {
            // The focused pane's view, unless it is fitted and another pane
            // was zoomed: that one is what to compare.
            let zoomed = |p: &crate::pane::Pane| p.video.is_none() && p.frame.is_some() && p.zoom != 1.0;
            let from = if self.panes.get(self.focused).is_some_and(zoomed) {
                self.focused
            } else {
                (0..self.panes.len()).find(|&j| zoomed(&self.panes[j])).unwrap_or(self.focused)
            };
            self.mirror_view(from, cx);
        }
        cx.notify();
    }

    /// The zoom and pan pane `ix` should take with the others when they are in
    /// sync, which are those of another pane showing a picture.
    pub(super) fn synced_view(&self, ix: usize) -> Option<(f32, (f32, f32))> {
        if !self.sync_view || self.split() < 2 || self.panes.get(ix).is_some_and(|p| p.video.is_some()) {
            return None;
        }
        (0..self.panes.len())
            .filter(|&j| j != ix)
            .map(|j| &self.panes[j])
            .find(|p| p.video.is_none() && p.frame.is_some())
            .map(|p| (p.zoom, p.pan))
    }

    /// With the views in sync, gives every other pane showing a picture
    /// the zoom and pan of pane `ix`, decoding each as sharp as it needs.
    pub(crate) fn mirror_view(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !self.sync_view || self.split() < 2 {
            return;
        }
        let Some(src) = self.panes.get(ix).filter(|p| p.video.is_none() && p.frame.is_some()) else { return };
        let (zoom, pan) = (src.zoom, src.pan);
        for j in 0..self.panes.len() {
            let p = &mut self.panes[j];
            if j == ix || p.video.is_some() || p.frame.is_none() || (p.zoom, p.pan) == (zoom, pan) {
                continue;
            }
            p.zoom = zoom;
            p.pan = pan;
            // The same pan, as far as this picture reaches.
            p.keep_in_view();
            let need = ((view_long(p) as f32) * zoom).min(crate::pane::WHOLE_MAX as f32) as u32;
            if zoom > 1.0 && p.request_sharper(need) {
                self.sharpen(j, need, cx);
            }
            self.update_detail(j, cx);
        }
    }

    /// The panes a step by hand in pane `ix` moves, that one, or every pane
    /// while the settings are in sync.
    pub(super) fn stepped_with(&self, ix: usize) -> std::ops::Range<usize> {
        match self.sync_settings && ix < self.panes.len() {
            true => 0..self.panes.len(),
            false => ix..ix + 1,
        }
    }

    /// Takes a step of the user in pane `ix`, with a key, the wheel or a
    /// button.
    ///
    /// In sync, every pane goes on (or back) by one of its own steps, whichever
    /// way its book reads. The slideshow and a video played to its end call
    /// `advance`, as each pane keeps its own time.
    pub(crate) fn step_by_hand(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        for i in self.stepped_with(ix) {
            self.advance(i, delta, cx);
        }
    }

    /// Goes to an end of what pane `ix` shows (Home and End), or in every pane
    /// while in sync.
    pub(crate) fn end_by_hand(&mut self, ix: usize, end: bool, cx: &mut Context<Self>) {
        for i in self.stepped_with(ix) {
            self.go_to_end(i, end, cx);
        }
    }
}
