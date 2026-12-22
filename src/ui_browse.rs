//! The library browser: sidebar, toolbar, grid of tiles, status bar.

use std::path::Path;

use gpui::{
    AnyElement, ClickEvent, Context, Div, HoverListenerMode, MouseButton, SharedString, Transformation, Window, div,
    img, list, percentage, prelude::*, px,
};

use crate::app::{FolderMenu, Rosier};
use crate::assets::Icon;
use crate::folder_colors::Color;
use crate::i18n::clock;
use crate::i18n::{human_size, t, tf, thousands};
use crate::library::{KindFilter, Scope, SortBy, Subfolders};
use crate::media::Kind;
use crate::ui::{DrawnAs, button, glass, glass_sheen, icon, segment, segmented};
use crate::{grid, theme};

/// A folder's colors after its name, as dots: the ones the sidebar shows,
/// each over the edge of the one before, as Finder draws them.
/// The search box's width at most.
pub(crate) const SEARCH_W: f32 = 240.0;
/// The row the search box takes above the tiles when rosier draws no title
/// bar, which is its 8 px margin and its 26 px height (`search.rs`).
const SEARCH_ROW_H: f32 = 34.0;

fn color_dots(colors: &[Color]) -> Div {
    let dots = crate::folder_colors::shown(colors).iter().enumerate().map(|(k, &color)| {
        div().size(px(8.0)).rounded_full().bg(theme::folder_color(color)).when(k > 0, |dot| dot.ml(px(-3.0)))
    });
    div().flex_none().flex().flex_row().children(dots)
}

impl Rosier {
    /// The library's ambient backdrop: the stage, and on it the selection
    /// blurred to a wash of its colors under a scrim. It fills the window,
    /// title bar included, and the glass panels float over it.
    pub(crate) fn browse_backdrop(&self) -> Div {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(theme::stage())
            .children(
                self.ambient
                    .clone()
                    .map(|a| img(a).absolute().top_0().left_0().size_full().object_fit(gpui::ObjectFit::Fill)),
            )
            .child(div().absolute().top_0().left_0().size_full().bg(theme::backdrop_scrim()))
    }

    pub(crate) fn render_browse(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let vp = window.viewport_size();
        self.sidebar_shown = theme::sidebar_fit(self.sidebar_w, f32::from(vp.width));
        let side_w = if self.sidebar_visible { self.sidebar_shown + theme::GUTTER } else { 0.0 };
        let main_w = f32::from(vp.width) - side_w - 2.0 * theme::GUTTER;
        let avail = (main_w - 2.0 * theme::GRID_PAD).max(120.0);
        let (cols, cell_w) = grid::columns(avail, self.tile_size, theme::TILE_GAP);
        if self.sidebar_drag.is_some() && !self.justified && cols != self.cols {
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
        // Rows are laid out after this returns; send their wanted thumbnails
        // to the workers once the frame is done.
        let scale = window.scale_factor();
        let ambient_size = crate::glass::target_size(
            // Sized to the library under the title bar; stretched over both.
            (f32::from(vp.width) * scale, (f32::from(vp.height) - self.titlebar_h).max(1.0) * scale),
            (4096, 4096),
        );
        cx.defer_in(window, move |this, _, cx| {
            // A tile scrolled out of sight gets no pointer-leave: a video
            // playing or a book flipping there stops here.
            let off = |i: Option<usize>| i.is_some_and(|i| !this.thumbs.visible.contains(&i));
            if off(this.tile_hovered) || off(this.tile_play.as_ref().map(|tp| tp.entry)) {
                this.hover_tile(None, (0, 0), cx);
            }
            this.want_rows_ahead();
            this.flush_wanted();
            this.count_pages(cx);
            this.update_ambient(ambient_size, cx);
        });

        // Rows drawn this frame say which tiles are on screen.
        self.thumbs.begin_frame();

        let view = cx.entity();
        let grid: AnyElement = if self.loaded && self.shown.is_empty() && !self.indexing {
            div()
                .flex_grow_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme::text_faint())
                .child(t("grid.empty"))
                .into_any_element()
        } else {
            let zoom_view = cx.entity().downgrade();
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
                        view.update(app, |this, cx| this.render_row(ix, cx))
                    })
                    .flex_grow_1(),
                )
                .children(self.scrollbar(cx))
                // Ctrl + wheel or a pinch resizes tiles. Caught in the capture
                // phase so the list does not scroll at the same time.
                .child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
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
                            window.on_mouse_event(move |ev: &gpui::PinchEvent, phase, _window, app| {
                                if phase == gpui::DispatchPhase::Capture && bounds.contains(&ev.position) {
                                    resize_by_pinch(crate::ui_split::pinch_factor(ev.delta), ev.position, app);
                                }
                            });
                            window.on_mouse_event(move |ev: &gpui::ScrollEvent, phase, _window, app| {
                                if phase != gpui::DispatchPhase::Capture
                                    || !crate::keys::shortcut(&ev.modifiers)
                                    || !bounds.contains(&ev.position)
                                {
                                    return;
                                }
                                let dy = f32::from(ev.delta.pixel_delta(px(20.0)).y);
                                if dy != 0.0 {
                                    resize(if dy > 0.0 { 1.08 } else { 1.0 / 1.08 }, ev.position, app);
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .into_any_element()
        };

        // PiP open: files clicked here go to a PiP pane; pick which.
        let pip_banner = self.pip.is_some().then(|| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .px(px(theme::GRID_PAD))
                .h(px(40.0))
                .flex_none()
                .bg(theme::accent_soft())
                .border_b_1()
                .border_color(theme::line())
                .text_sm()
                .child(icon(Icon::Pip, 16.0, theme::accent()))
                .child(div().flex_grow_1().child(t("grid.pip_banner")))
                .child(segmented().children((0..self.panes.len()).map(|k| {
                    segment(("pip-target", k), self.focused == k).h(px(22.0)).child((k + 1).to_string()).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.set_focus(k);
                            cx.notify();
                        }),
                    )
                })))
        });
        let banner = self.picking_for.map(|ix| {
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
                .child(icon(Icon::Split4, 16.0, theme::accent()))
                .child(div().flex_grow_1().child(tf("grid.pick_banner", &[("n", (ix + 1).to_string())])))
                .child(
                    button("pick-cancel")
                        .child(t("grid.pick_cancel"))
                        .on_click(cx.listener(|this, _, _, cx| this.go_split(cx))),
                )
        });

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
            .children(pip_banner)
            .children(banner)
            // Without a title bar of rosier's (a Linux desktop draws it, or
            // full screen) the search box sits at the panel's top right.
            .when(self.titlebar_h == 0.0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .px(px(theme::GRID_PAD))
                        .pt_2()
                        .child(div().w(px(SEARCH_W)).min_w(px(120.0)).flex_shrink_1().child(self.search.clone())),
                )
            })
            .child(grid)
            .child(self.render_status(cx));

        div()
            .relative()
            .size_full()
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_row()
                    .gap(px(theme::GUTTER))
                    .p(px(theme::GUTTER))
                    .when(self.sidebar_visible, |d| d.child(self.render_sidebar(cx)))
                    .child(div().flex_grow_1().min_w_0().h_full().flex().flex_col().child(grid_panel))
                    .when(self.sidebar_visible, |d| d.child(self.render_sidebar_edge(cx))),
            )
            .into_any_element()
    }

    /// The strip between the sidebar and the grid: dragged, it sets the
    /// sidebar's width.
    fn render_sidebar_edge(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let follow = gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                crate::ui_controls::follow_drag(
                    window,
                    view.clone(),
                    |this| this.sidebar_drag.is_some(),
                    |this, at, _| {
                        if let Some((from_x, from_w)) = this.sidebar_drag {
                            this.sidebar_pull = from_w + f32::from(at.x) - from_x;
                            this.sidebar_w = this.sidebar_pull.clamp(theme::SIDEBAR_MIN, theme::SIDEBAR_MAX);
                        }
                    },
                    |this, _| {
                        // Pulled well past the narrowest width: the sidebar
                        // closes, as its button closes it, and opens again
                        // at the width it had before the drag.
                        if let Some((_, from_w)) = this.sidebar_drag.take()
                            && this.sidebar_pull < theme::SIDEBAR_CLOSE
                        {
                            this.sidebar_w = from_w;
                            this.sidebar_visible = false;
                        }
                    },
                );
            },
        );
        div()
            .id("side-edge")
            .group("side-edge")
            .absolute()
            .top(px(theme::GUTTER))
            .bottom(px(theme::GUTTER))
            .left(px(theme::GUTTER + self.sidebar_shown))
            .w(px(theme::GUTTER))
            .flex()
            .justify_center()
            .cursor(gpui::CursorStyle::ResizeColumn)
            .child(follow.absolute().size_full())
            .child(
                div()
                    .w(px(2.0))
                    .h_full()
                    .rounded_full()
                    .bg(theme::text_faint())
                    .when(self.sidebar_drag.is_none(), |d| d.opacity(0.0).group_hover("side-edge", |s| s.opacity(1.0))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.sidebar_drag = Some((f32::from(ev.position.x), this.sidebar_shown));
                    this.sidebar_pull = this.sidebar_shown;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// The menu of the sidebar folder `dir`, if it is open. A right-click
    /// opens "Open in" and "Color ▸" where it was, and the colors show to
    /// the right of "Color ▸" while the pointer is on it. C opens the colors
    /// alone, below the folder's row, its parent.
    fn render_folder_menu(&self, dir: &Path, cx: &Context<Self>) -> Option<Div> {
        let menu = self.folder_menu.as_ref().filter(|menu| menu.dir == dir)?;
        let column = |panel: gpui::Stateful<Div>| panel.occlude().p_1().flex().flex_col();
        let colors_panel = menu.colors.then(|| {
            let colors = self.lib.colors_of(dir);
            let row = |k: usize, label: &'static str, on: bool| {
                crate::ui_menus::menu_row(format!("color-menu-{k}").into(), t(label).to_string(), on)
                    .drawn_as(|| format!("color-menu-{k}"))
                    .when(menu.cursor == Some(k), |row| row.bg(theme::raised_hover()))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_color_menu_row(k, cx)))
            };
            let color_rows = Color::ALL.into_iter().enumerate().map(|(k, color)| {
                row(k, color.label(), colors.contains(&color))
                    .child(div().flex_none().size(px(10.0)).rounded_full().bg(theme::folder_color(color)))
            });
            let remove_all = div().mt_1().pt_1().border_t_1().border_color(theme::line()).child(row(
                FolderMenu::REMOVE_ALL,
                "color.remove_all",
                false,
            ));
            column(crate::ui::menu_surface().id("color-menu").w(px(168.0))).children(color_rows).child(remove_all)
        });
        let panel = if menu.top {
            let keyed = |k: usize| menu.cursor == Some(k) && !menu.colors;
            let open = crate::ui_menus::menu_row("folder-menu-open".into(), t(open_in_label()).to_string(), false)
                .drawn_as(|| "folder-menu-open".to_string())
                .when(keyed(FolderMenu::OPEN), |row| row.bg(theme::raised_hover()))
                .on_hover(cx.listener(|this, on: &bool, _, cx| {
                    if *on {
                        this.hover_folder_menu_color(false, cx);
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| this.open_folder_in_file_manager(cx)));
            let color = crate::ui_menus::menu_row("folder-menu-color".into(), t("folder.color").to_string(), false)
                .drawn_as(|| "folder-menu-color".to_string())
                .when(keyed(FolderMenu::COLOR) || menu.colors, |row| row.bg(theme::raised_hover()))
                .on_hover(cx.listener(|this, on: &bool, _, cx| {
                    if *on {
                        this.hover_folder_menu_color(true, cx);
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| this.hover_folder_menu_color(true, cx)))
                .child(icon(Icon::Chevron, 12.0, theme::text_faint()));
            let top = column(crate::ui::menu_surface().id("folder-menu").w(px(208.0))).child(open).child(color);
            // The colors hang from the "Color ▸" row, one row and the
            // panel's padding down.
            let beside = colors_panel.map(|colors| div().ml_1().mt(px(theme::ROW_H)).child(colors));
            div().flex().flex_row().items_start().child(top).children(beside)
        } else {
            div().children(colors_panel)
        };
        // A press outside both panels closes the menu. Set on one panel,
        // it closed the menu before a click on the other picked a color.
        let panel = panel.id("folder-menu-panels").on_mouse_down_out(cx.listener(|this, ev, _, cx| {
            this.menu_closed_by(ev);
            this.folder_menu = None;
            cx.notify();
        }));
        let placed = gpui::anchored().snap_to_window_with_margin(px(8.0));
        let placed = match menu.at {
            Some(at) => placed.position(at),
            None => placed,
        };
        Some(div().absolute().left(px(24.0)).top(px(theme::ROW_H)).child(gpui::deferred(placed.child(panel))))
    }

    /// The arrow that closes the library folder `dir` (the `si`th), in the
    /// margin left of its icon. It shows while the pointer is on the row,
    /// and always while the folder is closed, so the rows of an open
    /// library look as they did before it could close.
    fn source_chevron(&self, si: usize, dir: &Path, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let open = !self.closed_sources.contains(dir);
        let chevron = icon(Icon::Chevron, 10.0, theme::text_faint());
        let chevron =
            if open { chevron.with_transformation(Transformation::rotate(percentage(0.25))) } else { chevron };
        let toggled = dir.to_path_buf();
        div()
            .drawn_as(move || format!("side-src-open-{si}"))
            .id(("side-src-open", si))
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-7.0))
            .w(px(12.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(theme::R_BADGE))
            .when(open, |d| d.opacity(0.0).group_hover("side-src", |s| s.opacity(1.0)))
            .hover(|s| s.bg(theme::raised_hover()))
            .child(chevron)
            .tooltip(crate::ui::tip(t(if open { "tip.hide-subfolders" } else { "tip.show-subfolders" })))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_open_folder(&toggled);
                cx.notify();
            }))
    }

    /// `row`, the sidebar folder `dir`, with its menu, which a right-click
    /// opens there.
    fn with_folder_menu(&self, row: gpui::Stateful<Div>, dir: &Path, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let clicked = dir.to_path_buf();
        row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                this.open_folder_menu(clicked.clone(), ev.position, cx)
            }),
        )
        .children(self.render_folder_menu(dir, cx))
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // A folder that left the sidebar takes its menu with it.
        if let Some(menu) = &self.folder_menu
            && !self.side_lists_folder(&menu.dir)
        {
            self.folder_menu = None;
        }
        let folder_menu_open = self.folder_menu.is_some();
        // Rows with a hover action (`group` set) swap their count for the
        // action in the same right-hand spot, so counts stay in one column.
        let item = |id: SharedString,
                    ic: Icon,
                    label: String,
                    colors: &[Color],
                    count: usize,
                    active: bool,
                    indent: f32,
                    group: Option<&'static str>,
                    path: Option<String>| {
            let count_el = div().flex_none().text_xs().text_color(theme::text_faint()).child(thousands(count));
            let count_el = match group {
                Some(g) => count_el.group_hover(g, |s| s.opacity(0.0)),
                None => count_el,
            };
            div()
                .drawn_as(|| id.to_string())
                .id(id)
                .relative()
                .when_some(group, |d, g| d.group(g))
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(theme::ROW_H))
                .mb(px(2.0))
                .pl(px(8.0 + indent))
                .pr_2()
                .mx_2()
                .rounded(px(theme::RADIUS))
                .text_sm()
                .cursor_pointer()
                .border_1()
                .when(active, |d| {
                    d.bg(theme::raised_active()).border_color(theme::glass_edge()).text_color(theme::text())
                })
                .when(!active, |d| {
                    d.border_color(gpui::rgba(0x00000000))
                        .text_color(theme::text_dim())
                        .hover(|s| s.bg(theme::raised()).text_color(theme::text()))
                })
                .child(icon(ic, 16.0, if active { theme::accent() } else { theme::text_faint() }))
                .child(
                    div()
                        .flex_grow_1()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        // A folder's whole path shows over its name, not over
                        // the row, so the buttons at its end keep their own
                        // tooltips.
                        .child(match path {
                            Some(path) => div()
                                .id("name")
                                .min_w_0()
                                .truncate()
                                // Not while the folder menu is open: the pointer
                                // is still on the name, and the tooltip would
                                // show over the menu.
                                .when(!folder_menu_open, |name| name.tooltip(crate::ui::tip(path)))
                                .child(label)
                                .into_any_element(),
                            None => div().min_w_0().truncate().child(label).into_any_element(),
                        })
                        .children((!colors.is_empty()).then(|| color_dots(colors))),
                )
                .child(count_el)
        };
        let section = |label: &'static str| {
            div()
                .px_4()
                .pt(px(20.0))
                .pb(px(8.0))
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme::text_faint())
                .child(label)
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        // "Library" header with the kind filter beside it, as icons. The one
        // for books shows only in a library that has some, or while it is on.
        // Four are drawn narrower, about as wide as three, so the header has
        // the room it had.
        let books = self.lib.has_books() || self.kind == KindFilter::Books;
        let kinds =
            [(KindFilter::All, Icon::Library), (KindFilter::Photos, Icon::Image), (KindFilter::Videos, Icon::Film)]
                .into_iter()
                .chain(books.then_some((KindFilter::Books, Icon::Book)));
        rows.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .pl_4()
                .pr_3()
                .pt_4()
                .pb_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::text_faint())
                        .child(t("side.library")),
                )
                .child(segmented().children(kinds.map(|(k, ic)| {
                    let on = self.kind == k;
                    segment(SharedString::from(format!("kind-{k:?}")), on)
                        .debug_selector(move || format!("kind-{k:?}"))
                        .tooltip(crate::ui::tip(t(match k {
                            KindFilter::All => "side.all",
                            KindFilter::Photos => "tip.photos",
                            KindFilter::Videos => "tip.videos",
                            KindFilter::Books => "tip.books",
                        })))
                        .h(px(22.0))
                        .map(|d| if books { d.px_1() } else { d.px_2() })
                        .child(icon(ic, 14.0, if on { theme::text() } else { theme::text_faint() }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.kind = k;
                            this.recompute_shown();
                            cx.notify();
                        }))
                })))
                .into_any_element(),
        );
        let mut cursor_row = None;
        for (scope, id, ic, label, n) in self.side_lists() {
            let on = self.scope == scope;
            let cursor = self.side_cursor.as_ref() == Some(&scope);
            if cursor {
                cursor_row = Some(rows.len());
            }
            rows.push(
                item(id.into(), ic, t(label).into(), &[], n, on, 0.0, None, None)
                    .when(cursor, |d| d.border_color(theme::accent()))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope.clone(), cx)))
                    .into_any_element(),
            );
        }
        rows.push(section(t("side.sources")).into_any_element());
        for (si, src) in self.lib.sources.iter().enumerate() {
            let path = src.path.clone();
            let active = self.scope == Scope::Folder(path.clone());
            let cursor = self.side_cursor == Some(Scope::Folder(path.clone()));
            if cursor {
                cursor_row = Some(rows.len());
            }
            let id = src.id;
            rows.push(
                item(
                    format!("side-src-{si}").into(),
                    Icon::Folder,
                    grid::source_name(src),
                    self.lib.colors_of(&src.path),
                    self.lib.source_counts.get(si).map_or(0, |c| c.of(self.kind)),
                    active,
                    0.0,
                    Some("side-src"),
                    Some(crate::media::shown(&src.path)),
                )
                .when(cursor, |d| d.border_color(theme::accent()))
                .when(self.source_has_folders(si), |row| row.child(self.source_chevron(si, &src.path, cx)))
                .map(|row| self.with_folder_menu(row, &src.path, cx))
                .child(
                    div()
                        .id(("side-remove", si))
                        .absolute()
                        .right(px(8.0))
                        .p_0p5()
                        .rounded(px(theme::R_BADGE))
                        .opacity(0.0)
                        .group_hover("side-src", |s| s.opacity(1.0))
                        .hover(|s| s.bg(theme::raised_hover()))
                        .child(icon(Icon::Close, 12.0, theme::text_dim()))
                        // Not while its dialog is open: the pointer is still
                        // on the ×, and the tooltip would show over the dialog.
                        .when(self.confirm_remove.is_none(), |d| d.tooltip(crate::ui::tip(t("tip.remove-folder"))))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.confirm_remove = Some(id);
                            cx.notify();
                        })),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.set_scope(Scope::Folder(path.clone()), cx)))
                .into_any_element(),
            );
            // Not there, or partly unreadable: said under the folder, where
            // its count would otherwise just look wrong.
            if let Some(issue) = self.lib.source_issues.get(&id) {
                rows.push(
                    div()
                        .id(("side-issue", si))
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap_1()
                        .mx_2()
                        .mb(px(4.0))
                        .pl(px(8.0))
                        .pr_2()
                        .text_xs()
                        .text_color(theme::danger())
                        .child(div().flex_none().pt(px(1.0)).child(icon(Icon::Info, 12.0, theme::danger())))
                        .child(div().flex_grow_1().min_w_0().child(issue.text()))
                        .into_any_element(),
                );
            }
            for (fi, f) in self.tree_rows(si) {
                let open = self.open_folders.contains(&f.path);
                let p = f.path.clone();
                let active = self.scope == Scope::Folder(p.clone());
                let cursor = self.side_cursor == Some(Scope::Folder(p.clone()));
                if cursor {
                    cursor_row = Some(rows.len());
                }
                let hide_path = p.clone();
                let open_path = p.clone();
                let deepest = theme::tree_indent_max(self.sidebar_shown);
                let indent = theme::tree_indent(f.depth).min(deepest);
                // A line down from each open folder above, under its arrow,
                // as in VS Code.
                let guides: Vec<f32> = (1..f.depth).map(theme::tree_indent).filter(|&x| x < indent).collect();
                let full_path = crate::media::shown(&f.path);
                let chevron = icon(Icon::Chevron, 12.0, theme::text_faint());
                let chevron =
                    if open { chevron.with_transformation(Transformation::rotate(percentage(0.25))) } else { chevron };
                let chevron_tip = if open { "tip.hide-subfolders" } else { "tip.show-subfolders" };
                rows.push(
                    item(
                        format!("side-f-{si}-{fi}").into(),
                        Icon::Folder,
                        f.name.clone(),
                        self.lib.colors_of(&f.path),
                        f.count.of(self.kind),
                        active,
                        indent,
                        Some("side-sub"),
                        Some(full_path),
                    )
                    .children(guides.into_iter().map(|x| {
                        div().absolute().top_0().bottom(px(-2.0)).left(px(x - 1.0)).w(px(1.0)).bg(theme::line())
                    }))
                    .when(cursor, |d| d.border_color(theme::accent()))
                    .when(f.has_subfolders, |row| {
                        row.child(
                            div()
                                .id(SharedString::from(format!("side-open-{si}-{fi}")))
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(indent - 8.0))
                                .w(px(14.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(theme::R_BADGE))
                                .hover(|s| s.bg(theme::raised_hover()))
                                .child(chevron)
                                .tooltip(crate::ui::tip(t(chevron_tip)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_open_folder(&open_path);
                                    cx.notify();
                                })),
                        )
                    })
                    .map(|row| self.with_folder_menu(row, &f.path, cx))
                    .child(
                        div()
                            .id(SharedString::from(format!("side-hide-{si}-{fi}")))
                            .absolute()
                            .right(px(8.0))
                            .p_0p5()
                            .rounded(px(theme::R_BADGE))
                            .opacity(0.0)
                            .group_hover("side-sub", |s| s.opacity(1.0))
                            .hover(|s| s.bg(theme::raised_hover()))
                            // An eye, as on a tile: open while the folder
                            // shows, as the tile's is while its file does. It
                            // hides (the hidden list shows it again), unlike
                            // the source's ×, which takes the folder out of
                            // the library.
                            .child(icon(Icon::Eye, 12.0, theme::text_dim()))
                            .tooltip(crate::ui::tip(t("tip.hide-folder")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.set_hidden(hide_path.clone(), true, cx);
                            })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.set_scope(Scope::Folder(p.clone()), cx)))
                    .into_any_element(),
                );
            }
        }

        if !self.lib.excluded.is_empty() {
            rows.push(section(t("side.hidden")).into_any_element());
            for (k, x) in self.lib.excluded.iter().enumerate() {
                let path = x.clone();
                let name = grid::folder_title(x, &self.lib.sources);
                rows.push(
                    div()
                        .id(("side-hidden", k))
                        .group("side-hidden")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .h(px(28.0))
                        .pl_2()
                        .pr_2()
                        .mx_2()
                        .rounded(px(theme::RADIUS))
                        .text_xs()
                        .text_color(theme::text_faint())
                        .child(icon(Icon::Folder, 14.0, theme::text_faint()))
                        .child(div().flex_grow_1().truncate().line_through().child(name))
                        .child(
                            div()
                                .id(("side-show", k))
                                .flex_none()
                                .px_2()
                                .rounded(px(theme::R_BADGE))
                                .text_color(theme::text_dim())
                                .opacity(0.0)
                                .group_hover("side-hidden", |s| s.opacity(1.0))
                                .hover(|s| s.bg(theme::raised_hover()).text_color(theme::text()))
                                .child(t("side.show"))
                                .on_click(cx.listener(move |this, _, _, cx| this.set_hidden(path.clone(), false, cx))),
                        )
                        .into_any_element(),
                );
            }
        }

        // The row the keys moved to stays in view.
        if let Some(k) = cursor_row
            && std::mem::take(&mut self.side_cursor_moved)
        {
            self.sidebar_scroll.scroll_to_item(k);
        }

        glass(theme::R_PANEL)
            .w(px(self.sidebar_shown))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .child(glass_sheen(theme::R_PANEL))
            .child(div().h(px(4.0)).flex_none())
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_grow_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll)
                    .pb_2()
                    .children(rows),
            )
            .child(
                div()
                    .p_2()
                    .border_t_1()
                    .border_color(theme::line())
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(
                        // It gives up its width first in a narrow sidebar (its
                        // label shortens), so the buttons after it stay inside.
                        button("side-add")
                            .flex_grow_1()
                            .flex_shrink_1()
                            .min_w_0()
                            .justify_start()
                            .child(icon(Icon::Plus, 16.0, theme::text_dim()))
                            .child(div().min_w_0().truncate().child(t("side.add")))
                            .on_click(cx.listener(|this, _, _, cx| this.add_folders(cx))),
                    )
                    .child(
                        // rosier's own icon: what opens is about rosier
                        // (and how to support it).
                        button("side-sponsor")
                            // Not while its dialog is open: a tooltip already up
                            // when the button was clicked would stay over the
                            // dialog until something repaints, as gpui checks a
                            // tooltip only when it paints the window.
                            .when(!self.show_sponsor, |b| b.tooltip(crate::ui::tip(t("tip.about"))))
                            .flex_none()
                            .w(px(theme::CONTROL_H))
                            .px_0()
                            .justify_center()
                            .children(crate::ui::app_icon(36).map(|i| gpui::img(i).size(px(18.0)).flex_none()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_sponsor = true;
                                cx.notify();
                            })),
                    )
                    .child(
                        button("side-lang")
                            .tooltip(crate::ui::tip(t("tip.language")))
                            .flex_none()
                            .w(px(theme::CONTROL_H))
                            .px_0()
                            .justify_center()
                            .when(self.lang_menu, |b| b.bg(theme::raised_active()))
                            .child(icon(Icon::Languages, 16.0, theme::text_dim()))
                            .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                                let closed = this.click_closed_a_menu(ev);
                                this.lang_menu = !this.lang_menu && !closed;
                                cx.notify();
                            })),
                    ),
            )
            .children(self.lang_menu.then(|| {
                let cur = crate::i18n::current();
                crate::ui::menu_surface()
                    .id("lang-menu")
                    // Clicks on the list must not reach the folder rows below.
                    .occlude()
                    .absolute()
                    .right(px(8.0))
                    .bottom(px(52.0))
                    .w(px(208.0_f32.min(self.sidebar_shown - 16.0)))
                    .p_1()
                    .flex()
                    .flex_col()
                    .on_mouse_down_out(cx.listener(|this, ev, _, cx| {
                        this.menu_closed_by(ev);
                        this.lang_menu = false;
                        cx.notify();
                    }))
                    .child({
                        // First: follow the system.
                        let on = self.lang_system;
                        div()
                            .id("lang-system")
                            .h(px(theme::ROW_H))
                            .px_2()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .rounded(px(theme::R_SMALL))
                            .text_sm()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::raised_hover()))
                            .child(
                                div()
                                    .w(px(16.0))
                                    .flex_none()
                                    .when(on, |d| d.child(icon(Icon::Check, 14.0, theme::accent()))),
                            )
                            .child(
                                div()
                                    .flex_grow_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(if on { theme::text() } else { theme::text_dim() })
                                    .child(t("lang.system")),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.follow_system_language(cx)))
                    })
                    .child(div().my_1().h(px(1.0)).bg(theme::line()))
                    .children(crate::i18n::LANGS.iter().enumerate().map(|(i, (_, name, _))| {
                        let i_on = i == cur && !self.lang_system;
                        div()
                            .id(("lang", i))
                            .h(px(theme::ROW_H))
                            .px_2()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .rounded(px(theme::R_SMALL))
                            .text_sm()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::raised_hover()))
                            .child(
                                div()
                                    .w(px(16.0))
                                    .flex_none()
                                    .when(i_on, |d| d.child(icon(Icon::Check, 14.0, theme::accent()))),
                            )
                            .child(
                                div()
                                    .flex_grow_1()
                                    .text_color(if i_on { theme::text() } else { theme::text_dim() })
                                    .child(*name),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.set_language(i, cx)))
                    }))
            }))
            .into_any_element()
    }

    /// The bottom bar. The sidebar toggle and where we are sit on the left,
    /// and the sort order and tile size on the right.
    fn render_status(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // Where we are, as a quiet breadcrumb: source / folder / subfolder.
        // A folder above the one shown opens on a click.
        let crumbs: Vec<(String, Option<std::path::PathBuf>)> = match &self.scope {
            Scope::All => vec![(t("side.all").into(), None)],
            Scope::Favorites => vec![(t("side.favorites").into(), None)],
            Scope::Rated => vec![(t("side.rated").into(), None)],
            Scope::Continue => vec![(t("side.continue").into(), None)],
            Scope::Hidden => vec![(t("side.hidden_files").into(), None)],
            Scope::Folder(p) => {
                grid::folder_crumbs(p, &self.lib.sources).into_iter().map(|(name, path)| (name, Some(path))).collect()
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
                div()
                    .id(("crumb", k))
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
        let meta = self.status_meta();
        let toggle = button("sidebar-toggle")
            .tooltip(crate::ui::tip(t("help.sidebar")))
            .h(px(24.0))
            .px_2()
            .child(icon(Icon::Sidebar, 16.0, if self.sidebar_visible { theme::text_faint() } else { theme::text() }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sidebar_visible = !this.sidebar_visible;
                cx.notify();
            }));
        let sorts = [
            (SortBy::Name, t(own_order(&self.scope))),
            (SortBy::Taken, t("tool.sort.taken")),
            (SortBy::Date, t("tool.sort.date")),
            (SortBy::Size, t("tool.sort.size")),
        ];
        // The button sorting now shows which way: ↓ descending, ↑ ascending.
        let sort_ctl = segmented().children(sorts.into_iter().map(|(s, label)| {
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
        }));
        // In a folder: its own files only, or its subfolders' files too.
        let subfolders_ctl = matches!(self.scope, Scope::Folder(_)).then(|| {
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
        });
        // Square tiles or pictures in shape, packed into rows.
        let layout_ctl = segmented().children(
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
        );
        // The icon shows the appearance in use: the system's, light or dark.
        let (scheme_icon, scheme_tip) = match self.scheme_choice {
            None => (Icon::Monitor, "tip.scheme.system"),
            Some(true) => (Icon::Sun, "tip.scheme.light"),
            Some(false) => (Icon::Moon, "tip.scheme.dark"),
        };
        let scheme = button("scheme-toggle")
            .tooltip(crate::ui::tip(t(scheme_tip)))
            .h(px(24.0))
            .px_2()
            .child(icon(scheme_icon, 16.0, theme::text_faint()))
            .on_click(cx.listener(|this, _, _, cx| {
                this.scheme_choice = theme::next_scheme(this.scheme_choice);
                cx.notify();
            }));
        #[cfg(test)]
        let scheme = {
            let drawn = self.test_scheme_button.clone();
            scheme.relative().child(
                gpui::canvas(move |bounds, _, _| drawn.set(Some(bounds)), |_, _, _, _| {}).absolute().size_full(),
            )
        };
        let range = theme::TILE_MAX - theme::TILE_MIN;
        let size_ctl = div()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap_2()
            .child(icon(Icon::TilesSmall, 14.0, theme::text_faint()))
            .child(div().w(px(96.0)).child(self.slider(
                "tile-size".into(),
                ((self.tile_size - theme::TILE_MIN) / range) as f64,
                crate::ui_controls::SliderStyle::on_chrome(),
                None,
                cx,
                move |this, f| {
                    // Larger or smaller tiles, the one at the top left stays.
                    this.anchor_top_left();
                    this.tile_size = theme::TILE_MIN + f as f32 * range;
                    this.rows_dirty = true;
                },
            )))
            .child(icon(Icon::TilesLarge, 16.0, theme::text_faint()));
        div()
            .h(px(theme::STATUS_H + 4.0))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .pl_1()
            .pr(px(theme::GRID_PAD))
            .bg(theme::glass_fill())
            .border_t_1()
            .border_color(theme::line())
            .text_xs()
            .text_color(theme::text_dim())
            .child(toggle)
            .child(title)
            // A long file name gives way (cut with "…"), not the controls.
            .child(div().flex_shrink_1().min_w_0().truncate().text_color(theme::text_faint()).child(meta.join(" · ")))
            .child(div().flex_grow_1())
            // Left of the sort buttons, so those and the slider keep their
            // places.
            .children(subfolders_ctl)
            .child(layout_ctl)
            .child(scheme)
            .child(sort_ctl)
            .child(size_ctl)
            .into_any_element()
    }

    /// A thin scrollbar on the grid's right edge: shows how far down the
    /// library you are, and can be dragged or clicked to jump.
    ///
    /// Rows all have the same height, so the position is computed from the
    /// row count instead of the list's measured (partial) heights.
    fn scrollbar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row_h = self.cell_w.max(1.0);
        let rows = self.rows.rows.len();
        let view_h = f32::from(self.list.viewport_bounds().size.height);
        let content = rows as f32 * row_h;
        // Nothing to scroll: no scrollbar (the track's height is not known
        // yet, so any will do here).
        grid::Scrollbar::new(1.0, view_h, content, 0.0)?;
        let top_px = self.scroll_top();
        let dragging = self.scroll_drag.is_some();
        let list = self.list.clone();
        let view = cx.entity().downgrade();
        Some(
            div()
                .absolute()
                .top(px(8.0))
                .bottom(px(4.0))
                .right(px(1.0))
                .w(px(10.0))
                .child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let Some(bar) =
                                grid::Scrollbar::new(f32::from(bounds.size.height), view_h, content, top_px)
                            else {
                                return;
                            };
                            let (thumb_h, thumb_y) = (bar.thumb, bar.thumb_y);
                            let thumb = gpui::Bounds::new(
                                gpui::point(bounds.origin.x + px(3.0), bounds.origin.y + px(thumb_y)),
                                gpui::size(px(4.0), px(thumb_h)),
                            );
                            let color = if dragging { theme::scrollbar_drag() } else { theme::scrollbar() };
                            window.paint_quad(gpui::fill(thumb, color).corner_radii(px(2.0)));

                            // Scroll so the thumb's top sits at `y` minus `grab`.
                            let scroll_to = {
                                let list = list.clone();
                                move |y: f32, grab: f32| {
                                    let top = bar.scroll_for(y - f32::from(bounds.origin.y), grab);
                                    let (item_ix, offset) = grid::row_offset(top, row_h);
                                    list.scroll_to(gpui::ListOffset { item_ix, offset_in_item: px(offset) });
                                }
                            };
                            {
                                let view = view.clone();
                                let scroll_to = scroll_to.clone();
                                window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, _, app| {
                                    if phase != gpui::DispatchPhase::Bubble
                                        || ev.button != MouseButton::Left
                                        || !bounds.contains(&ev.position)
                                    {
                                        return;
                                    }
                                    let y = f32::from(ev.position.y);
                                    // On the thumb by height across the whole 10 px strip,
                                    // not only its 4 px drawn line: a press a little beside
                                    // it grabs it rather than jumping the list.
                                    let (top, bottom) = (thumb.origin.y, thumb.origin.y + thumb.size.height);
                                    let on_thumb = ev.position.y >= top && ev.position.y < bottom;
                                    // Grabbing the thumb keeps the grab point; clicking
                                    // the track centres the thumb there.
                                    let grab = if on_thumb { y - f32::from(thumb.origin.y) } else { thumb_h / 2.0 };
                                    if !on_thumb {
                                        scroll_to(y, grab);
                                    }
                                    let _ = view.update(app, |this, cx| {
                                        this.scroll_drag = Some(grab);
                                        cx.notify();
                                    });
                                    app.stop_propagation();
                                });
                            }
                            {
                                let view = view.clone();
                                window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, _, app| {
                                    if phase != gpui::DispatchPhase::Bubble {
                                        return;
                                    }
                                    let Some(Some(grab)) = view.read_with(app, |this, _| this.scroll_drag).ok() else {
                                        return;
                                    };
                                    if ev.pressed_button != Some(MouseButton::Left) {
                                        let _ = view.update(app, |this, cx| {
                                            this.scroll_drag = None;
                                            cx.notify();
                                        });
                                        return;
                                    }
                                    scroll_to(f32::from(ev.position.y), grab);
                                    let _ = view.update(app, |_, cx| cx.notify());
                                });
                            }
                            window.on_mouse_event(move |ev: &gpui::MouseUpEvent, _, _, app| {
                                if ev.button == MouseButton::Left {
                                    let _ = view.update(app, |this, cx| {
                                        if this.scroll_drag.take().is_some() {
                                            cx.notify();
                                        }
                                    });
                                }
                            });
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        )
    }

    /// Queues thumbnails for the rows past the screen: two screens below,
    /// one above, nearest first. The list draws its overdraw rows only on
    /// its first frame after a rebuild, so they cannot be relied on to ask
    /// for them; without this, every Page Down started on empty tiles.
    pub(crate) fn want_rows_ahead(&mut self) {
        let h = self.cell_w.max(1.0);
        let n = self.rows.rows.len();
        // Tiles on screen still waiting come first: made alongside them,
        // the rows ahead slowed a folder's first screen by a tenth.
        if n == 0 || !self.thumbs.wanted.is_empty() {
            return;
        }
        let top = self.scroll_top();
        let page = self.page_rows();
        let first = ((top / h).floor() as usize).min(n - 1);
        let last = (((top + self.grid_h) / h).ceil() as usize).min(n);
        let below = last..(last + 2 * page).min(n);
        let above = first.saturating_sub(page)..first;
        for row in below.chain(above.rev()) {
            for k in 0..self.rows.rows[row].len() {
                let i = self.rows.rows[row][k];
                self.thumbs.want_ahead(i);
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

    /// The status bar's words after the list's name: how many files, the
    /// selected one, and what is still going on.
    pub(crate) fn status_meta(&self) -> Vec<String> {
        let mut meta = vec![crate::i18n::tn("grid.items", self.shown.len(), &[("n", thousands(self.shown.len()))])];
        if self.private {
            meta.insert(0, t("status.private").into());
        }
        // The selected file, so the keys need no pointer to say what is
        // selected (the tile shows its name only on hover).
        if let Some(e) = self.selected.filter(|i| self.shown.contains(i)).and_then(|i| self.lib.entries.get(i)) {
            let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            meta.push(format!("{name} ({})", human_size(e.size)));
        }
        // Folders being read: added ones show up as they are found.
        if self.indexing && self.loaded {
            meta.push(t("status.scanning").into());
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

    /// One tile, square or (justified) as wide as its slot: the thumbnail
    /// cropped to fill it, name and size on hover, a ring when selected, a
    /// heart when it is a favorite.
    fn tile(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let entry = &self.lib.entries[i];
        // What a click acts on. A rescan can land after the tiles were drawn
        // and before the click is delivered, which leaves `i` to another
        // file, so the listeners look the file up again.
        let file: std::rc::Rc<Path> = entry.path.as_path().into();
        let side = self.cell_w - theme::TILE_GAP;
        let tile_w = if self.justified { (self.rows.span(i).1 - theme::TILE_GAP).max(1.0) } else { side };
        // A video under the resting pointer plays in place of its still.
        let playing = self.tile_play.as_ref().filter(|tp| tp.entry == i).and_then(|tp| tp.frame.as_ref());
        let thumb = match playing.or(self.thumbs.get(i)) {
            Some(image) => {
                // Cover: the shorter side fills the tile and the tile clips
                // the rest. Sized by hand; object_fit did not constrain.
                let sz = image.size(0);
                let (w, h) = (i32::from(sz.width).max(1) as f32, i32::from(sz.height).max(1) as f32);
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
        };
        let name = entry.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let info = div()
            .absolute()
            .bottom_0()
            .left_0()
            .w_full()
            .px_2()
            .py_2()
            .bg(gpui::linear_gradient(
                0.0,
                gpui::linear_color_stop(gpui::rgba(0x000000d0), 0.0),
                gpui::linear_color_stop(gpui::rgba(0x00000000), 1.0),
            ))
            .text_xs()
            .text_color(gpui::white())
            .opacity(0.0)
            .group_hover("tile", |s| s.opacity(1.0))
            .child(div().truncate().child(name))
            .child(div().text_color(gpui::rgba(0xffffffb0)).child(human_size(entry.size)));
        // Videos show their length and books their page count once known;
        // how far a video was watched runs along the bottom edge.
        let badge = match entry.kind {
            Kind::Video => Some(tile_badge(Icon::Play, 10.0, self.lib.duration(i).map(clock))),
            // Books: a book mark with the page count once it is known.
            // A small pink bookmark after it when a page is bookmarked, and a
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
                // A check once it was read to its end; a click takes it off.
                .when(self.lib.is_finished(i), |d| {
                    let file = file.clone();
                    d.child(
                        div()
                            .id(("tile-finished", i))
                            .debug_selector(|| "tile-finished".into())
                            .cursor_pointer()
                            .tooltip(crate::ui::tip(t("tip.finished")))
                            .child(icon(Icon::Check, 12.0, gpui::white()))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if let Some(i) = this.lib.find(&file) {
                                    this.unfinish(i, cx);
                                }
                            })),
                    )
                }),
            ),
            Kind::Image => None,
        };
        let progress = self.lib.progress(i).map(|f| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(3.0))
                .bg(gpui::rgba(0xffffff40))
                .child(div().h_full().w(px(tile_w * f)).bg(theme::media_accent()))
        });
        // Heart: always shown for favorites, on hover otherwise; click toggles.
        let is_fav = self.lib.is_favorite(i);
        let fav = div()
            .id(("tile-fav", i))
            .absolute()
            .top_2()
            .right_2()
            .p_1()
            .rounded_full()
            .bg(theme::scrim_light())
            .cursor_pointer()
            .hover(|s| s.bg(theme::scrim()))
            .when(!is_fav, |d| d.opacity(0.0).group_hover("tile", |s| s.opacity(1.0)))
            .child(icon(
                if is_fav { Icon::HeartFill } else { Icon::Heart },
                14.0,
                if is_fav { theme::media_accent_hover() } else { gpui::rgba(0xffffffe0) },
            ))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener({
                let file = file.clone();
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    let Some(i) = this.lib.find(&file) else { return };
                    // The heart's tile becomes the selected one, so the keys
                    // pressed next (Ctrl+5) act on it too.
                    this.select(i);
                    this.toggle_favorite(i, cx);
                }
            }));
        // Eye, left of the heart: on hover, or always (crossed out) on a
        // hidden file; click hides the file from the library or shows it
        // again. The tile stays until the grid changes list.
        let is_hidden = self.lib.is_hidden(i);
        let hide = div()
            .id(("tile-hide", i))
            .absolute()
            .top_2()
            .right(px(36.0))
            .p_1()
            .rounded_full()
            .bg(theme::scrim_light())
            .cursor_pointer()
            .hover(|s| s.bg(theme::scrim()))
            .when(!is_hidden, |d| d.opacity(0.0).group_hover("tile", |s| s.opacity(1.0)))
            .child(icon(if is_hidden { Icon::EyeOff } else { Icon::Eye }, 14.0, gpui::rgba(0xffffffe0)))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener({
                let file = file.clone();
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(i) = this.lib.find(&file) {
                        this.toggle_hidden(i, cx);
                    }
                }
            }));
        // ×, left of the eye, in Continue watching only, on hover. A click
        // takes the file off the list.
        let drop = (self.scope == Scope::Continue).then(|| {
            div()
                .id(("tile-drop", i))
                .absolute()
                .top_2()
                .right(px(64.0))
                .p_1()
                .rounded_full()
                .bg(theme::scrim_light())
                .cursor_pointer()
                .hover(|s| s.bg(theme::scrim()))
                .opacity(0.0)
                .group_hover("tile", |s| s.opacity(1.0))
                .tooltip(crate::ui::tip(t("tip.drop-continue")))
                .child(icon(Icon::Close, 14.0, gpui::rgba(0xffffffe0)))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener({
                    let file = file.clone();
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(i) = this.lib.find(&file) {
                            this.drop_from_continue(i, cx);
                        }
                    }
                }))
        });
        // A hidden file shows dimmed while it is still in the grid.
        let veil = is_hidden.then(|| div().absolute().top_0().left_0().size_full().bg(gpui::rgba(0x000000a0)));
        // Stars, bottom right, for rated files.
        let stars = self.lib.rating(i);
        let rating = (stars > 0).then(|| {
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
        });
        let selected = self.selected == Some(i);
        div()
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
            .child(thumb)
            .children(veil)
            .children(badge)
            .children(progress)
            .children(rating)
            .child(hide)
            .child(fav)
            .children(drop)
            .child(info)
            .children(selected.then(|| {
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
                        // Twice the tile in physical pixels, 640 at most
                        // on the longer side.
                        let k = 2.0f32.min(640.0 / tile_w.max(side).max(1.0));
                        let px = ((tile_w * k) as u32, (side * k) as u32);
                        if *hovered {
                            this.hover_tile(Some(i), px, cx);
                        } else if this.tile_hovered == Some(i) {
                            this.hover_tile(None, (0, 0), cx);
                        }
                    },
                ))
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                // Click plays the file in the pane being picked for, or else
                // in the focused pane.
                let Some(i) = this.lib.find(&file) else { return };
                this.selected = Some(i);
                this.side_cursor = None;
                this.open(i, cx);
                cx.notify();
            }))
            .into_any_element()
    }
}

/// The mark in a tile's corner: an icon and, once known, a label.
fn tile_badge(ic: Icon, size: f32, label: Option<String>) -> gpui::Div {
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

/// The name of a list's own order, the first of the sort buttons: paths for
/// folders, when added for favorites, stars for rated, most recent first
/// for videos to continue.
fn own_order(scope: &Scope) -> &'static str {
    match scope {
        Scope::Favorites => "tool.sort.added",
        Scope::Rated => "tool.sort.stars",
        Scope::Continue => "tool.sort.recent",
        Scope::All | Scope::Folder(_) | Scope::Hidden => "tool.sort.path",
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

/// The folder menu's row that opens the folder, named for the system's file
/// manager.
fn open_in_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "folder.open_finder"
    } else if cfg!(windows) {
        "folder.open_explorer"
    } else {
        "folder.open_files"
    }
}

#[cfg(test)]
mod own_order_tests {
    use super::*;

    #[test]
    fn each_list_names_its_own_order() {
        assert_eq!(own_order(&Scope::All), "tool.sort.path");
        assert_eq!(own_order(&Scope::Hidden), "tool.sort.path");
        assert_eq!(own_order(&Scope::Favorites), "tool.sort.added");
        assert_eq!(own_order(&Scope::Rated), "tool.sort.stars");
        assert_eq!(own_order(&Scope::Continue), "tool.sort.recent");
    }
}

/// How much a picture `w` x `h` is scaled in a tile `tile_w` x `side`: to
/// cover it, 2 px over on every side, or with `whole` to fit inside it.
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
