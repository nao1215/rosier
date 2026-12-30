//! The grid, with the files it lists, its rows, the tile selected and the place
//! kept as they change.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, ListOffset, RenderImage, Window, px};

use super::Rosier;
use crate::entries::EntryIx;
use crate::library::{Scope, Subfolders};
use crate::render_images::{drop_images, to_render_image};
use crate::{grid, theme, thumb, thumbpool};

/// When the rows of the grid are packed again, and which tile stays in place.
pub(crate) struct Packing {
    /// The rows must be rebuilt (filters, entries or columns changed).
    pub(crate) dirty: bool,
    /// The rows were built before the library was last replaced, so their numbers are of the old list.
    pub(super) of_old_list: bool,
    /// The columns, width and layout the rows were built for.
    of: (usize, u32, bool),
    /// Shapes came in since the justified rows were packed.
    reflow: bool,
    /// When the justified rows were last packed again for shapes.
    pub(super) last: Option<Instant>,
    /// Whether a packing already waits for its turn.
    pub(super) waiting: bool,
    /// The tile the last reflow kept in place.
    pub(super) flow_anchor: Option<(EntryIx, f32, f32)>,
    /// The entry a resize keeps under the pointer, as (entry, the pointer's place in the tile as a
    /// fraction of its height, pointer y in the list).
    pub(crate) anchor: Option<(EntryIx, f32, f32)>,
    /// Where the grid was scrolled, in pixels, for a rebuild that has no
    /// tile to keep in place (the one at the top went).
    pub(crate) scroll_keep: Option<f32>,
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
    pub(super) fn follow(&mut self, to: impl Fn(EntryIx) -> Option<EntryIx>) {
        for kept in [&mut self.anchor, &mut self.flow_anchor] {
            *kept = kept.and_then(|(i, frac, y)| Some((to(i)?, frac, y)));
        }
    }

    /// Drops the anchors and the kept scroll position.
    pub(super) fn let_go(&mut self) {
        (self.anchor, self.flow_anchor, self.scroll_keep) = (None, None, None);
    }

    /// Has the justified rows packed again for the shapes that came in.
    pub(super) fn pack_again(&mut self) {
        self.dirty = true;
        self.reflow = true;
    }
}

impl Rosier {
    /// Switches the grid between square tiles and justified rows, keeping
    /// the tile at the screen's top left in view.
    pub(crate) fn toggle_justified(&mut self, cx: &mut Context<Self>) {
        self.browser.packing.anchor = self.anchor_at(theme::GRID_PAD, 0.0).or(self.browser.packing.anchor);
        self.browser.justified = !self.browser.justified;
        self.browser.packing.dirty = true;
        self.read_shapes(cx);
        cx.notify();
    }

    /// Lists the grid's files again where only their order or a few of them
    /// changed, keeping the tile at the top left in place.
    ///
    /// For dates taken that were read, a video's place saved, or one dropped
    /// from Continue.
    pub(crate) fn reshow(&mut self) {
        self.anchor_top_left();
        self.recompute_shown();
    }

    /// Lets go of a selected tile that the filters have left out. Enter opened it all the same.
    fn select_only_shown(&mut self) {
        self.browser.selected.take_if(|i| !self.browser.shown.contains(i));
    }

    /// Counts the sidebar's files under the orientation filter anew.
    pub(crate) fn count_narrowed(&mut self) {
        self.browser.narrowed = self.lib.narrowed(self.browser.kind, self.browser.orientation);
        self.count_tags();
        self.list_scenes();
        self.browser.narrowed_stale = false;
    }

    /// Recomputes which files the grid shows from scope, kind and sort.
    pub(crate) fn recompute_shown(&mut self) {
        self.boards.library += 1;
        #[cfg(test)]
        {
            self.test_recomputed += 1;
        }
        let (scope, subfolders) = (&self.browser.scope, self.browser.subfolders);
        let filter = (self.browser.kind, self.browser.orientation);
        self.browser.shown = self.lib.shown_matching(
            scope,
            subfolders,
            filter,
            self.browser.sort,
            self.browser.sort_dir,
            &self.browser.query,
        );
        self.count_narrowed();
        self.browser.stacks = crate::stacks::fold(&self.lib, &mut self.browser.shown, &self.settings);
        // None is picked that is not seen. One that went under another's tile is that one.
        if !self.browser.picks.files.is_empty() || self.browser.picks.from.is_some() {
            let shown: std::collections::HashSet<EntryIx> = self.browser.shown.iter().copied().collect();
            let tile = |p: &Path| {
                let i = self.lib.find(p).map(|i| self.browser.stacks.tile_of(i)).filter(|i| shown.contains(i))?;
                self.lib.path(i).map(Path::to_path_buf)
            };
            let picked = self.browser.picks.files.iter().filter_map(|p| tile(p)).collect();
            let from = self.browser.picks.from.as_deref().and_then(tile);
            (self.browser.picks.files, self.browser.picks.from) = (picked, from);
        }
        // One that went under another's tile, as dates taken came in.
        self.browser.selected = self.browser.selected.map(|i| self.browser.stacks.tile_of(i));
        self.browser.packing.follow(|i| Some(self.browser.stacks.tile_of(i)));
        self.browser.packing.dirty = true;
        // The list going to its place is no scrolling.
        self.browser.month_shown.0 = None;
    }

    /// Handles the search box having changed or let the keys go.
    pub(super) fn on_search(&mut self, ev: &crate::search::SearchEvent, cx: &mut Context<Self>) {
        use crate::query::Query;
        use crate::search::SearchEvent;
        match ev {
            SearchEvent::Changed => {
                (self.browser.keeping.cursor, self.browser.keeping.sure) = (None, None);
                let query = Query::new(&self.browser.search.read(cx).text(), self.settings.search_prompts);
                if query == self.browser.query {
                    return;
                }
                self.browser.query = query;
                self.read_prompts(cx);
                self.recompute_shown();
                self.browser.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) });
                self.browser.selected = None;
                self.pick_no_tiles();
            }
            // After Enter or Down the first match takes the selection, so
            // the arrows and Enter go on from there.
            SearchEvent::Confirm => {
                let chosen = self.browser.keeping.cursor.and_then(|k| self.lib.searches.all().get(k));
                let chosen = chosen.filter(|_| self.browser.keeping.open).map(|s| s.name.clone());
                self.browser.keeping.close();
                if let Some(name) = chosen {
                    self.browser.keeping.next = Some(super::saved::Next::Run(name));
                    return cx.notify();
                }
                self.browser.selected = self.browser.shown.first().copied();
                self.browser.selected_first = false;
                // The keys go to the tiles, also when the box was clicked
                // while the sidebar had them.
                self.browser.sidebar.cursor = None;
            }
            SearchEvent::Leave => {
                self.browser.sidebar.cursor = None;
                self.browser.keeping.close();
            }
            SearchEvent::Step(down) => self.step_searches(*down, cx),
            SearchEvent::Keep => self.browser.keeping.next = Some(super::saved::Next::Keep),
            SearchEvent::Enter => self.browser.sidebar.cursor = None,
        }
        cx.notify();
    }

    /// Gives the keys to the search box (Ctrl+F, or Command+F on macOS).
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.browser.sidebar.cursor = None;
        self.browser.search.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        // Also when it is shown already, so a folder dropped again opens the
        // sidebar folders above it if they were closed since.
        if let Scope::Folder(dir) = &scope {
            self.reveal_folder(dir);
        }
        // A row clicked while the sidebar has the keys takes the cursor.
        if self.browser.sidebar.cursor.is_some() {
            self.browser.sidebar.cursor = Some(scope.clone());
            self.settle_side_cursor();
        }
        if self.browser.scope != scope {
            if self.browser.scope == Scope::Boards {
                self.drop_faces(cx);
                self.boards.at = None;
            }
            self.browser.scope = scope;
            self.browser.subfolders = Subfolders::Included;
            if !self.saver.private {
                self.saver.public_scope = None;
            }
            // Files hidden or shown again on the last list leave it now.
            self.lib.lingering.clear();
            self.recompute_shown();
            // The month was the last list's.
            self.browser.month_shown = (None, None);
            self.browser.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) });
            self.browser.selected = None;
            self.pick_no_tiles();
        }
        cx.notify();
    }

    /// Opens the sidebar folders between `dir` and its source, so `dir` is
    /// listed.
    pub(super) fn reveal_folder(&mut self, dir: &Path) {
        let Some(si) = crate::db::source_of(&self.lib.sources, dir) else { return };
        self.browser.sidebar.reveal(dir, &self.lib.sources[si].path);
    }

    /// Lists the files again after the kind or orientation filter changed.
    pub(crate) fn filters_changed(&mut self, cx: &mut Context<Self>) {
        self.recompute_shown();
        self.select_only_shown();
        // A list with nothing left in it goes from the sidebar.
        self.settle_side_cursor();
        self.read_sizes(cx);
        self.read_shapes(cx);
    }

    /// Rebuilds grid rows when filters, entries or the column count changed.
    pub(crate) fn ensure_rows(&mut self) {
        // The width counts only for justified rows; square ones follow the
        // column count.
        let key = (
            self.browser.cols,
            if self.browser.justified { self.browser.grid_w.round() as u32 } else { 0 },
            self.browser.justified,
        );
        let h = self.browser.cell_w.max(1.0);
        if !self.browser.packing.dirty && self.browser.packing.of == key {
            // The same columns at a new width: the tiles are wider, and
            // where each lies (for the pointer) follows without packing the
            // rows again or moving the list.
            if !self.browser.justified {
                self.browser.rows.set_pitch(h);
            }
            return;
        }
        // Justified rows packed again for shapes read or a new width keep
        // the tile at the screen's top left where it was.
        let reflow = self.browser.justified
            && self.browser.packing.of.2
            && (self.browser.packing.reflow || self.browser.packing.of.1 != key.1);
        self.browser.packing.reflow = false;
        if reflow {
            self.browser.packing.last = Some(Instant::now());
        }
        if reflow
            && self.browser.packing.anchor.is_none()
            && self.browser.packing.scroll_keep.is_none()
            && !self.browser.rows.rows.is_empty()
        {
            // The same tile across a run of reflows while the screen stays
            // on its row: the one now at the top left may be an earlier one
            // that the last packing moved up, and anchoring it would walk
            // the screen back a row at a time.
            let now = self.anchor_at(theme::GRID_PAD, 0.0);
            let kept = self.browser.packing.flow_anchor.filter(|a| {
                now.is_some_and(|n| {
                    self.browser.rows.row_of(n.0).is_some()
                        && self.browser.rows.row_of(n.0) == self.browser.rows.row_of(a.0)
                })
            });
            // That tile, at where the screen is on its row now: the user may
            // have scrolled a little since the last reflow.
            self.browser.packing.anchor = kept.zip(now).map(|(k, n)| (k.0, n.1, n.2)).or(now);
            self.browser.packing.flow_anchor = self.browser.packing.anchor;
        }
        self.browser.rows = if self.browser.justified {
            let lib = &self.lib;
            grid::justify(
                lib.entries.len(),
                &self.browser.shown,
                |i| lib.shape(i),
                self.browser.grid_w,
                h,
                theme::TILE_GAP,
            )
        } else {
            grid::build(self.lib.entries.len(), &self.browser.shown, self.browser.cols, h)
        };
        self.browser.packing.of = key;
        self.browser.packing.dirty = false;
        self.browser.packing.of_old_list = false;
        self.browser.list.reset(self.browser.rows.rows.len());
        match self.browser.selected {
            Some(i) if self.browser.rows.contains(i) => self.reveal(i),
            _ => {
                self.browser.selected = self.browser.rows.order.first().copied();
                self.browser.selected_first = true;
            }
        }
        let keep = self.browser.packing.scroll_keep.take();
        if let Some((entry, frac, py)) = self.browser.packing.anchor.take()
            && let Some(row) = self.browser.rows.row_of(entry)
        {
            let (item_ix, offset) = grid::row_offset(row as f32 * h + frac * h - py, h);
            self.browser.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
        } else if let Some(top) = keep {
            let (item_ix, offset) = grid::row_offset(top, h);
            self.browser.list.scroll_to(ListOffset {
                item_ix: item_ix.min(self.browser.rows.rows.len().saturating_sub(1)),
                offset_in_item: px(offset),
            });
        }
    }

    /// How far down the grid list is scrolled, in pixels.
    pub(crate) fn scroll_top(&self) -> f32 {
        let top = self.browser.list.logical_scroll_top();
        top.item_ix as f32 * self.browser.cell_w.max(1.0) + f32::from(top.offset_in_item)
    }

    /// The entry at (x, y) in the grid list's coordinates, with where in its
    /// tile the point falls (as a fraction of the row height) and y itself.
    /// None while the rows are of the old list.
    pub(crate) fn anchor_at(&self, x: f32, y: f32) -> Option<(EntryIx, f32, f32)> {
        if self.browser.packing.of_old_list {
            return None;
        }
        let (entry, frac) = self.browser.rows.hit(self.scroll_top(), x, y, self.browser.cell_w.max(1.0))?;
        Some((entry, frac, y))
    }

    /// Grows or shrinks the tiles by the factor `step`, keeping the tile at (x,
    /// y) under the pointer (Ctrl + wheel over the grid).
    pub(crate) fn resize_tiles(&mut self, step: f32, x: f32, y: f32) {
        self.browser.packing.anchor = self.anchor_at(x, y).or(self.browser.packing.anchor);
        self.browser.tile_size = (self.browser.tile_size * step).clamp(theme::TILE_MIN, theme::TILE_MAX);
        self.browser.packing.dirty = true;
    }

    /// Keeps the tile at the grid's top left in place when the rows are next
    /// built again.
    pub(crate) fn anchor_top_left(&mut self) {
        if self.browser.packing.anchor.is_none() {
            self.browser.packing.anchor = self.anchor_at(theme::GRID_PAD, 0.0);
        }
    }

    /// Rebuilds the list shown after a file left it by a change made to it
    /// (stars taken below three, a favorite removed).
    ///
    /// The selection goes to the file that took its place, or the one before at
    /// the end, instead of back to the first.
    pub(crate) fn recompute_keeping_place(&mut self) {
        let at = self.browser.selected.and_then(|i| self.browser.shown.iter().position(|&k| k == i));
        self.recompute_shown();
        if let Some(k) = at
            && self.browser.selected.is_some_and(|i| !self.browser.shown.contains(&i))
        {
            self.browser.selected = self.browser.shown.get(k.min(self.browser.shown.len().saturating_sub(1))).copied();
            self.browser.selected_first = true;
        }
    }

    /// Switches thumbnail resolution (after a tile resize or a move to a screen
    /// with another scale factor) and drops the ones made at the old size.
    pub(crate) fn set_thumb_side(&mut self, side: u32, cx: &mut Context<Self>) {
        drop_images(self.pictures.thumbs.set_side(side), cx);
    }

    /// Hands this frame's wanted tiles to the workers, replacing older work.
    ///
    /// A frame that asks for the same as the last one leaves the workers alone.
    /// Hovering a video tile draws the grid on every frame of the video, and
    /// the queue the workers hold is already that work.
    pub(crate) fn flush_wanted(&mut self) {
        let ask = [self.pictures.strip_thumbs.ask(), self.pictures.thumbs.ask()];
        if ask == self.pictures.thumbs_asked {
            return;
        }
        // Each change of what is asked for goes to the log. On a macOS
        // runner a tile written over stayed empty while rosier said it was
        // idle.
        log::info!("thumbnails: asking for {:?}", ask.iter().flat_map(|a| &a.tiles).collect::<Vec<_>>());
        let mut jobs = self.pictures.strip_thumbs.jobs(&ask[0], &self.lib.entries);
        jobs.extend(self.pictures.thumbs.jobs(&ask[1], &self.lib.entries));
        for job in &mut jobs {
            job.keep &= !self.in_private_source(&job.entry.path);
        }
        self.pictures.thumbs_asked = ask;
        self.pictures.pool.set_wanted(jobs);
    }

    /// Settles for this frame which thumbnails the viewer shows, in the
    /// filmstrip and in the row of an empty pane, on a screen of this `scale`.
    ///
    /// They are the library's, unless those are blurred or smaller than the
    /// filmstrip draws them. Then the viewer has its own. A file is open there,
    /// and the next is picked by them.
    pub(super) fn settle_viewer_thumbs(&mut self, scale: f32, cx: &mut Context<Self>) {
        // It draws the middle square of each, a little larger than its place.
        let largest = crate::ui_filmstrip::LARGEST * self.settings.filmstrip_scale() + 4.0;
        let need = if self.settings.filmstrip { largest * scale } else { 0.0 };
        let side = self.pictures.thumbs.side();
        // A phone's whole picture is about twice as tall as it is wide. Counting
        // with the few that are taller still, every photo opened from rows of
        // whole pictures would be read again for the filmstrip at its usual size.
        let short = thumb::px(side) as f32 / if side & thumb::WHOLE == 0 { 1.0 } else { 2.0 };
        let small = need > short;
        self.pictures.viewer_side = if small { thumb::side_for(need) } else { side };
        self.pictures.viewer_apart = self.screen == super::Screen::Split && (small || self.settings.blur_thumbs);
        if !self.pictures.viewer_apart && self.pictures.strip_thumbs.in_use() {
            drop_images(self.pictures.strip_thumbs.clear(), cx);
        }
    }

    pub(crate) fn viewer_thumbs(&self) -> &crate::thumbcache::ThumbCache<Arc<RenderImage>> {
        if self.pictures.viewer_apart { &self.pictures.strip_thumbs } else { &self.pictures.thumbs }
    }

    pub(crate) fn viewer_thumbs_mut(&mut self) -> &mut crate::thumbcache::ThumbCache<Arc<RenderImage>> {
        if self.pictures.viewer_apart { &mut self.pictures.strip_thumbs } else { &mut self.pictures.thumbs }
    }

    /// Starts a frame of them.
    pub(crate) fn begin_viewer_thumbs(&mut self, cx: &mut Context<Self>) {
        self.pictures.thumbs.begin_frame();
        if self.pictures.viewer_apart {
            drop_images(self.pictures.strip_thumbs.set_side(self.pictures.viewer_side), cx);
            self.pictures.strip_thumbs.begin_frame();
        }
    }

    /// Has everything that holds memory to be fast hold less of it, or as much
    /// as it likes, by the setting.
    ///
    /// Pictures and pages are then decoded when they are gone to and not
    /// before, fewer thumbnails are kept and made at once, and the helper that
    /// decodes videos and HEIC ends when it has nothing to do.
    pub(super) fn tell_memory(&mut self) {
        let small = self.settings.save_memory;
        (self.pictures.thumbs.small, self.pictures.strip_thumbs.small) = (small, small);
        self.pictures.pool.set_few(small);
        crate::mpv::keep_none(small);
    }

    /// Does so once the setting was changed, and writes it down.
    pub(crate) fn apply_memory(&mut self, cx: &mut Context<Self>) {
        self.tell_memory();
        self.take_thumbs(None, cx);
        for ix in 0..self.viewer.panes.len() {
            self.fill_strip(ix, cx);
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
    pub(super) fn take_thumbs(&mut self, first: Option<thumbpool::Done>, cx: &mut Context<Self>) -> bool {
        let mut next = first.or_else(|| self.pictures.thumbs_made.try_recv().ok());
        let (mut any, mut gone) = (false, Vec::new());
        while let Some(d) = next {
            let (used, old) = self.on_thumb(d, cx);
            any |= used;
            gone.extend(old);
            next = self.pictures.thumbs_made.try_recv().ok();
        }
        gone.extend(self.pictures.thumbs.evict());
        gone.extend(self.pictures.strip_thumbs.evict());
        if self.settings.save_memory {
            gone.extend(self.viewer.panes.iter_mut().flat_map(crate::pane::Pane::clear_ready));
        }
        drop_images(gone, cx);
        any
    }

    fn on_thumb(&mut self, d: thumbpool::Done, cx: &mut Context<Self>) -> (bool, Option<Arc<RenderImage>>) {
        let whole = d.image.as_ref().filter(|_| d.side & thumb::WHOLE != 0).map(|b| (b.width, b.height));
        // An image the renderer cannot take counts as unreadable.
        let image = d.image.and_then(to_render_image);
        let cache = if crate::thumbcache::is_apart(d.epoch) {
            &mut self.pictures.strip_thumbs
        } else {
            &mut self.pictures.thumbs
        };
        let (used, old) = cache.take(d.i, d.side, d.epoch, image);
        log::info!("thumbnails: tile {} made, {}", d.i, if used { "shown" } else { "not used" });
        // A whole picture says its shape, for files whose header did not;
        // only one taken for this list (an older one may be another file's).
        if used
            && let Some(wh) = whole
            && self.lib.learn_shape(d.i, wh)
            && self.browser.justified
        {
            self.reflow_soon(cx);
        }
        // One not used was asked for before the library was replaced, and its number is old.
        if used {
            self.backdrop_may_be_made(d.i);
        }
        (used, old)
    }

    pub(crate) fn select(&mut self, i: EntryIx) {
        self.browser.selected = Some(i);
        self.browser.selected_first = false;
        self.reveal(i);
    }

    /// Scrolls the grid just enough to show tile `i`.
    ///
    /// The place is worked out from the row height, which every row shares. The
    /// list's own `scroll_to_reveal_item` counts only rows it has drawn since
    /// the last rebuild, so End stopped a page or so down instead of at the
    /// end.
    pub(crate) fn reveal(&mut self, i: EntryIx) {
        // Rows of the old list are built again soon, and that scrolls to the selected tile.
        let Some(row) = self.browser.rows.row_of(i).filter(|_| !self.browser.packing.of_old_list) else { return };
        let h = self.browser.cell_w.max(1.0);
        let top = self.scroll_top();
        let view = f32::from(self.browser.list.viewport_bounds().size.height);
        let view = if view > 0.0 { view } else { self.browser.grid_h };
        let (row_top, row_bottom) = (row as f32 * h, (row + 1) as f32 * h);
        let goal = if row_top < top {
            row_top
        } else if row_bottom > top + view {
            row_bottom - view
        } else {
            return;
        };
        let (item_ix, offset) = grid::row_offset(goal, h);
        self.browser.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
    }

    /// The height the grid's rows show in. A banner above them takes some of the
    /// grid's.
    pub(crate) fn rows_view_h(&self) -> f32 {
        match f32::from(self.browser.list.viewport_bounds().size.height) {
            h if h > 0.0 => h,
            _ => self.browser.grid_h,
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
        let n = self.browser.rows.rows.len();
        let row_h = self.browser.cell_w.max(1.0);
        let view_h = self.rows_view_h();
        if n == 0 || view_h <= 0.0 || self.browser.packing.of_old_list {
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
        rows.flat_map(|(r, _)| self.browser.rows.rows[r].iter().copied()).collect()
    }

    /// The tiles that come into view next when the grid scrolls on by `by` points.
    pub(super) fn tiles_ahead(&self, by: f32) -> Vec<EntryIx> {
        let seen = |rows: Vec<(usize, f32)>| rows.into_iter().filter(|&(_, part)| part > 0.0).map(|(r, _)| r);
        let on: Vec<usize> = seen(self.rows_on_screen()).collect();
        let next = seen(self.rows_at((self.scroll_top() + by).max(0.0))).filter(|r| !on.contains(r));
        next.flat_map(|r| self.browser.rows.rows[r].iter().copied()).collect()
    }

    /// Selects the first tile on screen when the selection is off it (the grid
    /// was scrolled away with the wheel), and returns true.
    ///
    /// The keys then go on from what is in view and do not jump back to where
    /// the selection was left.
    pub(crate) fn select_in_view(&mut self) -> bool {
        self.rows_of_new_list();
        let shown = self.rows_on_screen();
        // Of the rows on screen the first at least half shown (or the first,
        // when none is).
        let Some(&(top, _)) = shown.first() else { return false };
        let on = |row: usize| shown.iter().any(|&(r, part)| r == row && part > 0.0);
        if self.browser.selected.and_then(|i| self.browser.rows.row_of(i)).is_some_and(on) {
            return false;
        }
        let first = shown.iter().find(|(_, part)| *part >= 0.5).map_or(top, |&(r, _)| r);
        let Some(&i) = self.browser.rows.rows[first].first() else { return false };
        self.browser.selected = Some(i);
        self.browser.selected_first = false;
        true
    }

    /// Builds the rows now if they are of the old list, for a key pressed before the next frame.
    fn rows_of_new_list(&mut self) {
        if self.browser.packing.of_old_list {
            self.ensure_rows();
        }
    }

    pub(crate) fn step_selection(&mut self, delta: isize) {
        self.rows_of_new_list();
        let n = self.browser.rows.order.len();
        if n == 0 || self.select_in_view() {
            return;
        }
        let pos = self.browser.selected.and_then(|i| self.browser.rows.position(i)).unwrap_or(0);
        let next = (pos as isize + delta).clamp(0, n as isize - 1) as usize;
        self.select(self.browser.rows.order[next]);
    }

    /// Moves the selection by `rows` rows (Up and Down). The first press brings
    /// an off-screen selection into view instead.
    pub(crate) fn vertical_selection(&mut self, rows: isize) {
        if self.select_in_view() {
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
    pub(crate) fn page_selection(&mut self, rows: isize) {
        self.select_in_view();
        let Some(cur) = self.browser.selected.or_else(|| self.browser.rows.order.first().copied()) else { return };
        let next = self.browser.rows.vertical_clamped(cur, rows);
        let (Some(from), Some(to)) = (self.browser.rows.row_of(cur), self.browser.rows.row_of(next)) else {
            self.select(next);
            return;
        };
        let h = self.browser.cell_w.max(1.0);
        let view = match f32::from(self.browser.list.viewport_bounds().size.height) {
            v if v > 0.0 => v,
            _ => self.browser.grid_h,
        };
        let max_top = (self.browser.rows.rows.len() as f32 * h - view).max(0.0);
        let top = (self.scroll_top() + (to as f32 - from as f32) * h).clamp(0.0, max_top);
        let (item_ix, offset) = grid::row_offset(top, h);
        self.browser.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
        self.select(next);
    }

    fn move_rows(&mut self, rows: isize) {
        let Some(cur) = self.browser.selected.or_else(|| self.browser.rows.order.first().copied()) else { return };
        let next = self.browser.rows.vertical_clamped(cur, rows);
        self.select(next);
    }

    /// Selects the first (`last` false) or last tile.
    pub(crate) fn select_end(&mut self, last: bool) {
        self.rows_of_new_list();
        let end = if last { self.browser.rows.order.last() } else { self.browser.rows.order.first() };
        if let Some(&i) = end {
            self.select(i);
        }
    }

    pub(crate) fn page_rows(&self) -> usize {
        ((self.browser.grid_h / self.browser.cell_w.max(1.0)).floor() as usize).max(1)
    }
}
