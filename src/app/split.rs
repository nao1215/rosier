//! How many panes the player shows, and the panes a smaller split takes away.
//! They come back, on their pictures, when there is room again.

use std::path::Path;

use gpui::Context;

use super::{Rosier, Screen};
use crate::library::{Library, PaneSource};
use crate::media::Entry;
use crate::pane::Pane;
use crate::render_images::drop_images;

/// A pane taken away, with its pictures and its video closed.
pub(crate) struct SetAside {
    pub(super) pane: Pane,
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

    /// Points the pane at the same files after the library changed from `old`.
    pub(super) fn follow(&mut self, lib: &Library, old: &[Entry], raw_with_jpeg: bool) {
        let p = &mut self.pane;
        let was = p.current();
        let on = was.and_then(|i| lib.moved(old, i));
        let to: std::collections::HashMap<usize, usize> =
            p.items.iter().filter_map(|&i| Some((i, super::follow::went_to(p, lib, old, i, raw_with_jpeg)?))).collect();
        p.follow_items(|i| to.get(&i).copied());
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
            p.retain_items(|i| lib.is_favorite(i));
        } else if !p.listed
            && let Some(source) = &p.source
        {
            let now = lib.items_for(source);
            // A folder's list leaves out a hidden file opened from outside.
            if favorites || on.is_none_or(|on| now.contains(&on)) {
                p.list_again(now);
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
    pub(super) fn dropped(&mut self, i: usize) {
        let p = &mut self.pane;
        if p.current() == Some(i) {
            p.quiet_at = p.back_at.as_ref().map(|b| b.at);
        }
    }

    /// See `Queue::take_in`.
    pub(super) fn take_in(&mut self, list: &[usize]) {
        self.pane.take_in(list);
    }

    /// Adds file `i`, made a favorite, at the end of the list, as in a pane on
    /// screen.
    pub(super) fn made_favorite(&mut self, i: usize) {
        let p = &mut self.pane;
        if p.listed && p.source == Some(PaneSource::Favorites) {
            p.add_item(i);
        }
    }
}

impl Rosier {
    pub(crate) fn set_split(&mut self, n: usize, cx: &mut Context<Self>) {
        self.split_chosen = true;
        // The pane it is over may go, or another take its number.
        self.close_loupe(cx);
        // Back to one pane: the one being looked at stays (moved to the
        // front), not the first. Its loads and its video follow it, found by
        // generation; menus open on either pane close.
        let f = self.focused;
        if n == 1 && f > 0 && self.panes.get(f).is_some_and(|p| p.source.is_some()) {
            self.panes.swap(0, f);
            self.forget_over_panes();
            self.opening.retain(|o| o.pane != 0);
            self.opening.iter_mut().filter(|o| o.pane == f).for_each(|o| o.pane = 0);
            self.set_focus(0);
        }
        self.close_over_panes(|ix| ix >= n);
        self.picking_for.take_if(|ix| *ix >= n);
        self.hover_pane.take_if(|ix| *ix >= n);
        self.interval_held.take_if(|(ix, _, _)| *ix >= n);
        self.opening.retain(|o| o.pane < n);
        if n < self.panes.len() && (self.screen == Screen::Split || self.pip.is_some()) {
            // Where their videos and books are, for Continue watching. From
            // the library they were saved on the way out (see
            // `save_video_places`).
            self.note_video_places();
        }
        for mut p in self.panes.split_off(n.min(self.panes.len())) {
            drop_images(p.take_images(), cx);
            let place = p.place;
            // Sought in private mode, it stands where nobody is to know, also after
            // the mode.
            let private = self.private && p.video.is_some();
            match SetAside::of(p, &self.lib).map(|mut aside| {
                if private {
                    aside.pane.quiet_at = aside.pane.back_at.as_ref().map(|b| b.at);
                }
                aside
            }) {
                Some(aside) => self.set_aside.insert(place, aside),
                None => self.set_aside.remove(&place),
            };
        }
        if self.panes.len() < n {
            self.more_panes(n);
        }
        if self.focused >= n {
            self.set_focus(0);
        }
        // Point at the first empty pane so the next pick fills it.
        if let Some(empty) = self.panes.iter().position(|p| p.source.is_none()) {
            self.set_focus(empty);
        }
        self.show_panes(cx);
    }

    /// Goes up to `n` panes.
    ///
    /// Each pane goes to its own place (the one looked at alone stood in the
    /// first). The free places take the pane set aside there, or an empty one.
    fn more_panes(&mut self, n: usize) {
        let focused = self.panes.get(self.focused).map(|p| p.generation);
        let waiting: Vec<_> = std::mem::take(&mut self.opening)
            .into_iter()
            .filter_map(|o| Some((self.panes.get(o.pane)?.generation, o)))
            .collect();
        let mut slots: Vec<Option<Pane>> = (0..n).map(|_| None).collect();
        let (home, away): (Vec<_>, Vec<_>) = std::mem::take(&mut self.panes).into_iter().partition(|p| p.place < n);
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
                let mut p =
                    aside.map_or_else(|| Pane::at_place(place), |aside| aside.come_back(&self.lib, self.private));
                // In sync, a new pane starts with what the others share.
                if let Some(settings) = self.settings_shared.filter(|_| self.sync_settings) {
                    p.take_settings(settings);
                }
                p
            });
            self.panes.push(p);
        }
        self.opening = waiting
            .into_iter()
            .filter_map(|(generation, o)| Some(super::Opening { pane: self.pane_of(generation)?, ..o }))
            .collect();
        if let Some(ix) = focused.and_then(|generation| self.pane_of(generation))
            && ix != self.focused
        {
            self.forget_over_panes();
            self.set_focus(ix);
        }
    }
}
