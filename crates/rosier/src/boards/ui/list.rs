//! The boards in the library's place, where the sidebar has "Boards" chosen.

use gpui::{AnyElement, Context, Div, div, prelude::*, px};

use super::{note_says, sticky};
use crate::app::Rosier;
use crate::assets::Icon;
use crate::boards::{At, Face};
use crate::i18n::t;
use crate::ingest::Ingest;
use crate::library::Library;
use crate::theme;
use crate::ui::{icon, identified};

/// How wide a board is at least, and how high for its width.
const WIDE: f32 = 300.0;
const HIGH: f32 = 0.62;
const GAP: f32 = 12.0;
/// The room around what lies on a board, and how much larger than on the board it gets.
const AROUND: f32 = 14.0;
const LARGER: f32 = 1.5;

impl crate::boards::list::Gallery {
    fn new_board_tile(&self, w: f32, cx: &Context<Rosier>) -> Div {
        let tile = identified("board-tile-new")
            .size_full()
            .min_h(px((w - 14.0) * HIGH + 42.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .rounded(px(theme::R_PANEL))
            .border_1()
            .border_color(if self.at == Some(At::New) { theme::accent() } else { theme::line() })
            .text_sm()
            .text_color(theme::text_dim())
            .hover(|s| s.bg(theme::raised_hover()))
            .child(icon(Icon::Plus, 20.0, theme::text_dim()))
            .child(t("board.new"))
            .on_click(cx.listener(|this, _, _, cx| this.new_listed(cx)));
        div().w(px(w)).child(tile)
    }
}

impl crate::boards::Boards {
    fn listed_tile(&self, lib: &Library, ingest: &Ingest, id: i64, name: &str, w: f32, cx: &Context<Rosier>) -> Div {
        let b = &self;
        let face = b.gallery.faces.get(&id);
        let pictures = face.map_or(0, |f| f.items.iter().filter(|i| i.source.is_some()).count());
        let edge = if b.gallery.at == Some(At::Board(id)) {
            theme::accent()
        } else if b.current_listed() == Some(id) {
            theme::text_faint()
        } else {
            theme::line()
        };
        let plane = div()
            .relative()
            .w_full()
            .h(px((w - 14.0) * HIGH))
            .rounded(px(theme::RADIUS))
            .overflow_hidden()
            .bg(theme::board())
            .border_1()
            .border_color(edge)
            .children(face.map(|f| self.face(lib, ingest, (w - 16.0, (w - 14.0) * HIGH - 2.0), f)));
        let tile = identified(gpui::SharedString::from(format!("board-tile-{id}")))
            .size_full()
            .p(px(7.0))
            .flex()
            .flex_col()
            .gap_1p5()
            .rounded(px(theme::R_PANEL))
            .bg(theme::raised())
            .hover(|s| s.bg(theme::raised_hover()))
            .child(plane)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(icon(Icon::Board, 13.0, theme::accent()))
                    .child(div().flex_1().min_w_0().truncate().text_color(theme::text()).child(name.to_owned()))
                    .child(div().text_xs().text_color(theme::text_faint()).child(pictures.to_string())),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_listed(id, cx)));
        div().w(px(w)).child(tile)
    }

    /// What lies on a board, fitted into `room`.
    fn face(&self, lib: &Library, ingest: &Ingest, room: (f32, f32), face: &Face) -> Div {
        let Some((l, t, w, h)) = crate::board::around(&face.items) else { return div() };
        let by = ((room.0 - 2.0 * AROUND) / w).min((room.1 - 2.0 * AROUND) / h).min(LARGER);
        let (x, y) = ((room.0 - w * by) / 2.0, (room.1 - h * by) / 2.0);
        div().absolute().inset_0().children(face.items.iter().map(|i| {
            let (w, h) = (i.w * by, i.h * by);
            let at = (x + (i.x - l) * by, y + (i.y - t) * by, w, h);
            let Some(source) = &i.source else {
                return sticky(at, i.color, by, note_says(&i.note, i.color, by));
            };
            let image = face.images.get(&i.id).filter(|_| !self.hidden_on_board(lib, ingest, source));
            div()
                .absolute()
                .left(px(at.0))
                .top(px(at.1))
                .w(px(w))
                .h(px(h))
                .bg(theme::raised())
                .children(image.map(|image| crate::ui::media(image, w, h, true, Some(0), i.gray)))
        }))
    }
}

impl Rosier {
    pub(crate) fn render_board_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.boards.look_after_faces(&self.base.lib, &self.base.settings, &self.base.record, &self.base.home, cx);
        let room = self.browser.grid.tiles_w();
        let cols = (((room + GAP) / (WIDE + GAP)) as usize).max(1);
        self.boards.gallery.cols = cols;
        let w = ((room + GAP) / cols as f32 - GAP).floor();
        let all = self.boards.shelf.listed();
        if std::mem::take(&mut self.boards.gallery.at_moved)
            && let Some(at) = self.boards.gallery.at
        {
            let at = all.iter().position(|b| at == At::Board(b.id)).unwrap_or(all.len());
            self.boards.gallery.scroll.scroll_to_item(at / cols);
        }
        let mut tiles: Vec<Div> = all
            .iter()
            .map(|b| self.boards.listed_tile(&self.base.lib, &self.base.ingest, b.id, &b.name, w, cx))
            .collect();
        tiles.push(self.boards.gallery.new_board_tile(w, cx));
        let mut rows = Vec::new();
        let mut tiles = tiles.into_iter().peekable();
        while tiles.peek().is_some() {
            rows.push(div().flex().flex_row().flex_none().gap(px(GAP)).children(tiles.by_ref().take(cols)));
        }
        div()
            .id("board-list")
            .flex_grow_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.boards.gallery.scroll)
            .flex()
            .flex_col()
            .gap(px(GAP))
            .p(px(theme::GRID_PAD))
            .children(rows)
            .into_any_element()
    }
}
