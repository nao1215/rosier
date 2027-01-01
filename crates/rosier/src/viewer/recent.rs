//! The folders and books opened last, with what counts as opened, and the row
//! of them an empty pane offers (drawn in `ui::recent`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui::Context;

use crate::app::Rosier;
use crate::both::Offers;
use crate::entries::EntryIx;
use crate::render_images::Drawable;
use crate::viewer::Viewer;
use crate::viewer::ui::recent::{COVER_W, PITCH, SIDE, Track, slide_speed};
use rosier_media::media::Kind;

/// The row an empty pane shows while it is the chosen one.
pub(crate) struct RecentRow {
    /// The pane it is in.
    pub(crate) ix: usize,
    /// All that were opened, newest first. Read once, so the order stays put
    /// while the row shows.
    opened: Vec<PathBuf>,
    /// Those of `opened` the library has now. One on a drive that was taken out
    /// comes back to its place with it.
    pub(crate) items: Vec<PathBuf>,
    pub(crate) track: Track,
    /// How far it is slid, in layout pixels.
    pub(crate) scroll: f32,
    /// Where the pointer is over it, from the left of the first item at rest.
    pub(crate) x: Option<f32>,
    /// The end the pointer rests on (-1 left, 1 right, 0 none), since when,
    /// and the last frame it slid.
    edge: (i8, Instant, Instant),
    /// The item the keys chose, until the pointer moves over the row.
    pub(crate) chosen: Option<usize>,
    /// The book under the pointer, whose pages flip.
    pub(super) flips: Option<PathBuf>,
    pub(crate) fans: HashMap<PathBuf, Fan>,
}

/// The folders and books opened last, as an empty pane offers them.
#[derive(Default)]
pub(crate) struct Recent {
    /// The row, while an empty pane shows it.
    pub(super) row: Option<RecentRow>,
    /// When a click opened an item of the row, until the next click.
    pub(super) clicked: Option<Instant>,
    /// The menu of an item, and where it was right-clicked.
    pub(crate) menu: Option<(PathBuf, gpui::Point<gpui::Pixels>)>,
}

/// A folder's fan as drawn last: from which thumbnails, how high its cards
/// are in pixels and whether they have the white edge.
pub(crate) struct Fan {
    pub(crate) of: (Vec<gpui::ImageId>, u32, bool),
    pub(crate) image: Drawable,
}

impl RecentRow {
    /// The item under the pointer. None on an end, which slides the row.
    fn pointed(&self) -> Option<usize> {
        let x = self.x.filter(|&x| self.track.end_at(x, self.scroll) == 0)?;
        self.track.item_at(x, self.scroll, self.items.len())
    }

    /// The item shown as chosen, by the keys or the pointer.
    pub(crate) fn marked(&self) -> Option<usize> {
        self.chosen.or_else(|| self.pointed())
    }

    pub(crate) fn sliding(&self) -> bool {
        self.edge.0 != 0
    }

    /// Whether the pointer rests on a book, or did until its pages stopped.
    pub(crate) fn flipping(&self) -> bool {
        self.flips.is_some()
    }
}

impl Recent {
    /// Whether the menu of an item is open.
    pub(crate) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Whether the row has the pointer on the book `i`, for its pages.
    pub(crate) fn flips(&self, lib: &crate::library::Library, nav: &crate::navigation::Navigation, i: EntryIx) -> bool {
        nav.in_player()
            && self.row.as_ref().and_then(|row| row.flips.as_deref()).is_some_and(|p| lib.path(i) == Some(p))
    }

    pub(crate) fn forget_click(&mut self) {
        self.clicked = None;
    }

    /// How many files and books the row in an empty pane has.
    pub(crate) fn len(&self) -> usize {
        self.row.as_ref().map_or(0, |row| row.items.len())
    }

    /// Whether a book flips in the row of those opened last.
    pub(crate) fn flipping(&self) -> bool {
        self.row.as_ref().is_some_and(RecentRow::flipping)
    }
}

impl Rosier {
    /// Handles a key of the row in the chosen pane. False for one it leaves
    /// alone.
    pub(crate) fn recent_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(row) = self.viewer.recent.row.as_mut().filter(|row| row.ix == self.viewer.panes.focused) else {
            return false;
        };
        let last = row.items.len() - 1;
        let to = match (key, row.marked()) {
            ("right" | "l", at) => at.map_or(0, |k| (k + 1).min(last)),
            ("left" | "h", at) => at.map_or(0, |k| k.saturating_sub(1)),
            ("home", _) => 0,
            ("end", _) => last,
            ("enter", at) => {
                if let Some(path) = at.map(|k| row.items[k].clone()) {
                    self.open_recent(&path, cx);
                }
                return true;
            }
            _ => return false,
        };
        row.chosen = Some(to);
        row.scroll = row.track.showing(to, row.scroll);
        cx.notify();
        true
    }

    /// Opens `path` from the row in its pane: a folder at its first file, a
    /// book where it was left. The next empty pane becomes the chosen one.
    pub(crate) fn open_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        let ix = self.viewer.recent.row.as_ref().map_or(self.viewer.panes.focused, |row| row.ix);
        let Some(i) = self.base.lib.stand_for(path).next() else { return };
        self.offers().close(cx);
        self.play_with_folder(ix, i, cx);
        if let Some(next) = self.viewer.panes.iter().position(|p| p.source.is_none()) {
            self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, next);
        }
    }
}

impl Viewer {
    /// Takes note that the user opened a file in pane `ix` or went on to it.
    /// Its folder, or the book, is then the one opened last.
    ///
    /// Not in private mode, nor for a file only looked at or one still showing
    /// that was opened in private mode.
    pub(crate) fn note_opened(
        &mut self,
        lib: &mut crate::library::Library,
        record: &mut crate::record::Record,
        ingest: &crate::ingest::Ingest,
        ix: usize,
    ) {
        let Some(p) = self.panes.get(ix).filter(|p| !record.private().on() && !p.opened_private) else {
            return;
        };
        let marked = p.current().and_then(|i| lib.opened(i, crate::app::now_ms()));
        record.keep(lib, marked, ingest.reads_library());
    }
}

impl Viewer {
    /// Takes `path` off the folders and books opened last.
    pub(crate) fn forget_recent(
        &mut self,
        lib: &mut crate::library::Library,
        record: &mut crate::record::Record,
        ingest: &crate::ingest::Ingest,
        path: &Path,
        cx: &mut Context<Rosier>,
    ) {
        let marked = lib.forget_opened(path, crate::app::now_ms());
        record.keep(lib, [marked.erasing()], ingest.reads_library());
        if let Some(row) = &mut self.recent.row {
            row.opened.retain(|p| p != path);
            row.items.retain(|p| p != path);
            row.chosen = None;
        }
        self.recent.menu = None;
        cx.notify();
    }
}

impl Offers<'_> {
    /// Gets the row for pane `ix`, `w` wide, ready to draw. It is the one
    /// there, or a new one that starts at the item opened last. False when
    /// there is nothing to show.
    pub(crate) fn ready(&mut self, ix: usize, w: f32, cx: &mut Context<Rosier>) -> bool {
        // It goes with the filmstrip, and an empty pane stays empty without it.
        if !self.base.settings.filmstrip {
            self.close(cx);
            return false;
        }
        if self.viewer.recent.row.as_ref().is_some_and(|row| row.ix != ix) {
            self.close(cx);
        }
        let row = self.viewer.recent.row.get_or_insert_with(|| {
            let now = Instant::now();
            RecentRow {
                ix,
                opened: self.base.lib.kept.recent().map(Path::to_path_buf).collect(),
                items: Vec::new(),
                track: Track::default(),
                scroll: 0.0,
                x: None,
                edge: (0, now, now),
                chosen: None,
                flips: None,
                fans: HashMap::new(),
            }
        });
        let there = |p: &&PathBuf| self.base.lib.stand_for(p).next().is_some();
        let chosen = row.chosen.map(|k| row.items.swap_remove(k));
        row.items = row.opened.iter().filter(there).take(crate::recent::SHOWN).cloned().collect();
        if row.items.is_empty() {
            self.viewer.recent.row = None;
            return false;
        }
        let was = std::mem::replace(&mut row.track, Track::new(w, row.items.len()));
        row.scroll = row.scroll.clamp(0.0, row.track.max);
        // Others may have come or gone before the one the keys are on.
        let now = chosen.and_then(|path| row.items.iter().position(|p| *p == path));
        let before = row.chosen;
        row.chosen = now.or(before).map(|k| k.min(row.items.len() - 1));
        // The one the keys are on stays in sight as it moves or the pane gets narrower.
        if let Some(k) = row.chosen.filter(|_| was != row.track || before != row.chosen) {
            row.scroll = row.track.showing(k, row.scroll);
        }
        true
    }

    /// Lets the row go, as it is no longer drawn.
    pub(crate) fn close(&mut self, cx: &mut Context<Rosier>) {
        self.viewer.recent.menu = None;
        let Some(row) = self.viewer.recent.row.take() else { return };
        if row.flips.is_some() {
            self.browser
                .tile_player(
                    &self.base.lib,
                    &self.base.settings,
                    &self.base.nav,
                    &self.base.window,
                    &self.base.pictures,
                )
                .hover(None, (0, 0), cx);
        }
    }

    /// Takes note that the pointer is at `x` over the row (None: off it).
    ///
    /// `moved` says the pointer itself moved there, and not the row under it.
    /// Only then does it rest on an end.
    pub(crate) fn point(&mut self, x: Option<f32>, moved: bool, scale: f32, cx: &mut Context<Rosier>) {
        let Some(row) = &mut self.viewer.recent.row else { return };
        row.x = x;
        if moved {
            row.chosen = None;
        }
        let edge = x.map_or(0, |x| row.track.end_at(x, row.scroll));
        if edge != row.edge.0 && (moved || edge == 0) {
            let now = Instant::now();
            row.edge = (edge, now, now);
        }
        self.flip(scale, cx);
        cx.notify();
    }

    /// Flips the pages of the book under the pointer, and of no other.
    fn flip(&mut self, scale: f32, cx: &mut Context<Rosier>) {
        let Some(row) = &self.viewer.recent.row else { return };
        let book = row.pointed().map(|k| &row.items[k]).and_then(|p| Some((self.base.lib.find(p)?, p.clone())));
        let book = book.filter(|&(i, _)| self.base.lib.entries()[i].kind == Kind::Book);
        if book.as_ref().map(|(_, p)| p) == row.flips.as_ref() {
            return;
        }
        let i = book.as_ref().map(|&(i, _)| i);
        if let Some(row) = &mut self.viewer.recent.row {
            row.flips = book.map(|(_, p)| p);
        }
        self.browser
            .tile_player(&self.base.lib, &self.base.settings, &self.base.nav, &self.base.window, &self.base.pictures)
            .hover(i, ((COVER_W * scale) as u32, (SIDE * scale) as u32), cx);
    }

    /// Slides the row while the pointer rests on one of its ends, as the
    /// filmstrip does, and stops where the list ends. True while it moves.
    pub(crate) fn tick(&mut self, scale: f32, cx: &mut Context<Rosier>) -> bool {
        let Some(row) = &mut self.viewer.recent.row else { return false };
        let (edge, since, last) = row.edge;
        if edge == 0 {
            return false;
        }
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        let by = slide_speed(now.duration_since(since).as_secs_f32()) * dt * PITCH;
        row.edge.2 = now;
        self.scroll(f32::from(edge) * by, scale, cx);
        self.viewer.recent.row.as_ref().is_some_and(RecentRow::sliding)
    }

    /// Moves the row on by `by` layout pixels.
    pub(crate) fn scroll(&mut self, by: f32, scale: f32, cx: &mut Context<Rosier>) {
        let Some(row) = &mut self.viewer.recent.row else { return };
        row.scroll = (row.scroll + by).clamp(0.0, row.track.max);
        let x = row.x;
        self.point(x, false, scale, cx);
    }
}
