//! What changes which screen shows, with what leaving one and coming to another needs.

use gpui::Context;

use super::{Rosier, library_screen};
use crate::browser::Browser;
use crate::ingest::Ingest;
use crate::library::Library;
use crate::navigation::{Enter, Navigation, Screen, To};
use crate::pictures::Pictures;
use crate::prefs::Chosen;
use crate::record::Record;
use crate::shell::Unlocked;
use crate::tagging::Tagging;
use crate::viewer::Viewer;
use crate::window::MainWindow;

/// Which screen shows. It borrows what the way from one to another changes.
pub(crate) struct Screens<'a> {
    pub(crate) nav: &'a mut Navigation,
    pub(crate) lib: &'a mut Library,
    pub(crate) settings: &'a Chosen,
    pub(crate) record: &'a mut Record,
    pub(crate) ingest: &'a Ingest,
    pub(crate) pictures: &'a mut Pictures,
    pub(crate) window: &'a mut MainWindow,
    pub(crate) tagging: &'a mut Tagging,
    pub(crate) browser: &'a mut Browser,
    pub(crate) viewer: &'a mut Viewer,
}

impl Rosier {
    pub(crate) fn screens(&mut self) -> Screens<'_> {
        Screens {
            nav: &mut self.nav,
            lib: &mut self.lib,
            settings: &self.settings,
            record: &mut self.record,
            ingest: &self.ingest,
            pictures: &mut self.pictures,
            window: &mut self.window,
            tagging: &mut self.tagging,
            browser: &mut self.browser,
            viewer: &mut self.viewer,
        }
    }
}

impl Screens<'_> {
    /// Changes the screen. The one place that does, with what leaving and coming
    /// each way needs.
    pub(crate) fn go(&mut self, to: To, cx: &mut Context<Rosier>) {
        let screen = match to {
            To::Back | To::BesidePip => library_screen(self.ingest, self.lib),
            To::Browse => Screen::Browse,
            To::FirstRun => Screen::Onboarding,
            To::Player(_) => Screen::Split,
        };
        if matches!(to, To::Player(Enter::Back | Enter::Opening)) {
            self.viewer.count_slides_anew(self.nav);
        }
        let went = self.nav.go(screen);
        // Picture in picture plays the panes on, so they are not left.
        if went.left_player && to != To::BesidePip {
            self.leave_player();
            self.pictures.forget_page_thumbs();
            // The selection moves to what the viewer showed last, when the
            // grid has it, so the library picks up where the viewer was.
            // Asked of the list, not of the grid's rows: a rescan while the
            // viewer was open moved the entries, and the rows are rebuilt
            // (revealing the selection) only when the grid draws again.
            self.browser.forget_left();
            if let Some(i) = self.viewer.panes.focused_item().and_then(|i| self.browser.tiles.listed_tile_of(i)) {
                self.browser.select(i);
                self.browser.come_back_to(self.lib.entries()[i].id);
            }
        }
        match to {
            To::Back | To::Browse | To::BesidePip => self.viewer.controls.leave_bar(),
            To::FirstRun | To::Player(Enter::Opening) => {}
            To::Player(Enter::Restored) => {
                self.viewer.load_waiting_panes(self.lib, self.settings, self.record, self.nav, cx);
            }
            To::Player(Enter::Back) => {
                self.viewer.load_waiting_panes(self.lib, self.settings, self.record, self.nav, cx);
                // One zoomed in may have let go of its full size.
                (0..self.viewer.panes.len()).for_each(|ix| {
                    self.viewer.sight_of(self.lib, self.settings, ix).update_detail(cx);
                });
            }
        }
    }

    /// Brings the player up from the library, not to pick a file for a pane (see `show_panes`).
    pub(crate) fn go_split(&mut self, unlocked: Option<Unlocked>, cx: &mut Context<Rosier>) {
        self.viewer.stop_picking();
        self.show_panes(unlocked, cx);
    }

    /// Brings the player up, with every pane going on where it was. Its videos play on unless
    /// rosier is locked.
    pub(crate) fn show_panes(&mut self, unlocked: Option<Unlocked>, cx: &mut Context<Rosier>) {
        self.go(To::Player(Enter::Back), cx);
        self.viewer.resume_videos(unlocked);
        cx.notify();
    }

    /// Pauses the videos and saves where they are, as the player is left for
    /// the library.
    ///
    /// The timer that saves places runs only while the videos show. With
    /// picture in picture open they play on.
    pub(crate) fn leave_player(&mut self) {
        self.viewer.panes.note_video_places(self.lib, self.record);
        self.browser.save_watch(self.lib, self.settings, self.record, self.tagging);
        self.viewer.pause_videos();
    }

    pub(crate) fn browse(&mut self, picking_for: Option<usize>, cx: &mut Context<Rosier>) {
        // Leaving a split with empty panes: the next pick fills the first one.
        let waits = picking_for.or_else(|| self.viewer.panes.first_empty());
        self.viewer.pick_for(waits, picking_for.is_some());
        // Back from a file looked at with nothing in the library yet, the
        // first screen shows, to add folders.
        self.go(To::Back, cx);
        if self.viewer.pip.is_open() {
            self.viewer.aim_pip_at_waiting(self.tagging, self.window, cx);
        }
        cx.notify();
    }
}
