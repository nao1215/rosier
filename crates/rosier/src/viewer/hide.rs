//! Delete in the viewer hides the file on screen, and Ctrl+Z brings it back.

use std::path::PathBuf;

use gpui::Context;

use crate::app::Rosier;
use crate::both::Marker;
use crate::flows::hide::{self, Back, Hidden};
use crate::undo::{Again, Kind, Undo, Undoable};
use crate::viewer::jobs_on_a_pane::Opener;
use crate::viewer::{Check, Viewer};

impl Viewer {
    /// The pane the file hidden last was on screen in.
    pub(crate) fn hidden_from(&self, undo: &Undo) -> Option<usize> {
        self.panes.hidden_from(undo.hidden()?)
    }
}

impl Viewer {
    /// Has the files hidden in the library leave its list and those of the panes (see
    /// `flows::lists::settle_hidden`).
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    pub(crate) fn settle_hidden(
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
        for Check { ix, before } in crate::flows::lists::settle_hidden(lib, &mut self.panes) {
            self.opener_of(lib, settings, record, nav, ingest, home, window, tagging, ix).pair_again(before, cx);
        }
    }
}

impl Opener<'_> {
    /// Reads the two pages side by side in the pane again when they are no
    /// longer those of `before`, as its list changed and with it what goes
    /// beside what. Returns whether they are others. A column gets the pages it
    /// lacks.
    pub(crate) fn pair_again(&mut self, before: Option<Vec<PathBuf>>, cx: &mut Context<Rosier>) -> bool {
        let others = before.is_some() && self.pages().pair_shown() != before;
        if others {
            self.reload(cx);
        } else if self.viewer.panes.in_column(self.lib, self.ix) {
            // Pages that moved up in a column, whose top may be the second of a pair now.
            self.viewer
                .strip_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .keep_within(cx);
            self.viewer
                .strip_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .fill(cx);
        }
        others
    }
}

impl Marker<'_> {
    /// Hides the picture or video on screen in pane `ix`, which goes on to the
    /// next file (see `hide::target`).
    pub(crate) fn hide_shown(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        let Some(target) = hide::target(&self.base.lib, &self.viewer.panes, ix) else { return };
        // Where a video stopped is kept with it.
        self.viewer.panes.note_video_places(&mut self.base.lib, &mut self.base.record);
        let with = self.browser.raws_with(&self.base.lib, &self.base.settings, target.file);
        let private = self.base.record.private().on();
        let Hidden { marked, regroup, mut undo } =
            hide::hide(&mut self.base.lib, &mut self.viewer.panes, target, &with, private);
        self.base.keep(marked);
        self.browser.reshow(&self.base.lib, &self.base.settings, &mut self.base.record, &mut self.base.tagging);
        for mut regroup in regroup {
            let ix = regroup.ix;
            if self
                .viewer
                .opener_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    ix,
                )
                .pair_again(regroup.before.take(), cx)
            {
                let now = self.viewer.panes[ix].current().and_then(|i| self.base.lib.path(i));
                undo.went_on(regroup, now.map(|path| path.to_path_buf()));
            }
        }
        let p = &mut self.viewer.panes[ix];
        p.screen_mut().forget_shown();
        if p.items.is_empty() {
            p.clear();
        } else {
            self.viewer
                .opener_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    ix,
                )
                .load(cx);
        }
        // Gone while the note shows.
        self.viewer.strip.let_go();
        crate::app::keep_undo(&mut self.base.undo, Undoable::Hidden(undo), cx);
        if self.base.nav.in_player() && self.viewer.panes.iter().all(|p| p.current().is_none()) {
            self.screens().browse(None, cx);
        }
        cx.notify();
    }

    /// Shows what was hidden last again, in the lists and places it had. In the
    /// library it is selected.
    pub(crate) fn unhide_last(&mut self, cx: &mut Context<Rosier>) {
        let Some(Undoable::Hidden(last)) = self.base.undo.take(Kind::Hidden) else { return };
        let Back { marked, files } = hide::undo(&mut self.base.lib, &last);
        self.base.keep(marked);
        self.browser.reshow(&self.base.lib, &self.base.settings, &mut self.base.record, &mut self.base.tagging);
        let tile = files[0].and_then(|i| self.browser.tiles.listed_tile_of(i));
        if let Some(i) = tile.filter(|_| self.base.nav.in_library()) {
            self.browser.select(i);
        }
        let viewing = self.base.nav.in_player();
        for k in 0..last.lists() {
            let again = self.viewer.panes.put_back(&self.base.lib, &last, k, &files, viewing);
            let Some((ix, again)) = again else { continue };
            match again {
                Again::Load { private, quiet_at } => {
                    self.viewer
                        .opener_of(
                            &mut self.base.lib,
                            &self.base.settings,
                            &mut self.base.record,
                            &self.base.nav,
                            &mut self.base.ingest,
                            &self.base.home,
                            &mut self.base.window,
                            &mut self.base.tagging,
                            ix,
                        )
                        .load(cx);
                    self.viewer.panes[ix].also_seen_in(private);
                    self.viewer.panes[ix].reading_mut().noted_mut().quiet_at = quiet_at;
                }
                Again::Regroup(before) => {
                    _ = self
                        .viewer
                        .opener_of(
                            &mut self.base.lib,
                            &self.base.settings,
                            &mut self.base.record,
                            &self.base.nav,
                            &mut self.base.ingest,
                            &self.base.home,
                            &mut self.base.window,
                            &mut self.base.tagging,
                            ix,
                        )
                        .pair_again(before, cx);
                }
            }
        }
        cx.notify();
    }
}
