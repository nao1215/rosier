//! The library browser, with its sidebar, toolbar, grid of tiles and status
//! bar.

use gpui::{AnyElement, Context, Div, Window, div, img, list, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::entries::EntryIx;
use crate::i18n::{t, tf};
use crate::jobs;
use crate::library::{Library, ListOf, Scope, SortBy};
use crate::pictures::Pictures;
use crate::ui::{DrawnAs, button, icon, segment, segmented};
use crate::ui_scrollbar::Bar;
use crate::viewer::Viewer;
use crate::{grid, theme};

mod filter;
mod saved;
mod sidebar;
mod status;
mod tags;
mod tile;

pub(crate) use tags::tag_list;
pub(crate) use tile::tile_badge;

/// The row the search box takes above the tiles when rosier draws no title
/// bar, which is its 8 px margin and its 26 px height (`search.rs`).
const SEARCH_ROW_H: f32 = 34.0;

impl Viewer {
    /// With picture in picture open, the files clicked here go to one of its panes.
    /// This picks which.
    fn pip_banner(&self, cx: &mut Context<Rosier>) -> Option<gpui::Div> {
        self.pip.is_open().then(|| {
            banner(Icon::Pip, t("grid.pip_banner").into()).border_b_1().border_color(theme::line()).child(
                segmented().children((0..self.panes.len()).map(|k| {
                    segment(("pip-target", k), self.panes.focused() == k)
                        .h(px(22.0))
                        .child((k + 1).to_string())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.viewer.aim_pip(&mut this.base.tagging, &mut this.base.window, k, cx);
                        }))
                })),
            )
        })
    }

    /// Says that the file clicked next goes to a pane, and offers the way back.
    fn pick_banner(&self, cx: &mut Context<Rosier>) -> Option<gpui::Div> {
        self.picking_for().map(|ix| {
            banner(Icon::Split4, tf("grid.pick_banner", &[("n", (ix + 1).to_string())])).child(
                button("pick-cancel")
                    .child(t("grid.pick_cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.go_split(cx))),
            )
        })
    }
}

impl crate::browser::Grid {
    /// The year and month of the topmost tiles beside the scrollbar's thumb, in
    /// a list sorted by date. It shows while the grid is scrolled and a moment
    /// longer.
    fn month_label(&mut self, lib: &Library, sort: SortBy, cx: &mut Context<Rosier>) -> Option<AnyElement> {
        const STAYS: std::time::Duration = std::time::Duration::from_millis(900);
        const H: f32 = 32.0;
        let row_h = self.cell_w.max(1.0);
        let top = self.scroll_top();
        // More of a row on screen than not is the topmost.
        let last = self.rows.rows.len().checked_sub(1)?;
        let row = &self.rows.rows[((top / row_h).round() as usize).min(last)];
        let at = lib.dated(*row.first()?, sort)?;
        let (before, since) = self.month_shown;
        let moved = before.is_some_and(|b| (b - top).abs() > 0.5);
        self.month_shown.0 = Some(top);
        if moved {
            let now = std::time::Instant::now();
            self.month_shown.1 = Some(now);
            // One timer for a scroll, however many frames it takes.
            if since.is_none() {
                // Again in what is left of it since the last move.
                jobs::repeat(cx, STAYS, |this: &mut Rosier, cx| {
                    let held = this.shell.bars.held(Bar::Library).is_some();
                    let since = this.browser.grid.month_shown.1?.elapsed();
                    let left = if held { STAYS } else { STAYS.saturating_sub(since) };
                    if left.is_zero() {
                        this.browser.grid.month_shown.1 = None;
                        cx.notify();
                        return None;
                    }
                    Some(left)
                });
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
}

impl crate::browser::saved::SearchBox {
    /// The search box, with the searches kept under it.
    pub(crate) fn render(&self, lib: &Library, listing: &ListOf, cx: &mut Context<Rosier>) -> AnyElement {
        div().relative().child(self.input.clone()).children(self.list(lib, listing, cx)).into_any_element()
    }
}

impl crate::window::MainWindow {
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
                self.backdrop_image()
                    .cloned()
                    .map(|a| img(a).absolute().top_0().left_0().size_full().object_fit(gpui::ObjectFit::Fill)),
            )
            .child(div().absolute().top_0().left_0().size_full().bg(theme::backdrop_scrim()))
    }
}

impl crate::browser::tiles::Grid {
    /// Queues thumbnails for the rows past the screen, nearest first.
    ///
    /// At rest that is two screens below and one above. While the grid moves it
    /// is every row the budget has room for, on the way it goes. With Page Down
    /// held, a page shows for two frames, and one asked for once it was on
    /// screen came too late for either.
    ///
    /// The list draws its overdraw rows only on its first frame after a
    /// rebuild, so they cannot be relied on to ask for them.
    pub(crate) fn want_rows_ahead(&mut self, pictures: &mut Pictures) {
        let h = self.cell_w.max(1.0);
        let n = self.rows.rows.len();
        let top = self.scroll_top();
        let moving = self.motion.at(top);
        // Tiles on screen still waiting come first: made alongside them,
        // the rows ahead slowed a folder's first screen by a tenth.
        if n == 0 || moving.is_none() && !pictures.grid().wanted.is_empty() {
            return;
        }
        let page = self.page_rows();
        let first = ((top / h).floor() as usize).min(n - 1);
        let last = (((top + self.height) / h).ceil() as usize).min(n);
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
                if !pictures.want_ahead(i) {
                    return;
                }
            }
        }
    }
}

impl Rosier {
    pub(crate) fn render_browse(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.lay_out_grid(window);
        self.load_after_drawing(window, cx);
        // Rows drawn this frame say which tiles are on screen.
        self.base.pictures.begin_grid_frame();

        let grid = match self.browser.listing.scope {
            Scope::Boards => self.render_board_list(cx),
            Scope::Scenes => self.browser.render_scene_list(&mut self.base, cx),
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
            .children(self.viewer.pip_banner(cx))
            .children(self.viewer.pick_banner(cx))
            // Without a title bar of rosier's (a Linux desktop draws it, or
            // full screen) the search box sits at the panel's top right.
            .when(self.base.window.titlebar_h() == 0.0, |d| {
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
                        .child(
                            div()
                                .w(px(theme::SEARCH_W))
                                .min_w(px(120.0))
                                .flex_shrink_1()
                                .child(self.browser.search.render(&self.base.lib, &self.browser.listing, cx)),
                        ),
                )
            })
            .child(grid)
            .child(self.browser.render_status(
                &self.base.lib,
                &self.base.settings,
                &self.base.record,
                &self.base.tagging,
                &self.base.ingest,
                &self.base.input,
                &self.base.pictures,
                cx,
            ));

        let library = div().relative().flex_1().min_w_0().h_full().child(
            div()
                .relative()
                .size_full()
                .flex()
                .flex_row()
                .gap(px(theme::GUTTER))
                .p(px(theme::GUTTER))
                .when(self.browser.sidebar.is_drawn(), |d| d.child(self.render_sidebar(cx)))
                .child(div().flex_grow_1().min_w_0().h_full().flex().flex_col().child(grid_panel))
                .when(self.browser.sidebar.is_drawn(), |d| d.child(self.browser.sidebar.render_edge(cx))),
        );
        div()
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .child(library)
            .children(crate::boards::dock(&self.boards, cx))
            .into_any_element()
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
        let (side, board) = (self.browser.sidebar.visible, self.boards.stand.is_open());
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
                    this.browser.sidebar.toggle();
                    cx.notify();
                })),
            )
            // In a window of its own the board is nothing of this one.
            .when(!self.boards.stand.has_window() && self.base.settings.features().boards().is_some(), |d| {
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

    /// Fits the columns, or the rows, and the thumbnails' size to the window.
    fn lay_out_grid(&mut self, window: &Window) {
        let vp = window.viewport_size();
        // The board beside it leaves the library room for a column or two.
        let all_w = f32::from(vp.width);
        let library_w = all_w - self.boards.stand.lay_out_dock(all_w);
        self.browser.sidebar.shown_width = theme::sidebar_fit(self.browser.sidebar.width, library_w);
        // In a small window the board and the sidebar left no tile in view.
        let left = library_w - self.browser.sidebar.shown_width - 3.0 * theme::GUTTER - 2.0 * theme::GRID_PAD;
        self.browser.sidebar.gives_way = self.boards.stand.is_beside_library() && left < 120.0;
        let side_w =
            if self.browser.sidebar.is_drawn() { self.browser.sidebar.shown_width + theme::GUTTER } else { 0.0 };
        let main_w = library_w - side_w - 2.0 * theme::GUTTER;
        let avail = (main_w - 2.0 * theme::GRID_PAD).max(120.0);
        let (cols, cell_w) = grid::columns(avail, self.browser.grid.tile_size, theme::TILE_GAP);
        let dragged = self.browser.sidebar.drag.is_some() || self.boards.stand.is_being_sized();
        if dragged && !self.browser.grid.justified && cols != self.browser.grid.cols {
            self.browser.grid.anchor_top_left();
        }
        (self.browser.grid.cols, self.browser.grid.cell_w) = (cols, cell_w);
        self.browser.grid.width = avail + theme::TILE_GAP;
        if self.browser.grid.justified {
            // Rows as tall as the slider's tile; their widths follow the
            // pictures.
            self.browser.grid.cell_w = (self.browser.grid.tile_size + theme::TILE_GAP).round();
        }
        // Without a title bar of rosier's the search box takes a row above
        // the tiles.
        let search_row = if self.base.window.titlebar_h() == 0.0 { SEARCH_ROW_H } else { 0.0 };
        self.browser.grid.height = f32::from(vp.height)
            - self.base.window.titlebar_h()
            - 2.0 * theme::GUTTER
            - theme::STATUS_H
            - 16.0
            - search_row;
        // Thumbnails at least as sharp as the tiles they fill.
        let side = crate::thumb::side_for(self.browser.grid.cell_w * window.scale_factor());
        // Justified tiles want the whole picture, not its middle square.
        let side = if self.browser.grid.justified { side | crate::thumb::WHOLE } else { side };
        self.base.pictures.set_side(side);
        self.browser.ensure_rows(&self.base.lib);
    }

    /// Has what the tiles drawn now still need read once the frame is done. Their
    /// rows are laid out after `render_browse` returns.
    fn load_after_drawing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vp = window.viewport_size();
        let scale = window.scale_factor();
        let backdrop_size = rosier_media::glass::target_size(
            // Sized to the library under the title bar; stretched over both.
            (f32::from(vp.width) * scale, (f32::from(vp.height) - self.base.window.titlebar_h()).max(1.0) * scale),
            (4096, 4096),
        );
        cx.defer_in(window, move |this, _, cx| {
            if std::mem::take(&mut this.browser.grid.reveal_again)
                && let Some(i) = this.browser.tiles.selected
            {
                this.browser.grid.reveal(i);
                cx.notify();
            }
            // A tile scrolled out of sight gets no pointer-leave: a video
            // playing or a book flipping there stops here.
            let off = |i: Option<EntryIx>| i.is_some_and(|i| !this.base.pictures.grid().visible.contains(&i));
            if off(this.browser.plays.pointed.tile) || off(this.browser.plays.pointed.play.as_ref().map(|tp| tp.entry))
            {
                this.browser
                    .tile_player(
                        &this.base.lib,
                        &this.base.settings,
                        &this.base.nav,
                        &this.base.window,
                        &this.base.pictures,
                    )
                    .hover(None, (0, 0), cx);
            }
            this.browser
                .tile_player(
                    &this.base.lib,
                    &this.base.settings,
                    &this.base.nav,
                    &this.base.window,
                    &this.base.pictures,
                )
                .drawn(cx);
            this.browser.grid.want_rows_ahead(&mut this.base.pictures);
            this.base.pictures.flush_wanted(&this.base.lib, this.base.record.private());
            this.base.ingest.count_pages(
                &this.base.lib,
                this.base.record.private(),
                &this.base.pictures,
                &this.base.home,
                cx,
            );
            this.browser.update_backdrop(&mut this.base, backdrop_size, cx);
        });
    }

    /// The tiles, with their scrollbar and the month scrolled to.
    fn render_grid(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        if self.base.ingest.is_loaded()
            && self.browser.tiles.shown.is_empty()
            && !self.base.ingest.is_reading(self.base.record.reads_library())
        {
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
                    list(self.browser.grid.list.clone(), move |ix, _window, app| {
                        let row = view.update(app, |this, cx| this.render_row(ix, cx));
                        row.unwrap_or_else(|_| div().into_any_element())
                    })
                    .flex_grow_1(),
                )
                .children(self.scrollbar(cx))
                .children(self.browser.grid.month_label(&self.base.lib, self.browser.listing.sort, cx))
                .child(resizes_tiles(cx))
                .into_any_element()
        }
    }

    /// The scrollbar on the grid's right edge.
    ///
    /// Rows all have the same height, so the position is computed from the row
    /// count instead of the list's measured (partial) heights.
    fn scrollbar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row_h = self.browser.grid.cell_w.max(1.0);
        let content = self.browser.grid.rows.rows.len() as f32 * row_h;
        let view = f32::from(self.browser.grid.list.viewport_bounds().size.height);
        // Nothing to scroll: no scrollbar (the track's height is not known
        // yet, so any will do here).
        grid::Scrollbar::new(1.0, view, content, 0.0)?;
        let top = self.browser.grid.scroll_top();
        let list = self.browser.grid.list.clone();
        let bar = self.shell.bars.draw(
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

    /// Draws grid row `ix` and queues thumbnails for its tiles. The list
    /// calls this for rows on screen and, on its first frame, in the
    /// overdraw band.
    fn render_row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(items) = self.browser.grid.rows.rows.get(ix) else { return div().into_any_element() };
        for &i in items {
            self.base.pictures.saw(i);
        }
        let tiles = items.iter().map(|&i| self.tile(i, cx));
        div().flex().flex_row().px(px(theme::GRID_PAD)).pb(px(theme::TILE_GAP)).children(tiles).into_any_element()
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

impl crate::browser::sidebar::Sidebar {
    /// Whether the sidebar is there, which the board beside the library may leave no room for.
    pub(crate) fn is_drawn(&self) -> bool {
        self.visible && !self.gives_way
    }
}

/// Hears Ctrl + wheel and a pinch over the tiles, which resize them. In the
/// capture phase, so the list does not scroll at the same time.
fn resizes_tiles(cx: &Context<Rosier>) -> impl IntoElement + use<> {
    let zoom_view = cx.entity().downgrade();
    gpui::canvas(
        // Hears nothing under a dialog or a menu, which lie over it.
        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
        move |bounds, hitbox: gpui::Hitbox, window, _| {
            // Around the tile under the pointer: it stays put.
            let resize = move |factor: f32, at: gpui::Point<gpui::Pixels>, app: &mut gpui::App| {
                let _ = zoom_view.update(app, |this, cx| {
                    this.browser.grid.resize_tiles(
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
                    resize_by_pinch(crate::viewer::ui::pinch_factor(ev.delta), ev.position, app);
                }
            });
            window.on_mouse_event(move |ev: &gpui::ScrollEvent, phase, window, app| {
                if phase != gpui::DispatchPhase::Capture
                    || !crate::keys::shortcut(&ev.modifiers)
                    || !hitbox.should_handle_scroll(window)
                {
                    return;
                }
                if let Some(factor) = crate::viewer::ui::wheel_factor(1.08, &ev.delta) {
                    resize(factor, ev.position, app);
                }
            });
        },
    )
    .absolute()
    .size_full()
}
