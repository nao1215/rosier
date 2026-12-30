//! What is done to the tiles chosen, in the bar under the library, with the list of tags
//! that opens there and in the viewer, and the tags in the sidebar.

use crate::entries::EntryIx;
use crate::library::Library;
use gpui::{AnyElement, Context, Div, MouseButton, SharedString, Stateful, div, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::browser::tags::{TagMenu, TagsOf, Writes};
use crate::i18n::{t, thousands, tn};
use crate::theme;
use crate::ui::{DrawnAs as _, FloatsOver as _, icon, identified};

/// The room the actions take with their names, and with the stars.
const WITH_NAMES: f32 = 590.0;
const WITH_STARS: f32 = 270.0;

/// The rows of tags in the list, and in the sidebar, for what shows under the pointer.
const TAG_ROW: &str = "tag-row";
const SIDE_TAG: &str = "side-tag";

impl crate::browser::Browser {
    /// Five stars, lit as those chosen have them in common. A click gives all of them so many,
    /// or takes them away.
    fn chosen_stars(&self, lib: &Library, chosen: &[EntryIx], cx: &mut Context<Rosier>) -> Div {
        let first = chosen.first().map_or(0, |&i| lib.rating(i));
        let same = if chosen.iter().all(|&i| lib.rating(i) == first) { first } else { 0 };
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
                    this.browser.tagging.over_star(n, *over);
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.browser.tagging.leave_stars();
                    let stars = if same == n { 0 } else { n };
                    let tiles = this.browser.tiles_to_mark(&this.base.lib);
                    this.set_ratings(&tiles, stars, cx);
                }))
        }))
    }

    /// The × at the end of the row of the tag `name`, under the pointer. Clicked once it asks
    /// whether to delete it.
    fn tag_delete(&self, id: String, name: &str, group: &'static str, cx: &mut Context<Rosier>) -> Stateful<Div> {
        let sure = self.tagging.sure.as_deref() == Some(name);
        let name = name.to_string();
        let end = identified(SharedString::from(id)).flex_none().rounded(px(theme::R_BADGE)).cursor_pointer();
        let end = if sure {
            let says = div().text_xs().text_color(theme::danger()).whitespace_nowrap().child(t("tag.delete-sure"));
            end.px_1p5().py_0p5().child(says)
        } else {
            end.p_1()
                .opacity(0.0)
                .group_hover(group, |s| s.opacity(1.0))
                .tooltip(crate::ui::tip(t("tag.delete")))
                .child(icon(Icon::Close, 12.0, theme::text_dim()))
        };
        end.hover(|s| s.bg(theme::raised_active()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.delete_tag_if_sure(&name, cx);
            }))
    }

    /// The menu of the tag `name`, if it is open.
    fn tag_menu(&self, name: &str, cx: &mut Context<Rosier>) -> Option<Div> {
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
                this.shell.menus.menu_closed_by(ev, "tag-menu");
                this.browser.tagging.close_menu();
                this.keep_from_tiles(ev, cx);
                cx.notify();
            }));
        let placed = gpui::anchored().snap_to_window_with_margin(px(8.0)).position(menu.at).child(panel);
        Some(div().absolute().left_0().top_0().child(gpui::deferred(placed)))
    }
}

impl Rosier {
    /// What is done to the tiles chosen, for the bar under the library, `w` wide. None with no
    /// tile chosen.
    pub(crate) fn chosen_row(&self, w: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chosen = self.browser.tiles_to_mark(&self.base.lib);
        if self.browser.picks.files.is_empty() || chosen.is_empty() {
            return None;
        }
        let (names, stars) = (w >= WITH_NAMES, w >= WITH_STARS);
        let n = chosen.len();
        let count = if names { tn("chosen.count", n, &[("n", thousands(n))]) } else { thousands(n) };
        let all = |is: &dyn Fn(EntryIx) -> bool| chosen.iter().all(|&i| is(i));
        let (loved, hidden) = (all(&|i| self.base.lib.is_favorite(i)), all(&|i| self.base.lib.is_hidden(i)));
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
        let open = self.browser.tagging.open == Some(TagsOf::Tiles);
        let row = div()
            .drawn_as(|| "chosen".into())
            .flex_none()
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
                        this.browser.pick_no_tiles();
                        cx.notify();
                    })),
            )
            .child(line())
            .when(stars, |d| d.child(self.browser.chosen_stars(&self.base.lib, &chosen, cx)).child(line()))
            .child(
                action("chosen-favorite", if loved { Icon::HeartFill } else { Icon::Heart }, "help.fav", loved)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_favorites_picked(cx))),
            )
            .child(
                div()
                    .relative()
                    .child(
                        action("chosen-tags", Icon::Tag, "side.tags", open)
                            .when(open, |d| d.bg(theme::raised_active()))
                            .on_click(cx.listener(|this, ev, window, cx| {
                                if !this.shell.menus.click_closed(ev, "tag-list") {
                                    this.open_tags(window, cx);
                                }
                            })),
                    )
                    .children(open.then(|| self.tag_list(&chosen, cx))),
            )
            .child(
                action(
                    "chosen-hide",
                    if hidden { Icon::EyeOff } else { Icon::Eye },
                    if hidden { "side.show" } else { "names.hide" },
                    hidden,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let tiles = this.browser.tiles_to_mark(&this.base.lib);
                    this.set_tiles_hidden(&tiles, hide, cx);
                })),
            );
        Some(row.into_any_element())
    }

    /// The tags to put on the files `chosen`, each with a box that is checked when all have it
    /// and has a line when some do.
    pub(crate) fn tag_list(&self, chosen: &[EntryIx], cx: &mut Context<Self>) -> AnyElement {
        let names = self.base.lib.tags().names();
        let last = names.len();
        let keyed = |k: usize| self.browser.tagging.cursor == Some(k);
        let rows: Vec<_> = names
            .into_iter()
            .enumerate()
            .map(|(k, name)| {
                let (on, picked) = (self.base.tag_on_chosen(chosen, &name), name.clone());
                let delete = self.browser.tag_delete(format!("tag-drop-{k}"), &name, TAG_ROW, cx);
                let left = self.unsure_when_left(&name, cx);
                crate::ui::menu_item(SharedString::from(format!("tag-pick-{k}")))
                    .group(TAG_ROW)
                    .on_hover(left)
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
                    .child(delete)
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_tag(&picked, cx)))
            })
            .collect();
        let new = match self.browser.tagging.writing.as_ref().filter(|(what, _)| *what == Writes::ForChosen) {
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
                this.shell.menus.menu_closed_by(ev, "tag-list");
                this.close_tag_list(cx);
                this.keep_from_tiles(ev, cx);
            }))
            .when(last > 0, |d| {
                let list = div()
                    .id("tag-rows")
                    .max_h(px(320.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.browser.tagging.scroll);
                let list = list.flex().flex_col().children(rows);
                d.child(list).child(div().flex_none().h(px(1.0)).my_1().bg(theme::line()))
            })
            .child(new);
        // It opens upward, as the bar it belongs to is at the bottom.
        let placed = gpui::anchored().anchor(gpui::Anchor::BottomLeft).snap_to_window_with_margin(px(8.0)).child(panel);
        div().absolute().left_0().top(px(-8.0)).child(gpui::deferred(placed)).into_any_element()
    }

    /// Has the × of the tag `name` ask no more once the pointer left its row.
    fn unsure_when_left(
        &self,
        name: &str,
        cx: &Context<Self>,
    ) -> impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static + use<> {
        let (name, view) = (name.to_string(), cx.entity().downgrade());
        move |over, _, app| {
            if !*over {
                let _ = view.update(app, |this, cx| {
                    if this.browser.tagging.sure.take_if(|sure| *sure == name).is_some() {
                        cx.notify();
                    }
                });
            }
        }
    }

    /// Closes the list of tags. A name half written is made a tag, as one in the sidebar is.
    fn close_tag_list(&mut self, cx: &mut Context<Self>) {
        self.finish_tag(true, cx);
        self.browser.tagging.close_list();
        cx.notify();
    }

    /// The tags in the sidebar, under "Tags", with whether the keys are on each. The last row is
    /// for a new one.
    pub(crate) fn side_tags(&self, cx: &mut Context<Self>) -> Vec<(Stateful<Div>, bool)> {
        use crate::library::Scope;
        let mut rows = Vec::new();
        for (k, (name, count)) in self.browser.tagging.counts.iter().enumerate() {
            let scope = Scope::Tag(name.clone());
            let on_it = self.browser.sidebar.cursor.as_ref() == Some(&scope);
            let renamed = self
                .browser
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
            // Not while its × asks, which takes the place of the number.
            let count = if name.is_some() && self.browser.tagging.sure == *name { None } else { Some(*count) };
            let group = name.is_some().then_some(SIDE_TAG);
            let row = super::sidebar::list_row(id, Icon::Tag, label, count, self.browser.listing.scope == scope, group);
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
                    .on_hover(self.unsure_when_left(name, cx))
                    .child(div().absolute().right(px(6.0)).child(self.browser.tag_delete(
                        format!("side-tag-x-{k}"),
                        name,
                        SIDE_TAG,
                        cx,
                    )))
                    .children(self.browser.tag_menu(name, cx))
                }
                None => row,
            };
            rows.push((row, on_it));
        }
        let new = match self.browser.tagging.writing.as_ref().filter(|(what, _)| *what == Writes::New) {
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
