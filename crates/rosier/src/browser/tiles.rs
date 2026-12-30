//! The grid, with the files it lists, its rows, the tile selected and the place
//! kept as they change.

use crate::prefs::Settings;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, ListOffset, RenderImage, Window, px};

use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::library::{Library, Scope, Subfolders};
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
        self.search.update(cx, |s, cx| s.focus(window, cx));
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
    /// Opens the sidebar folders between `dir` and its source, so `dir` is
    /// listed.
    pub(crate) fn reveal_folder(&mut self, lib: &Library, dir: &Path) {
        let Some(si) = lib.source_of(dir) else { return };
        self.sidebar.reveal(dir, &lib.sources()[si].path);
    }

    /// Rebuilds grid rows when filters, entries or the column count changed.
    pub(crate) fn ensure_rows(&mut self, lib: &Library) {
        // The width counts only for justified rows; square ones follow the
        // column count.
        let key = (self.cols, if self.justified { self.grid_w.round() as u32 } else { 0 }, self.justified);
        let h = self.cell_w.max(1.0);
        if !self.packing.dirty && self.packing.of == key {
            // The same columns at a new width: the tiles are wider, and
            // where each lies (for the pointer) follows without packing the
            // rows again or moving the list.
            if !self.justified {
                self.rows.set_pitch(h);
            }
            return;
        }
        // Justified rows packed again for shapes read or a new width keep
        // the tile at the screen's top left where it was.
        let reflow = self.justified && self.packing.of.2 && (self.packing.reflow || self.packing.of.1 != key.1);
        self.packing.reflow = false;
        if reflow {
            self.packing.last = Some(Instant::now());
        }
        if reflow && self.packing.anchor.is_none() && self.packing.scroll_keep.is_none() && !self.rows.rows.is_empty() {
            // The same tile across a run of reflows while the screen stays
            // on its row: the one now at the top left may be an earlier one
            // that the last packing moved up, and anchoring it would walk
            // the screen back a row at a time.
            let now = self.anchor_at(theme::GRID_PAD, 0.0);
            let kept = self.packing.flow_anchor.filter(|a| {
                now.is_some_and(|n| self.rows.row_of(n.0).is_some() && self.rows.row_of(n.0) == self.rows.row_of(a.0))
            });
            // That tile, at where the screen is on its row now: the user may
            // have scrolled a little since the last reflow.
            self.packing.anchor = kept.zip(now).map(|(k, n)| (k.0, n.1, n.2)).or(now);
            self.packing.flow_anchor = self.packing.anchor;
        }
        self.rows = if self.justified {
            grid::justify(lib.entries().len(), &self.shown, |i| lib.shape(i), self.grid_w, h, theme::TILE_GAP)
        } else {
            grid::build(lib.entries().len(), &self.shown, self.cols, h)
        };
        self.packing.of = key;
        self.packing.dirty = false;
        self.packing.of_old_list = false;
        self.list.reset(self.rows.rows.len());
        match self.selected {
            Some(i) if self.rows.contains(i) => self.reveal(i),
            _ => {
                self.start_on(self.rows.order.first().copied());
            }
        }
        let keep = self.packing.scroll_keep.take();
        if let Some((entry, frac, py)) = self.packing.anchor.take()
            && let Some(row) = self.rows.row_of(entry)
        {
            let (item_ix, offset) = grid::row_offset(row as f32 * h + frac * h - py, h);
            self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
        } else if let Some(top) = keep {
            let (item_ix, offset) = grid::row_offset(top, h);
            self.list.scroll_to(ListOffset {
                item_ix: item_ix.min(self.rows.rows.len().saturating_sub(1)),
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
        let shown = self.rows_on_screen();
        // Of the rows on screen the first at least half shown (or the first,
        // when none is).
        let Some(&(top, _)) = shown.first() else { return false };
        let on = |row: usize| shown.iter().any(|&(r, part)| r == row && part > 0.0);
        if self.selected.and_then(|i| self.rows.row_of(i)).is_some_and(on) {
            return false;
        }
        let first = shown.iter().find(|(_, part)| *part >= 0.5).map_or(top, |&(r, _)| r);
        let Some(&i) = self.rows.rows[first].first() else { return false };
        self.choose(i);
        true
    }

    /// Builds the rows now if they are of the old list, for a key pressed before the next frame.
    fn rows_of_new_list(&mut self, lib: &Library) {
        if self.packing.of_old_list {
            self.ensure_rows(lib);
        }
    }

    pub(crate) fn step_selection(&mut self, lib: &Library, delta: isize) {
        self.rows_of_new_list(lib);
        let n = self.rows.order.len();
        if n == 0 || self.select_in_view(lib) {
            return;
        }
        let pos = self.selected.and_then(|i| self.rows.position(i)).unwrap_or(0);
        let next = (pos as isize + delta).clamp(0, n as isize - 1) as usize;
        self.select(self.rows.order[next]);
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
        let Some(cur) = self.selected.or_else(|| self.rows.order.first().copied()) else { return };
        let next = self.rows.vertical_clamped(cur, rows);
        let (Some(from), Some(to)) = (self.rows.row_of(cur), self.rows.row_of(next)) else {
            self.select(next);
            return;
        };
        let h = self.cell_w.max(1.0);
        let view = match f32::from(self.list.viewport_bounds().size.height) {
            v if v > 0.0 => v,
            _ => self.grid_h,
        };
        let max_top = (self.rows.rows.len() as f32 * h - view).max(0.0);
        let top = (self.scroll_top() + (to as f32 - from as f32) * h).clamp(0.0, max_top);
        let (item_ix, offset) = grid::row_offset(top, h);
        self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
        self.select(next);
    }

    /// Selects the first (`last` false) or last tile.
    pub(crate) fn select_end(&mut self, lib: &Library, last: bool) {
        self.rows_of_new_list(lib);
        let end = if last { self.rows.order.last() } else { self.rows.order.first() };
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
        self.packing.anchor = self.anchor_at(theme::GRID_PAD, 0.0).or(self.packing.anchor);
        self.justified = !self.justified;
        self.pack_again();
        self.read_shapes(base, cx);
        cx.notify();
    }

    /// Counts the sidebar's files under the orientation filter anew.
    pub(crate) fn count_narrowed(&mut self, base: &mut crate::app::Base) {
        self.narrowed = base.lib.narrowed(self.kind, self.orientation);
        self.count_tags(&base.lib);
        self.list_scenes(base);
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
            && self.justified
        {
            self.reflow_soon(cx);
        }
        // One not used was asked for before the library was replaced, and its number is old.
        if used {
            base.window.backdrop_may_be_made(&base.lib, i);
        }
        (used, old)
    }
}

impl Rosier {
    /// Lists the grid's files again where only their order or a few of them
    /// changed, keeping the tile at the top left in place.
    ///
    /// For dates taken that were read, a video's place saved, or one dropped
    /// from Continue.
    pub(crate) fn reshow(&mut self) {
        self.browser.anchor_top_left();
        self.recompute_shown();
    }

    /// Recomputes which files the grid shows from scope, kind and sort.
    pub(crate) fn recompute_shown(&mut self) {
        self.boards.library_changed();
        #[cfg(test)]
        {
            self.base.test_recomputed += 1;
        }
        let (scope, subfolders) = (&self.browser.scope, self.browser.subfolders);
        let filter = (self.browser.kind, self.browser.orientation);
        self.browser.shown = self.base.lib.shown_matching(
            scope,
            subfolders,
            filter,
            self.browser.sort,
            self.browser.sort_dir,
            &self.browser.query,
        );
        self.browser.count_narrowed(&mut self.base);
        self.browser.stacks = crate::stacks::fold(&self.base.lib, &mut self.browser.shown, &self.base.settings);
        // None is picked that is not seen. One that went under another's tile is that one.
        if !self.browser.picks.files.is_empty() || self.browser.picks.from.is_some() {
            let shown: std::collections::HashSet<EntryIx> = self.browser.shown.iter().copied().collect();
            let tile = |p: &Path| {
                let i = self.base.lib.find(p).map(|i| self.browser.stacks.tile_of(i)).filter(|i| shown.contains(i))?;
                self.base.lib.path(i).map(Path::to_path_buf)
            };
            let picked = self.browser.picks.files.iter().filter_map(|p| tile(p)).collect();
            let from = self.browser.picks.from.as_deref().and_then(tile);
            self.browser.picks = super::picks::Picks { files: picked, from };
        }
        // One that went under another's tile, as dates taken came in.
        self.browser.follow_stacks();
    }

    /// Handles the search box having changed or let the keys go.
    pub(crate) fn on_search(&mut self, ev: &crate::search::SearchEvent, cx: &mut Context<Self>) {
        use crate::query::Query;
        use crate::search::SearchEvent;
        match ev {
            SearchEvent::Changed => {
                self.browser.keeping.choose_none();
                let query = Query::new(&self.browser.search.read(cx).text(), self.base.settings.search_prompts);
                if query == self.browser.query {
                    // It finds the same, but may no longer do so once prompts are searched.
                    return self.browser.look_for(query);
                }
                self.browser.look_for(query);
                self.browser.read_prompts(&mut self.base, cx);
                self.recompute_shown();
                self.browser.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) });
                self.browser.deselect();
                self.browser.pick_no_tiles();
            }
            // After Enter or Down the first match takes the selection, so
            // the arrows and Enter go on from there.
            SearchEvent::Confirm => {
                let chosen = self.browser.keeping.cursor.and_then(|k| self.base.lib.searches().get(k));
                let chosen = chosen.filter(|_| self.browser.keeping.open).map(|s| s.name.clone());
                self.browser.keeping.close();
                if let Some(name) = chosen {
                    self.browser.keeping.next = Some(super::saved::Next::Run(name));
                    return cx.notify();
                }
                self.browser.put_frame(self.browser.shown.first().copied(), true);
                // The keys go to the tiles, also when the box was clicked
                // while the sidebar had them.
                self.browser.sidebar.give_keys_back();
            }
            SearchEvent::Leave => {
                self.browser.sidebar.give_keys_back();
                self.browser.keeping.close();
            }
            SearchEvent::Step(down) => self.browser.step_searches(&self.base.lib, *down, cx),
            SearchEvent::Keep => self.browser.keeping.next = Some(super::saved::Next::Keep),
            SearchEvent::Enter => self.browser.sidebar.give_keys_back(),
        }
        cx.notify();
    }

    pub(crate) fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        // Also when it is shown already, so a folder dropped again opens the
        // sidebar folders above it if they were closed since.
        if let Scope::Folder(dir) = &scope {
            self.browser.reveal_folder(&self.base.lib, dir);
        }
        // A row clicked while the sidebar has the keys takes the cursor.
        if self.browser.sidebar.cursor.is_some() {
            self.browser.sidebar.put_cursor(scope.clone());
            self.settle_side_cursor();
        }
        if self.browser.scope != scope {
            if self.browser.scope == Scope::Boards {
                self.boards.leave_board_list(cx);
            }
            self.browser.list(scope);
            self.browser.list_subfolders(Subfolders::Included);
            if !self.base.saver.private() {
                self.base.saver.forget_public_scope();
            }
            // Files hidden or shown again on the last list leave it now.
            self.base.lib.settle_hidden();
            self.panes_leave_out_hidden(cx);
            self.recompute_shown();
            // The month was the last list's.
            self.browser.month_shown = (None, None);
            self.browser.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) });
            self.browser.deselect();
            self.browser.pick_no_tiles();
        }
        cx.notify();
    }

    /// Lists the files again after the kind or orientation filter changed.
    pub(crate) fn filters_changed(&mut self, cx: &mut Context<Self>) {
        self.recompute_shown();
        self.browser.select_only_shown();
        // A list with nothing left in it goes from the sidebar.
        self.settle_side_cursor();
        self.browser.read_sizes(&mut self.base, cx);
        self.browser.read_shapes(&mut self.base, cx);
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
            let next = self.browser.shown.get(k.min(self.browser.shown.len().saturating_sub(1))).copied();
            self.browser.start_on(next);
        }
    }

    /// Does so once the setting was changed, and writes it down.
    pub(crate) fn apply_memory(&mut self, cx: &mut Context<Self>) {
        self.base.pictures.tell_memory(&self.base.settings);
        self.take_thumbs(None, cx);
        for ix in 0..self.viewer.split() {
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
            gone.extend(self.viewer.clear_ready());
        }
        drop_images(gone, cx);
        any
    }
}

impl crate::app::Browser {
    /// Lets go of a selected tile that the filters have left out. Enter opened it all the same.
    fn select_only_shown(&mut self) {
        self.selected.take_if(|i| !self.shown.contains(i));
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

    pub(crate) fn select(&mut self, i: EntryIx) {
        self.selected = Some(i);
        self.selected_first = false;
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
        let Some(row) = self.rows.row_of(i).filter(|_| !self.packing.of_old_list) else { return };
        let h = self.cell_w.max(1.0);
        let top = self.scroll_top();
        let view = f32::from(self.list.viewport_bounds().size.height);
        let view = if view > 0.0 { view } else { self.grid_h };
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
            _ => self.grid_h,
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

    fn move_rows(&mut self, rows: isize) {
        let Some(cur) = self.selected.or_else(|| self.rows.order.first().copied()) else { return };
        let next = self.rows.vertical_clamped(cur, rows);
        self.select(next);
    }

    pub(crate) fn page_rows(&self) -> usize {
        ((self.grid_h / self.cell_w.max(1.0)).floor() as usize).max(1)
    }
}
