//! The library's sidebar, with the lists, the folders and the hidden ones, and
//! the strip that sets its width.

use std::path::Path;

use gpui::{
    AnyElement, Context, Div, MouseButton, Pixels, SharedString, Stateful, Transformation, div, percentage, point,
    prelude::*, px, size,
};

use crate::app::{FolderMenu, Rosier};
use crate::assets::Icon;
use crate::folder_colors::Color;
use crate::i18n::{t, thousands};
use crate::library::{Scope, SideFolder};
use crate::theme;
use crate::ui::{DrawnAs, button, glass, glass_sheen, icon};

/// The room between two rows.
const ROW_GAP: f32 = 2.0;

/// A folder's colors after its name, as dots. They are the ones the sidebar
/// shows, each over the edge of the one before, as Finder draws them.
fn color_dots(colors: &[Color]) -> Div {
    let dots = crate::folder_colors::shown(colors).iter().enumerate().map(|(k, &color)| {
        div().size(px(8.0)).rounded_full().bg(theme::folder_color(color)).when(k > 0, |dot| dot.ml(px(-3.0)))
    });
    div().flex_none().flex().flex_row().children(dots)
}

/// The name of a folder in its row. With an `alias`, that is in its place, and
/// the name shows while the pointer is on the row (`group`).
fn named(group: Option<&'static str>, name: String, alias: Option<String>) -> Div {
    let place = div().min_w_0();
    let (Some(alias), Some(group)) = (alias, group) else { return place.truncate().child(name) };
    place
        .flex_grow_1()
        .relative()
        .child(div().truncate().group_hover(group, |s| s.opacity(0.0)).child(alias))
        .child(div().absolute().inset_0().truncate().opacity(0.0).group_hover(group, |s| s.opacity(1.0)).child(name))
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

/// A row of the sidebar that shows a list or a folder.
struct SideRow<'a> {
    id: SharedString,
    icon: Icon,
    name: String,
    /// What stands for the name while folder names are hidden.
    alias: Option<String>,
    colors: &'a [Color],
    count: Option<usize>,
    /// The library shows this one.
    active: bool,
    indent: f32,
    /// Set for a row with a hover action, which takes the place of the count
    /// while the pointer is on the row, so the counts stay in one column.
    group: Option<&'static str>,
    /// A folder's whole path, for its tooltip.
    path: Option<String>,
    /// Whether its tooltip may show.
    tips: bool,
}

impl SideRow<'_> {
    fn draw(self) -> Stateful<Div> {
        let SideRow { id, icon: ic, name: label, alias, colors, count, active, indent, group, path, tips } = self;
        let count_el = div().flex_none().text_xs().text_color(theme::text_faint()).children(count.map(thousands));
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
            .mb(px(ROW_GAP))
            .pl(px(8.0 + indent))
            .pr_2()
            .mx_2()
            .rounded(px(theme::RADIUS))
            .text_sm()
            .cursor_pointer()
            .border_1()
            .when(active, |d| d.bg(theme::raised_active()).border_color(theme::glass_edge()).text_color(theme::text()))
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
                        // Not with its name hidden: that shows under the
                        // pointer, and the folders above stay hidden.
                        Some(_) if alias.is_some() => named(group, label, alias).into_any_element(),
                        Some(path) => named(group, label, None)
                            .id("name")
                            // Not while the folder menu is open: the pointer
                            // is still on the name, and the tooltip would
                            // show over the menu.
                            .when(tips, |name| name.tooltip(crate::ui::tip(path)))
                            .into_any_element(),
                        None => div().min_w_0().truncate().child(label).into_any_element(),
                    })
                    .children((!colors.is_empty()).then(|| color_dots(colors))),
            )
            .child(count_el)
    }
}

/// The row of a list, which is no folder.
///
/// `group` is of the buttons over its end that show under the pointer.
pub(crate) fn list_row(
    id: SharedString,
    icon: Icon,
    name: String,
    count: Option<usize>,
    active: bool,
    group: Option<&'static str>,
) -> Stateful<Div> {
    let row =
        SideRow { id, icon, name, alias: None, colors: &[], count, active, indent: 0.0, group, path: None, tips: true };
    row.draw()
}

/// The name over a part of the sidebar.
fn section(label: &'static str) -> Div {
    div()
        .px_4()
        .pt(px(20.0))
        .pb(px(8.0))
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme::text_faint())
        .child(label)
}

impl Rosier {
    /// The strip between the sidebar and the grid. Dragging it sets the
    /// sidebar's width.
    pub(crate) fn render_sidebar_edge(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let follow = gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                crate::ui_controls::follow_drag(
                    window,
                    view,
                    |this| this.browser.sidebar.drag.is_some(),
                    |this, at, _| {
                        if let Some((from_x, from_w)) = this.browser.sidebar.drag {
                            this.browser.sidebar.pull = from_w + f32::from(at.x) - from_x;
                            this.browser.sidebar.width =
                                this.browser.sidebar.pull.clamp(theme::SIDEBAR_MIN, theme::SIDEBAR_MAX);
                        }
                    },
                    |this, _| {
                        // Pulled well past the narrowest width: the sidebar
                        // closes, as its button closes it, and opens again
                        // at the width it had before the drag.
                        if let Some((_, from_w)) = this.browser.sidebar.drag.take()
                            && this.browser.sidebar.pull < theme::SIDEBAR_CLOSE
                        {
                            this.browser.sidebar.width = from_w;
                            this.browser.sidebar.visible = false;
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
            .left(px(theme::GUTTER + self.browser.sidebar.shown_width))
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
                    .when(self.browser.sidebar.drag.is_none(), |d| {
                        d.opacity(0.0).group_hover("side-edge", |s| s.opacity(1.0))
                    }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.browser.sidebar.drag = Some((f32::from(ev.position.x), this.browser.sidebar.shown_width));
                    this.browser.sidebar.pull = this.browser.sidebar.shown_width;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// The menu of the sidebar folder `dir`, if it is open.
    ///
    /// A right-click opens "Open in" and "Color ▸" where it was, and the colors
    /// show to the right of "Color ▸" while the pointer is on it. C opens the
    /// colors alone, below the folder's row, which is the menu's parent.
    fn render_folder_menu(&self, dir: &Path, cx: &Context<Self>) -> Option<Div> {
        let menu = self.shell.folder_menu.as_ref().filter(|menu| menu.dir == dir)?;
        let column = |panel: Stateful<Div>| panel.occlude().p_1().flex().flex_col();
        let colors_panel = menu.colors.then(|| {
            let colors = self.lib.colors_of(dir);
            let row = |k: usize, label: &'static str, on: bool| {
                crate::ui_menus::menu_row(format!("color-menu-{k}").into(), t(label).to_string(), on)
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
                .when(keyed(FolderMenu::OPEN), |row| row.bg(theme::raised_hover()))
                .on_hover(cx.listener(|this, on: &bool, _, cx| {
                    if *on {
                        this.hover_folder_menu_color(false, cx);
                    }
                }))
                .on_click(cx.listener(|this, _, _, cx| this.open_folder_in_file_manager(cx)));
            let color = crate::ui_menus::menu_row("folder-menu-color".into(), t("folder.color").to_string(), false)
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
        let panel = panel.id("folder-menu-panels").floats_as(|| "folder-menu".into()).occlude().on_mouse_down_out(
            cx.listener(|this, ev, _, cx| {
                this.menu_closed_by(ev, "folder-menu");
                this.shell.folder_menu = None;
                this.keep_from_tiles(ev, cx);
                cx.notify();
            }),
        );
        let placed = gpui::anchored().snap_to_window_with_margin(px(8.0));
        let placed = match menu.at {
            Some(at) => placed.position(at),
            None => placed,
        };
        Some(div().absolute().left(px(24.0)).top(px(theme::ROW_H)).child(gpui::deferred(placed.child(panel))))
    }

    /// The arrow that closes the library folder `dir` (the `si`th), in the
    /// margin left of its icon.
    ///
    /// It shows while the pointer is on the row, and always while the folder is
    /// closed, so the rows of an open library look as they did before it could
    /// close.
    fn source_chevron(&self, si: usize, dir: &Path, cx: &Context<Self>) -> Stateful<Div> {
        let open = self.browser.sidebar.source_open(dir);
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

    /// Gives `row`, that of the sidebar folder `dir`, its menu, which a
    /// right-click opens there.
    fn with_folder_menu(&self, row: Stateful<Div>, dir: &Path, cx: &Context<Self>) -> Stateful<Div> {
        let clicked = dir.to_path_buf();
        row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                this.open_folder_menu(clicked.clone(), ev.position, cx);
            }),
        )
        .children(self.render_folder_menu(dir, cx))
    }

    /// "Library" over the lists, with the filters beside it.
    fn sidebar_header(&self, cx: &mut Context<Self>) -> Div {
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
            .child(self.filter_buttons(cx))
    }

    /// The row of the `si`th library folder.
    fn source_row(&self, si: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let src = &self.lib.sources[si];
        let (id, path) = (src.id, src.path.clone());
        let count = match &self.browser.narrowed {
            Some(n) => n.source(si),
            None => self.lib.source_counts.get(si).map_or(0, |c| c.of(self.browser.kind)),
        };
        SideRow {
            id: format!("side-src-{si}").into(),
            icon: Icon::Folder,
            name: crate::library::source_name(src),
            alias: self.row_alias(si, None),
            colors: self.lib.colors_of(&src.path),
            count: Some(count),
            active: self.browser.scope == Scope::Folder(path.clone()),
            indent: 0.0,
            group: Some("side-src"),
            path: Some(crate::media::shown(&src.path)),
            tips: self.shell.folder_menu.is_none(),
        }
        .draw()
        .when(self.source_has_folders(si), |row| row.child(self.source_chevron(si, &src.path, cx)))
        .map(|row| self.with_folder_menu(row, &src.path, cx))
        .child(
            row_button(("side-remove", si), "side-src", Icon::Close)
                // Not while its dialog is open: the pointer is still
                // on the ×, and the tooltip would show over the dialog.
                .when(self.shell.confirm_remove.is_none(), |d| d.tooltip(crate::ui::tip(t("tip.remove-folder"))))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.shell.confirm_remove = Some(id);
                    cx.notify();
                })),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.set_scope(Scope::Folder(path.clone()), cx)))
    }

    /// What is wrong with library folder `si`, if it is not there or partly
    /// unreadable. It is said under the folder, where the count would otherwise
    /// just look wrong.
    fn source_issue(&self, si: usize, id: i64) -> Option<Stateful<Div>> {
        let issue = self.lib.source_issues.get(&id)?;
        Some(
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
                .child(div().flex_grow_1().min_w_0().child(issue.text())),
        )
    }

    /// The rows of the folders listed under library folder `si`. Those in view alone are
    /// made. With 2,000 folders all of them took a tenth of a second at every frame.
    fn folder_rows(&self, si: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let folders: Vec<usize> = self.tree_rows(si).into_iter().map(|(fi, _)| fi).collect();
        if folders.is_empty() {
            return None;
        }
        let (view, step) = (cx.entity(), px(theme::ROW_H + ROW_GAP));
        // The room under the last one is a margin, as under the other rows.
        let height = step * folders.len() as f32 - px(ROW_GAP);
        let rows = gpui::canvas(
            move |bounds, window, app| {
                let seen = window.content_mask().bounds;
                let row_at = |y: Pixels| ((y - bounds.top()) / step).max(0.0);
                let first = row_at(seen.top()).floor() as usize;
                let end = (row_at(seen.bottom()).ceil() as usize).min(folders.len());
                let mut rows: Vec<(usize, AnyElement)> = view.update(app, |this, cx| {
                    this.reveal_side_folder(si, &folders, (bounds.top(), step), cx);
                    (first..end).filter_map(|k| Some((k, this.folder_row_at(si, folders[k], cx)?))).collect()
                });
                let room = size(bounds.size.width, step).map(gpui::AvailableSpace::Definite);
                for (k, row) in &mut rows {
                    row.layout_as_root(room, window, app);
                    row.prepaint_at(bounds.origin + point(px(0.0), step * *k as f32), window, app);
                }
                rows
            },
            |_, rows, window, app| rows.into_iter().for_each(|(_, mut row)| row.paint(window, app)),
        );
        Some(rows.w_full().h(height).mb(px(ROW_GAP)).into_any_element())
    }

    /// Scrolls to the folder that the keys moved to, if it is one of `folders` of library
    /// folder `si`, whose rows begin at `top` and are `step` high.
    fn reveal_side_folder(
        &mut self,
        si: usize,
        folders: &[usize],
        (top, step): (Pixels, Pixels),
        cx: &mut Context<Self>,
    ) {
        let (true, Some(Scope::Folder(dir))) = (self.browser.sidebar.cursor_moved, &self.browser.sidebar.cursor) else {
            return;
        };
        let all = self.lib.side_folders.get(si);
        let Some(k) = folders.iter().position(|&fi| all.and_then(|all| all.get(fi)).is_some_and(|f| f.path == *dir))
        else {
            return;
        };
        self.browser.sidebar.cursor_moved = false;
        let (seen, from) = (self.browser.sidebar.scroll.bounds(), top + step * k as f32);
        let by = (seen.top() - from).max(px(0.0)) + (seen.bottom() - from - px(theme::ROW_H)).min(px(0.0));
        if by != px(0.0) {
            self.browser.sidebar.scroll.set_offset(self.browser.sidebar.scroll.offset() + point(px(0.0), by));
            cx.notify();
        }
    }

    fn folder_row_at(&self, si: usize, fi: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.lib.side_folders.get(si)?.get(fi)?;
        let cursor = matches!(&self.browser.sidebar.cursor, Some(Scope::Folder(d)) if *d == f.path);
        let row = self.folder_row(si, fi, f, cx).when(cursor, |d| d.border_color(theme::accent()));
        // A margin of its own would be left out.
        Some(div().size_full().child(row).into_any_element())
    }

    /// The row of the folder `f`, the `fi`th under library folder `si`.
    fn folder_row(&self, si: usize, fi: usize, f: &SideFolder, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = f.path.clone();
        let hide_path = p.clone();
        let deepest = theme::tree_indent_max(self.browser.sidebar.shown_width);
        let indent = theme::tree_indent(f.depth).min(deepest);
        // A line down from each open folder above, under its arrow, as in VS
        // Code.
        let guides: Vec<f32> = (1..f.depth).map(theme::tree_indent).filter(|&x| x < indent).collect();
        SideRow {
            id: format!("side-f-{si}-{fi}").into(),
            icon: Icon::Folder,
            name: f.name.clone(),
            alias: self.row_alias(si, Some(fi)),
            colors: self.lib.colors_of(&f.path),
            count: Some(
                self.browser.narrowed.as_ref().map_or_else(|| f.count.of(self.browser.kind), |n| n.folder(&f.path)),
            ),
            active: self.browser.scope == Scope::Folder(p.clone()),
            indent,
            group: Some("side-sub"),
            path: Some(crate::media::shown(&f.path)),
            tips: self.shell.folder_menu.is_none(),
        }
        .draw()
        .children(
            guides
                .into_iter()
                .map(|x| div().absolute().top_0().bottom(px(-2.0)).left(px(x - 1.0)).w(px(1.0)).bg(theme::line())),
        )
        .when(f.has_subfolders, |row| row.child(self.folder_arrow(si, fi, f, indent, cx)))
        .map(|row| self.with_folder_menu(row, &f.path, cx))
        .child(
            row_button(SharedString::from(format!("side-hide-{si}-{fi}")), "side-sub", Icon::Eye)
                // An eye, as on a tile: open while the folder
                // shows, as the tile's is while its file does. It
                // hides (the hidden list shows it again), unlike
                // the source's ×, which takes the folder out of
                // the library.
                .tooltip(crate::ui::tip(t("tip.hide-folder")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.set_hidden(hide_path.clone(), true, cx);
                })),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.set_scope(Scope::Folder(p.clone()), cx)))
    }

    /// The arrow that shows or hides the folders in `f`.
    fn folder_arrow(&self, si: usize, fi: usize, f: &SideFolder, indent: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let open = self.browser.sidebar.open.contains(&f.path);
        let open_path = f.path.clone();
        let chevron = icon(Icon::Chevron, 12.0, theme::text_faint());
        let chevron =
            if open { chevron.with_transformation(Transformation::rotate(percentage(0.25))) } else { chevron };
        let chevron_tip = if open { "tip.hide-subfolders" } else { "tip.show-subfolders" };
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
            }))
    }

    /// The row of the hidden folder `x`, the `k`th.
    fn hidden_row(&self, k: usize, x: &Path, cx: &mut Context<Self>) -> Stateful<Div> {
        let path = x.to_path_buf();
        let name = crate::library::folder_title(x, &self.lib.sources);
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
            .child(named(Some("side-hidden"), name, self.folder_alias(x)).flex_grow_1().line_through())
            .child(
                crate::ui::identified(("side-show", k))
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
    }

    /// "Add folder" and the settings at the foot of the sidebar.
    fn sidebar_foot(&self, cx: &mut Context<Self>) -> Div {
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
                // rosier's own icon in a gear: what opens is about
                // rosier too.
                button("side-settings")
                    // Not while the settings are open: a tooltip already up
                    // when the button was clicked would stay over them
                    // until something repaints, as gpui checks a tooltip
                    // only when it paints the window.
                    .when(self.shell.settings_window.is_none(), |b| b.tooltip(crate::ui::tip(t("settings.title"))))
                    .flex_none()
                    .w(px(theme::CONTROL_H))
                    .px_0()
                    .child(
                        div()
                            .relative()
                            .size(px(26.0))
                            .flex_none()
                            .child(icon(Icon::Gear, 26.0, theme::text_dim()))
                            .children(
                                crate::ui::app_icon(32)
                                    .map(|i| gpui::img(i).absolute().top(px(5.0)).left(px(5.0)).size(px(16.0))),
                            ),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
            )
    }

    pub(crate) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // A folder that left the sidebar takes its menu with it.
        if let Some(menu) = &self.shell.folder_menu
            && !self.side_lists_folder(&menu.dir)
        {
            self.shell.folder_menu = None;
        }
        if self.browser.narrowed_stale {
            self.count_narrowed();
        }
        let mut rows: Vec<AnyElement> = vec![self.sidebar_header(cx).into_any_element()];
        let mut cursor_row = None;
        // The row the keys are on has a border.
        let mut push = |rows: &mut Vec<AnyElement>, row: Stateful<Div>, cursor: bool| {
            if cursor {
                cursor_row = Some(rows.len());
            }
            rows.push(row.when(cursor, |d| d.border_color(theme::accent())).into_any_element());
        };
        for (scope, id, ic, label, count) in self.side_lists() {
            let cursor = self.browser.sidebar.cursor.as_ref() == Some(&scope);
            let row = list_row(id.into(), ic, t(label).into(), Some(count), self.browser.scope == scope, None);
            let row = row.on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope.clone(), cx)));
            push(&mut rows, row, cursor);
        }
        rows.push(section(t("side.sources")).into_any_element());
        let on_folder = |dir: &Path| matches!(&self.browser.sidebar.cursor, Some(Scope::Folder(d)) if d == dir);
        for (si, src) in self.lib.sources.iter().enumerate() {
            push(&mut rows, self.source_row(si, cx), on_folder(&src.path));
            rows.extend(self.source_issue(si, src.id).map(IntoElement::into_any_element));
            rows.extend(self.folder_rows(si, cx));
        }
        rows.push(section(t("side.tags")).into_any_element());
        for (row, cursor) in self.side_tags(cx) {
            push(&mut rows, row, cursor);
        }
        let files = self.side_hidden_files();
        if !self.lib.excluded.is_empty() || files.is_some() {
            rows.push(section(t("side.hidden")).into_any_element());
            for (k, x) in self.lib.excluded.iter().enumerate() {
                push(&mut rows, self.hidden_row(k, x, cx), false);
            }
        }
        if let Some(n) = files {
            let on = self.browser.scope == Scope::Hidden;
            let row =
                list_row("side-hidden-files".into(), Icon::EyeOff, t("side.hidden_files").into(), Some(n), on, None);
            let row = row.on_click(cx.listener(|this, _, _, cx| this.set_scope(Scope::Hidden, cx)));
            push(&mut rows, row, self.browser.sidebar.cursor == Some(Scope::Hidden));
        }

        // The row the keys moved to stays in view. A folder's says itself where it is.
        if let Some(k) = cursor_row
            && std::mem::take(&mut self.browser.sidebar.cursor_moved)
        {
            self.browser.sidebar.scroll.scroll_to_item(k);
        }

        glass(theme::R_PANEL)
            .w(px(self.browser.sidebar.shown_width))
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
                    .track_scroll(&self.browser.sidebar.scroll)
                    .pb_2()
                    .children(rows),
            )
            .child(self.sidebar_foot(cx))
            .into_any_element()
    }
}

/// The button at the right end of a folder's row, seen under the pointer over the
/// row, which is of the group `row`.
fn row_button(id: impl Into<gpui::ElementId>, row: &'static str, mark: Icon) -> gpui::Stateful<gpui::Div> {
    crate::ui::identified(id)
        .absolute()
        .right(px(8.0))
        .p_0p5()
        .rounded(px(theme::R_BADGE))
        .opacity(0.0)
        .group_hover(row, |s| s.opacity(1.0))
        .hover(|s| s.bg(theme::raised_hover()))
        .child(icon(mark, 12.0, theme::text_dim()))
}
