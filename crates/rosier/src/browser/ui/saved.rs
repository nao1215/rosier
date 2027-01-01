//! The searches kept, in a list under the search box.

use gpui::{AnyElement, Context, MouseButton, SharedString, div, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::t;
use crate::library::{KindFilter, Library, ListOf, Orientation};
use crate::saved::Search;
use crate::theme;
use crate::ui::{DrawnAs as _, FloatsOver as _, icon, identified};

/// How many rows the list has before it scrolls, about.
const ROWS: f32 = 8.0;
const ROW_H: f32 = 44.0;

/// What `s` looks for in a line.
fn says(s: &Search) -> String {
    let kind = match s.kind {
        KindFilter::All => None,
        KindFilter::Photos => Some("filter.photos"),
        KindFilter::Videos => Some("filter.videos"),
        KindFilter::Books => Some("filter.books"),
    };
    let orientation = match s.orientation {
        Orientation::All => None,
        Orientation::Tall => Some("filter.tall"),
        Orientation::Wide => Some("filter.wide"),
        Orientation::Square => Some("filter.square"),
    };
    let text = Some(s.text.clone()).filter(|text| !text.is_empty());
    let parts = text.into_iter().chain([kind, orientation].into_iter().flatten().map(|key| t(key).to_string()));
    parts.collect::<Vec<_>>().join("  ·  ")
}

impl crate::browser::saved::SearchBox {
    /// The list, or the box a name is written in. None while there is nothing to show.
    pub(crate) fn list(&self, lib: &Library, listing: &ListOf, cx: &mut Context<Rosier>) -> Option<AnyElement> {
        let offered = if self.open { self.offered(lib, listing, cx) } else { Vec::new() };
        let inside = match &self.writing {
            // The name of one in the list is written in its place.
            Some((from, input)) if !offered.iter().any(|s| Some(&s.name) == from.as_ref()) => {
                div().child(input.clone()).into_any_element()
            }
            _ => {
                if offered.is_empty() {
                    return None;
                }
                let rows: Vec<AnyElement> = offered.iter().enumerate().map(|(k, s)| self.row(k, s, cx)).collect();
                div()
                    .id("kept-rows")
                    .max_h(px(ROWS * ROW_H + ROW_H / 2.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .children(rows)
                    .into_any_element()
            }
        };
        let panel = crate::ui::menu_surface()
            .id("kept-searches")
            .drawn_as(|| "kept-searches".into())
            .floats_as(|| "kept-searches".into())
            .occlude()
            .w(px(theme::SEARCH_W))
            .p_1()
            .text_sm()
            .keeps_presses()
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.browser.search.pressed = true))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                // A name half written is kept, as a tag's is.
                this.browser.finish_search_name(
                    &mut this.base.lib,
                    &mut this.base.record,
                    &mut this.base.ingest,
                    &mut this.base.window,
                    true,
                    cx,
                );
                this.browser.search.close();
                cx.notify();
            }))
            .child(inside);
        let placed = gpui::anchored().snap_to_window_with_margin(px(8.0)).child(panel);
        Some(div().absolute().left_0().top(px(31.0)).child(gpui::deferred(placed)).into_any_element())
    }

    fn row(&self, k: usize, s: &Search, cx: &mut Context<Rosier>) -> AnyElement {
        if let Some((_, input)) = self.writing.as_ref().filter(|(from, _)| from.as_ref() == Some(&s.name)) {
            return div().flex_none().p_1().child(input.clone()).into_any_element();
        }
        let (keyed, sure) = (self.cursor == Some(k), self.sure.as_ref() == Some(&s.name));
        let [run, rename, delete] = [s.name.clone(), s.name.clone(), s.name.clone()];
        let end = if sure {
            identified(SharedString::from(format!("kept-sure-{k}")))
                .px_1p5()
                .py_0p5()
                .rounded(px(theme::R_BADGE))
                .text_xs()
                .text_color(theme::danger())
                .child(t("tag.delete-sure"))
        } else {
            identified(SharedString::from(format!("kept-delete-{k}")))
                .p_1()
                .rounded(px(theme::R_BADGE))
                .opacity(0.0)
                .group_hover("kept-row", |s| s.opacity(1.0))
                .child(icon(Icon::Close, 12.0, theme::text_dim()))
        };
        identified(SharedString::from(format!("kept-{k}")))
            .group("kept-row")
            .flex_none()
            .h(px(ROW_H))
            .px_2()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .rounded(px(theme::R_SMALL))
            .cursor_pointer()
            .when(keyed, |d| d.bg(theme::raised_hover()))
            .hover(|s| s.bg(theme::raised_hover()))
            .child(icon(Icon::Bookmark, 15.0, if keyed { theme::accent() } else { theme::text_dim() }))
            .child(
                div()
                    .flex_grow_1()
                    .min_w_0()
                    .child(div().truncate().text_color(theme::text()).child(s.name.clone()))
                    .child(div().truncate().text_xs().text_color(theme::text_faint()).child(says(s))),
            )
            .child(end.flex_none().hover(|s| s.bg(theme::raised_active())).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.browser.delete_search(
                        &mut this.base.lib,
                        &mut this.base.record,
                        &this.base.ingest,
                        &delete,
                        cx,
                    );
                },
            )))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    this.browser.search.write_name(&this.base.window, Some(rename.clone()), window, cx);
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.run_search(&run, window, cx)))
            .into_any_element()
    }
}
