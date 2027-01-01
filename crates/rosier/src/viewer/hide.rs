//! Delete in the viewer hides the file on screen, and Ctrl+Z brings it back.

use crate::viewer::fill_column;
use std::path::PathBuf;

use gpui::Context;

use crate::app::Marker;
use crate::app::Rosier;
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
    pub(crate) fn settle_hidden(
        &mut self,
        lib: &mut crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &crate::record::Record,
        nav: &crate::navigation::Navigation,
        cx: &mut Context<Rosier>,
    ) {
        for Check { ix, before } in crate::flows::lists::settle_hidden(lib, &mut self.panes) {
            self.opener_of(lib, settings, record, nav, ix).pair_again(before, cx);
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
            let left = self.viewer.strip_of(self.lib, self.settings, self.record, self.ix).keep_within(cx);
            if let Some(left) = left {
                self.load(cx);
                left.finish(&mut self.viewer.panes[self.ix]);
            }
            fill_column(self.viewer, self.lib, self.settings, self.ix, cx);
        }
        others
    }
}

impl Marker<'_> {
    /// Hides the picture or video on screen in pane `ix`, which goes on to the
    /// next file (see `hide::target`).
    pub(crate) fn hide_shown(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        let Some(target) = hide::target(self.lib, &self.viewer.panes, ix) else { return };
        // Where a video stopped is kept with it.
        self.viewer.panes.note_video_places(self.lib, self.record);
        let with = self.browser.raws_with(self.lib, self.settings, target.file);
        let private = self.record.private().on();
        let Hidden { marked, regroup, mut undo } = hide::hide(self.lib, &mut self.viewer.panes, target, &with, private);
        self.record.keep(self.lib, marked);
        self.browser.reshow(self.lib, self.settings, self.record, self.tagging);
        for mut regroup in regroup {
            let ix = regroup.ix;
            if self
                .viewer
                .opener_of(self.lib, self.settings, self.record, self.nav, ix)
                .pair_again(regroup.before.take(), cx)
            {
                let now = self.viewer.panes[ix].current().and_then(|i| self.lib.path(i));
                undo.went_on(regroup, now.map(|path| path.to_path_buf()));
            }
        }
        let p = &mut self.viewer.panes[ix];
        p.screen_mut().forget_shown();
        if p.items.is_empty() {
            p.clear();
        } else {
            self.viewer.opener_of(self.lib, self.settings, self.record, self.nav, ix).load(cx);
        }
        // Gone while the note shows.
        self.viewer.strip.let_go();
        crate::app::keep_undo(self.undo, Undoable::Hidden(undo), cx);
        if self.nav.in_player() && self.viewer.panes.iter().all(|p| p.current().is_none()) {
            self.screens().browse(None, cx);
        }
        cx.notify();
    }

    /// Shows what was hidden last again, in the lists and places it had. In the
    /// library it is selected.
    pub(crate) fn unhide_last(&mut self, cx: &mut Context<Rosier>) {
        let Some(Undoable::Hidden(last)) = self.undo.take(Kind::Hidden) else { return };
        let Back { marked, files } = hide::undo(self.lib, &last);
        self.record.keep(self.lib, marked);
        self.browser.reshow(self.lib, self.settings, self.record, self.tagging);
        let tile = files[0].and_then(|i| self.browser.tiles.listed_tile_of(i));
        if let Some(i) = tile.filter(|_| self.nav.in_library()) {
            self.browser.select(i);
        }
        let viewing = self.nav.in_player();
        for k in 0..last.lists() {
            let again = self.viewer.panes.put_back(self.lib, &last, k, &files, viewing);
            let Some((ix, again)) = again else { continue };
            match again {
                Again::Load { private, quiet_at } => {
                    self.viewer.opener_of(self.lib, self.settings, self.record, self.nav, ix).load(cx);
                    self.viewer.panes[ix].also_seen_in(private);
                    self.viewer.panes[ix].reading_mut().noted_mut().quiet_at = quiet_at;
                }
                Again::Regroup(before) => {
                    _ = self
                        .viewer
                        .opener_of(self.lib, self.settings, self.record, self.nav, ix)
                        .pair_again(before, cx);
                }
            }
        }
        cx.notify();
    }
}
