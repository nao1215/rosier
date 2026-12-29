//! What is done to the tiles chosen, over the library, with the list of tags that opens
//! there, and the tags in the sidebar.

use gpui::{AnyElement, Context, Div, MouseButton, SharedString, Stateful, div, prelude::*, px};

use crate::app::Rosier;
use crate::app::tags::{TagMenu, Writes};
use crate::assets::Icon;
use crate::i18n::{t, thousands, tn};
use crate::theme;
use crate::ui::{DrawnAs as _, FloatsOver as _, icon, identified};

/// The room the actions take with their names, and with icons alone.
const WITH_NAMES: f32 = 570.0;
const ICONS: f32 = 262.0;
/// The room of the search box as a button.
const SEARCH_ICON: f32 = 34.0;

/// How the actions share the row over the library with the search box and the buttons for the
/// panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Room {
    /// Everything as it is.
    Names,
    /// The actions without their names.
    Icons,
    /// The search box as a button too.
    SearchIcon,
    /// And no buttons for the panels.
    Alone,
    /// Nor the stars, which the keys give too.
    NoStars,
}

impl Room {
    /// Whether the search box is a button.
    pub(crate) fn search_is_icon(self) -> bool {
        matches!(self, Room::SearchIcon | Room::Alone | Room::NoStars)
    }

    pub(crate) fn has_panels(self) -> bool {
        !matches!(self, Room::Alone | Room::NoStars)
    }
}

impl Room {
    /// What fits in `w`, which the search box and `panels` share with the actions.
    fn of(w: f32, panels: f32) -> Self {
        let beside = w - panels - crate::ui_browse::SEARCH_W;
        if beside >= WITH_NAMES {
            Room::Names
        } else if beside >= ICONS {
            Room::Icons
        } else if w - panels - SEARCH_ICON >= ICONS {
            Room::SearchIcon
        } else if w - SEARCH_ICON >= ICONS {
            Room::Alone
        } else {
            Room::NoStars
        }
    }
}

impl Rosier {
    /// The row for the tiles chosen, for a place `w` wide with the search box and `panels`.
    /// None with no tile chosen, or while the search box has the only room.
    pub(crate) fn chosen_row(&self, w: f32, panels: f32, cx: &mut Context<Self>) -> Option<(Room, AnyElement)> {
        let chosen = self.tiles_to_mark();
        if self.tiles_picked.is_empty() || chosen.is_empty() {
            return None;
        }
        let room = Room::of(w, panels);
        if room.search_is_icon() && self.tagging.search_shown {
            return None;
        }
        let names = room == Room::Names;
        let n = chosen.len();
        let count = if names { tn("chosen.count", n, &[("n", thousands(n))]) } else { thousands(n) };
        let all = |is: &dyn Fn(usize) -> bool| chosen.iter().all(|&i| is(i));
        let (loved, hidden) = (all(&|i| self.lib.is_favorite(i)), all(&|i| self.lib.is_hidden(i)));
        let line = || div().flex_none().w(px(1.0)).h(px(18.0)).bg(theme::glass_edge());
        let action = |id: &'static str, ic: Icon, name: &'static str, on: bool| {
            let color = match on {
                true if matches!(ic, Icon::HeartFill) => theme::heart(),
                true => theme::accent(),
                false => theme::text_dim(),
            };
            identified(id)
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .h(px(26.0))
                .px(px(if names { 7.0 } else { 5.0 }))
                .rounded(px(theme::RADIUS))
                .cursor_pointer()
                .hover(|s| s.bg(theme::raised_hover()))
                .when(!names, |d| d.tooltip(crate::ui::tip(t(name))))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(ic, 16.0, color))
                .when(names, |d| d.child(div().whitespace_nowrap().child(t(name))))
        };
        let hide = !hidden;
        let row = div()
            .drawn_as(|| "chosen".into())
            .flex()
            .flex_row()
            .items_center()
            .gap(px(if names { 7.0 } else { 3.0 }))
            .text_sm()
            .text_color(theme::text_dim())
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child(count),
            )
            .child(
                crate::ui::round_button("chosen-none", 22.0)
                    .hover(|s| s.bg(theme::raised_hover()))
                    .tooltip(crate::ui::tip(t("chosen.none")))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(icon(Icon::Close, 12.0, theme::text_dim()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tiles_picked.clear();
                        this.tiles_from = None;
                        cx.notify();
                    })),
            )
            .child(line())
            .when(room != Room::NoStars, |d| d.child(self.chosen_stars(&chosen, cx)).child(line()))
            .child(
                action("chosen-favorite", if loved { Icon::HeartFill } else { Icon::Heart }, "help.fav", loved)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_favorites_picked(cx))),
            )
            .child(
                div()
                    .relative()
                    .child(
                        action("chosen-tags", Icon::Tag, "side.tags", self.tagging.open)
                            .when(self.tagging.open, |d| d.bg(theme::raised_active()))
                            .on_click(cx.listener(|this, ev, window, cx| {
                                if !this.click_closed(ev, "tag-list") {
                                    this.open_tags(window, cx);
                                }
                            })),
                    )
                    .children(self.tagging.open.then(|| self.tag_list(&chosen, cx))),
            )
            .child(
                action(
                    "chosen-hide",
                    if hidden { Icon::EyeOff } else { Icon::Eye },
                    if hidden { "side.show" } else { "names.hide" },
                    hidden,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let tiles = this.tiles_to_mark();
                    this.set_tiles_hidden(&tiles, hide, cx);
                })),
            );
        Some((room, row.into_any_element()))
    }

    /// The search box in the row, or the button for it.
    pub(crate) fn search_in(&self, room: Option<Room>, cx: &mut Context<Self>) -> AnyElement {
        if !room.is_some_and(Room::search_is_icon) {
            return div().relative().child(self.search.clone()).children(self.searches_kept(cx)).into_any_element();
        }
        let color = if self.query.is_empty() { theme::text_dim() } else { theme::accent() };
        crate::ui::round_button("search-open", 26.0)
            .hover(|s| s.bg(theme::raised_hover()))
            .tooltip(crate::ui::tip(t("help.search")))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(icon(Icon::Search, 15.0, color))
            .on_click(cx.listener(|this, _, window, cx| this.focus_search(window, cx)))
            .into_any_element()
    }

    /// Five stars, lit as those chosen have them in common. A click gives all of them so many,
    /// or takes them away.
    fn chosen_stars(&self, chosen: &[usize], cx: &mut Context<Self>) -> Div {
        let first = chosen.first().map_or(0, |&i| self.lib.rating(i));
        let same = if chosen.iter().all(|&i| self.lib.rating(i) == first) { first } else { 0 };
        let lit = self.tagging.star_over.unwrap_or(same);
        div().flex_none().flex().flex_row().children((1..=5u8).map(|n| {
            let on = n <= lit;
            crate::ui::round_button(SharedString::from(format!("chosen-star-{n}")), 21.0)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon(
                    if on { Icon::StarFill } else { Icon::Star },
                    15.0,
                    if on { theme::star() } else { theme::text_dim() },
                ))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    if *over {
                        this.tagging.star_over = Some(n);
                    } else {
                        this.tagging.star_over.take_if(|at| *at == n);
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tagging.star_over = None;
                    let stars = if same == n { 0 } else { n };
                    let tiles = this.tiles_to_mark();
                    this.set_ratings(&tiles, stars, cx);
                }))
        }))
    }

    /// The tags to put on the tiles chosen, each with a box that is checked when all have it
    /// and has a line when some do.
    fn tag_list(&self, chosen: &[usize], cx: &mut Context<Self>) -> AnyElement {
        let names = self.lib.tags.names();
        let last = names.len();
        let keyed = |k: usize| self.tagging.cursor == Some(k);
        let rows: Vec<_> = names
            .into_iter()
            .enumerate()
            .map(|(k, name)| {
                let (on, picked) = (self.tag_on_chosen(chosen, &name), name.clone());
                crate::ui::menu_item(SharedString::from(format!("tag-pick-{k}")))
                    .when(keyed(k), |d| d.bg(theme::raised_hover()))
                    .child(check_box(on))
                    .child(
                        div()
                            .flex_grow_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if on == Some(false) { theme::text_dim() } else { theme::text() })
                            .child(name),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_tag(&picked, cx)))
            })
            .collect();
        let new = match self.tagging.writing.as_ref().filter(|(what, _)| *what == Writes::ForChosen) {
            Some((_, input)) => div().p_1().child(input.clone()).into_any_element(),
            None => crate::ui::menu_item("tag-new")
                .when(keyed(last), |d| d.bg(theme::raised_hover()))
                .child(icon(Icon::Plus, 16.0, theme::text_dim()))
                .child(div().text_color(theme::text()).child(t("tag.new")))
                .on_click(cx.listener(|this, _, window, cx| this.write_tag(Writes::ForChosen, window, cx)))
                .into_any_element(),
        };
        let panel = crate::ui::menu_surface()
            .id("tag-list")
            .floats_as(|| "tag-list".into())
            .occlude()
            .w(px(236.0))
            .p_1()
            .flex()
            .flex_col()
            .text_sm()
            .keeps_presses()
            .on_mouse_down_out(cx.listener(|this, ev, _, cx| {
                this.menu_closed_by(ev, "tag-list");
                this.close_tag_list(cx);
                this.keep_from_tiles(ev, cx);
            }))
            .when(last > 0, |d| {
                let list = div().id("tag-rows").max_h(px(320.0)).overflow_y_scroll().track_scroll(&self.tagging.scroll);
                let list = list.flex().flex_col().children(rows);
                d.child(list).child(div().flex_none().h(px(1.0)).my_1().bg(theme::line()))
            })
            .child(new);
        let placed = gpui::anchored().snap_to_window_with_margin(px(8.0)).child(panel);
        div().absolute().left_0().top(px(30.0)).child(gpui::deferred(placed)).into_any_element()
    }

    /// Closes the list of tags. A name half written is made a tag, as one in the sidebar is.
    fn close_tag_list(&mut self, cx: &mut Context<Self>) {
        self.finish_tag(true, cx);
        self.tagging.open = false;
        self.tagging.cursor = None;
        cx.notify();
    }

    /// The tags in the sidebar, under "Tags", with whether the keys are on each. The last row is
    /// for a new one.
    pub(crate) fn side_tags(&self, cx: &mut Context<Self>) -> Vec<(Stateful<Div>, bool)> {
        use crate::library::Scope;
        let mut rows = Vec::new();
        for (k, (name, count)) in self.tagging.counts.iter().enumerate() {
            let scope = Scope::Tag(name.clone());
            let on_it = self.side_cursor.as_ref() == Some(&scope);
            let renamed = self
                .tagging
                .writing
                .as_ref()
                .filter(|(what, _)| matches!(what, Writes::Rename(from) if Some(from) == name.as_ref()));
            if let Some((_, input)) = renamed {
                rows.push((self.side_tag_input(input.clone(), cx), false));
                continue;
            }
            let label = name.clone().unwrap_or_else(|| t("tag.all").into());
            let id = SharedString::from(format!("side-tag-{k}"));
            let row = crate::ui_sidebar::list_row(id, Icon::Tag, label, *count, self.scope == scope);
            let row = row.on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope.clone(), cx)));
            let row = match name {
                Some(name) => {
                    let asked = name.clone();
                    row.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            this.open_tag_menu(asked.clone(), ev.position, cx);
                        }),
                    )
                    .children(self.tag_menu(name, cx))
                }
                None => row,
            };
            rows.push((row, on_it));
        }
        let new = match self.tagging.writing.as_ref().filter(|(what, _)| *what == Writes::New) {
            Some((_, input)) => self.side_tag_input(input.clone(), cx),
            None => identified("side-tag-new")
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(theme::ROW_H))
                .px_2()
                .mx_2()
                .rounded(px(theme::RADIUS))
                .border_1()
                .border_color(gpui::rgba(0x00000000))
                .text_sm()
                .text_color(theme::text_faint())
                .cursor_pointer()
                .hover(|s| s.bg(theme::raised()).text_color(theme::text()))
                .child(icon(Icon::Plus, 16.0, theme::text_faint()))
                .child(div().min_w_0().truncate().child(t("tag.new")))
                .on_click(cx.listener(|this, _, window, cx| this.write_tag(Writes::New, window, cx))),
        };
        rows.push((new, false));
        rows
    }

    fn side_tag_input(&self, input: gpui::Entity<crate::search::SearchInput>, cx: &mut Context<Self>) -> Stateful<Div> {
        identified("side-tag-input").mx_2().my_0p5().child(input).on_mouse_down_out(cx.listener(|this, _, _, cx| {
            // What was written is kept, as with the name of a board.
            this.finish_tag(true, cx);
        }))
    }

    /// The menu of the tag `name`, if it is open.
    fn tag_menu(&self, name: &str, cx: &mut Context<Self>) -> Option<Div> {
        let menu = self.tagging.menu.as_ref().filter(|menu| menu.name == name)?;
        let row = |id: &'static str, k: usize, label: &'static str| {
            crate::ui::menu_item(id)
                .when(menu.cursor == Some(k), |d| d.bg(theme::raised_hover()))
                .child(div().flex_grow_1().min_w_0().truncate().child(t(label)))
                .on_click(cx.listener(move |this, _, window, cx| this.pick_tag_menu_row(k, window, cx)))
        };
        let delete = if menu.sure { "tag.delete-sure" } else { "tag.delete" };
        let panel = crate::ui::menu_surface()
            .id("tag-menu")
            .floats_as(|| "tag-menu".into())
            .occlude()
            .min_w(px(168.0))
            .p_1()
            .flex()
            .flex_col()
            .text_color(theme::text_dim())
            .child(row("tag-rename", TagMenu::RENAME, "board.rename"))
            .child(row("tag-delete", TagMenu::DELETE, delete).when(menu.sure, |d| d.text_color(theme::danger())))
            .on_mouse_down_out(cx.listener(|this, ev, _, cx| {
                this.menu_closed_by(ev, "tag-menu");
                this.tagging.menu = None;
                this.keep_from_tiles(ev, cx);
                cx.notify();
            }));
        let placed = gpui::anchored().snap_to_window_with_margin(px(8.0)).position(menu.at).child(panel);
        Some(div().absolute().left_0().top_0().child(gpui::deferred(placed)))
    }
}

/// A box that is checked, has a line for some (None), or is empty.
fn check_box(on: Option<bool>) -> Div {
    let mark = match on {
        Some(true) => icon(Icon::Check, 12.0, gpui::white()).into_any_element(),
        Some(false) => div().into_any_element(),
        None => div().w(px(8.0)).h(px(2.0)).rounded_full().bg(theme::text()).into_any_element(),
    };
    div()
        .flex_none()
        .size(px(16.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.0))
        .map(|d| {
            if on == Some(true) { d.bg(theme::media_accent()) } else { d.border_1().border_color(theme::text_faint()) }
        })
        .child(mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_actions_give_way_as_the_room_gets_smaller() {
        let of = |w: f32| Room::of(w, 60.0);
        assert_eq!(of(200.0), Room::NoStars);
        assert_eq!(
            [of(990.0), of(700.0), of(420.0), of(300.0)],
            [Room::Names, Room::Icons, Room::SearchIcon, Room::Alone]
        );
    }
}
