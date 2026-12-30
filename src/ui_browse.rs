//! The library browser, with its sidebar, toolbar, grid of tiles and status
//! bar.

use std::path::Path;

use gpui::{
    AnyElement, ClickEvent, Context, Div, HoverListenerMode, SharedString, Window, div, img, list, prelude::*, px,
};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::clock;
use crate::i18n::{human_size, t, tf, thousands};
use crate::library::{Scope, SortBy, Subfolders};
use crate::media::Kind;
use crate::ui::{DrawnAs, button, icon, segment, segmented};
use crate::ui_board::{TileDrag, TileGhost};
use crate::ui_scrollbar::Bar;
use crate::{grid, theme};

/// The most the search box is wide.
pub(crate) const SEARCH_W: f32 = 240.0;
/// The row the search box takes above the tiles when rosier draws no title
/// bar, which is its 8 px margin and its 26 px height (`search.rs`).
/// The least width of the board beside the library, and of the library then.
const DOCK_MIN: f32 = 400.0;
const LIBRARY_MIN: f32 = 420.0;
const SEARCH_ROW_H: f32 = 34.0;
/// The library from this wide on has the size of the tiles beside the actions on those chosen.
const CHOSEN_WITH_SIZE: f32 = 880.0;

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

    /// Where we are, as a quiet breadcrumb: source / folder / subfolder.
    /// A folder above the one shown opens on a click.
    fn status_crumbs(&self, cx: &mut Context<Self>) -> gpui::Div {
        let crumbs: Vec<(String, Option<std::path::PathBuf>)> = match &self.scope {
            Scope::All => vec![(t("side.all").into(), None)],
            Scope::Favorites => vec![(t("side.favorites").into(), None)],
            Scope::Unfinished => vec![(t("side.unfinished").into(), None)],
            Scope::Boards => vec![(t("side.boards").into(), None)],
            Scope::Scenes => vec![(t("side.scenes").into(), None)],
            Scope::Rated => vec![(t("side.rated").into(), None)],
            Scope::Continue => vec![(t("side.continue").into(), None)],
            Scope::Hidden => vec![(t("side.hidden_files").into(), None)],
            Scope::Tag(None) => vec![(t("side.tags").into(), None)],
            Scope::Tag(Some(name)) => vec![(name.clone(), None)],
            Scope::Folder(p) => {
                // By number, only those the sidebar numbers: one it leaves out,
                // as it holds nothing but the next, has none.
                let crumbs = grid::folder_crumbs(p, &self.lib.sources).into_iter();
                let crumbs =
                    crumbs.filter(|(_, path)| path == p || !self.settings.hide_folder_names || self.numbered(path));
                crumbs.map(|(name, path)| (self.folder_alias(&path).unwrap_or(name), Some(path))).collect()
            }
        };
        let last = crumbs.len().saturating_sub(1);
        // The list's name keeps its room (up to 40% of the bar); the words
        // after it give way first.
        let mut title =
            div().flex().flex_row().items_center().gap_1().flex_none().max_w(gpui::relative(0.4)).overflow_hidden();
        for (k, (c, path)) in crumbs.into_iter().enumerate() {
            if k > 0 {
                title = title.child(icon(Icon::Chevron, 12.0, theme::text_faint()));
            }
            title = title.child(
                crate::ui::identified(("crumb", k))
                    .truncate()
                    .when(k == last, |d| d.text_color(theme::text()))
                    .when(k != last, |d| d.text_color(theme::text_faint()))
                    .when_some(path.filter(|_| k != last), |d, path| {
                        d.cursor_pointer().hover(|s| s.text_color(theme::text())).on_click(
                            cx.listener(move |this, _, _, cx| this.set_scope(Scope::Folder(path.clone()), cx)),
                        )
                    })
                    .child(c),
            );
        }
        title
    }

    /// The sort orders. The one in use shows which way, ↓ descending, ↑ ascending.
    fn sort_control(&self, cx: &mut Context<Self>) -> gpui::Div {
        let sorts = [
            (SortBy::Name, t(own_order(&self.scope))),
            (SortBy::Taken, t("tool.sort.taken")),
            (SortBy::Date, t("tool.sort.date")),
            (SortBy::Size, t("tool.sort.size")),
        ];
        segmented().children(sorts.into_iter().map(|(s, label)| {
            let arrow = match self.sort_dir.filter(|_| self.sort == s) {
                Some(crate::library::Dir::Desc) => " ↓",
                Some(crate::library::Dir::Asc) => " ↑",
                None => "",
            };
            segment(SharedString::from(format!("sort-{s:?}")), self.sort == s)
                .h(px(20.0))
                .child(format!("{label}{arrow}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    (this.sort, this.sort_dir) = crate::library::next_sort((this.sort, this.sort_dir), s);
                    this.recompute_shown();
                    cx.notify();
                }))
        }))
    }

    /// In a folder, whether its own files show alone or with its subfolders'.
    fn subfolders_control(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        matches!(self.scope, Scope::Folder(_)).then(|| {
            segmented().children(
                [
                    (Subfolders::Excluded, Icon::Folder, "tool.subfolders.off"),
                    (Subfolders::Included, Icon::FolderTree, "tool.subfolders.on"),
                ]
                .into_iter()
                .map(|(choice, ic, tip)| {
                    let on = self.subfolders == choice;
                    segment(SharedString::from(format!("subfolders-{choice:?}")), on)
                        .h(px(20.0))
                        .px_2()
                        .tooltip(crate::ui::tip(t(tip)))
                        .child(icon(ic, 14.0, if on { theme::text() } else { theme::text_faint() }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.subfolders != choice {
                                this.subfolders = choice;
                                this.recompute_shown();
                                cx.notify();
                            }
                        }))
                }),
            )
        })
    }

    /// Square tiles, or pictures in shape packed into rows.
    fn layout_control(&self, cx: &mut Context<Self>) -> gpui::Div {
        segmented().children(
            [(false, Icon::Grid, "tool.layout.square"), (true, Icon::Justified, "tool.layout.justified")]
                .into_iter()
                .map(|(justified, ic, tip)| {
                    let on = self.justified == justified;
                    segment(SharedString::from(if justified { "layout-justified" } else { "layout-square" }), on)
                        .h(px(20.0))
                        .px_2()
                        .tooltip(crate::ui::tip(t(tip)))
                        .child(icon(ic, 14.0, if on { theme::text() } else { theme::text_faint() }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.justified != justified {
                                this.toggle_justified(cx);
                            }
                        }))
                }),
        )
    }

    /// The slider of the tiles' size.
    fn tile_size_control(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let range = theme::TILE_MAX - theme::TILE_MIN;
        div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap_2()
            .child(icon(Icon::TilesSmall, 14.0, theme::text_faint()))
            .child(div().w(px(96.0)).child(self.slider(
                "tile-size".into(),
                f64::from((self.tile_size - theme::TILE_MIN) / range),
                crate::ui_controls::SliderStyle::on_chrome(),
                None,
                cx,
                move |this, f| {
                    // Larger or smaller tiles, the one at the top left stays.
                    this.anchor_top_left();
                    this.tile_size = theme::TILE_MIN + f as f32 * range;
                    this.packing.dirty = true;
                },
            )))
            .child(icon(Icon::TilesLarge, 16.0, theme::text_faint()))
    }

    /// The bottom bar. The sidebar toggle and where we are sit on the left,
    /// and the sort order and tile size on the right. While tiles are chosen it has what is
    /// done to them instead, so nothing above it moves.
    fn render_status(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let bar = div()
            .h(px(theme::STATUS_H + 4.0))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .pl_3()
            .pr(px(theme::GRID_PAD))
            .bg(theme::glass_fill())
            .border_t_1()
            .border_color(theme::line())
            .text_xs()
            .text_color(theme::text_dim());
        if let Some(chosen) = self.chosen_row(self.grid_w, cx) {
            // As much on each side of it keeps it in the middle.
            let side = || div().flex_1().min_w_0().flex().flex_row();
            let note = div().min_w_0().truncate().text_color(theme::text_faint()).children(self.sync_note.clone());
            let size = (self.grid_w >= CHOSEN_WITH_SIZE).then(|| self.tile_size_control(cx));
            return bar
                .child(side().child(note))
                .child(chosen)
                .child(side().justify_end().children(size))
                .into_any_element();
        }
        let files = !matches!(self.scope, Scope::Boards | Scope::Scenes);
        let meta = if !files { Vec::new() } else { self.status_meta() };
        bar.child(self.status_crumbs(cx))
            // A long file name gives way (cut with "…"), not the controls.
            .child(div().flex_shrink_1().min_w_0().truncate().text_color(theme::text_faint()).child(meta.join(" · ")))
            .child(div().flex_grow_1())
            // They are for files.
            .when(files, |d| {
                d.children(self.subfolders_control(cx))
                    .child(self.layout_control(cx))
                    .child(self.sort_control(cx))
                    .child(self.tile_size_control(cx))
            })
            .into_any_element()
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

    /// The status bar's words after the list's name, with how many files there
    /// are, the selected one, and what is still going on.
    pub(crate) fn status_meta(&self) -> Vec<String> {
        let mut meta = vec![crate::i18n::tn("grid.items", self.shown.len(), &[("n", thousands(self.shown.len()))])];
        if self.private {
            meta.insert(0, t("status.private").into());
        }
        // The selected file, so the keys need no pointer to say what is
        // selected (the tile shows its name only on hover).
        if let Some(e) = self.selected.filter(|i| self.shown.contains(i)).and_then(|i| self.lib.entries.get(i)) {
            let size = human_size(e.size);
            meta.push(self.file_name(e).map_or_else(|| size.clone(), |name| format!("{name} ({size})")));
        }
        // Folders being read: added ones show up as they are found.
        if self.indexing && self.loaded {
            meta.push(t("status.scanning").into());
        }
        if let Some(n) = self.reading.prompts.filter(|&n| n > 0) {
            meta.push(tf("status.prompts", &[("n", crate::i18n::thousands(n))]));
        }
        if let Some(n) = self.reading.sizes.filter(|_| self.orientation != crate::library::Orientation::All) {
            meta.push(tf("status.shapes", &[("n", crate::i18n::thousands(n))]));
        }
        if self.thumbs.pending > 0 {
            meta.push(tf("status.thumbs", &[("n", self.thumbs.pending.to_string())]));
        }
        if !self.loaded {
            meta.push(t("grid.loading").into());
        }
        // What the last rescan found (files added or gone while running),
        // or why reading the library failed.
        if let Some(note) = &self.sync_note {
            meta.push(note.clone());
        }
        meta
    }

    /// The check in the badge of tile `i`, the file at `file`, once it was
    /// watched or read to its end. A click takes it off.
    fn finished_check(
        &self,
        i: usize,
        file: &std::rc::Rc<Path>,
        tip: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let file = file.clone();
        self.lib.is_finished(i).then(|| {
            div()
                .id(("tile-finished", i))
                .cursor_pointer()
                .tooltip(crate::ui::tip(t(tip)))
                .child(icon(Icon::Check, 12.0, gpui::white()))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(i) = this.lib.find(&file) {
                        this.unfinish(i, cx);
                    }
                }))
        })
    }

    /// One tile, square or (justified) as wide as its slot. It has the
    /// thumbnail cropped to fill it, name and size on hover, a ring when
    /// selected and a heart when it is a favorite.
    fn tile(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let entry = &self.lib.entries[i];
        // What a click acts on. A rescan can land after the tiles were drawn
        // and before the click is delivered, which leaves `i` to another
        // file, so the listeners look the file up again.
        let file: std::rc::Rc<Path> = entry.path.as_path().into();
        let side = self.cell_w - theme::TILE_GAP;
        let (tile_w, px_size) = self.tile_size_of(i);
        // Heart and eye: always shown on a favorite and on a hidden file, else on
        // hover, with the name and size.
        let (is_fav, is_hidden) = (self.lib.is_favorite(i), self.lib.is_hidden(i));
        let view = cx.entity().downgrade();
        let board = self.board_open().then(|| self.tile_on_board(i));
        let always =
            [is_hidden.then(|| hide_button(i, &file, true, &view)), is_fav.then(|| heart(i, &file, true, &view))];
        let over = crate::ui::under_pointer({
            let (file, view) = (file.clone(), view);
            let named = !self.settings.hide_file_names;
            let (size, of_continue) = (entry.size, self.scope == Scope::Continue);
            move || {
                let all = div().size_full().relative();
                all.children((!is_hidden).then(|| hide_button(i, &file, false, &view)))
                    .children((!is_fav).then(|| heart(i, &file, false, &view)))
                    .children(of_continue.then(|| drop_button(i, &file, &view)))
                    .child(name_and_size(&file, named, size))
                    .into_any_element()
            }
        });
        // A hidden file shows dimmed while it is still in the grid.
        let veil = is_hidden.then(|| div().absolute().top_0().left_0().size_full().bg(gpui::rgba(0x000000a0)));
        let selected = self.selected == Some(i);
        let picked = self.tiles_picked.contains(&entry.path);
        // With some chosen all of those have the frame, and where the keys are has a thin one.
        let (frame, keys_here) = (picked || selected && self.tiles_picked.is_empty(), selected && !picked);
        div()
            .drawn_as(|| format!("tile-{i}"))
            .id(("tile", i))
            .group("tile")
            .relative()
            .flex_none()
            .w(px(tile_w))
            .h(px(side))
            .mr(px(theme::TILE_GAP))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(px(theme::R_TILE))
            .bg(theme::raised())
            .cursor_pointer()
            .child(self.tile_picture(i, tile_w, side))
            .children(veil)
            .children(self.tile_mark(i, &file, tile_w, cx))
            .children(self.tile_progress(i, tile_w))
            .children(self.tile_stars(i))
            .children(always.into_iter().flatten())
            .children((board == Some(true)).then(|| board_mark(i)))
            .children(picked.then(|| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(px(theme::R_TILE))
                    .bg(theme::media_accent())
                    .opacity(0.35)
            }))
            .child(over)
            .children((keys_here && !frame).then(|| {
                let here = div().absolute().top_0().left_0().size_full().rounded(px(theme::R_TILE));
                here.border_1().border_color(gpui::rgba(0xffffffc0))
            }))
            .children(frame.then(|| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(px(theme::R_TILE))
                    .border_3()
                    .border_color(theme::media_accent())
                    .child(div().size_full().border_1().border_color(gpui::rgba(0x00000080)))
            }))
            // A video plays and a book flips through its pages under the
            // resting pointer.
            .when(matches!(entry.kind, Kind::Video | Kind::Book), |d| {
                d.hover_listener_mode(HoverListenerMode::InputModalityIndependent).on_hover(cx.listener(
                    move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.hover_tile(Some(i), px_size, cx);
                        } else if this.pointed.tile == Some(i) {
                            this.hover_tile(None, (0, 0), cx);
                        }
                    },
                ))
            })
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.tile_pressed_at = ev.position;
                    this.press_picture(i, cx);
                }),
            )
            .when(board.is_some(), |d| self.tile_drag(d, i, &file, cx))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.tile_clicked(&file, ev.modifiers(), cx)))
            .into_any_element()
    }

    /// Has tile `d` of `file` be dragged to the board. Let go of where it was taken, it
    /// was a click all the same, as a pen slips a little.
    fn tile_drag(
        &self,
        d: gpui::Stateful<Div>,
        i: usize,
        file: &std::rc::Rc<Path>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        const SLIP: f32 = 10.0;
        let (image, view) = (self.thumbs.get(i).cloned(), cx.entity().downgrade());
        let own = file.clone();
        d.on_drag(TileDrag { own: file.to_path_buf() }, move |tile, _, window, app| {
            let dragged = view.update(app, |this, cx| {
                let all = this.dragged_with(&tile.own);
                let many = all.len();
                this.boards.dragged = Some((all, image.clone()));
                cx.notify();
                many
            });
            let many = dragged.unwrap_or(1);
            let rosier = view.clone();
            app.new(|_| TileGhost { image: image.clone(), many, of: window.window_handle().window_id(), rosier })
        })
        .on_drop(cx.listener(move |this, tile: &TileDrag, window, cx| {
            this.boards.dragged = None;
            cx.notify();
            let by = window.mouse_position() - this.tile_pressed_at;
            if *tile.own == *own && f32::from(by.x).hypot(f32::from(by.y)) < SLIP {
                this.tile_clicked(&own, window.modifiers(), cx);
            }
        }))
    }

    /// What is dragged with the tile of `file`, which is all picked when it is one of
    /// them. It is the first, which goes where it is let go of, and the others come in the
    /// order of the library.
    fn dragged_with(&self, file: &Path) -> Vec<std::path::PathBuf> {
        let mut all = if self.tiles_picked.contains(file) { self.picked_tiles() } else { Vec::new() };
        all.retain(|p| p != file);
        all.insert(0, file.to_path_buf());
        all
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

    /// A tile was clicked. With Ctrl it is picked with others or no more, with Shift
    /// all from the last one to it are. Else it opens.
    fn tile_clicked(&mut self, file: &Path, m: gpui::Modifiers, cx: &mut Context<Self>) {
        let at = |p: &Path| self.shown.iter().position(|&i| self.lib.path(i) == Some(p));
        if m.shift {
            let selected = self.selected.and_then(|i| self.lib.path(i)).map(Path::to_path_buf);
            let from = self.tiles_from.clone().or(selected);
            if let (Some(a), Some(b)) = (from.as_deref().and_then(at), at(file)) {
                let range = self.shown[a.min(b)..=a.max(b)].iter();
                let new: Vec<_> = range.filter_map(|&i| self.lib.path(i)).map(Path::to_path_buf).collect();
                self.tiles_picked.extend(new);
            }
        } else if crate::keys::shortcut(&m) {
            if !self.tiles_picked.remove(file) {
                // The one with the frame before looks chosen, and is. Only the first tile of
                // a list has it of itself.
                let framed = self.selected.filter(|_| self.tiles_picked.is_empty() && !self.selected_first);
                let framed = framed.filter(|i| self.shown.contains(i)).and_then(|i| self.lib.path(i));
                self.tiles_picked.extend(framed.map(Path::to_path_buf));
                self.tiles_picked.insert(file.to_path_buf());
            }
            self.tiles_from = Some(file.to_path_buf());
        } else {
            self.pick_no_tiles();
            return self.open_tile(file, cx);
        }
        self.selected = self.lib.find(file);
        // The last one taken out again keeps the frame, and is not chosen by it.
        self.selected_first = self.tiles_picked.is_empty();
        cx.notify();
    }

    /// Plays `file` in the pane being picked for, or else in the focused pane.
    fn open_tile(&mut self, file: &Path, cx: &mut Context<Self>) {
        let Some(i) = self.lib.find(file) else { return };
        self.selected = Some(i);
        self.selected_first = false;
        self.sidebar.cursor = None;
        self.open(i, cx);
        cx.notify();
    }

    /// What tile `i` shows, which is its thumbnail, or the video or book that moves in
    /// its place.
    fn tile_picture(&self, i: usize, tile_w: f32, side: f32) -> AnyElement {
        let entry = &self.lib.entries[i];
        let playing = self.tile_frame(i);
        match playing.or(self.thumbs.get(i)) {
            Some(image) => {
                // Cover: the shorter side fills the tile and the tile clips
                // the rest. Sized by hand; object_fit did not constrain.
                let (w, h) = crate::render_images::size_of(image);
                // 2 px over on every side: the GPU samples the outermost
                // texels of a scaled sprite together with its neighbor in
                // the texture atlas, which showed as a line of another
                // picture's color along the tile's edge (and differed from
                // one Mesa build to the next). The tile clips the overscan.
                // A book flipping under the pointer shows each page whole,
                // in either layout: covered, a page as tall as its frame lost
                // the overscan's 2 px at its edges.
                let whole = playing.is_some() && entry.kind == Kind::Book;
                let scale = tile_scale(tile_w, side, w, h, whole);
                let (iw, ih) = (w * scale, h * scale);
                let pic = img(image.clone()).w(px(iw)).h(px(ih)).flex_none();
                if self.justified {
                    // Placed by hand in the middle: flex centering put a
                    // picture taller than its tile at the top, cropping its
                    // bottom only. (Square tiles overscan 4 px and keep
                    // that, so their approved shots stay as they are.)
                    pic.absolute().left(px((tile_w - iw) / 2.0)).top(px((side - ih) / 2.0)).into_any_element()
                } else {
                    pic.into_any_element()
                }
            }
            None if self.thumbs.failed(i) => {
                div().text_xs().text_color(theme::text_faint()).child(t("grid.unreadable")).into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    /// The mark at the corner of tile `i`. A video shows its length and a book its page
    /// count, once known.
    fn tile_mark(&self, i: usize, file: &std::rc::Rc<Path>, tile_w: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let entry = &self.lib.entries[i];
        match entry.kind {
            // A check after it when it was watched to its end.
            Kind::Video => {
                Some(tile_badge(Icon::Play, 10.0, self.lib.duration(i).map(clock)).children(self.finished_check(
                    i,
                    file,
                    "tip.watched",
                    cx,
                )))
            }
            // Books: a book mark with the page count once it is known.
            // A small bookmark in the accent after it when a page is bookmarked, and a
            // check when it was read to its end.
            Kind::Book => Some(
                tile_badge(
                    Icon::Book,
                    12.0,
                    self.lib.duration(i).filter(|&n| n > 0.0).map(|n| crate::i18n::thousands(n as usize)),
                )
                .when(self.lib.bookmarks.contains_key(&entry.path), |d| {
                    d.child(icon(Icon::Ribbon, 12.0, theme::media_accent()).w(px(7.5)).h(px(12.0)))
                })
                .children(self.finished_check(i, file, "tip.finished", cx)),
            ),
            // How many photos of a burst the tile stands for, or that it is
            // also for a photo's RAW file.
            Kind::Image => match self.stacks.burst(i) {
                Some(photos) => Some(tile_badge(Icon::Library, 14.0, Some(crate::i18n::thousands(photos.len())))),
                None => self.stacks.has_raw(i).then(|| {
                    // Left of the heart and the eye, also on the smallest tile.
                    let label = if tile_w < RAW_BADGE_ROOM { "RAW" } else { "RAW + JPEG" };
                    tile_badge(Icon::Image, 12.0, Some(label.into()))
                }),
            },
        }
    }

    /// How far the video or book of tile `i` was watched or read, along the bottom.
    fn tile_progress(&self, i: usize, tile_w: f32) -> Option<gpui::Div> {
        self.lib.progress(i).map(|f| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(3.0))
                .bg(gpui::rgba(0xffffff40))
                .child(div().h_full().w(px(tile_w * f)).bg(theme::media_accent()))
        })
    }

    /// The stars of a rated file, at the bottom right of tile `i`.
    fn tile_stars(&self, i: usize) -> Option<gpui::Div> {
        let stars = self.lib.rating(i);
        (stars > 0).then(|| {
            div()
                .absolute()
                .bottom(px(8.0))
                .right_2()
                .px_1()
                .py_0p5()
                .flex()
                .flex_row()
                .gap_0p5()
                .rounded(px(theme::R_BADGE))
                .bg(theme::scrim_light())
                .children((0..stars).map(|_| icon(Icon::StarFill, 10.0, theme::star())))
        })
    }
}

/// A round button at the top of the tile of `file`. Unless it `stays`, it shows
/// while the pointer is on the tile.
fn tile_button(id: (&'static str, usize), right: gpui::Pixels, stays: bool, mark: gpui::Svg) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .top_2()
        .right(right)
        .p_1()
        .rounded_full()
        .bg(theme::scrim_light())
        .cursor_pointer()
        .hover(|s| s.bg(theme::scrim()))
        .when(!stays, |d| d.opacity(0.0).group_hover("tile", |s| s.opacity(1.0)))
        .child(mark)
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Does `what` to the file of a tile when its button is clicked.
fn on_file(
    file: &std::rc::Rc<Path>,
    view: &gpui::WeakEntity<Rosier>,
    what: fn(&mut Rosier, usize, &mut Context<Rosier>),
) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let (file, view) = (file.clone(), view.clone());
    move |_, _, cx| {
        cx.stop_propagation();
        let _ = view.update(cx, |this, cx| {
            if let Some(i) = this.lib.find(&file) {
                what(this, i, cx);
            }
        });
    }
}

/// The heart of tile `i`. A click makes its file a favorite, or no longer.
fn heart(i: usize, file: &std::rc::Rc<Path>, is_fav: bool, view: &gpui::WeakEntity<Rosier>) -> gpui::Stateful<Div> {
    let mark = icon(
        if is_fav { Icon::HeartFill } else { Icon::Heart },
        14.0,
        if is_fav { theme::heart() } else { gpui::rgba(0xffffffe0) },
    );
    tile_button(("tile-fav", i), px(8.0), is_fav, mark).floats_as(|| format!("tile-fav-{i}")).on_click(on_file(
        file,
        view,
        |this, i, cx| {
            // The heart's tile becomes the selected one, so the keys pressed
            // next (Ctrl+5) act on it too.
            this.select(i);
            this.toggle_favorite(i, cx);
        },
    ))
}

/// The eye left of the heart, crossed out on a hidden file. A click hides the
/// file from the library or shows it again. The tile stays until the grid
/// changes list.
fn hide_button(
    i: usize,
    file: &std::rc::Rc<Path>,
    hidden: bool,
    view: &gpui::WeakEntity<Rosier>,
) -> gpui::Stateful<Div> {
    let mark = icon(if hidden { Icon::EyeOff } else { Icon::Eye }, 14.0, gpui::rgba(0xffffffe0));
    tile_button(("tile-hide", i), px(36.0), hidden, mark).floats_as(|| format!("tile-hide-{i}")).on_click(on_file(
        file,
        view,
        |this, i, cx| this.toggle_tile_hidden(i, cx),
    ))
}

/// Says that the picture is on the board already.
fn board_mark(i: usize) -> Div {
    div()
        .floats_as(move || format!("tile-board-{i}"))
        .absolute()
        .top(px(40.0))
        .right(px(10.0))
        .p(px(3.0))
        .rounded_full()
        .bg(theme::media_accent())
        .child(icon(Icon::Check, 12.0, gpui::white()))
}

/// The × left of the eye, in Continue watching only. A click takes the file off
/// the list.
fn drop_button(i: usize, file: &std::rc::Rc<Path>, view: &gpui::WeakEntity<Rosier>) -> gpui::Stateful<Div> {
    tile_button(("tile-drop", i), px(64.0), false, icon(Icon::Close, 14.0, gpui::rgba(0xffffffe0)))
        .tooltip(crate::ui::tip(t("tip.drop-continue")))
        .on_click(on_file(file, view, |this, i, cx| this.drop_from_continue(i, cx)))
}

/// The name of a tile's file, unless names are hidden, over its size.
fn name_and_size(file: &Path, named: bool, size: u64) -> Div {
    let name = file.file_name().filter(|_| named).map(|name| name.to_string_lossy().into_owned());
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .px_2()
        .py_2()
        // As dark behind the size alone as behind both lines.
        .when(name.is_none(), |d| d.pt(px(24.0)))
        .bg(gpui::linear_gradient(
            0.0,
            gpui::linear_color_stop(gpui::rgba(0x000000d0), 0.0),
            gpui::linear_color_stop(gpui::rgba(0x00000000), 1.0),
        ))
        .text_xs()
        .text_color(gpui::white())
        .opacity(0.0)
        .group_hover("tile", |s| s.opacity(1.0))
        .children(name.map(|name| div().truncate().child(name)))
        .child(div().text_color(gpui::rgba(0xffffffb0)).child(human_size(size)))
}

/// How wide a tile is that has room for the whole RAW + JPEG badge.
const RAW_BADGE_ROOM: f32 = 180.0;

/// The mark in a tile's corner, an icon and, once known, a label.
pub(crate) fn tile_badge(ic: Icon, size: f32, label: Option<String>) -> gpui::Div {
    div()
        .absolute()
        .top_2()
        .left_2()
        .p_1()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .rounded(px(theme::R_BADGE))
        .bg(theme::scrim_light())
        .child(icon(ic, size, gpui::white()))
        .children(
            label.map(|l| div().pr_0p5().text_size(px(11.0)).line_height(px(12.0)).text_color(gpui::white()).child(l)),
        )
}

/// The message key naming a list's own order, the first of the sort buttons. It
/// is by path for folders, when added for favorites, stars for rated, and most
/// recent first for videos and books to continue.
fn own_order(scope: &Scope) -> &'static str {
    match scope {
        Scope::Favorites => "tool.sort.added",
        Scope::Rated => "tool.sort.stars",
        Scope::Continue => "tool.sort.recent",
        Scope::All
        | Scope::Boards
        | Scope::Scenes
        | Scope::Folder(_)
        | Scope::Unfinished
        | Scope::Hidden
        | Scope::Tag(_) => "tool.sort.path",
    }
}

/// What the sidebar and the notes say about a source's issue. It is here,
/// beside the sidebar, so that `library` keeps no UI strings.
impl crate::library::SourceIssue {
    /// The line under the folder in the sidebar.
    pub fn text(self) -> String {
        match self {
            Self::Missing => t("source.missing").to_string(),
            Self::Unreadable(n) => tf("source.unreadable", &[("n", n.to_string())]),
        }
    }

    /// The note shown when it first happens, naming the folder.
    pub fn note(self, name: String) -> String {
        match self {
            Self::Missing => tf("status.source_missing", &[("name", name)]),
            Self::Unreadable(n) => tf("status.source_unreadable", &[("name", name), ("n", n.to_string())]),
        }
    }
}

#[cfg(test)]
mod own_order_tests {
    use super::*;

    #[test]
    fn each_list_names_its_own_order() {
        assert_eq!(own_order(&Scope::All), "tool.sort.path");
        assert_eq!(own_order(&Scope::Hidden), "tool.sort.path");
        assert_eq!(own_order(&Scope::Unfinished), "tool.sort.path");
        assert_eq!(own_order(&Scope::Favorites), "tool.sort.added");
        assert_eq!(own_order(&Scope::Rated), "tool.sort.stars");
        assert_eq!(own_order(&Scope::Continue), "tool.sort.recent");
    }
}

/// How much a picture `w` x `h` is scaled in a tile `tile_w` x `side`. It
/// covers the tile, 2 px over on every side, or with `whole` fits inside it.
pub(crate) fn tile_scale(tile_w: f32, side: f32, w: f32, h: f32, whole: bool) -> f32 {
    if whole { (tile_w / w).min(side / h) } else { ((tile_w + 4.0) / w).max((side + 4.0) / h) }
}

#[cfg(test)]
mod tile_scale_tests {
    use super::tile_scale;

    #[test]
    fn a_flipping_page_fits_a_narrow_tile_and_a_cover_fills_it() {
        // A square frame in a tile half as wide as tall.
        let fit = tile_scale(100.0, 200.0, 400.0, 400.0, true);
        assert!(400.0 * fit <= 100.0, "fits the width");
        let cover = tile_scale(100.0, 200.0, 400.0, 400.0, false);
        assert!(400.0 * cover >= 204.0, "covers the height, 2 px over");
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
