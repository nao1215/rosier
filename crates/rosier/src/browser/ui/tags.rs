//! What is done to the tiles chosen, in the bar under the library, with the list of tags
//! that opens there and in the viewer, and the tags in the sidebar.

use crate::browser::Browser;
use crate::entries::EntryIx;
use crate::features::{On, Stars, Tags};
use crate::library::Library;
use gpui::{AnyElement, Context, Div, MouseButton, SharedString, Stateful, div, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{t, thousands, tn};
use crate::input::Input;
use crate::prefs::Settings;
use crate::tagging::{TagMenu, Tagging, TagsOf, Writes};
use crate::theme;
use crate::ui::{DrawnAs as _, FloatsOver as _, icon, identified};

/// The room the actions take with their names, and with the stars.
const WITH_NAMES: f32 = 590.0;
const WITH_STARS: f32 = 270.0;

/// The rows of tags in the list, and in the sidebar, for what shows under the pointer.
const TAG_ROW: &str = "tag-row";
const SIDE_TAG: &str = "side-tag";

impl crate::tagging::Tagging {
    /// Five stars, lit as those chosen have them in common. A click gives all of them so many,
    /// or takes them away.
    fn chosen_stars(
        rate: On<Stars>,
        lib: &Library,
        chosen: &[EntryIx],
        over: Option<u8>,
        cx: &mut Context<Rosier>,
    ) -> Div {
        use crate::stars::{Row, after_click, lit};
        let first = chosen.first().map_or(0, |&i| lib.rating(i));
        let same = if chosen.iter().all(|&i| lib.rating(i) == first) { first } else { 0 };
        let lit = lit(same, over);
        div().flex_none().flex().flex_row().children((1..=5u8).map(|n| {
            crate::ui::round_button(SharedString::from(format!("chosen-star-{n}")), 21.0)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(crate::ui::star(n <= lit, crate::ui::STAR, crate::ui::Backdrop::Panel))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    this.base.input.stars_mut().hover(Row::Chosen, n, *over);
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.base.input.stars_mut().leave();
                    let stars = after_click(same, n);
                    let tiles = this.browser.tiles.tiles_to_mark(&this.base.lib);
                    this.browser.set_ratings(rate, &mut this.base, &tiles, stars, cx);
                }))
        }))
    }

    /// The × at the end of the row of the tag `name`, under the pointer. Clicked once it asks
    /// whether to delete it.
    fn delete_button(&self, id: String, name: &str, group: &'static str, cx: &mut Context<Rosier>) -> Stateful<Div> {
        let sure = self.sure.as_deref() == Some(name);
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
                this.marker().delete_tag_if_sure(&name, cx);
            }))
    }

    /// The menu of the tag `name`, if it is open.
    fn menu_of(&self, name: &str, cx: &mut Context<Rosier>) -> Option<Div> {
        let menu = self.menu.as_ref().filter(|menu| menu.name == name)?;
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
                this.base.input.menu_closed_by(ev, "tag-menu");
                this.base.tagging.menu = None;
                crate::app::keep_from_tiles(ev, cx);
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

/// Has the × of the tag `name` ask no more once the pointer left its row.
fn unsure_when_left(
    name: &str,
    cx: &Context<Rosier>,
) -> impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static + use<> {
    let (name, view) = (name.to_string(), cx.entity().downgrade());
    move |over, _, app| {
        if !*over {
            let _ = view.update(app, |this, cx| {
                if this.base.tagging.sure.take_if(|sure| *sure == name).is_some() {
                    cx.notify();
                }
            });
        }
    }
}

fn side_tag_input(input: gpui::Entity<crate::search::SearchInput>, cx: &mut Context<Rosier>) -> Stateful<Div> {
    identified("side-tag-input").mx_2().my_0p5().child(input).on_mouse_down_out(cx.listener(|this, _, _, cx| {
        // What was written is kept, as with the name of a board.
        this.marker().finish_tag(true, cx);
    }))
}

/// What is done to the tiles chosen, for the bar under the library, `w` wide. None with no
/// tile chosen.
pub(crate) fn chosen_row(
    browser: &Browser,
    lib: &Library,
    settings: &Settings,
    tagging: &Tagging,
    input: &Input,
    w: f32,
    cx: &mut Context<Rosier>,
) -> Option<AnyElement> {
    let chosen = browser.tiles.tiles_to_mark(lib);
    if browser.tiles.picks.files.is_empty() || chosen.is_empty() {
        return None;
    }
    let (names, stars) = (w >= WITH_NAMES, w >= WITH_STARS);
    let features = settings.features();
    let n = chosen.len();
    let count = if names { tn("chosen.count", n, &[("n", thousands(n))]) } else { thousands(n) };
    let all = |is: &dyn Fn(EntryIx) -> bool| chosen.iter().all(|&i| is(i));
    let (loved, hidden) = (all(&|i| lib.is_favorite(i)), all(&|i| lib.is_hidden(i)));
    let line = || div().flex_none().w(px(1.0)).h(px(18.0)).bg(theme::glass_edge());
    let action = |id: &'static str, ic: Icon, name: &'static str, on: bool| {
        let color = match on {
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
            .group(id)
            .map(|d| match ic {
                Icon::Heart => d.child(crate::ui::heart(on, 16.0, id, theme::text_dim())),
                _ => d.child(icon(ic, 16.0, color)),
            })
            .when(names, |d| d.child(div().whitespace_nowrap().child(t(name))))
    };
    let hide = !hidden;
    let open = tagging.open == Some(TagsOf::Tiles);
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
                    this.browser.tiles.pick_no_tiles();
                    cx.notify();
                })),
        )
        .child(line())
        .when_some(features.stars().filter(|_| stars), |d, on| {
            d.child(crate::tagging::Tagging::chosen_stars(
                on,
                lib,
                &chosen,
                input.stars().at(crate::stars::Row::Chosen),
                cx,
            ))
            .child(line())
        })
        .when_some(features.favorites(), |d, on| {
            d.child(
                action("chosen-favorite", Icon::Heart, "help.fav", loved)
                    .on_click(cx.listener(move |this, _, _, cx| this.marker().toggle_favorites_picked(on, cx))),
            )
        })
        .when_some(features.tags(), |d, on| {
            d.child(
                div()
                    .relative()
                    .child(
                        action("chosen-tags", Icon::Tag, "side.tags", open)
                            .when(open, |d| d.bg(theme::raised_active()))
                            .on_click(cx.listener(move |this, ev, window, cx| {
                                if !this.base.input.click_closed(ev, "tag-list") {
                                    this.open_tags(on, window, cx);
                                }
                            })),
                    )
                    .children(open.then(|| tag_list(on, lib, tagging, &chosen, cx))),
            )
        })
        .child(
            action(
                "chosen-hide",
                if hidden { Icon::EyeOff } else { Icon::Eye },
                if hidden { "side.show" } else { "names.hide" },
                hidden,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let tiles = this.browser.tiles.tiles_to_mark(&this.base.lib);
                this.marker().set_tiles_hidden(&tiles, hide, cx);
            })),
        );
    Some(row.into_any_element())
}

/// The tags to put on the files `chosen`, each with a box that is checked when all have it
/// and has a line when some do.
pub(crate) fn tag_list(
    tags: On<Tags>,
    lib: &Library,
    tagging: &Tagging,
    chosen: &[EntryIx],
    cx: &mut Context<Rosier>,
) -> AnyElement {
    let names = lib.marks.tags().names();
    let last = names.len();
    let keyed = |k: usize| tagging.cursor == Some(k);
    let rows: Vec<_> = names
        .into_iter()
        .enumerate()
        .map(|(k, name)| {
            let (on, picked) = (crate::browser::tags::tag_on_chosen(lib, chosen, &name), name.clone());
            let delete = tagging.delete_button(format!("tag-drop-{k}"), &name, TAG_ROW, cx);
            let left = unsure_when_left(&name, cx);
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
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.browser.pick_tag(
                        tags,
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &mut this.base.tagging,
                        &this.base.ingest,
                        &picked,
                        cx,
                    );
                }))
        })
        .collect();
    let new = match tagging.writing.as_ref().filter(|(what, _)| *what == Writes::ForChosen) {
        Some((_, input)) => div().p_1().child(input.clone()).into_any_element(),
        None => crate::ui::menu_item("tag-new")
            .when(keyed(last), |d| d.bg(theme::raised_hover()))
            .child(icon(Icon::Plus, 16.0, theme::text_dim()))
            .child(div().text_color(theme::text()).child(t("tag.new")))
            .on_click(cx.listener(move |this, _, window, cx| this.write_tag(tags, Writes::ForChosen, window, cx)))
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
            this.base.input.menu_closed_by(ev, "tag-list");
            // A name half written is made a tag, as one in the sidebar is.
            this.marker().finish_tag(true, cx);
            this.base.tagging.close_list();
            cx.notify();
            crate::app::keep_from_tiles(ev, cx);
        }))
        .when(last > 0, |d| {
            let list = div().id("tag-rows").max_h(px(320.0)).overflow_y_scroll().track_scroll(&tagging.scroll);
            let list = list.flex().flex_col().children(rows);
            d.child(list).child(div().flex_none().h(px(1.0)).my_1().bg(theme::line()))
        })
        .child(new);
    // It opens upward, as the bar it belongs to is at the bottom.
    let placed = gpui::anchored().anchor(gpui::Anchor::BottomLeft).snap_to_window_with_margin(px(8.0)).child(panel);
    div().absolute().left_0().top(px(-8.0)).child(gpui::deferred(placed)).into_any_element()
}

/// The tags in the sidebar, under "Tags", with whether the keys are on each. The last row is
/// for a new one.
pub(crate) fn side_tags(
    on: On<Tags>,
    browser: &Browser,
    tagging: &Tagging,
    cx: &mut Context<Rosier>,
) -> Vec<(Stateful<Div>, bool)> {
    use crate::library::Scope;
    let mut rows = Vec::new();
    for (k, (name, count)) in tagging.counts.iter().enumerate() {
        let scope = Scope::Tag(name.clone());
        let on_it = browser.sidebar.cursor.as_ref() == Some(&scope);
        let renamed = tagging
            .writing
            .as_ref()
            .filter(|(what, _)| matches!(what, Writes::Rename(from) if Some(from) == name.as_ref()));
        if let Some((_, input)) = renamed {
            rows.push((side_tag_input(input.clone(), cx), false));
            continue;
        }
        let label = name.clone().unwrap_or_else(|| t("tag.all").into());
        let id = SharedString::from(format!("side-tag-{k}"));
        // Not while its × asks, which takes the place of the number.
        let count = if name.is_some() && tagging.sure == *name { None } else { Some(*count) };
        let group = name.is_some().then_some(SIDE_TAG);
        let row = super::sidebar::list_row(id, Icon::Tag, label, count, browser.listing.scope == scope, group);
        let row = row.on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope.clone(), cx)));
        let row = match name {
            Some(name) => {
                let asked = name.clone();
                row.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        this.close_menus();
                        let menu = TagMenu { name: asked.clone(), at: ev.position, cursor: None, sure: false };
                        this.base.tagging.menu = Some(menu);
                        cx.notify();
                    }),
                )
                .on_hover(unsure_when_left(name, cx))
                .child(div().absolute().right(px(6.0)).child(tagging.delete_button(
                    format!("side-tag-x-{k}"),
                    name,
                    SIDE_TAG,
                    cx,
                )))
                .children(tagging.menu_of(name, cx))
            }
            None => row,
        };
        rows.push((row, on_it));
    }
    let new = match tagging.writing.as_ref().filter(|(what, _)| *what == Writes::New) {
        Some((_, input)) => side_tag_input(input.clone(), cx),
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
            .on_click(cx.listener(move |this, _, window, cx| this.write_tag(on, Writes::New, window, cx))),
    };
    rows.push((new, false));
    rows
}
