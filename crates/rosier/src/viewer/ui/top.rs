//! The bar at the top of the viewer.

use gpui::prelude::*;
use gpui::{AnyElement, Context, HoverListenerMode, div, px};

use super::info::i18n_count;
use super::menus::{book_menu_el, fit_menu_el};
use crate::app::{PaneMenu, Rosier};
use crate::assets::Icon;
use crate::boards::Boards;
use crate::i18n::t;
use crate::theme;
use crate::ui::{DrawnAs as _, button, icon};
use crate::viewer::Viewer;

/// The bar of a `corner`, known to the tests as `name`.
fn corner_bar(name: &'static str) -> gpui::Div {
    crate::ui::floating_bar().floats_as(|| name.into()).flex().items_center().h(px(theme::TOOLBAR_H - 8.0)).px_2()
}

impl Boards {
    /// While pictures of the board have the panes, the way back to what was there.
    fn board_bar(&self, cx: &mut Context<Rosier>) -> Option<gpui::Div> {
        let shown = self.lent_panes()?.shown();
        Some(
            div().absolute().top(px(60.0)).left_0().w_full().flex().justify_center().child(
                crate::ui::floating_bar()
                    .occlude()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h(px(36.0))
                    .text_sm()
                    .text_color(theme::text())
                    .child(i18n_count(shown))
                    .child(
                        button("board-return")
                            .h(px(26.0))
                            .bg(theme::raised_active())
                            .child(t("board.return"))
                            .on_click(cx.listener(|this, _, _, cx| this.back_from_board(cx))),
                    ),
            ),
        )
    }
}

impl Rosier {
    /// The bars along the top of the window, with the layout and the view in the
    /// middle, the way back to the library at the left and the details at the
    /// right. They show with the controls, or while the pointer is near.
    ///
    /// In a `narrow` window the top bar keeps the layout and full screen, and
    /// Browse shows its icon only, so nothing piles up.
    pub(super) fn top_zone(&self, tix: usize, narrow: bool, cx: &mut Context<Self>) -> gpui::Div {
        let sync_btn = |cx: &mut Context<Self>| {
            button("split-sync")
                .tooltip(crate::ui::tip(t("help.syncview")))
                .child(icon(
                    Icon::Link,
                    16.0,
                    if self.viewer.panes.sync_view { theme::accent() } else { theme::text_dim() },
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.viewer.toggle_sync_view(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        cx,
                    );
                }))
                .into_any_element()
        };
        let pip_btn = |cx: &mut Context<Self>| {
            button("split-pip")
                .tooltip(crate::ui::tip(t("help.pip")))
                .child(icon(
                    Icon::Pip,
                    16.0,
                    if self.viewer.pip.window.is_some() { theme::accent() } else { theme::text_dim() },
                ))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_pip(cx)))
                .into_any_element()
        };
        // Narrow, they go into a "…" menu instead of away.
        let (view_settings, more) = if narrow {
            let mut more = super::controls::view_settings(&self.viewer, tix, cx);
            if self.viewer.panes.len() > 1 {
                more.push(sync_btn(cx));
            }
            more.push(pip_btn(cx));
            (Vec::new(), more)
        } else {
            (super::controls::view_settings(&self.viewer, tix, cx), Vec::new())
        };
        let more_btn = narrow.then(|| {
            button("split-more")
                .tooltip(crate::ui::tip(t("tip.more")))
                .when(self.viewer.controls.more, |d| d.bg(theme::raised_hover()))
                .child(icon(
                    Icon::More,
                    16.0,
                    if self.viewer.controls.more { theme::accent() } else { theme::text_dim() },
                ))
                .on_click(cx.listener(|this, ev: &gpui::ClickEvent, _, cx| {
                    let closed = this.base.input.click_closed(ev, "top-more");
                    this.viewer.controls.toggle_more(closed);
                    cx.notify();
                }))
        });
        let more_menu = (narrow && self.viewer.controls.more).then(|| {
            crate::ui::menu_surface()
                .id("top-more")
                .floats_as(|| "top-more".into())
                .occlude()
                .absolute()
                .top(px(52.0))
                .right(px(0.0))
                .p_1()
                .flex()
                .flex_row()
                .gap_1()
                .children(more)
                .on_mouse_down_out(cx.listener(|this, ev, _, cx| {
                    this.base.input.menu_closed_by(ev, "top-more");
                    this.viewer.controls.more = false;
                    cx.notify();
                }))
        });

        let toolbar = crate::ui::floating_bar()
            .floats_as(|| "top-bar".into())
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(px(theme::TOOLBAR_H - 8.0))
            .px_2()
            .child(layout_button(&self.viewer, cx))
            .children(self.base.settings.features().boards().map(|on| self.board_buttons(on, cx)))
            .when(!narrow, |d| d.child(div().w(px(1.0)).h(px(20.0)).bg(theme::line())))
            .children(view_settings)
            .when(self.viewer.panes.len() > 1 && !narrow, |d| d.child(sync_btn(cx)))
            .child(div().w(px(1.0)).h(px(20.0)).bg(theme::line()))
            .when(!narrow, |d| d.child(pip_btn(cx)))
            .children(more_btn)
            .child(
                button("split-full")
                    .tooltip(crate::ui::tip(t("help.full")))
                    .child(icon(Icon::Fullscreen, 16.0, theme::text_dim()))
                    .on_click(cx.listener(|_, _, window, cx| {
                        window.toggle_fullscreen();
                        cx.notify();
                    })),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(72.0))
            .group("topbar")
            .flex()
            .justify_center()
            .pt(px(theme::GUTTER))
            .child(
                div()
                    .relative()
                    .when(
                        !self.viewer.controls.shown
                            && !self.viewer.controls.more
                            && !self.viewer.controls.menu().is_some_and(|(_, menu)| menu.below_top_bar())
                            && !self.viewer.controls.layouts,
                        |d| d.opacity(0.0).group_hover("topbar", |s| s.opacity(1.0)),
                    )
                    .child(toolbar)
                    .children(match self.viewer.controls.menu() {
                        Some((ix, PaneMenu::Fit)) => {
                            Some(fit_menu_el(&self.viewer, &self.base.lib, &self.base.settings, ix, cx))
                        }
                        Some((ix, PaneMenu::Book)) => Some(book_menu_el(
                            &self.viewer,
                            &self.base.lib,
                            &self.base.settings,
                            &self.base.pictures,
                            ix,
                            cx,
                        )),
                        _ => None,
                    })
                    .children(more_menu),
            )
            .children(self.boards.board_bar(cx))
            .children(details_bar(&self.viewer, &self.base.record, tix, cx))
            .child(library_bar(&self.viewer, narrow, cx))
    }

    /// The board, one press away from what is on screen. The plus puts that on it, of
    /// every pane.
    fn board_buttons(&self, on: crate::features::On<crate::features::Boards>, cx: &mut Context<Self>) -> gpui::Div {
        let color = if self.boards.stand.is_open() { theme::accent() } else { theme::text() };
        div()
            .flex()
            .flex_row()
            .items_center()
            .child(
                button("top-board")
                    .tooltip(crate::ui::tip(format!("{} (G)", t("board.open"))))
                    .child(icon(Icon::Board, 16.0, color))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_board(cx))),
            )
            .child(
                button("top-board-add")
                    .tooltip(crate::ui::tip(if self.viewer.panes.len() > 1 {
                        t("board.add-panes").to_string()
                    } else {
                        format!("{} (Shift+G)", t("board.add"))
                    }))
                    .child(icon(Icon::Plus, 14.0, theme::text()))
                    .on_click(cx.listener(move |this, _, _, cx| this.panes_to_board(on, cx))),
            )
    }
}

/// A place at the top for a bar of its own, seen while the controls or the
/// layouts show, or `stays`, and under the pointer.
fn corner(viewer: &Viewer, stays: bool) -> gpui::Div {
    div().absolute().top(px(theme::GUTTER)).when(!viewer.controls.shown && !viewer.controls.layouts && !stays, |d| {
        d.opacity(0.0).group_hover("topbar", |s| s.opacity(1.0))
    })
}

/// The button of the file's details, apart at the right. The panel opens below
/// it. Private mode shows its eye there too, for videos as well.
fn details_bar(
    viewer: &Viewer,
    record: &crate::record::Record,
    tix: usize,
    cx: &mut Context<Rosier>,
) -> Option<gpui::Div> {
    let picture = viewer.panes[tix].play.video.is_none() && viewer.panes[tix].current().is_some();
    (picture || record.private().on()).then(|| {
        corner(viewer, viewer.details.show_info).right(px(theme::GUTTER)).child(
            corner_bar("private-bar")
                // Private mode: nothing watched here is kept.
                .when(record.private().on(), |d| {
                    d.child(div().id("private-mark").px_1().tooltip(crate::ui::tip(t("status.private"))).child(icon(
                        Icon::EyeOff,
                        16.0,
                        theme::accent(),
                    )))
                })
                .when(picture, |d| {
                    d.child(
                        button("split-info")
                            .tooltip(crate::ui::tip(t("help.info")))
                            .child(icon(
                                Icon::Info,
                                16.0,
                                if viewer.details.show_info { theme::accent() } else { theme::text_dim() },
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.viewer.details.toggle_info(&this.viewer.panes, &this.base.lib, cx);
                            })),
                    )
                }),
        )
    })
}

/// The way back to the library, apart from the settings at the left.
fn library_bar(viewer: &Viewer, narrow: bool, cx: &mut Context<Rosier>) -> gpui::Div {
    corner(viewer, false).left(px(theme::GUTTER)).child(
        corner_bar("details-bar").child(
            button("split-back")
                .tooltip(crate::ui::tip(t("tool.view.grid")))
                .child(icon(Icon::Grid, 16.0, theme::text_dim()))
                .when(!narrow, |d| d.child(t("tool.view.grid")))
                .on_click(cx.listener(|this, _, _, cx| this.screens().browse(None, cx))),
        ),
    )
}

/// The layout button of the top bar. It shows the current layout's icon,
/// and under the pointer the four layouts open below it.
fn layout_button(viewer: &Viewer, cx: &mut Context<Rosier>) -> AnyElement {
    let layouts = [
        (1usize, false, Icon::Split1, "tip.split1"),
        (2, false, Icon::Split2v, "tip.split2stacked"),
        (2, true, Icon::Split2, "tip.split2side"),
        (4, false, Icon::Split4, "tip.split4"),
    ];
    let now = layouts
        .iter()
        .find(|(n, side, _, _)| viewer.panes.len() == *n && (*n != 2 || viewer.panes.split_side == *side))
        .map_or(Icon::Split1, |l| l.2);
    // Panes that take each other's settings, under the layouts with more
    // than one.
    let on = viewer.panes.sync_settings;
    let sync = (viewer.panes.len() > 1).then(|| {
        div()
            .id("sync-settings")
            .mt_1()
            .pt_1()
            .border_t_1()
            .border_color(theme::line())
            .child(
                crate::viewer::ui::menus::drawn_menu_row(
                    "sync-settings-row".into(),
                    Icon::Link,
                    "layout.syncsettings",
                    on,
                )
                .child(crate::ui::keycap("E"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.viewer.toggle_sync_settings(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        cx,
                    );
                })),
            )
            .into_any_element()
    });
    let menu = viewer.controls.layouts.then(|| {
        div()
            .id("layout-menu")
            .floats_as(|| "layout-menu".into())
            // The panes under it must not see the pointer, which would
            // close it (see pointer_moved).
            .occlude()
            .absolute()
            // Right below the button, its top padding bridging the gap:
            // the pointer never crosses a pane on its way down.
            .top_full()
            .left(px(-8.0))
            .pt(px(12.0))
            .child(
                crate::ui::menu_surface().w(px(220.0)).p_1().flex().flex_col().children(
                    layouts
                        .into_iter()
                        .enumerate()
                        .map(|(k, (n, side, ic, tip))| {
                            let active = viewer.panes.len() == n && (n != 2 || viewer.panes.split_side == side);
                            crate::ui::identified(("layout", k))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .h(px(theme::ROW_H))
                                .rounded(px(theme::RADIUS))
                                .cursor_pointer()
                                .text_sm()
                                .text_color(if active { theme::text() } else { theme::text_dim() })
                                .when(active, |d| d.bg(gpui::rgba(0xffffff14)))
                                .hover(|s| s.bg(gpui::rgba(0xffffff1f)))
                                .child(icon(ic, 16.0, if active { theme::accent() } else { theme::text_dim() }))
                                .child(t(tip))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.viewer.panes.put_side_by_side(side);
                                    this.viewer.controls.layouts = false;
                                    this.set_split(n, cx);
                                }))
                                .into_any_element()
                        })
                        .chain(sync),
                ),
            )
    });
    div()
        .id("layout-wrap")
        .relative()
        .occlude()
        .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
        // Opens under the pointer; moving on over a pane closes it.
        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
            if *hovered && !this.viewer.controls.layouts {
                this.viewer.controls.layouts = true;
                cx.notify();
            }
        }))
        .child(
            button("layout")
                // A pen that is not felt before it touches has no pointer over it.
                .on_click(cx.listener(|this, _, _, cx| {
                    this.viewer.controls.layouts = true;
                    cx.notify();
                }))
                .child(icon(now, 16.0, if on && viewer.panes.len() > 1 { theme::accent() } else { theme::text() }))
                .child(icon(Icon::Chevron, 12.0, theme::text_dim())),
        )
        .children(menu)
        .into_any_element()
}
