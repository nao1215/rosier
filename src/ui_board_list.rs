//! The boards in the library's place, where the sidebar has "Boards" chosen.

use std::sync::Arc;

use gpui::{AnyElement, Context, Div, div, prelude::*, px};

use crate::app::Rosier;
use crate::app::boards::{At, Face};
use crate::assets::Icon;
use crate::board::Item;
use crate::i18n::t;
use crate::theme;
use crate::ui::{icon, identified};
use crate::ui_board::{note_says, sticky};

/// How wide a board is at least, and how high for its width.
const WIDE: f32 = 300.0;
const HIGH: f32 = 0.62;
const GAP: f32 = 12.0;
/// The room around what lies on a board, and how much larger than on the board it gets.
const AROUND: f32 = 14.0;
const LARGER: f32 = 1.5;

impl Rosier {
    pub(crate) fn render_board_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.look_after_faces(cx);
        let room = self.grid_w - theme::TILE_GAP;
        let cols = (((room + GAP) / (WIDE + GAP)) as usize).max(1);
        self.boards.cols = cols;
        let w = ((room + GAP) / cols as f32 - GAP).floor();
        let all = self.boards.listed();
        if std::mem::take(&mut self.boards.at_moved)
            && let Some(at) = self.boards.at
        {
            let at = all.iter().position(|b| at == At::Board(b.id)).unwrap_or(all.len());
            self.boards.scroll.scroll_to_item(at / cols);
        }
        let mut tiles: Vec<Div> = all.iter().map(|b| self.listed_tile(b.id, &b.name, w, cx)).collect();
        tiles.push(self.new_board_tile(w, cx));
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
            .track_scroll(&self.boards.scroll)
            .flex()
            .flex_col()
            .gap(px(GAP))
            .p(px(theme::GRID_PAD))
            .children(rows)
            .into_any_element()
    }

    fn listed_tile(&self, id: i64, name: &str, w: f32, cx: &Context<Self>) -> Div {
        let b = &self.boards;
        let face = b.faces.get(&id);
        let pictures = face.map_or(0, |f| f.items.iter().filter(|i| i.source.is_some()).count());
        let edge = if b.at == Some(At::Board(id)) {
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
            .children(face.map(|f| self.face((w - 16.0, (w - 14.0) * HIGH - 2.0), f)));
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

    fn new_board_tile(&self, w: f32, cx: &Context<Self>) -> Div {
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
            .border_color(if self.boards.at == Some(At::New) { theme::accent() } else { theme::line() })
            .text_sm()
            .text_color(theme::text_dim())
            .hover(|s| s.bg(theme::raised_hover()))
            .child(icon(Icon::Plus, 20.0, theme::text_dim()))
            .child(t("board.new"))
            .on_click(cx.listener(|this, _, _, cx| this.new_listed(cx)));
        div().w(px(w)).child(tile)
    }

    /// What lies on a board, fitted into `room`.
    fn face(&self, room: (f32, f32), face: &Face) -> Div {
        let ends = |i: &Arc<Item>| (i.x, i.y, i.x + i.w, i.y + i.h);
        let all = face.items.iter().map(ends);
        let around = all.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
        let Some((l, t, r, d)) = around else { return div() };
        let by = ((room.0 - 2.0 * AROUND) / (r - l)).min((room.1 - 2.0 * AROUND) / (d - t)).min(LARGER);
        let (x, y) = ((room.0 - (r - l) * by) / 2.0, (room.1 - (d - t) * by) / 2.0);
        div().absolute().inset_0().children(face.items.iter().map(|i| {
            let (w, h) = (i.w * by, i.h * by);
            let at = (x + (i.x - l) * by, y + (i.y - t) * by, w, h);
            let Some(source) = &i.source else {
                return sticky(at, i.color, by, note_says(&i.note, i.color, by));
            };
            let image = face.images.get(&i.id).filter(|_| !self.hidden_on_board(source));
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
