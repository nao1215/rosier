//! The two filters over the sidebar's lists, for the kind of file and for its
//! orientation. Each is a button that opens its choices and then shows the one
//! chosen.

use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::t;
use crate::library::{KindFilter, Orientation};
use crate::shell::Filter;
use crate::theme;
use crate::ui::{DrawnAs as _, FloatsOver as _, icon};

/// A choice of one of the filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Kind(KindFilter),
    Orientation(Orientation),
}

impl Choice {
    fn face(self) -> (Icon, &'static str) {
        match self {
            Choice::Kind(KindFilter::All) => (Icon::Library, "filter.all"),
            Choice::Kind(KindFilter::Photos) => (Icon::Image, "filter.photos"),
            Choice::Kind(KindFilter::Videos) => (Icon::Film, "filter.videos"),
            Choice::Kind(KindFilter::Books) => (Icon::Book, "filter.books"),
            Choice::Orientation(Orientation::All) => (Icon::OrientAll, "filter.all"),
            Choice::Orientation(Orientation::Tall) => (Icon::OrientTall, "filter.tall"),
            Choice::Orientation(Orientation::Wide) => (Icon::OrientWide, "filter.wide"),
            Choice::Orientation(Orientation::Square) => (Icon::OrientSquare, "filter.square"),
        }
    }

    /// Whether it leaves files out.
    fn narrows(self) -> bool {
        !matches!(self, Choice::Kind(KindFilter::All) | Choice::Orientation(Orientation::All))
    }
}

impl Rosier {
    pub(crate) fn filter_buttons(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        // The one for books only in a library that has some, or while it is on.
        let books = self.lib.has_books() || self.browser.listing.kind == KindFilter::Books;
        let kinds = [KindFilter::All, KindFilter::Photos, KindFilter::Videos].into_iter();
        let kinds = kinds.chain(books.then_some(KindFilter::Books)).map(Choice::Kind).collect();
        let orientations = [Orientation::All, Orientation::Tall, Orientation::Wide, Orientation::Square];
        let orientations = orientations.map(Choice::Orientation).to_vec();
        div()
            .flex()
            .flex_none()
            .flex_row()
            .gap(px(5.0))
            .id("filters")
            .on_hover(cx.listener(|this, on: &bool, _, _| this.browser.over_filters = *on))
            .child(self.filter_button(Filter::Kind, Choice::Kind(self.browser.listing.kind), kinds, cx))
            .child(self.filter_button(
                Filter::Orientation,
                Choice::Orientation(self.browser.listing.orientation),
                orientations,
                cx,
            ))
    }

    fn filter_button(&self, filter: Filter, now: Choice, choices: Vec<Choice>, cx: &Context<Self>) -> AnyElement {
        let open = self.shell.menus.filter_menu() == Some(filter);
        let (id, name) = match filter {
            Filter::Kind => ("filter-kind", "filter.kind"),
            Filter::Orientation => ("filter-orientation", "filter.orient"),
        };
        let lit = open || now.narrows();
        let color = match (now.narrows(), open) {
            (true, _) => theme::accent(),
            (false, true) => theme::text(),
            (false, false) => theme::text_dim(),
        };
        let button = crate::ui::identified(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(29.0))
            // As high as the header was before, so the lists stay where they are.
            .h(px(28.0))
            .rounded(px(theme::RADIUS))
            .border_1()
            .border_color(if lit { theme::glass_edge() } else { theme::line() })
            .bg(if lit { theme::raised_active() } else { theme::raised() })
            .cursor_pointer()
            .hover(|s| s.bg(theme::raised_hover()))
            // Not over its own menu.
            .when(self.shell.menus.filter_menu().is_none(), |d| d.tooltip(crate::ui::tip(t(name))))
            .child(icon(now.face().0, 15.0, color))
            .on_click(cx.listener(move |this, ev, _, cx| {
                let closed = this.input.click_closed(ev, id);
                let opens = !closed && this.shell.menus.filter_menu() != Some(filter);
                this.overlays().close_menus();
                if opens {
                    this.shell.menus.open_filter_menu(filter);
                }
                cx.notify();
            }));
        let menu = open.then(|| {
            let rows = choices.into_iter().enumerate().map(|(k, choice)| filter_row((id, k), choice, now, cx));
            let panel = crate::ui::menu_surface()
                .id("filter-menu")
                .floats_as(|| "filter-menu".into())
                .occlude()
                .min_w(px(150.0))
                .p_1()
                .flex()
                .flex_col()
                .keeps_presses()
                .on_mouse_down_out(cx.listener(move |this, ev, _, cx| {
                    this.input.menu_closed_by(ev, id);
                    this.shell.menus.close_filter_menu();
                    // The buttons hear it. The other one opens its own menu.
                    if !this.browser.over_filters {
                        crate::app::keep_from_tiles(ev, cx);
                    }
                    cx.notify();
                }))
                .children(rows);
            let placed = gpui::anchored().snap_to_window_with_margin(px(8.0)).child(panel);
            div().absolute().left_0().top(px(32.0)).child(gpui::deferred(placed))
        });
        div().relative().child(button).children(menu).into_any_element()
    }
}

fn filter_row(id: (&'static str, usize), choice: Choice, now: Choice, cx: &Context<Rosier>) -> AnyElement {
    let on = choice == now;
    let (mark, label) = choice.face();
    let color = if on { theme::text() } else { theme::text_dim() };
    crate::ui::identified(SharedString::from(format!("{}-{}", id.0, id.1)))
        .h(px(theme::ROW_H))
        .px_2()
        .flex()
        .flex_row()
        .items_center()
        .gap_2p5()
        .rounded(px(theme::R_SMALL))
        .text_sm()
        .text_color(color)
        .cursor_pointer()
        .when(on, |d| d.bg(theme::raised_active()))
        .hover(|s| s.bg(theme::raised_hover()))
        .child(icon(mark, 16.0, color))
        .child(div().flex_grow_1().whitespace_nowrap().child(t(label)))
        .child(div().w(px(16.0)).flex_none().when(on, |d| d.child(icon(Icon::Check, 14.0, theme::accent()))))
        .on_click(cx.listener(move |this, _, _, cx| {
            match choice {
                Choice::Kind(kind) => this.browser.filter_kind(kind),
                Choice::Orientation(orientation) => this.browser.filter_orientation(orientation),
            }
            this.shell.menus.close_filter_menu();
            {
                let listed = this.boards.listed(this.record.private());
                this.queues().filters_changed(listed, cx);
            };
            cx.notify();
        }))
        .into_any_element()
}
