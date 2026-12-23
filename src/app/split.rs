//! How many panes the player shows, and the panes a smaller split takes
//! away: they come back, on their pictures, when there is room again.

use std::path::Path;

use gpui::Context;

use super::{Rosier, Screen};
use crate::library::{Library, PaneSource};
use crate::media::Entry;
use crate::pane::Pane;
use crate::render_images::drop_images;

/// A pane taken away, with its pictures and its video closed.
pub(crate) struct SetAside {
    pane: Pane,
    /// Its file went, and it is on the next one, which it never showed.
    moved_on: bool,
}

impl SetAside {
    /// None for an empty pane. Its images are taken already.
    fn of(mut p: Pane, lib: &Library) -> Option<Self> {
        p.source.as_ref()?;
        let path = p.current().and_then(|i| lib.path(i)).map(|path| path.to_path_buf());
        p.put_away(path);
        Some(Self { pane: p, moved_on: false })
    }

    /// The folder it goes through, or None for the favorites.
    pub(super) fn folder(&self) -> Option<&Path> {
        match &self.pane.source {
            Some(PaneSource::Folder(dir)) => Some(dir),
            _ => None,
        }
    }

    /// The library changed from `old`: the same files, where they are now.
    pub(super) fn follow(&mut self, lib: &Library, old: &[Entry]) {
        let p = &mut self.pane;
        let moved = |v: &[usize]| -> Vec<usize> { v.iter().filter_map(|&i| lib.moved(old, i)).collect() };
        let was = p.current();
        let on = was.and_then(|i| lib.moved(old, i));
        // Gone: the next file still there takes its place.
        let next = p.items.iter().skip(p.pos).find_map(|&i| lib.moved(old, i));
        p.items = moved(&p.items);
        p.unshuffled = p.unshuffled.as_deref().map(moved);
        let last = p.items.len().saturating_sub(1);
        p.pos = next.and_then(|on| p.items.iter().position(|&i| i == on)).unwrap_or(last);
        self.moved_on |= was.is_some() && on.is_none();
        // Written over, it is another video or book.
        let on = on.filter(|&k| was.is_some_and(|i| lib.entries[k].same_version(&old[i])));
        p.forget_shuffle_history();
        p.upcoming_reset();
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

    /// The pane again, on its file or on what took that one's place. With no
    /// file left it is empty but for the settings. A file it did not show
    /// before is opened in the mode it is now (`private`).
    fn come_back(self, lib: &Library, private: bool) -> Pane {
        let mut p = self.pane;
        let on = p.current();
        let favorites = p.source == Some(PaneSource::Favorites);
        if p.listed && favorites {
            p.items.retain(|&i| lib.is_favorite(i));
            if let Some(order) = &mut p.unshuffled {
                order.retain(|&i| lib.is_favorite(i));
            }
        } else if !p.listed
            && let Some(source) = &p.source
        {
            let now = lib.items_for(source);
            // A folder's list leaves out a hidden file opened from outside.
            if favorites || on.is_none_or(|on| now.contains(&on)) {
                let order = std::mem::replace(&mut p.items, now);
                if p.unshuffled.take().is_some() {
                    p.keep_order(&order);
                }
            }
        }
        if p.items.is_empty() {
            let mut empty = Pane::at_place(p.place);
            empty.restore_preferences(p.preferences());
            return empty;
        }
        p.pos = on.and_then(|on| p.items.iter().position(|&i| i == on)).unwrap_or(p.pos.min(p.items.len() - 1));
        if p.current() != on {
            // Taken out of the favorites: the next one has its own place.
            p.forget_place();
        }
        if self.moved_on || p.current() != on {
            p.opened_private = private;
        }
        p
    }

    /// File `i` was made a favorite: it comes last, as in a pane on screen.
    pub(super) fn made_favorite(&mut self, i: usize) {
        let p = &mut self.pane;
        if p.listed && p.source == Some(PaneSource::Favorites) && !p.items.contains(&i) {
            p.items.push(i);
            if let Some(order) = &mut p.unshuffled {
                order.push(i);
            }
        }
    }
}

impl Rosier {
    pub(crate) fn set_split(&mut self, n: usize, cx: &mut Context<Self>) {
        // The pane it is over may go, or another take its number.
        self.close_loupe(cx);
        // Back to one pane: the one being looked at stays (moved to the
        // front), not the first. Its loads and its video follow it, found by
        // generation; menus open on either pane close.
        let f = self.focused;
        if n == 1 && f > 0 && self.panes.get(f).is_some_and(|p| p.source.is_some()) {
            self.panes.swap(0, f);
            self.close_menus();
            self.stars_open = None;
            self.vol_open = None;
            self.hover_pane = None;
            self.bar_hover = None;
            self.interval_held = None;
            self.open_when_found = match self.open_when_found.take() {
                Some((what, ix)) if ix == f => Some((what, 0)),
                Some((_, 0)) | None => None,
                other => other,
            };
            self.set_focus(0);
        }
        for slot in [
            &mut self.fit_menu,
            &mut self.book_menu,
            &mut self.speed_menu,
            &mut self.track_menu,
            &mut self.bar_more,
            &mut self.stars_open,
            &mut self.vol_open,
            &mut self.picking_for,
            &mut self.hover_pane,
        ] {
            if slot.is_some_and(|ix| ix >= n) {
                *slot = None;
            }
        }
        if self.interval_held.is_some_and(|(ix, _, _)| ix >= n) {
            self.interval_held = None;
        }
        if self.open_when_found.as_ref().is_some_and(|(_, ix)| *ix >= n) {
            self.open_when_found = None;
        }
        if n < self.panes.len() && (self.screen == Screen::Split || self.pip.is_some()) {
            // Where their videos and books are, for Continue watching. From
            // the library they were saved on the way out (see
            // `save_video_places`).
            self.note_video_places();
        }
        for mut p in self.panes.split_off(n.min(self.panes.len())) {
            drop_images(p.take_images(), cx);
            let place = p.place;
            match SetAside::of(p, &self.lib) {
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
        self.count_slides_anew();
        self.screen = Screen::Split;
        self.load_waiting_panes(cx);
        self.resume_videos();
        cx.notify();
    }

    /// Goes up to `n` panes. Each pane goes to its own place (the one looked
    /// at alone stood in the first), and the free ones take the pane set
    /// aside there, or an empty one.
    fn more_panes(&mut self, n: usize) {
        let focused = self.panes.get(self.focused).map(|p| p.generation);
        let waiting = self.open_when_found.take().and_then(|(f, ix)| Some((f, self.panes.get(ix)?.generation)));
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
        self.open_when_found = waiting.and_then(|(f, generation)| Some((f, self.pane_of(generation)?)));
        if let Some(ix) = focused.and_then(|generation| self.pane_of(generation))
            && ix != self.focused
        {
            // The menus are the pane's that stood here.
            self.close_menus();
            self.stars_open = None;
            self.vol_open = None;
            self.hover_pane = None;
            self.bar_hover = None;
            self.interval_held = None;
            self.set_focus(ix);
        }
    }
}
