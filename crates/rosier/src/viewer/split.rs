//! How many panes the player shows, and the panes a smaller split takes away.
//! They come back, on their pictures, when there is room again.

use std::path::Path;

use gpui::Context;

use super::Panes;
use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::library::{Library, PaneSource};
use crate::pane::{Pane, PanePreferences};

/// What is added to the numbers of the panes set aside while others have their
/// places. They follow the library as the rest of those set aside do.
const LENT: usize = 1000;

/// The panes as they were before they were lent to pictures of the board.
pub(crate) struct Lent {
    /// Their places, in the order they stood, and how each shows and plays.
    panes: Vec<(usize, PanePreferences)>,
    side: bool,
    focused: usize,
    chosen: bool,
}

impl Lent {
    /// Has pane `ix`, `p`, be as loud as the one that was there, or as the last.
    pub(crate) fn sound(&self, ix: usize, p: &mut Pane) {
        if let Some((_, was)) = self.panes.get(ix).or(self.panes.last()) {
            p.play_mut().be_as_loud_as(was);
        }
    }
}

/// A pane taken away, with its pictures and its video closed.
pub(crate) struct SetAside {
    pub(crate) pane: Pane,
    /// Set when its file went and it is on the next one, which it never showed.
    pub(crate) moved_on: bool,
}

impl SetAside {
    /// Sets a pane aside, whose images are taken already. None for an empty
    /// pane.
    fn of(mut p: Pane, lib: &Library) -> Option<Self> {
        p.source.as_ref()?;
        let path = p.current().and_then(|i| lib.path(i)).map(|path| path.to_path_buf());
        // Written over since, the old one played on, and its place and loop are
        // not those of the file that opens when the pane is back.
        let other = p.play.video.is_some() && p.current().is_some_and(|i| !crate::pane::plays_listed(lib, &p, i));
        p.put_away(path);
        if other {
            p.reading_mut().forget_place();
            p.play_mut().forget_ab();
        }
        Some(Self { pane: p, moved_on: false })
    }

    /// The folder it goes through, or None for the favorites.
    pub(crate) fn folder(&self) -> Option<&Path> {
        match &self.pane.source {
            Some(PaneSource::Folder(dir)) => Some(dir),
            _ => None,
        }
    }

    /// Points the pane at the same files after the library was replaced.
    pub(crate) fn follow(&mut self, to: &crate::library::Replaced, raw_with_jpeg: bool) {
        self.pane.list_mut().follow(to);
        let p = &mut self.pane;
        let was = p.current();
        let on = was.and_then(|i| to.now(i));
        let went: std::collections::HashMap<EntryIx, EntryIx> =
            p.items.iter().filter_map(|&i| Some((i, super::routes::went_to(p, to, i, raw_with_jpeg)?))).collect();
        p.list_mut().queue_mut().follow(|i| went.get(&i).copied());
        self.moved_on |= was.is_some() && on.is_none();
        // Written over, it is another video or book.
        let on = was.and_then(|i| to.unchanged(i));
        match on.and_then(|i| to.lib.path(i)) {
            // Renamed in case only, it is the same file still.
            Some(path) => p.reading_mut().place_is_in(path),
            // The place in the file gone or written over is not one in what
            // is there now.
            None => {
                p.reading_mut().forget_place();
            }
        }
    }

    /// Gives the pane back, on its file or on what took that one's place.
    ///
    /// With no file left it is empty but for the settings. A file it did not
    /// show before is opened in the mode it is now (`private`).
    fn come_back(self, lib: &Library, settings: &crate::prefs::Settings, record: &crate::record::Record) -> Pane {
        let (lib, private) = (lib, record.private().on());
        let mut p = self.pane;
        // A list turned off while it was away is not there to go through.
        super::routes::leave_features_off(&mut p, lib, settings.features());
        let on = p.current();
        let favorites = p.source == Some(PaneSource::Favorites);
        if p.listed && favorites {
            // On the next one there, should its own have gone.
            let next = p.items.iter().skip(p.pos).copied().find(|&i| lib.is_favorite(i));
            let files = p.items.len();
            p.list_mut().queue_mut().retain(|i| lib.is_favorite(i));
            // One that came in meanwhile had no place among those that are gone now.
            if p.items.len() < files
                && let Some(list) = p.list().map(|list| crate::lists::opened_from(lib, settings, list))
            {
                p.list_mut().queue_mut().order_as(&list);
            }
            let next = next.and_then(|next| p.items.iter().position(|&i| i == next));
            let last = p.items.len().saturating_sub(1);
            p.list_mut().go_to(next.unwrap_or(last));
        } else if !p.listed
            && let Some(source) = &p.source
        {
            let now = lib.items_for(source);
            // A folder's list leaves out a hidden file opened from outside.
            if favorites || on.is_none_or(|on| now.contains(&on)) {
                p.list_mut().queue_mut().list_again(now);
            }
        }
        if p.items.is_empty() {
            let mut empty = Pane::at_place(p.place);
            empty.restore_preferences(p.preferences());
            return empty;
        }
        let pos = on.and_then(|on| p.items.iter().position(|&i| i == on)).unwrap_or(p.pos.min(p.items.len() - 1));
        p.list_mut().go_to(pos);
        if p.current() != on {
            // Taken out of the favorites: the next one has its own place.
            p.reading_mut().forget_place();
        }
        if self.moved_on || p.current() != on {
            p.seen_in(private);
        }
        p
    }

    /// File `i` was taken off Continue watching. The place the pane comes back to does
    /// not bring it back.
    pub(crate) fn dropped(&mut self, i: EntryIx) {
        let p = &mut self.pane;
        if p.current() == Some(i) {
            p.reading_mut().quiet_at_place();
        }
    }

    /// Has a video wait when the pane is back.
    pub(crate) fn pause(&mut self) {
        self.pane.play_mut().pause();
    }
}

impl Panes {
    /// Goes down to `n` panes. The others are set aside.
    fn shrink(&mut self, lib: &Library, record: &crate::record::Record, n: usize) {
        for p in self.list.split_off(n.min(self.list.len())) {
            let place = p.place;
            self.put_aside(lib, record, p, place);
        }
    }

    /// Goes up to `n` panes.
    ///
    /// Each pane goes to its own place (the one looked at alone stood in the
    /// first). The free places take the pane set aside there, or an empty one.
    fn grow(&mut self, n: usize, lib: &Library, settings: &crate::prefs::Settings, record: &crate::record::Record) {
        let mut slots: Vec<Option<Pane>> = (0..n).map(|_| None).collect();
        let (home, away): (Vec<_>, Vec<_>) = std::mem::take(&mut self.list).into_iter().partition(|p| p.place < n);
        for p in home {
            let place = p.place;
            slots[place] = Some(p);
        }
        // One whose place is not on screen yet stands in for the first free.
        for p in away {
            if let Some(free) = slots.iter_mut().find(|s| s.is_none()) {
                *free = Some(p);
            }
        }
        for (place, slot) in slots.into_iter().enumerate() {
            let p = slot.unwrap_or_else(|| {
                let aside = self.set_aside.remove(&place);
                let mut p = aside.map_or_else(|| Pane::at_place(place), |aside| aside.come_back(lib, settings, record));
                // In sync, a new pane starts with what the others share.
                if let Some(settings) = self.settings_shared.filter(|_| self.sync_settings) {
                    p.take_settings(settings);
                }
                p
            });
            self.list.push(p);
        }
    }

    /// Sets all of them aside for pictures of the board, with an empty one in their place.
    fn lend(&mut self, lib: &Library, record: &crate::record::Record) -> Lent {
        self.set_aside = std::mem::take(&mut self.set_aside).into_iter().map(|(k, a)| (k + LENT, a)).collect();
        let mut panes = Vec::new();
        for p in std::mem::take(&mut self.list) {
            let place = p.place;
            panes.push((place, p.preferences()));
            self.put_aside(lib, record, p, place + LENT);
        }
        self.list = vec![Pane::at_place(0)];
        Lent { panes, side: self.split_side, focused: self.focused, chosen: self.split_chosen }
    }

    /// Lets go of the pictures of the board, with an empty pane in their place.
    fn empty_lent(&mut self) {
        for mut p in std::mem::take(&mut self.list) {
            p.drop_every_image();
        }
        self.set_aside.retain(|k, _| *k >= LENT);
        self.list = vec![Pane::at_place(0)];
    }

    /// Puts them back as they were when they were lent, but for the chosen one.
    fn take_back(
        &mut self,
        lent: Lent,
        lib: &Library,
        settings: &crate::prefs::Settings,
        record: &crate::record::Record,
    ) {
        self.list = Vec::new();
        for (place, preferences) in lent.panes {
            let pane = match self.set_aside.remove(&(place + LENT)) {
                Some(aside) => aside.come_back(lib, settings, record),
                None => {
                    let mut empty = Pane::at_place(place);
                    empty.restore_preferences(preferences);
                    empty
                }
            };
            self.list.push(pane);
        }
        self.set_aside = std::mem::take(&mut self.set_aside).into_iter().map(|(k, a)| (k - LENT, a)).collect();
        (self.split_side, self.split_chosen) = (lent.side, lent.chosen);
    }

    /// Closes pane `p` and keeps it as number `key` of those set aside.
    fn put_aside(&mut self, lib: &Library, record: &crate::record::Record, mut p: Pane, key: usize) {
        p.drop_every_image();
        // Sought in private mode, it stands where nobody is to know, also after
        // the mode.
        let private = record.private().on() && p.play.video.is_some();
        let Some(mut aside) = SetAside::of(p, lib) else {
            self.set_aside.remove(&key);
            return;
        };
        if private {
            aside.pane.reading_mut().quiet_at_place();
        }
        self.set_aside.insert(key, aside);
    }
}

impl Rosier {
    pub(crate) fn set_split(&mut self, n: usize, cx: &mut Context<Self>) {
        self.viewer.panes.split_chosen = true;
        // The pane it is over may go, or another take its number.
        self.viewer.magnifier.close(cx);
        // Back to one pane: the one being looked at stays (moved to the
        // front), not the first. Its loads and its video follow it, found by
        // generation; menus open on either pane close.
        let f = self.viewer.panes.focused;
        if n == 1 && f > 0 && self.viewer.panes.get(f).is_some_and(|p| p.source.is_some()) {
            self.viewer.panes.swap(0, f);
            self.forget_over_panes();
            self.base.ingest.first_is_now(f);
            self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, 0);
        }
        self.viewer.close_over_panes(&mut self.base.tagging, &mut self.base.window, |ix| ix >= n);
        self.viewer.picking_for.take_if(|ix| *ix >= n);
        self.viewer.controls.pane.take_if(|ix| *ix >= n);
        self.viewer.controls.interval.take_if(|(ix, _, _)| *ix >= n);
        self.base.ingest.panes_are_now(|ix| (ix < n).then_some(ix));
        if n < self.viewer.panes.len() && self.viewer.panes_show(&self.base.nav) {
            // Where their videos and books are, for Continue watching. From
            // the library they were saved on the way out (see
            // `save_video_places`).
            self.viewer.panes.note_video_places(&mut self.base.lib, &mut self.base.record);
        }
        self.viewer.panes.shrink(&self.base.lib, &self.base.record, n);
        if self.viewer.panes.len() < n {
            self.more_panes(n);
        }
        if self.viewer.panes.focused >= n {
            self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, 0);
        }
        // Point at the first empty pane so the next pick fills it.
        if let Some(empty) = self.viewer.panes.iter().position(|p| p.source.is_none()) {
            self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, empty);
        }
        self.keep_what_opened();
        self.show_panes(cx);
    }

    /// Lends all panes to pictures of the board, with none of their own left in
    /// them. What was there comes back with `panes_back`, also those a smaller split
    /// had taken away.
    pub(crate) fn lend_panes(&mut self, cx: &mut Context<Self>) -> Lent {
        self.viewer.magnifier.close(cx);
        self.forget_over_panes();
        self.viewer.stop_picking();
        if self.viewer.panes_show(&self.base.nav) {
            self.viewer.panes.note_video_places(&mut self.base.lib, &mut self.base.record);
        }
        self.base.ingest.forget_given();
        let lent = self.viewer.panes.lend(&self.base.lib, &self.base.record);
        self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, 0);
        lent
    }

    /// Empties the panes that are lent, for other pictures of the board.
    pub(crate) fn empty_lent_panes(&mut self, cx: &mut Context<Self>) {
        self.viewer.magnifier.close(cx);
        self.forget_over_panes();
        self.viewer.stop_picking();
        self.base.ingest.forget_given();
        self.viewer.panes.empty_lent();
        self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, 0);
    }

    /// Puts the panes back as they were when they were lent.
    pub(crate) fn panes_back(&mut self, lent: Lent, cx: &mut Context<Self>) {
        self.empty_lent_panes(cx);
        let focused = lent.focused;
        self.viewer.panes.take_back(lent, &self.base.lib, &self.base.settings, &self.base.record);
        self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, focused.min(self.viewer.panes.len() - 1));
    }

    /// Lets go of what the panes had before they were lent, as something else was
    /// opened in them since. Private mode gives them back at its end whatever is there.
    pub(crate) fn keep_what_opened(&mut self) {
        let Some(before) = self.boards.lent_panes() else { return };
        let compares = self.viewer.panes.iter().any(|p| p.reading.compared.is_some()) || self.base.ingest.compares();
        if compares || before.private() {
            return;
        }
        self.boards.keep_panes();
        // Nor do pictures of the board come back in the places a smaller split took.
        self.viewer.panes.set_aside.retain(|k, a| *k < LENT && a.pane.reading.compared.is_none());
    }

    /// Goes up to `n` panes. The chosen one stays so.
    fn more_panes(&mut self, n: usize) {
        let focused = self.viewer.panes.get(self.viewer.panes.focused).map(|p| p.generation);
        let before: Vec<u64> = self.viewer.panes.iter().map(|p| p.generation).collect();
        self.viewer.panes.grow(n, &self.base.lib, &self.base.settings, &self.base.record);
        self.base.ingest.panes_are_now(|ix| self.viewer.panes.pane_of(*before.get(ix)?));
        if let Some(ix) = focused.and_then(|generation| self.viewer.panes.pane_of(generation))
            && ix != self.viewer.panes.focused
        {
            self.forget_over_panes();
            self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, ix);
        }
    }
}

impl Panes {
    /// The pane of `place` that waits while pictures of the board have the panes.
    pub(crate) fn lent_from(&self, place: usize) -> Option<&Pane> {
        self.set_aside.get(&(place + LENT)).map(|a| &a.pane)
    }

    /// The pane set aside from `place` that `is` the one looked for. It was `lent` when it was
    /// last seen, and another may stand in its place meanwhile.
    pub(crate) fn aside_from(&mut self, place: usize, lent: bool, is: impl Fn(&Pane) -> bool) -> Option<&mut SetAside> {
        let keys = if lent { [place + LENT, place] } else { [place, place + LENT] };
        let key = keys.into_iter().find(|k| self.set_aside.get(k).is_some_and(|a| is(&a.pane)))?;
        self.set_aside.get_mut(&key)
    }
}
