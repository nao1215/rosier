//! The grid, with the files it lists, its rows, the tile selected and the place
//! kept as they change.

use crate::prefs::Settings;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, ListAlignment, ListOffset, ListState, RenderImage, Window, px};

use super::tile_play::TILE_FRAME_MAX;
use crate::app::{Base, Rosier};
use crate::entries::EntryIx;
use crate::jobs;
use crate::library::{Library, Replaced, Scope, Subfolders};
use crate::render_images::drop_images;
use crate::{grid, theme, thumb, thumbpool};

/// When the rows of the grid are packed again, and which tile stays in place.
pub(crate) struct Packing {
    /// The rows must be rebuilt (filters, entries or columns changed).
    pub(crate) dirty: bool,
    /// The rows were built before the library was last replaced, so their numbers are of the old list.
    pub(crate) of_old_list: bool,
    /// The columns, width and layout the rows were built for.
    of: (usize, u32, bool),
    /// Shapes came in since the justified rows were packed.
    reflow: bool,
    /// When the justified rows were last packed again for shapes.
    pub(crate) last: Option<Instant>,
    /// Whether a packing already waits for its turn.
    pub(crate) waiting: bool,
    /// The tile the last reflow kept in place.
    pub(crate) flow_anchor: Option<(EntryIx, f32, f32)>,
    /// The entry a resize keeps under the pointer, as (entry, the pointer's place in the tile as a
    /// fraction of its height, pointer y in the list).
    pub(crate) anchor: Option<(EntryIx, f32, f32)>,
    /// Where the grid was scrolled, in pixels, for a rebuild that has no
    /// tile to keep in place (the one at the top went).
    pub(crate) scroll_keep: Option<f32>,
}

/// Where the tiles lie, and how far the grid is scrolled.
pub(crate) struct Grid {
    /// Target tile width in logical pixels (status bar slider).
    pub(super) tile_size: f32,
    pub(super) rows: grid::Layout,
    /// Pictures kept in shape and packed into rows (the status bar's
    /// layout button) instead of square tiles.
    pub(super) justified: bool,
    /// Width the grid's rows fill, tiles and the gap after each, in px.
    pub(super) width: f32,
    pub(super) list: ListState,
    pub(super) cols: usize,
    pub(super) cell_w: f32,
    pub(super) height: f32,
    /// Which way the grid moves, for the thumbnails made ahead.
    pub(super) motion: grid::Motion,
    /// Where the grid was when it was last drawn, and when it came there by
    /// scrolling, for the month beside the scrollbar.
    pub(super) month_shown: (Option<f32>, Option<Instant>),
    /// The selected tile is to be in view once the grid is drawn.
    pub(super) reveal_again: bool,
    pub(super) packing: Packing,
}

impl Grid {
    pub(super) fn new() -> Self {
        Self {
            tile_size: theme::TILE_DEFAULT,
            rows: grid::Layout::default(),
            justified: false,
            width: 0.0,
            // Overdraw doubles as prefetch: rows this far past the screen are
            // laid out, so their thumbnails are requested early.
            list: ListState::new(0, ListAlignment::Top, px(1600.0)),
            cols: 1,
            cell_w: theme::TILE_DEFAULT,
            height: 600.0,
            motion: grid::Motion::default(),
            month_shown: (None, None),
            reveal_again: false,
            packing: Packing::default(),
        }
    }

    /// Has the same tile stay in place after the library was replaced. `top` is the tile at the top
    /// of the grid, scrolled down `scrolled` px. Drawing builds the rows.
    pub(super) fn follow(&mut self, to: &Replaced, top: Option<(EntryIx, f32)>, scrolled: f32) {
        let Self {
            rows: _,
            packing,
            // These hold no number of a file.
            tile_size: _,
            justified: _,
            width: _,
            list: _,
            cols: _,
            cell_w: _,
            height: _,
            motion: _,
            month_shown: _,
            reveal_again: _,
        } = self;
        // The tile to keep in place is the one the tiles were just resized around, if the
        // rows are still to be built for that, or else the topmost.
        packing.anchor = packing.anchor.or(top.map(|(i, frac)| (i, frac, 0.0)));
        packing.follow(|i| to.now(i));
        if packing.anchor.is_none() {
            packing.scroll_keep = Some(scrolled);
        }
        packing.of_old_list = true;
    }

    /// How far down the grid list is scrolled, in pixels.
    pub(crate) fn scroll_top(&self) -> f32 {
        let top = self.list.logical_scroll_top();
        top.item_ix as f32 * self.cell_w.max(1.0) + f32::from(top.offset_in_item)
    }

    /// The entry at (x, y) in the grid list's coordinates, with where in its
    /// tile the point falls (as a fraction of the row height) and y itself.
    /// None while the rows are of the old list.
    pub(crate) fn anchor_at(&self, x: f32, y: f32) -> Option<(EntryIx, f32, f32)> {
        if self.packing.of_old_list {
            return None;
        }
        let (entry, frac) = self.rows.hit(self.scroll_top(), x, y, self.cell_w.max(1.0))?;
        Some((entry, frac, y))
    }

    /// Grows or shrinks the tiles by the factor `step`, keeping the tile at (x,
    /// y) under the pointer (Ctrl + wheel over the grid).
    pub(crate) fn resize_tiles(&mut self, step: f32, x: f32, y: f32) {
        self.packing.anchor = self.anchor_at(x, y).or(self.packing.anchor);
        self.tile_size = (self.tile_size * step).clamp(theme::TILE_MIN, theme::TILE_MAX);
        self.packing.dirty = true;
    }

    /// Keeps the tile at the grid's top left in place when the rows are next
    /// built again.
    pub(crate) fn anchor_top_left(&mut self) {
        if self.packing.anchor.is_none() {
            self.packing.anchor = self.anchor_at(theme::GRID_PAD, 0.0);
        }
    }

    /// Scrolls the grid just enough to show tile `i`.
    ///
    /// The place is worked out from the row height, which every row shares. The
    /// list's own `scroll_to_reveal_item` counts only rows it has drawn since
    /// the last rebuild, so End stopped a page or so down instead of at the
    /// end.
    pub(crate) fn reveal(&mut self, i: EntryIx) {
        // Rows of the old list are built again soon, and that scrolls to the selected tile.
        let Some(row) = self.rows.row_of(i).filter(|_| !self.packing.of_old_list) else { return };
        let h = self.cell_w.max(1.0);
        let top = self.scroll_top();
        let view = f32::from(self.list.viewport_bounds().size.height);
        let view = if view > 0.0 { view } else { self.height };
        let (row_top, row_bottom) = (row as f32 * h, (row + 1) as f32 * h);
        let goal = if row_top < top {
            row_top
        } else if row_bottom > top + view {
            row_bottom - view
        } else {
            return;
        };
        let (item_ix, offset) = grid::row_offset(goal, h);
        self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
    }

    /// The height the grid's rows show in. A banner above them takes some of the
    /// grid's.
    pub(crate) fn rows_view_h(&self) -> f32 {
        match f32::from(self.list.viewport_bounds().size.height) {
            h if h > 0.0 => h,
            _ => self.height,
        }
    }

    /// The grid's rows on screen, each with how much of its height shows, 0 to
    /// 1.
    ///
    /// They are worked out from the scroll position, as the tiles drawn last
    /// frame include rows the list draws ahead, off screen.
    fn rows_on_screen(&self) -> Vec<(usize, f32)> {
        self.rows_at(self.scroll_top())
    }

    /// `rows_on_screen` with the grid scrolled down to `top`.
    fn rows_at(&self, top: f32) -> Vec<(usize, f32)> {
        let n = self.rows.rows.len();
        let row_h = self.cell_w.max(1.0);
        let view_h = self.rows_view_h();
        if n == 0 || view_h <= 0.0 || self.packing.of_old_list {
            return Vec::new();
        }
        let lo = ((top / row_h).floor() as usize).min(n - 1);
        let hi = ((((top + view_h) / row_h).ceil() as usize).saturating_sub(1)).clamp(lo, n - 1);
        // A row's tiles, without the gap under them.
        let part = |r: usize| {
            let (a, b) = (r as f32 * row_h, (r + 1) as f32 * row_h - theme::TILE_GAP);
            (b.min(top + view_h) - a.max(top)) / row_h
        };
        (lo..=hi).map(|r| (r, part(r))).collect()
    }

    /// The tiles of which more than `part` of the height is on screen, in the
    /// grid's order.
    pub(crate) fn tiles_on_screen(&self, part: f32) -> Vec<EntryIx> {
        let rows = self.rows_on_screen().into_iter().filter(|&(_, shown)| shown > part);
        rows.flat_map(|(r, _)| self.rows.rows[r].iter().copied()).collect()
    }

    /// The tiles that come into view next when the grid scrolls on by `by` points.
    pub(crate) fn tiles_ahead(&self, by: f32) -> Vec<EntryIx> {
        let seen = |rows: Vec<(usize, f32)>| rows.into_iter().filter(|&(_, part)| part > 0.0).map(|(r, _)| r);
        let on: Vec<usize> = seen(self.rows_on_screen()).collect();
        let next = seen(self.rows_at((self.scroll_top() + by).max(0.0))).filter(|r| !on.contains(r));
        next.flat_map(|r| self.rows.rows[r].iter().copied()).collect()
    }

    pub(crate) fn page_rows(&self) -> usize {
        ((self.height / self.cell_w.max(1.0)).floor() as usize).max(1)
    }

    /// Has the rows built again at the next frame.
    pub(crate) fn pack_again(&mut self) {
        self.packing.dirty = true;
    }

    /// Makes the tiles larger or smaller. The one at the top left stays.
    pub(crate) fn size_tiles(&mut self, size: f32) {
        self.anchor_top_left();
        self.tile_size = size;
        self.pack_again();
    }

    pub(crate) fn is_justified(&self) -> bool {
        self.justified
    }

    pub(crate) fn tile_size(&self) -> f32 {
        self.tile_size
    }

    /// How wide the place for the tiles is.
    pub(crate) fn tiles_w(&self) -> f32 {
        self.width - theme::TILE_GAP
    }

    /// Whether the rows are to be built again, which the next frame does.
    #[cfg(feature = "devtools")]
    pub(crate) fn is_to_pack(&self) -> bool {
        self.packing.dirty
    }

    /// Packs the rows again for shapes that came in.
    pub(crate) fn pack_for_shapes(&mut self) {
        self.packing.pack_again();
    }

    /// Whether the month scrolled to shows.
    #[cfg(feature = "devtools")]
    pub(crate) fn shows_month(&self) -> bool {
        self.month_shown.1.is_some()
    }

    /// Packs the justified rows again for the shapes that came in, at most twice a second. A shape
    /// that comes sooner waits for the next turn.
    ///
    /// Thumbnails arriving one per frame each packed 200,000 tiles on the UI thread.
    pub(crate) fn reflow_soon(&mut self, cx: &mut Context<Rosier>) {
        const EVERY: Duration = Duration::from_millis(500);
        let packing = &mut self.packing;
        let since = packing.last.map_or(EVERY, |t: Instant| t.elapsed());
        if since >= EVERY {
            packing.pack_again();
            return;
        }
        if std::mem::replace(&mut packing.waiting, true) {
            return;
        }
        jobs::later(cx, EVERY - since, move |this, cx| {
            this.browser.grid.packing.waiting = false;
            this.browser.grid.packing.pack_again();
            cx.notify();
        });
    }

    /// The pixels tile `i` has on the screen, and so its video's frames.
    ///
    /// Made to fit a square twice the tile's height, those of a tall video had
    /// four times the pixels it shows, and a very wide one was drawn enlarged.
    pub(crate) fn tile_pixels(&self, base: &Base, i: EntryIx) -> (u32, u32) {
        let side = self.cell_w - theme::TILE_GAP;
        let w = self.tile_size_of(i).0;
        let k = base.window.scale().min(TILE_FRAME_MAX / w.max(side).max(1.0));
        (((w * k).ceil() as u32).max(2), ((side * k).ceil() as u32).max(2))
    }

    /// The width of tile `i`, and the size to play or flip it at, in physical
    /// pixels.
    ///
    /// That is twice the tile, 640 at most on the longer side.
    pub(crate) fn tile_size_of(&self, i: EntryIx) -> (f32, (u32, u32)) {
        let side = self.cell_w - theme::TILE_GAP;
        let w = if self.justified { (self.rows.span(i).1 - theme::TILE_GAP).max(1.0) } else { side };
        let k = 2.0f32.min(640.0 / w.max(side).max(1.0));
        (w, ((w * k) as u32, (side * k) as u32))
    }
}

impl Default for Packing {
    fn default() -> Self {
        Self {
            dirty: true,
            of_old_list: false,
            of: (0, 0, false),
            reflow: false,
            last: None,
            waiting: false,
            flow_anchor: None,
            anchor: None,
            scroll_keep: None,
        }
    }
}

impl Packing {
    /// Moves both anchors to where their entries are now, as `to` says.
    pub(crate) fn follow(&mut self, to: impl Fn(EntryIx) -> Option<EntryIx>) {
        for kept in [&mut self.anchor, &mut self.flow_anchor] {
            *kept = kept.and_then(|(i, frac, y)| Some((to(i)?, frac, y)));
        }
    }

    /// Drops the anchors and the kept scroll position.
    pub(crate) fn let_go(&mut self) {
        (self.anchor, self.flow_anchor, self.scroll_keep) = (None, None, None);
    }

    /// Has the justified rows packed again for the shapes that came in.
    pub(crate) fn pack_again(&mut self) {
        self.dirty = true;
        self.reflow = true;
    }
}

impl crate::app::Browser {
    /// Gives the keys to the search box (Ctrl+F, or Command+F on macOS).
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Rosier>) {
        self.sidebar.give_keys_back();
        self.search.input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }
}

impl crate::pictures::Pictures {
    /// Switches thumbnail resolution (after a tile resize or a move to a screen
    /// with another scale factor) and drops the ones made at the old size.
    pub(crate) fn set_thumb_side(&mut self, side: u32, cx: &mut Context<Rosier>) {
        drop_images(self.set_side(side), cx);
    }

    /// Starts a frame of them.
    pub(crate) fn begin_viewer_thumbs(&mut self, cx: &mut Context<Rosier>) {
        drop_images(self.begin_viewer_frame(), cx);
    }
}

impl crate::browser::Browser {
    /// Rebuilds grid rows when filters, entries or the column count changed.
    pub(crate) fn ensure_rows(&mut self, lib: &Library) {
        // The width counts only for justified rows; square ones follow the
        // column count.
        let key =
            (self.grid.cols, if self.grid.justified { self.grid.width.round() as u32 } else { 0 }, self.grid.justified);
        let h = self.grid.cell_w.max(1.0);
        if !self.grid.packing.dirty && self.grid.packing.of == key {
            // The same columns at a new width: the tiles are wider, and
            // where each lies (for the pointer) follows without packing the
            // rows again or moving the list.
            if !self.grid.justified {
                self.grid.rows.set_pitch(h);
            }
            return;
        }
        // Justified rows packed again for shapes read or a new width keep
        // the tile at the screen's top left where it was.
        let reflow = self.grid.justified
            && self.grid.packing.of.2
            && (self.grid.packing.reflow || self.grid.packing.of.1 != key.1);
        self.grid.packing.reflow = false;
        if reflow {
            self.grid.packing.last = Some(Instant::now());
        }
        if reflow
            && self.grid.packing.anchor.is_none()
            && self.grid.packing.scroll_keep.is_none()
            && !self.grid.rows.rows.is_empty()
        {
            // The same tile across a run of reflows while the screen stays
            // on its row: the one now at the top left may be an earlier one
            // that the last packing moved up, and anchoring it would walk
            // the screen back a row at a time.
            let now = self.grid.anchor_at(theme::GRID_PAD, 0.0);
            let kept = self.grid.packing.flow_anchor.filter(|a| {
                now.is_some_and(|n| {
                    self.grid.rows.row_of(n.0).is_some() && self.grid.rows.row_of(n.0) == self.grid.rows.row_of(a.0)
                })
            });
            // That tile, at where the screen is on its row now: the user may
            // have scrolled a little since the last reflow.
            self.grid.packing.anchor = kept.zip(now).map(|(k, n)| (k.0, n.1, n.2)).or(now);
            self.grid.packing.flow_anchor = self.grid.packing.anchor;
        }
        self.grid.rows = if self.grid.justified {
            grid::justify(lib.entries().len(), &self.tiles.shown, |i| lib.shape(i), self.grid.width, h, theme::TILE_GAP)
        } else {
            grid::build(lib.entries().len(), &self.tiles.shown, self.grid.cols, h)
        };
        self.grid.packing.of = key;
        self.grid.packing.dirty = false;
        self.grid.packing.of_old_list = false;
        self.grid.list.reset(self.grid.rows.rows.len());
        match self.tiles.selected {
            Some(i) if self.grid.rows.contains(i) => self.grid.reveal(i),
            _ => {
                self.tiles.start_on(self.grid.rows.order.first().copied());
            }
        }
        let keep = self.grid.packing.scroll_keep.take();
        if let Some((entry, frac, py)) = self.grid.packing.anchor.take()
            && let Some(row) = self.grid.rows.row_of(entry)
        {
            let (item_ix, offset) = grid::row_offset(row as f32 * h + frac * h - py, h);
            self.grid.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
        } else if let Some(top) = keep {
            let (item_ix, offset) = grid::row_offset(top, h);
            self.grid.list.scroll_to(ListOffset {
                item_ix: item_ix.min(self.grid.rows.rows.len().saturating_sub(1)),
                offset_in_item: px(offset),
            });
        }
    }

    /// Selects the first tile on screen when the selection is off it (the grid
    /// was scrolled away with the wheel), and returns true.
    ///
    /// The keys then go on from what is in view and do not jump back to where
    /// the selection was left.
    pub(crate) fn select_in_view(&mut self, lib: &Library) -> bool {
        self.rows_of_new_list(lib);
        let shown = self.grid.rows_on_screen();
        // Of the rows on screen the first at least half shown (or the first,
        // when none is).
        let Some(&(top, _)) = shown.first() else { return false };
        let on = |row: usize| shown.iter().any(|&(r, part)| r == row && part > 0.0);
        if self.tiles.selected.and_then(|i| self.grid.rows.row_of(i)).is_some_and(on) {
            return false;
        }
        let first = shown.iter().find(|(_, part)| *part >= 0.5).map_or(top, |&(r, _)| r);
        let Some(&i) = self.grid.rows.rows[first].first() else { return false };
        self.tiles.choose(i);
        true
    }

    /// Builds the rows now if they are of the old list, for a key pressed before the next frame.
    fn rows_of_new_list(&mut self, lib: &Library) {
        if self.grid.packing.of_old_list {
            self.ensure_rows(lib);
        }
    }

    pub(crate) fn step_selection(&mut self, lib: &Library, delta: isize) {
        self.rows_of_new_list(lib);
        let n = self.grid.rows.order.len();
        if n == 0 || self.select_in_view(lib) {
            return;
        }
        let pos = self.tiles.selected.and_then(|i| self.grid.rows.position(i)).unwrap_or(0);
        let next = (pos as isize + delta).clamp(0, n as isize - 1) as usize;
        self.select(self.grid.rows.order[next]);
    }

    /// Moves the selection by `rows` rows (Up and Down). The first press brings
    /// an off-screen selection into view instead.
    pub(crate) fn vertical_selection(&mut self, lib: &Library, rows: isize) {
        if self.select_in_view(lib) {
            return;
        }
        self.move_rows(rows);
    }

    /// Moves the selection by a screen of rows (Page Up and Down), from the
    /// tiles in view when it is off screen.
    ///
    /// The view moves by as many rows as the selection did, so the selection
    /// keeps its height on screen (as far as the list's ends allow). The arrows
    /// still scroll only to reveal.
    pub(crate) fn page_selection(&mut self, lib: &Library, rows: isize) {
        self.select_in_view(lib);
        let Some(cur) = self.tiles.selected.or_else(|| self.grid.rows.order.first().copied()) else { return };
        let next = self.grid.rows.vertical_clamped(cur, rows);
        let (Some(from), Some(to)) = (self.grid.rows.row_of(cur), self.grid.rows.row_of(next)) else {
            self.select(next);
            return;
        };
        let h = self.grid.cell_w.max(1.0);
        let view = match f32::from(self.grid.list.viewport_bounds().size.height) {
            v if v > 0.0 => v,
            _ => self.grid.height,
        };
        let max_top = (self.grid.rows.rows.len() as f32 * h - view).max(0.0);
        let top = (self.grid.scroll_top() + (to as f32 - from as f32) * h).clamp(0.0, max_top);
        let (item_ix, offset) = grid::row_offset(top, h);
        self.grid.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
        self.select(next);
    }

    /// Selects the first (`last` false) or last tile.
    pub(crate) fn select_end(&mut self, lib: &Library, last: bool) {
        self.rows_of_new_list(lib);
        let end = if last { self.grid.rows.order.last() } else { self.grid.rows.order.first() };
        if let Some(&i) = end {
            self.select(i);
        }
    }
}

impl crate::pictures::Pictures {
    /// Has everything that holds memory to be fast hold less of it, or as much
    /// as it likes, by the setting.
    ///
    /// Pictures and pages are then decoded when they are gone to and not
    /// before, fewer thumbnails are kept and made at once, and the helper that
    /// decodes videos and HEIC ends when it has nothing to do.
    pub(crate) fn tell_memory(&mut self, settings: &Settings) {
        let small = settings.save_memory;
        self.hold_few(small);
        rosier_media::mpv::keep_none(small);
    }
}

impl crate::app::Base {
    /// Hands this frame's wanted tiles to the workers (see `Pictures::ask`).
    pub(crate) fn flush_wanted(&mut self) {
        let (lib, private) = (&self.lib, self.ingest.private_files());
        self.pictures.ask(lib.entries(), |path| !private.has(path, || lib.holds(path)));
    }

    /// Settles for this frame which thumbnails the viewer shows, in the
    /// filmstrip and in the row of an empty pane, on a screen of this `scale`.
    ///
    /// They are the library's, unless those are blurred or smaller than the
    /// filmstrip draws them. Then the viewer has its own. A file is open there,
    /// and the next is picked by them.
    pub(crate) fn settle_viewer_thumbs(&mut self, scale: f32, cx: &mut Context<Rosier>) {
        // It draws the middle square of each, a little larger than its place.
        let largest = crate::viewer::ui::filmstrip::LARGEST * self.settings.filmstrip_scale() + 4.0;
        let need = if self.settings.filmstrip { largest * scale } else { 0.0 };
        let shown = self.screen == crate::app::Screen::Split;
        drop_images(self.pictures.settle_viewer(need, shown, self.settings.blur_thumbs), cx);
    }
}

impl crate::browser::Browser {
    /// Switches the grid between square tiles and justified rows, keeping
    /// the tile at the screen's top left in view.
    pub(crate) fn toggle_justified(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        self.grid.packing.anchor = self.grid.anchor_at(theme::GRID_PAD, 0.0).or(self.grid.packing.anchor);
        self.grid.justified = !self.grid.justified;
        self.grid.pack_again();
        base.read_shapes(&self.listing, self.grid.justified, cx);
        cx.notify();
    }

    /// Counts the sidebar's files under the orientation filter anew.
    pub(crate) fn count_narrowed(&mut self, base: &mut crate::app::Base) {
        self.narrowed = base.lib.narrowed(self.listing.kind, self.listing.orientation);
        self.count_tags(&base.lib);
        base.list_scenes(self.listing.kind);
        self.narrowed_stale = false;
    }

    fn on_thumb(
        &mut self,
        base: &mut crate::app::Base,
        d: thumbpool::Done,
        cx: &mut Context<Rosier>,
    ) -> (bool, Option<Arc<RenderImage>>) {
        let whole = d.image.as_ref().filter(|_| d.side & thumb::WHOLE != 0).map(|b| (b.width, b.height));
        let i = d.i;
        let (used, old) = base.pictures.take(d);
        // A whole picture says its shape, for files whose header did not;
        // only one taken for this list (an older one may be another file's).
        if used
            && let Some(wh) = whole
            && base.lib.learn_shape(i, wh)
            && self.grid.justified
        {
            self.grid.reflow_soon(cx);
        }
        // One not used was asked for before the library was replaced, and its number is old.
        if used {
            base.window.backdrop_may_be_made(&base.lib, i);
        }
        (used, old)
    }
}

impl super::Browser {
    /// Lists the files again. The counts, the tiles that stand for several files and what is
    /// chosen follow.
    fn rebuild(&mut self, base: &mut crate::app::Base) {
        self.tiles.shown = base.lib.list(&self.listing);
        self.count_narrowed(base);
        self.tiles.stacks = crate::stacks::fold(&base.lib, &mut self.tiles.shown, &base.settings);
        self.tiles.picks_follow(&base.lib);
        // One that went under another's tile, as dates taken came in.
        self.follow_stacks();
    }
}

impl Rosier {
    /// Lists the grid's files again where only their order or a few of them
    /// changed, keeping the tile at the top left in place.
    ///
    /// For dates taken that were read, a video's place saved, or one dropped
    /// from Continue.
    pub(crate) fn reshow(&mut self) {
        self.browser.grid.anchor_top_left();
        self.recompute_shown();
    }

    /// Recomputes which files the grid shows from scope, kind and sort.
    pub(crate) fn recompute_shown(&mut self) {
        self.boards.gallery.library_changed();
        #[cfg(test)]
        {
            self.base.test_recomputed += 1;
        }
        self.browser.rebuild(&mut self.base);
    }

    /// Handles the search box having changed or let the keys go.
    pub(crate) fn on_search(&mut self, ev: &crate::search::SearchEvent, cx: &mut Context<Self>) {
        use crate::query::Query;
        use crate::search::SearchEvent;
        match ev {
            SearchEvent::Changed => {
                self.browser.search.choose_none();
                let query = Query::new(&self.browser.search.input.read(cx).text(), self.base.settings.search_prompts);
                if query == self.browser.listing.query {
                    // It finds the same, but may no longer do so once prompts are searched.
                    return self.browser.look_for(query);
                }
                self.browser.look_for(query);
                self.base.read_prompts(self.browser.listing(), cx);
                self.recompute_shown();
                self.browser.grid.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) });
                self.browser.tiles.deselect();
                self.browser.tiles.pick_no_tiles();
            }
            // After Enter or Down the first match takes the selection, so
            // the arrows and Enter go on from there.
            SearchEvent::Confirm => {
                let chosen = self.browser.search.cursor.and_then(|k| self.base.lib.kept.searches().get(k));
                let chosen = chosen.filter(|_| self.browser.search.open).map(|s| s.name.clone());
                self.browser.search.close();
                if let Some(name) = chosen {
                    self.browser.search.next = Some(super::saved::Next::Run(name));
                    return cx.notify();
                }
                self.browser.tiles.put_frame(self.browser.tiles.shown.first().copied(), true);
                // The keys go to the tiles, also when the box was clicked
                // while the sidebar had them.
                self.browser.sidebar.give_keys_back();
            }
            SearchEvent::Leave => {
                self.browser.sidebar.give_keys_back();
                self.browser.search.close();
            }
            SearchEvent::Step(down) => self.browser.search.step(&self.base.lib, *down, cx),
            SearchEvent::Keep => self.browser.search.next = Some(super::saved::Next::Keep),
            SearchEvent::Enter => self.browser.sidebar.give_keys_back(),
        }
        cx.notify();
    }

    pub(crate) fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        // Also when it is shown already, so a folder dropped again opens the
        // sidebar folders above it if they were closed since.
        if let Scope::Folder(dir) = &scope {
            self.browser.sidebar.reveal_folder(&self.base.lib, dir);
        }
        // A row clicked while the sidebar has the keys takes the cursor.
        if self.browser.sidebar.cursor.is_some() {
            self.browser.sidebar.put_cursor(scope.clone());
            self.settle_side_cursor();
        }
        if self.browser.listing.scope != scope {
            if self.browser.listing.scope == Scope::Boards {
                self.boards.gallery.leave(cx);
            }
            self.browser.list(scope);
            self.browser.list_subfolders(Subfolders::Included);
            if !self.base.saver.private() {
                self.base.saver.forget_public_scope();
            }
            // Files hidden or shown again on the last list leave it now.
            self.base.lib.marks.settle_hidden();
            self.panes_leave_out_hidden(cx);
            self.recompute_shown();
            // The month was the last list's.
            self.browser.grid.month_shown = (None, None);
            self.browser.grid.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) });
            self.browser.tiles.deselect();
            self.browser.tiles.pick_no_tiles();
        }
        cx.notify();
    }

    /// Lists the files again after the kind or orientation filter changed.
    pub(crate) fn filters_changed(&mut self, cx: &mut Context<Self>) {
        self.recompute_shown();
        // A tile that is left out now is selected no more. Enter would still open it.
        let tiles = &mut self.browser.tiles;
        tiles.selected.take_if(|i| !tiles.shown.contains(i));
        // A list with nothing left in it goes from the sidebar.
        self.settle_side_cursor();
        self.base.read_sizes(self.browser.listing(), cx);
        self.base.read_shapes(self.browser.listing(), self.browser.grid.is_justified(), cx);
    }

    /// Rebuilds the list shown after a file left it by a change made to it
    /// (stars taken below three, a favorite removed).
    ///
    /// The selection goes to the file that took its place, or the one before at
    /// the end, instead of back to the first.
    pub(crate) fn recompute_keeping_place(&mut self) {
        let at = self.browser.tiles.selected.and_then(|i| self.browser.tiles.shown.iter().position(|&k| k == i));
        self.recompute_shown();
        if let Some(k) = at
            && self.browser.tiles.selected.is_some_and(|i| !self.browser.tiles.shown.contains(&i))
        {
            let next = self.browser.tiles.shown.get(k.min(self.browser.tiles.shown.len().saturating_sub(1))).copied();
            self.browser.tiles.start_on(next);
        }
    }

    /// Does so once the setting was changed, and writes it down.
    pub(crate) fn apply_memory(&mut self, cx: &mut Context<Self>) {
        self.base.pictures.tell_memory(&self.base.settings);
        self.take_thumbs(None, cx);
        for ix in 0..self.viewer.panes.len() {
            self.viewer.fill_strip(&mut self.base, ix, cx);
        }
        self.save_session();
        cx.notify();
    }

    /// Takes every thumbnail made by now, `first` before them. Returns whether
    /// one of them is used.
    ///
    /// Each frame does this before it draws. When they were taken one at a time
    /// and in turn with the keys, none was taken for a dozen frames while Page
    /// Down was held, though all were made. Then hundreds at once stopped the
    /// window for up to 0.4 s.
    pub(crate) fn take_thumbs(&mut self, first: Option<thumbpool::Done>, cx: &mut Context<Self>) -> bool {
        let mut next = first.or_else(|| self.base.pictures.next_made());
        let (mut any, mut gone) = (false, Vec::new());
        while let Some(d) = next {
            let (used, old) = self.browser.on_thumb(&mut self.base, d, cx);
            any |= used;
            gone.extend(old);
            next = self.base.pictures.next_made();
        }
        gone.extend(self.base.pictures.evict());
        if self.base.settings.save_memory {
            gone.extend(self.viewer.panes.clear_ready());
        }
        drop_images(gone, cx);
        any
    }
}

impl crate::app::Browser {
    pub(crate) fn select(&mut self, i: EntryIx) {
        self.tiles.selected = Some(i);
        self.tiles.selected_first = false;
        self.grid.reveal(i);
    }

    fn move_rows(&mut self, rows: isize) {
        let Some(cur) = self.tiles.selected.or_else(|| self.grid.rows.order.first().copied()) else { return };
        let next = self.grid.rows.vertical_clamped(cur, rows);
        self.select(next);
    }
}
