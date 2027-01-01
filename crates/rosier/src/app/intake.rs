//! What the library being read asks of the owners: it is read from the database and the folders,
//! given files from outside and folders to add, and each time it changes the owners that show it
//! follow, in one place (`replace_library`).
//!
//! `Ingest` says what is read and what waits. What is done with that is here, where the owners are
//! at hand.

mod given;
mod learned;

pub(crate) use given::{dropped, open_given};
pub(crate) use learned::{Learned, pack_for_shapes, read_prompts, shapes_wanted};
mod library;
mod readers;
mod rescan;
mod sources;

use crate::app::marks;
use gpui::Context;

use crate::app::Rosier;
use crate::browser::SideOf;
use crate::library::Fresh;
use crate::lists::JustListed;
use crate::viewer::PaneBefore;
use crate::viewer::drive;
use crate::viewer::routes::Following;

impl Rosier {
    /// Gives the library a new list. The selection and the panes keep
    /// pointing at the same files.
    ///
    /// The panes that follow are settled now, or were before folders were renamed, which the panes
    /// know already. The grid was listed for it.
    pub(crate) fn replace_library(
        &mut self,
        fresh: Fresh,
        following: Option<Following>,
        cx: &mut Context<Self>,
    ) -> JustListed {
        let following = following.unwrap_or_else(|| self.queues().following());
        self.browser.tile_player(&self.lib, &self.settings, &self.nav, &self.window, &self.pictures).hover(
            None,
            (0, 0),
            cx,
        );
        let shown = self.viewer.shown_before(&self.lib);
        // The tile at the top of the grid, so a rescan landing mid-scroll
        // (Page Down through a folder still being read) leaves the view
        // where it was instead of back at the top.
        let old_top = self.browser.grid.anchor_at(1.0, 0.0).map(|(i, frac, _)| (i, frac));
        let old_scroll = self.browser.grid.scroll_top();
        let old = self.lib.install(fresh);
        self.ingest.names_on_screen(&self.lib);
        self.shell.follow_folders(&self.lib);
        let to = old.replaced(&self.lib);
        let before = self.viewer.follow_replaced(shown, &to, self.settings.raw_with_jpeg);
        self.undo.follow(&to);
        self.pictures.follow(&to);
        self.browser.follow(&to, old_top, old_scroll);
        let found = self.ingest.find_ready(&self.lib);
        let showed_something = before.iter().any(PaneBefore::showed_something);
        drive::follow_library(self, &old, before, cx);
        self.browser.leave_gone_folder(&mut self.lib, &self.settings, &self.ingest);
        // Listed below, with the rest.
        _ = marks::leave_gone_tag(self, cx);
        // The folder the keys are on may have gone, or been hidden.
        self.browser.settle_side_cursor(SideOf::new(
            &self.lib,
            &self.settings,
            &self.tagging,
            &self.boards,
            self.record.private(),
        ));
        let just = self.browser.recompute_shown(&self.lib, &self.settings, &mut self.record, &mut self.tagging);
        self.queues().take_in_new(&following, Some(just), cx);
        self.lib.learned.listed_shapes();
        // Every file the viewer showed went and nothing took its place (its
        // folder is empty now): the library, not a pane loading forever.
        if self.nav.in_player() && showed_something && !found && self.viewer.panes.iter().all(|p| p.current().is_none())
        {
            self.screens().browse(None, cx);
        }
        // Once the library is read: before it, the list is the one picture
        // rosier was started on.
        if self.ingest.is_loaded() {
            self.ingest.try_away_again();
            self.ingest.probe_durations(&self.lib, &self.home, cx);
            self.ingest.read_taken(&self.lib, &self.home, cx);
            self.queues().read_prompts(cx);
            self.queues().read_shapes(cx);
            self.browser.colors.read_new(&self.ingest, &self.settings, &mut self.lib, &self.home, cx);
        }
        self.open_ready(cx);
        cx.notify();
        just
    }
}
