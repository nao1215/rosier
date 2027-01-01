//! The panes, which are lent to pictures of the board to compare them.

use super::*;
use crate::entries::EntryIx;

/// The panes as they were before pictures of the board took them.
pub(crate) struct Before {
    lent: crate::viewer::Lent,
    in_player: bool,
    /// The pane that the next pick in the library was for.
    picking: (Option<usize>, bool),
    /// Taken in private mode. They are given back as it ends, so that nothing of it
    /// stays on screen.
    private: bool,
    shown: usize,
}

impl Before {
    /// Whether they are given back as private mode ends.
    pub(crate) fn private(&self) -> bool {
        self.private
    }

    /// How many pictures of the board were opened.
    pub(crate) fn shown(&self) -> usize {
        self.shown
    }
}

impl Boards {
    /// The panes as they were, while pictures of the board have them.
    pub(crate) fn lent_panes(&self) -> Option<&Before> {
        self.before.as_ref()
    }

    /// Forgets how they were, as something else was opened in them.
    pub(crate) fn keep_panes(&mut self) {
        self.before = None;
    }
}

impl Rosier {
    /// Opens the picked pictures in the panes of the main window. False when there
    /// are none that can be shown, or more than four.
    ///
    /// The panes are lent for it. What they had before comes back with Back.
    pub(crate) fn board_to_panes(&mut self, cx: &mut Context<Self>) -> bool {
        let shows = |id: &u64| {
            let item = self.boards.desk.board.item(*id)?;
            let source = item.source.clone()?;
            let shows = self.boards.desk.pictures.get(id).map_or(Shows::Nothing, |p| p.shows);
            // Written over since it was read, it is another picture.
            let now = stamp_now(&source.path);
            let same = item.stamp.is_none_or(|was| now.is_some_and(|now| same_stamp(was, now)));
            let there = matches!(shows, Shows::Nothing | Shows::Picture) && source.path.is_file() && same;
            (there && !self.boards.hidden_on_board(&self.base.lib, &self.base.ingest, &source)).then_some(source)
        };
        let sources: Vec<Source> = self.boards.desk.picked_pictures().iter().filter_map(shows).collect();
        if sources.is_empty() || sources.len() > 4 || self.shell.lock.covers() {
            return false;
        }
        // Taken out while the panes change, which would end it otherwise.
        let before = if let Some(before) = self.boards.before.take() {
            self.empty_lent_panes(cx);
            Before { private: before.private || self.base.record.private().on(), shown: sources.len(), ..before }
        } else {
            self.save_session();
            let (in_player, picking) =
                (self.base.nav.in_player(), (self.viewer.picking_for(), self.viewer.pick_asked()));
            let lent = self.lend_panes(cx);
            Before { lent, in_player, picking, private: self.base.record.private().on(), shown: sources.len() }
        };
        self.viewer.panes.put_side_by_side(sources.len() == 2 || self.viewer.look().side_by_side);
        self.set_split(if sources.len() > 2 { 4 } else { sources.len() }, cx);
        for ix in 0..self.viewer.panes.len() {
            self.viewer.panes.get_mut(ix).into_iter().for_each(|p| before.lent.sound(ix, p));
        }
        for (ix, Source { path, page }) in sources.into_iter().enumerate() {
            let compared = Compared { path: path.clone(), page, alone: true };
            self.take_dropped(crate::app::Dropped::look(&[path]).compared(compared), Some(ix), true, cx);
        }
        self.boards.before = Some(before);
        self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, 0);
        self.base.window.to_front(cx);
        cx.notify();
        true
    }

    /// Puts the panes back as they were before pictures of the board took them.
    pub(crate) fn back_from_board(&mut self, cx: &mut Context<Self>) {
        let Some(before) = self.boards.before.take() else { return };
        self.panes_back(before.lent, cx);
        if !before.in_player {
            self.screens().browse(None, cx);
            self.viewer.pick_for(before.picking.0, before.picking.1);
        }
        // Picture in picture shows them over the library too.
        if before.in_player || self.viewer.pip.is_open() {
            self.viewer.load_waiting_panes(
                &mut self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &self.base.nav,
                &mut self.base.ingest,
                &self.base.home,
                &mut self.base.window,
                &mut self.base.tagging,
                cx,
            );
            self.viewer.resume_videos(self.shell.lock.unlocked());
        }
        // To the board as well, which the main window may cover. It has the keys again.
        if let Some(on) = self.base.settings.features().boards().filter(|_| self.boards.stand.is_open()) {
            self.board_place().open(on, cx);
        }
        if let Some(dock) = self.boards.stand.dock.clone().filter(|_| self.base.nav.in_library()) {
            cx.defer(move |app| dock.update(app, |board, cx| board.wants_keys(cx)));
        }
        cx.notify();
    }

    /// Selects the tile of the picture on the board that was picked.
    pub(crate) fn board_in_library(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.board_tile() else { return };
        self.screens().browse(None, cx);
        if !self.browser.tiles.shows(i) {
            self.browser.filter_kind(crate::library::KindFilter::All);
            self.browser.filter_orientation(crate::library::Orientation::All);
            let hidden = self.base.lib.is_hidden(i);
            self.set_scope(if hidden { Scope::Hidden } else { Scope::All }, cx);
            // The box is emptied after. What it says of that is no news then, which
            // would select nothing.
            self.browser.look_for(crate::query::Query::new("", false));
            if let (Some(main), search) = (self.base.window.main(), self.browser.search.input().clone()) {
                cx.defer(move |app| {
                    let _ = main.update(app, |_, window, app| search.update(app, |s, cx| s.search_for("", window, cx)));
                });
            }
        }
        self.browser.recompute_shown(
            &self.base.lib,
            &self.base.settings,
            &mut self.base.record,
            &mut self.base.tagging,
        );
        // The tile of a burst that the search left out has the photo now.
        self.browser.select(self.browser.tiles.tile_of(i));
        self.base.window.to_front(cx);
        cx.notify();
    }

    /// The tile of the only picture picked, unless its file is not in the library.
    pub(crate) fn board_tile(&self) -> Option<EntryIx> {
        let picked = self.boards.desk.picked_pictures();
        let [id] = picked[..] else { return None };
        let path = &self.boards.desk.board.item(id)?.source.as_ref()?.path;
        let i = self.base.lib.find(path).filter(|&i| crate::library::kept(self.base.lib.entries()[i].id))?;
        Some(self.browser.tiles.tile_of(i))
    }
}
