//! How many panes the player shows, and the panes a smaller split takes
//! away: they come back, on their pictures, when there is room again.

use gpui::Context;

use super::{Rosier, Screen};
use crate::library::{Library, PaneSource};
use crate::pane::{BackAt, Pane};
use crate::prefs::PanePreferences;
use crate::render_images::drop_images;

/// What is kept of a pane taken away: what it was on and its settings. Its
/// pictures and its video go.
pub(crate) struct SetAside {
    pub(super) source: PaneSource,
    /// Entry indices, as in `Pane::items` (see `follow`).
    items: Vec<usize>,
    pos: usize,
    listed: bool,
    slideshow: bool,
    paused: bool,
    opened_private: bool,
    folder_layout: Option<crate::book::Layout>,
    preferences: PanePreferences,
    back_at: Option<BackAt>,
}

impl SetAside {
    /// None for an empty pane.
    fn of(p: &Pane, lib: &Library) -> Option<Self> {
        let path = p.current().and_then(|i| lib.path(i)).map(|path| path.to_path_buf());
        let at = match (&p.book, &p.video) {
            (Some(_), _) if p.resumed => Some(p.orig_page(p.page) as f64),
            (_, Some(v)) => {
                let (at, length, _) = v.status();
                // At its very end it would be over as it opens.
                Some(if length > 0.0 { at.min(length - 1.0).max(0.0) } else { at })
            }
            _ => None,
        };
        let back_at = match (path, at) {
            (Some(path), Some(at)) => Some(BackAt { path, at, scroll: p.scroll, end_seen: p.end_seen }),
            // Still opening.
            _ => p.back_at.clone(),
        };
        Some(Self {
            source: p.source.clone()?,
            items: p.unshuffled.clone().unwrap_or_else(|| p.items.clone()),
            pos: match (&p.unshuffled, p.current()) {
                (Some(order), Some(on)) => order.iter().position(|&i| i == on).unwrap_or(0),
                _ => p.pos,
            },
            listed: p.listed,
            slideshow: p.slideshow,
            paused: p.paused,
            opened_private: p.opened_private,
            folder_layout: p.folder_layout,
            preferences: p.preferences(),
            back_at,
        })
    }

    /// The library changed: the same files, where `moved` says they are now.
    pub(super) fn follow(&mut self, moved: impl Fn(usize) -> Option<usize>) {
        let on = self.items.get(self.pos).and_then(|&i| moved(i));
        self.items = self.items.iter().filter_map(|&i| moved(i)).collect();
        if let Some(at) = on.and_then(|on| self.items.iter().position(|&i| i == on)) {
            self.pos = at;
        }
    }

    /// Puts it back into `p`: on its file, or on what took that one's place.
    /// With no file left, `p` stays empty but for the settings.
    fn put_back(self, p: &mut Pane, lib: &Library) {
        p.restore_preferences(self.preferences);
        p.folder_layout = self.folder_layout;
        let on = self.items.get(self.pos).copied();
        let mut items = self.items;
        if !self.listed {
            let now = lib.items_for(&self.source);
            // A folder's list leaves out a hidden file opened from outside.
            if self.source == PaneSource::Favorites || on.is_none_or(|on| now.contains(&on)) {
                items = now;
            }
        } else if self.source == PaneSource::Favorites {
            items.retain(|&i| lib.is_favorite(i));
        }
        if items.is_empty() {
            return;
        }
        let at = on.and_then(|on| items.iter().position(|&i| i == on));
        p.pos = at.unwrap_or(self.pos).min(items.len() - 1);
        p.items = items;
        p.source = Some(self.source);
        p.listed = self.listed;
        p.slideshow = self.slideshow;
        p.paused = self.paused;
        p.opened_private = self.opened_private;
        p.back_at = self.back_at;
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
        if n < self.panes.len() {
            // Where their videos and books are, for Continue watching.
            self.note_video_places();
        }
        for mut p in self.panes.split_off(n.min(self.panes.len())) {
            match SetAside::of(&p, &self.lib) {
                Some(aside) => self.set_aside.insert(p.place, aside),
                None => self.set_aside.remove(&p.place),
            };
            drop_images(p.take_images(), cx);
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
                let mut p = Pane::at_place(place);
                if let Some(aside) = self.set_aside.remove(&place) {
                    aside.put_back(&mut p, &self.lib);
                }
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
