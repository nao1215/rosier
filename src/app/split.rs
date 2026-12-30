//! How many panes the player shows, and the panes a smaller split takes away.
//! They come back, on their pictures, when there is room again.

use std::path::Path;

use gpui::Context;

use super::{Rosier, Screen};
use crate::entries::EntryIx;
use crate::library::{Library, PaneSource};
use crate::pane::{Compared, Pane, PanePreferences};
use crate::render_images::drop_images;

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
    pub(super) fn sound(&self, ix: usize, p: &mut Pane) {
        if let Some((_, was)) = self.panes.get(ix).or(self.panes.last()) {
            (p.volume, p.muted) = (was.volume, was.muted);
        }
    }
}

/// A pane taken away, with its pictures and its video closed.
pub(crate) struct SetAside {
    pub(crate) pane: Pane,
    /// Set when its file went and it is on the next one, which it never showed.
    pub(super) moved_on: bool,
}

impl SetAside {
    /// Sets a pane aside, whose images are taken already. None for an empty
    /// pane.
    fn of(mut p: Pane, lib: &Library) -> Option<Self> {
        p.source.as_ref()?;
        let path = p.current().and_then(|i| lib.path(i)).map(|path| path.to_path_buf());
        // Written over since, the old one played on, and its place and loop are
        // not those of the file that opens when the pane is back.
        let other = p.video.is_some() && p.current().is_some_and(|i| !super::marks::plays_listed(lib, &p, i));
        p.put_away(path);
        if other {
            p.forget_place();
            (p.ab, p.ab_off) = (None, None);
        }
        Some(Self { pane: p, moved_on: false })
    }

    /// The folder it goes through, or None for the favorites.
    pub(super) fn folder(&self) -> Option<&Path> {
        match &self.pane.source {
            Some(PaneSource::Folder(dir)) => Some(dir),
            _ => None,
        }
    }

    /// Points the pane at the same files after the library was replaced.
    pub(super) fn follow(&mut self, to: &crate::library::Replaced, raw_with_jpeg: bool) {
        let (lib, old) = (to.lib, to.old);
        let p = &mut self.pane;
        let was = p.current();
        let on = was.and_then(|i| lib.moved(old, i));
        let to: std::collections::HashMap<EntryIx, EntryIx> =
            p.items.iter().filter_map(|&i| Some((i, super::follow::went_to(p, lib, old, i, raw_with_jpeg)?))).collect();
        p.queue.follow(|i| to.get(&i).copied());
        self.moved_on |= was.is_some() && on.is_none();
        // Written over, it is another video or book.
        let on = on.filter(|&k| was.is_some_and(|i| lib.entries[k].same_version(&old[i])));
        match (&mut p.back_at, on.and_then(|i| lib.path(i))) {
            // Renamed in case only, it is the same file still.
            (Some(back), Some(path)) => back.path = path.to_path_buf(),
            (None, Some(_)) => {}
            // The place in the file gone or written over is not one in what
            // is there now.
            (_, None) => {
                p.forget_place();
            }
        }
    }

    /// Gives the pane back, on its file or on what took that one's place.
    ///
    /// With no file left it is empty but for the settings. A file it did not
    /// show before is opened in the mode it is now (`private`).
    fn come_back(self, lib: &Library, private: bool) -> Pane {
        let mut p = self.pane;
        let on = p.current();
        let favorites = p.source == Some(PaneSource::Favorites);
        if p.listed && favorites {
            p.queue.retain(|i| lib.is_favorite(i));
        } else if !p.listed
            && let Some(source) = &p.source
        {
            let now = lib.items_for(source);
            // A folder's list leaves out a hidden file opened from outside.
            if favorites || on.is_none_or(|on| now.contains(&on)) {
                p.queue.list_again(now);
            }
        }
        if p.items.is_empty() {
            let mut empty = Pane::at_place(p.place);
            empty.restore_preferences(p.preferences());
            return empty;
        }
        p.go_to(on.and_then(|on| p.items.iter().position(|&i| i == on)).unwrap_or(p.pos.min(p.items.len() - 1)));
        if p.current() != on {
            // Taken out of the favorites: the next one has its own place.
            p.forget_place();
        }
        if self.moved_on || p.current() != on {
            p.opened_private = private;
        }
        p
    }

    /// File `i` was taken off Continue watching. The place the pane comes back to does
    /// not bring it back.
    pub(super) fn dropped(&mut self, i: EntryIx) {
        let p = &mut self.pane;
        if p.current() == Some(i) {
            p.noted.quiet_at = p.back_at.as_ref().map(|b| b.at);
        }
    }

    /// Has a video wait when the pane is back.
    pub(crate) fn pause(&mut self) {
        self.pane.paused = true;
    }

    /// Adds file `i`, made a favorite, at the end of the list, as in a pane on
    /// screen.
    pub(super) fn made_favorite(&mut self, i: EntryIx) {
        let p = &mut self.pane;
        if p.listed && p.source == Some(PaneSource::Favorites) {
            p.queue.add(i);
        }
    }
}

impl Rosier {
    pub(crate) fn set_split(&mut self, n: usize, cx: &mut Context<Self>) {
        self.viewer.split_chosen = true;
        // The pane it is over may go, or another take its number.
        self.close_loupe(cx);
        // Back to one pane: the one being looked at stays (moved to the
        // front), not the first. Its loads and its video follow it, found by
        // generation; menus open on either pane close.
        let f = self.viewer.focused;
        if n == 1 && f > 0 && self.viewer.panes.get(f).is_some_and(|p| p.source.is_some()) {
            self.viewer.panes.swap(0, f);
            self.forget_over_panes();
            self.ingest.opening.retain(|o| o.pane != 0);
            self.ingest.opening.iter_mut().filter(|o| o.pane == f).for_each(|o| o.pane = 0);
            self.set_focus(0);
        }
        self.close_over_panes(|ix| ix >= n);
        self.viewer.picking_for.take_if(|ix| *ix >= n);
        self.viewer.controls.pane.take_if(|ix| *ix >= n);
        self.viewer.controls.interval.take_if(|(ix, _, _)| *ix >= n);
        self.ingest.opening.retain(|o| o.pane < n);
        if n < self.viewer.panes.len() && (self.screen == Screen::Split || self.viewer.pip.is_some()) {
            // Where their videos and books are, for Continue watching. From
            // the library they were saved on the way out (see
            // `save_video_places`).
            self.note_video_places();
        }
        for p in self.viewer.panes.split_off(n.min(self.viewer.panes.len())) {
            let place = p.place;
            self.put_aside(p, place, cx);
        }
        if self.viewer.panes.len() < n {
            self.more_panes(n);
        }
        if self.viewer.focused >= n {
            self.set_focus(0);
        }
        // Point at the first empty pane so the next pick fills it.
        if let Some(empty) = self.viewer.panes.iter().position(|p| p.source.is_none()) {
            self.set_focus(empty);
        }
        self.keep_what_opened();
        self.show_panes(cx);
    }

    /// Closes pane `p` and keeps it as number `key` of those set aside.
    fn put_aside(&mut self, mut p: Pane, key: usize, cx: &mut Context<Self>) {
        drop_images(p.take_images(), cx);
        // Sought in private mode, it stands where nobody is to know, also after
        // the mode.
        let private = self.saver.private && p.video.is_some();
        let Some(mut aside) = SetAside::of(p, &self.lib) else {
            self.viewer.set_aside.remove(&key);
            return;
        };
        if private {
            aside.pane.noted.quiet_at = aside.pane.back_at.as_ref().map(|b| b.at);
        }
        self.viewer.set_aside.insert(key, aside);
    }

    /// What pane `ix` was opened with from the board, while it is on that file.
    pub(crate) fn compared(&self, ix: usize) -> Option<&Compared> {
        let p = self.viewer.panes.get(ix)?;
        let path = self.lib.path(p.current()?)?;
        p.compared.as_ref().filter(|c| c.is_of(path))
    }

    /// Lends all panes to pictures of the board, with none of their own left in
    /// them. What was there comes back with `panes_back`, also those a smaller split
    /// had taken away.
    pub(super) fn lend_panes(&mut self, cx: &mut Context<Self>) -> Lent {
        self.close_loupe(cx);
        self.forget_over_panes();
        self.viewer.picking_for = None;
        if self.screen == Screen::Split || self.viewer.pip.is_some() {
            self.note_video_places();
        }
        self.ingest.opening.clear();
        self.viewer.set_aside =
            std::mem::take(&mut self.viewer.set_aside).into_iter().map(|(k, a)| (k + LENT, a)).collect();
        let mut panes = Vec::new();
        for p in std::mem::take(&mut self.viewer.panes) {
            let place = p.place;
            panes.push((place, p.preferences()));
            self.put_aside(p, place + LENT, cx);
        }
        self.viewer.panes = vec![Pane::at_place(0)];
        let lent = Lent {
            panes,
            side: self.viewer.split_side,
            focused: self.viewer.focused,
            chosen: self.viewer.split_chosen,
        };
        self.set_focus(0);
        lent
    }

    /// Empties the panes that are lent, for other pictures of the board.
    pub(super) fn empty_lent_panes(&mut self, cx: &mut Context<Self>) {
        self.close_loupe(cx);
        self.forget_over_panes();
        self.viewer.picking_for = None;
        self.ingest.opening.clear();
        for mut p in std::mem::take(&mut self.viewer.panes) {
            drop_images(p.take_images(), cx);
        }
        self.viewer.set_aside.retain(|k, _| *k >= LENT);
        self.viewer.panes = vec![Pane::at_place(0)];
        self.set_focus(0);
    }

    /// Puts the panes back as they were when they were lent.
    pub(super) fn panes_back(&mut self, lent: Lent, cx: &mut Context<Self>) {
        self.empty_lent_panes(cx);
        self.viewer.panes = Vec::new();
        for (place, preferences) in lent.panes {
            let pane = match self.viewer.set_aside.remove(&(place + LENT)) {
                Some(aside) => aside.come_back(&self.lib, self.saver.private),
                None => {
                    let mut empty = Pane::at_place(place);
                    empty.restore_preferences(preferences);
                    empty
                }
            };
            self.viewer.panes.push(pane);
        }
        self.viewer.set_aside =
            std::mem::take(&mut self.viewer.set_aside).into_iter().map(|(k, a)| (k - LENT, a)).collect();
        (self.viewer.split_side, self.viewer.split_chosen) = (lent.side, lent.chosen);
        self.set_focus(lent.focused.min(self.viewer.panes.len() - 1));
    }

    /// Lets go of what the panes had before they were lent, as something else was
    /// opened in them since. Private mode gives them back at its end whatever is there.
    pub(super) fn keep_what_opened(&mut self) {
        let Some(before) = &self.boards.before else { return };
        let compares = self.viewer.panes.iter().any(|p| p.compared.is_some())
            || self.ingest.opening.iter().any(|o| o.compared.is_some());
        if compares || before.private {
            return;
        }
        self.boards.before = None;
        // Nor do pictures of the board come back in the places a smaller split took.
        self.viewer.set_aside.retain(|k, a| *k < LENT && a.pane.compared.is_none());
    }

    /// The pane set aside from `place`, lent or not, that `is` the one looked for.
    pub(super) fn aside_from(&mut self, place: usize, is: impl Fn(&Pane) -> bool) -> Option<&mut SetAside> {
        let key =
            [place, place + LENT].into_iter().find(|k| self.viewer.set_aside.get(k).is_some_and(|a| is(&a.pane)))?;
        self.viewer.set_aside.get_mut(&key)
    }

    /// Goes up to `n` panes.
    ///
    /// Each pane goes to its own place (the one looked at alone stood in the
    /// first). The free places take the pane set aside there, or an empty one.
    fn more_panes(&mut self, n: usize) {
        let focused = self.viewer.panes.get(self.viewer.focused).map(|p| p.generation);
        let waiting: Vec<_> = std::mem::take(&mut self.ingest.opening)
            .into_iter()
            .filter_map(|o| Some((self.viewer.panes.get(o.pane)?.generation, o)))
            .collect();
        let mut slots: Vec<Option<Pane>> = (0..n).map(|_| None).collect();
        let (home, away): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.viewer.panes).into_iter().partition(|p| p.place < n);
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
                let aside = self.viewer.set_aside.remove(&place);
                let mut p =
                    aside.map_or_else(|| Pane::at_place(place), |aside| aside.come_back(&self.lib, self.saver.private));
                // In sync, a new pane starts with what the others share.
                if let Some(settings) = self.viewer.settings_shared.filter(|_| self.viewer.sync_settings) {
                    p.take_settings(settings);
                }
                p
            });
            self.viewer.panes.push(p);
        }
        self.ingest.opening = waiting
            .into_iter()
            .filter_map(|(generation, o)| Some(super::Opening { pane: self.pane_of(generation)?, ..o }))
            .collect();
        if let Some(ix) = focused.and_then(|generation| self.pane_of(generation))
            && ix != self.viewer.focused
        {
            self.forget_over_panes();
            self.set_focus(ix);
        }
    }
}
