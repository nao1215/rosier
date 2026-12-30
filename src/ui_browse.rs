//! The library browser, with its sidebar, toolbar, grid of tiles and status
//! bar.

use std::path::Path;

use gpui::{AnyElement, Context, Div, Window, div, img, list, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::library::Scope;
use crate::ui::{DrawnAs, button, icon, segment, segmented};
use crate::ui_scrollbar::Bar;
use crate::{grid, theme};

mod status;
mod tile;

pub(crate) use tile::tile_badge;

/// The most the search box is wide.
pub(crate) const SEARCH_W: f32 = 240.0;
/// The row the search box takes above the tiles when rosier draws no title
/// bar, which is its 8 px margin and its 26 px height (`search.rs`).
/// The least width of the board beside the library, and of the library then.
const DOCK_MIN: f32 = 400.0;
const LIBRARY_MIN: f32 = 420.0;
const SEARCH_ROW_H: f32 = 34.0;

impl Rosier {
    /// The library's backdrop, which is the stage and on it the
    /// selection blurred to a wash of its colors under a scrim.
    ///
    /// It fills the window, title bar included, and the glass panels float over
    /// it.
    pub(crate) fn browse_backdrop(&self) -> Div {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(theme::stage())
            .children(
                self.backdrop
                    .image
                    .clone()
                    .map(|a| img(a).absolute().top_0().left_0().size_full().object_fit(gpui::ObjectFit::Fill)),
            )
            .child(div().absolute().top_0().left_0().size_full().bg(theme::backdrop_scrim()))
    }

    /// The search box, with the searches kept under it.
    pub(crate) fn search_box(&self, cx: &mut Context<Self>) -> AnyElement {
        div().relative().child(self.search.clone()).children(self.searches_kept(cx)).into_any_element()
    }

    pub(crate) fn render_browse(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.lay_out_grid(window, cx);
        self.load_after_drawing(window, cx);
        // Rows drawn this frame say which tiles are on screen.
        self.thumbs.begin_frame();

        let grid = match self.scope {
            Scope::Boards => self.render_board_list(cx),
            Scope::Scenes => self.render_scene_list(cx),
            _ => self.render_grid(cx),
        };
        let grid_panel = div()
            .flex_grow_1()
            .min_h_0()
            .flex()
            .flex_col()
            .rounded(px(theme::R_PANEL))
            .bg(theme::glass_deep())
            .border_1()
            .border_color(theme::glass_edge())
            .overflow_hidden()
            .children(self.pip_banner(cx))
            .children(self.pick_banner(cx))
            // Without a title bar of rosier's (a Linux desktop draws it, or
            // full screen) the search box sits at the panel's top right.
            .when(self.titlebar_h == 0.0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .items_center()
                        .gap_2()
                        .h(px(SEARCH_ROW_H))
                        .px(px(theme::GRID_PAD))
                        .pt_2()
                        .child(self.panel_buttons(cx))
                        .child(div().w(px(SEARCH_W)).min_w(px(120.0)).flex_shrink_1().child(self.search_box(cx))),
                )
            })
            .child(grid)
            .child(self.render_status(cx));

        let library = div().relative().flex_1().min_w_0().h_full().child(
            div()
                .relative()
                .size_full()
                .flex()
                .flex_row()
                .gap(px(theme::GUTTER))
                .p(px(theme::GUTTER))
                .when(self.sidebar_drawn(), |d| d.child(self.render_sidebar(cx)))
                .child(div().flex_grow_1().min_w_0().h_full().flex().flex_col().child(grid_panel))
                .when(self.sidebar_drawn(), |d| d.child(self.render_sidebar_edge(cx))),
        );
        div()
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .child(library)
            .children(self.boards.dock.clone().map(|board| {
                div()
                    .relative()
                    .flex_none()
                    .w(px(self.boards.dock_shown))
                    .h_full()
                    .border_l_1()
                    .border_color(theme::line())
                    .child(board)
                    .child(self.dock_edge(cx))
            }))
            .into_any_element()
    }

    /// The left edge of the board beside the library, which is dragged to size it.
    fn dock_edge(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.entity().downgrade();
        let follow = gpui::canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                crate::ui_controls::follow_drag(
                    window,
                    view,
                    |this| this.boards.dock_drag.is_some(),
                    |this, at, _| {
                        if let Some((from_x, from_w)) = this.boards.dock_drag {
                            this.boards.dock_w = (from_w - f32::from(at.x) + from_x).max(DOCK_MIN);
                        }
                    },
                    |this, _| {
                        this.boards.dock_drag = None;
                        // As wide as it could be drawn.
                        this.boards.dock_w = this.boards.dock_shown;
                    },
                );
            },
        );
        div()
            .absolute()
            .top_0()
            .left(px(-3.0))
            .w(px(6.0))
            .h_full()
            .cursor(gpui::CursorStyle::ResizeColumn)
            .occlude()
            .child(follow.absolute().size_full())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.boards.dock_drag = Some((f32::from(ev.position.x), this.boards.dock_shown));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    /// The buttons that show the sidebar and the board or put them away, at the right of
    /// the title bar. Which side is filled says which it is.
    pub(crate) fn panel_buttons(&self, cx: &mut Context<Self>) -> Div {
        let one = |id: &'static str, ic: Icon, hint: String| {
            crate::ui::round_button(id, 26.0)
                .tooltip(crate::ui::tip(hint))
                .hover(|s| s.bg(theme::raised_hover()))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(ic, 16.0, theme::text_dim()))
        };
        let (side, board) = (self.sidebar.visible, self.board_open());
        div()
            .flex()
            .flex_row()
            .flex_none()
            .gap_1()
            .child(
                one(
                    "sidebar-toggle",
                    if side { Icon::PanelLeft } else { Icon::PanelLeftOff },
                    t("help.sidebar").to_string(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sidebar.visible = !this.sidebar.visible;
                    cx.notify();
                })),
            )
            // In a window of its own the board is nothing of this one.
            .when(self.boards.window.is_none(), |d| {
                d.child(
                    one(
                        "board-open",
                        if board { Icon::PanelRight } else { Icon::PanelRightOff },
                        format!("{} (G)", t("board.title")),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_board(cx))),
                )
            })
    }

    /// Whether the sidebar is there, which the board beside the library may leave no room for.
    pub(crate) fn sidebar_drawn(&self) -> bool {
        self.sidebar.visible && !self.sidebar.gives_way
    }

    /// Fits the columns, or the rows, and the thumbnails' size to the window.
    fn lay_out_grid(&mut self, window: &Window, cx: &mut Context<Self>) {
        let vp = window.viewport_size();
        // The board beside it leaves the library room for a column or two.
        let all_w = f32::from(vp.width);
        let asked = if self.boards.dock_w > 0.0 { self.boards.dock_w } else { all_w * 0.45 };
        self.boards.dock_shown = asked.clamp(DOCK_MIN, (all_w - LIBRARY_MIN).max(DOCK_MIN));
        let library_w = if self.boards.dock.is_some() { all_w - self.boards.dock_shown } else { all_w };
        self.sidebar.shown_width = theme::sidebar_fit(self.sidebar.width, library_w);
        // In a small window the board and the sidebar left no tile in view.
        let left = library_w - self.sidebar.shown_width - 3.0 * theme::GUTTER - 2.0 * theme::GRID_PAD;
        self.sidebar.gives_way = self.boards.dock.is_some() && left < 120.0;
        let side_w = if self.sidebar_drawn() { self.sidebar.shown_width + theme::GUTTER } else { 0.0 };
        let main_w = library_w - side_w - 2.0 * theme::GUTTER;
        let avail = (main_w - 2.0 * theme::GRID_PAD).max(120.0);
        let (cols, cell_w) = grid::columns(avail, self.tile_size, theme::TILE_GAP);
        let dragged = self.sidebar.drag.is_some() || self.boards.dock_drag.is_some();
        if dragged && !self.justified && cols != self.cols {
            self.anchor_top_left();
        }
        (self.cols, self.cell_w) = (cols, cell_w);
        self.grid_w = avail + theme::TILE_GAP;
        if self.justified {
            // Rows as tall as the slider's tile; their widths follow the
            // pictures.
            self.cell_w = (self.tile_size + theme::TILE_GAP).round();
        }
        // Without a title bar of rosier's the search box takes a row above
        // the tiles.
        let search_row = if self.titlebar_h == 0.0 { SEARCH_ROW_H } else { 0.0 };
        self.grid_h =
            f32::from(vp.height) - self.titlebar_h - 2.0 * theme::GUTTER - theme::STATUS_H - 16.0 - search_row;
        // Thumbnails at least as sharp as the tiles they fill.
        let side = crate::thumb::side_for(self.cell_w * window.scale_factor());
        // Justified tiles want the whole picture, not its middle square.
        let side = if self.justified { side | crate::thumb::WHOLE } else { side };
        self.set_thumb_side(side, cx);
        self.ensure_rows();
    }

    /// Has what the tiles drawn now still need read once the frame is done. Their
    /// rows are laid out after `render_browse` returns.
    fn load_after_drawing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vp = window.viewport_size();
        let scale = window.scale_factor();
        let backdrop_size = crate::glass::target_size(
            // Sized to the library under the title bar; stretched over both.
            (f32::from(vp.width) * scale, (f32::from(vp.height) - self.titlebar_h).max(1.0) * scale),
            (4096, 4096),
        );
        cx.defer_in(window, move |this, _, cx| {
            if std::mem::take(&mut this.reveal_again)
                && let Some(i) = this.selected
            {
                this.reveal(i);
                cx.notify();
            }
            // A tile scrolled out of sight gets no pointer-leave: a video
            // playing or a book flipping there stops here.
            let off = |i: Option<usize>| i.is_some_and(|i| !this.thumbs.visible.contains(&i));
            if off(this.pointed.tile) || off(this.pointed.play.as_ref().map(|tp| tp.entry)) {
                this.hover_tile(None, (0, 0), cx);
            }
            this.tiles_drawn(cx);
            this.want_rows_ahead();
            this.flush_wanted();
            this.count_pages(cx);
            this.update_backdrop(backdrop_size, cx);
        });
    }

    /// The tiles, with their scrollbar and the month scrolled to.
    fn render_grid(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        if self.loaded && self.shown.is_empty() && !self.indexing {
            div()
                .flex_grow_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme::text_faint())
                .child(t("grid.empty"))
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_grow_1()
                .flex()
                .flex_col()
                // Inset from the panel's rounded corners: gpui clips to the
                // rectangle, so tiles must not reach into the corners.
                .pt(px(8.0))
                .pb(px(4.0))
                .child(
                    list(self.list.clone(), move |ix, _window, app| {
                        let row = view.update(app, |this, cx| this.render_row(ix, cx));
                        row.unwrap_or_else(|_| div().into_any_element())
                    })
                    .flex_grow_1(),
                )
                .children(self.scrollbar(cx))
                .children(self.month_label(cx))
                .child(self.resizes_tiles(cx))
                .into_any_element()
        }
    }

    /// Hears Ctrl + wheel and a pinch over the tiles, which resize them. In the
    /// capture phase, so the list does not scroll at the same time.
    fn resizes_tiles(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let zoom_view = cx.entity().downgrade();
        gpui::canvas(
            // Hears nothing under a dialog or a menu, which lie over it.
            |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
            move |bounds, hitbox: gpui::Hitbox, window, _| {
                // Around the tile under the pointer: it stays put.
                let resize = move |factor: f32, at: gpui::Point<gpui::Pixels>, app: &mut gpui::App| {
                    let _ = zoom_view.update(app, |this, cx| {
                        this.resize_tiles(
                            factor,
                            f32::from(at.x - bounds.origin.x) - theme::GRID_PAD,
                            f32::from(at.y - bounds.origin.y),
                        );
                        cx.notify();
                    });
                    app.stop_propagation();
                };
                let resize_by_pinch = resize.clone();
                let pinched = hitbox.clone();
                window.on_mouse_event(move |ev: &gpui::PinchEvent, phase, window, app| {
                    if phase == gpui::DispatchPhase::Capture && pinched.should_handle_scroll(window) {
                        resize_by_pinch(crate::ui_split::pinch_factor(ev.delta), ev.position, app);
                    }
                });
                window.on_mouse_event(move |ev: &gpui::ScrollEvent, phase, window, app| {
                    if phase != gpui::DispatchPhase::Capture
                        || !crate::keys::shortcut(&ev.modifiers)
                        || !hitbox.should_handle_scroll(window)
                    {
                        return;
                    }
                    if let Some(factor) = crate::ui_split::wheel_factor(1.08, &ev.delta) {
                        resize(factor, ev.position, app);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// With picture in picture open, the files clicked here go to one of its panes.
    /// This picks which.
    fn pip_banner(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.pip.is_some().then(|| {
            banner(Icon::Pip, t("grid.pip_banner").into()).border_b_1().border_color(theme::line()).child(
                segmented().children((0..self.panes.len()).map(|k| {
                    segment(("pip-target", k), self.focused == k)
                        .h(px(22.0))
                        .child((k + 1).to_string())
                        .on_click(cx.listener(move |this, _, _, cx| this.aim_pip(k, cx)))
                })),
            )
        })
    }

    /// Says that the file clicked next goes to a pane, and offers the way back.
    fn pick_banner(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.picking_for.map(|ix| {
            banner(Icon::Split4, tf("grid.pick_banner", &[("n", (ix + 1).to_string())])).child(
                button("pick-cancel")
                    .child(t("grid.pick_cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.go_split(cx))),
            )
        })
    }

    /// The scrollbar on the grid's right edge.
    ///
    /// Rows all have the same height, so the position is computed from the row
    /// count instead of the list's measured (partial) heights.
    fn scrollbar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row_h = self.cell_w.max(1.0);
        let content = self.rows.rows.len() as f32 * row_h;
        let view = f32::from(self.list.viewport_bounds().size.height);
        // Nothing to scroll: no scrollbar (the track's height is not known
        // yet, so any will do here).
        grid::Scrollbar::new(1.0, view, content, 0.0)?;
        let top = self.scroll_top();
        let list = self.list.clone();
        let bar = self.scrollbar_for(
            Bar::Library,
            move || (view, content, top),
            cx,
            move |top| {
                let (item_ix, offset) = grid::row_offset(top, row_h);
                list.scroll_to(gpui::ListOffset { item_ix, offset_in_item: px(offset) });
            },
        );
        Some(bar.top(px(8.0)).bottom(px(4.0)).right(px(1.0)).into_any_element())
    }

    /// The year and month of the topmost tiles beside the scrollbar's thumb, in
    /// a list sorted by date. It shows while the grid is scrolled and a moment
    /// longer.
    fn month_label(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        const STAYS: std::time::Duration = std::time::Duration::from_millis(900);
        const H: f32 = 32.0;
        let row_h = self.cell_w.max(1.0);
        let top = self.scroll_top();
        // More of a row on screen than not is the topmost.
        let last = self.rows.rows.len().checked_sub(1)?;
        let row = &self.rows.rows[((top / row_h).round() as usize).min(last)];
        let at = self.lib.dated(*row.first()?, self.sort)?;
        let (before, since) = self.month_shown;
        let moved = before.is_some_and(|b| (b - top).abs() > 0.5);
        self.month_shown.0 = Some(top);
        if moved {
            let now = std::time::Instant::now();
            self.month_shown.1 = Some(now);
            // One timer for a scroll, however many frames it takes.
            if since.is_none() {
                cx.spawn(async move |this, cx| {
                    let mut wait = STAYS;
                    loop {
                        cx.background_executor().timer(wait).await;
                        // What is left of it since the last move.
                        let left = this.update(cx, |this, cx| {
                            let held = this.scroll_drag.is_some_and(|(b, _)| b == Bar::Library);
                            let since = this.month_shown.1?.elapsed();
                            let left = if held { STAYS } else { STAYS.saturating_sub(since) };
                            if left.is_zero() {
                                this.month_shown.1 = None;
                                cx.notify();
                                return None;
                            }
                            Some(left)
                        });
                        let Ok(Some(left)) = left else { break };
                        wait = left;
                    }
                })
                .detach();
            }
        }
        self.month_shown.1?;
        let view = f32::from(self.list.viewport_bounds().size.height);
        let laid = grid::Scrollbar::new(view - 12.0, view, self.rows.rows.len() as f32 * row_h, top)?;
        let y = 8.0 + laid.thumb_y + (laid.thumb - H) / 2.0;
        Some(
            div()
                .absolute()
                .top(px(y))
                .right(px(16.0))
                .h(px(H))
                .px_3()
                .flex()
                .items_center()
                .rounded(px(theme::RADIUS))
                .bg(gpui::rgba(0x1c1c21f2))
                .border_1()
                .border_color(theme::glass_edge())
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .text_color(gpui::white())
                .floats_as(|| "month".into())
                .child(crate::i18n::month(at))
                .into_any_element(),
        )
    }

    /// Queues thumbnails for the rows past the screen, nearest first.
    ///
    /// At rest that is two screens below and one above. While the grid moves it
    /// is every row the budget has room for, on the way it goes. With Page Down
    /// held, a page shows for two frames, and one asked for once it was on
    /// screen came too late for either.
    ///
    /// The list draws its overdraw rows only on its first frame after a
    /// rebuild, so they cannot be relied on to ask for them.
    pub(crate) fn want_rows_ahead(&mut self) {
        let h = self.cell_w.max(1.0);
        let n = self.rows.rows.len();
        let top = self.scroll_top();
        let moving = self.grid_motion.at(top);
        // Tiles on screen still waiting come first: made alongside them,
        // the rows ahead slowed a folder's first screen by a tenth.
        if n == 0 || moving.is_none() && !self.thumbs.wanted.is_empty() {
            return;
        }
        let page = self.page_rows();
        let first = ((top / h).floor() as usize).min(n - 1);
        let last = (((top + self.grid_h) / h).ceil() as usize).min(n);
        // The screen's own rows too while it moves. A key may have moved the
        // grid since the frame was drawn, and the page it moved to is then
        // neither among the tiles drawn nor past the screen. Left out, it was
        // let go just before it showed.
        let (screen, down, up) = match moving {
            None => (first..first, 2 * page, page),
            Some(true) => (first..last, n, 0),
            Some(false) => (first..last, 0, n),
        };
        let below = last..(last + down).min(n);
        let above = first.saturating_sub(up)..first;
        for row in screen.chain(below).chain(above.rev()) {
            for &i in &self.rows.rows[row] {
                if !self.thumbs.want_ahead(i) {
                    return;
                }
            }
        }
    }

    /// Draws grid row `ix` and queues thumbnails for its tiles. The list
    /// calls this for rows on screen and, on its first frame, in the
    /// overdraw band.
    fn render_row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(items) = self.rows.rows.get(ix).cloned() else { return div().into_any_element() };
        for &i in &items {
            self.thumbs.saw(i);
        }
        let tiles: Vec<AnyElement> = items.iter().map(|&i| self.tile(i, cx)).collect();
        div().flex().flex_row().px(px(theme::GRID_PAD)).pb(px(theme::TILE_GAP)).children(tiles).into_any_element()
    }

    /// The files of the tiles picked that are shown, in their order.
    pub(crate) fn picked_tiles(&self) -> Vec<std::path::PathBuf> {
        self.picked_shown().into_iter().filter_map(|i| self.lib.path(i)).map(Path::to_path_buf).collect()
    }

    fn picked_shown(&self) -> Vec<usize> {
        let picked = |i: &usize| self.lib.path(*i).is_some_and(|p| self.tiles_picked.contains(p));
        if self.tiles_picked.is_empty() { Vec::new() } else { self.shown.iter().copied().filter(picked).collect() }
    }

    /// The places in the list of the tiles picked.
    #[cfg(test)]
    pub(crate) fn picked_shown_at(&self) -> Vec<usize> {
        let picked = self.picked_shown();
        (0..self.shown.len()).filter(|&k| picked.contains(&self.shown[k])).collect()
    }

    /// The tiles that stars, favorites and the like go to. They are those picked, or
    /// with none the selected one.
    pub(crate) fn tiles_to_mark(&self) -> Vec<usize> {
        let picked = self.picked_shown();
        if picked.is_empty() { self.selected.into_iter().collect() } else { picked }
    }

    /// Makes the tiles picked favorites, or takes them out once all are.
    pub(crate) fn toggle_favorites_picked(&mut self, cx: &mut Context<Self>) {
        let tiles = self.tiles_to_mark();
        let on = !tiles.iter().all(|&i| self.lib.is_favorite(i));
        self.set_favorites(&tiles, on, cx);
    }
}

/// The strip over the grid that says what a click there does now, for the caller
/// to add the way out to.
fn banner(mark: Icon, says: String) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .px(px(theme::GRID_PAD))
        .h(px(40.0))
        .flex_none()
        .bg(theme::accent_soft())
        .text_sm()
        .child(icon(mark, 16.0, theme::accent()))
        .child(div().flex_grow_1().child(says))
}
