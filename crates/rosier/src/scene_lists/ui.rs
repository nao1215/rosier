//! The lists of scenes in the library's place, where the sidebar has "Scenes"
//! chosen, and what the player says of the one that plays.

use gpui::{AnyElement, Context, div, img, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{clock, t, tn};
use crate::scene_lists::Listed;
use crate::theme;
use crate::ui::{icon, identified};

/// How wide a tile is at least, and how high its picture is for its width.
const WIDE: f32 = 300.0;
const HIGH: f32 = 0.62;
const GAP: f32 = 12.0;
/// The room around the picture in its tile, and that of the line under it.
const EDGE: f32 = 7.0;
const LINE: f32 = 28.0;

impl crate::app::Base {
    fn scene_tile(&self, k: usize, list: &Listed, w: f32, cx: &Context<Rosier>) -> gpui::Stateful<gpui::Div> {
        let (pw, ph) = (w - 2.0 * EDGE, (w - 2.0 * EDGE) * HIGH);
        let (n, folder) = (list.scenes.len(), list.folder.clone());
        let name = match &list.folder {
            Some(dir) => self.names().folder_title(dir),
            None => t("scenes.all").to_string(),
        };
        let picture = self.lib.find_id(list.face).and_then(|i| self.pictures.grid().get(i)).map(|image| {
            // Fills it, and what is over is cut off.
            let (iw, ih) = crate::render_images::size_of(image);
            let by = (pw / iw).max(ph / ih);
            img(image.clone()).flex_none().w(px(iw * by)).h(px(ih * by))
        });
        let edge = if self.scenes.at == Some(k) { theme::accent() } else { theme::line() };
        identified(gpui::SharedString::from(format!("scenes-{k}")))
            .w(px(w))
            .h_full()
            .p(px(EDGE))
            .flex()
            .flex_col()
            .rounded(px(theme::R_PANEL))
            .bg(theme::raised())
            .hover(|s| s.bg(theme::raised_hover()))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(ph))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::RADIUS))
                    .overflow_hidden()
                    .bg(theme::board())
                    .border_1()
                    .border_color(edge)
                    .children(picture)
                    .child(crate::browser::tile_badge(Icon::Play, 10.0, Some(clock(list.long())))),
            )
            .child(
                div()
                    .h(px(LINE))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(icon(Icon::Scenes, 14.0, theme::accent()))
                    .child(div().flex_1().min_w_0().truncate().text_color(theme::text()).child(name))
                    .child(div().text_xs().text_color(theme::text_faint()).child(tn(
                        "scenes.count",
                        n,
                        &[("n", n.to_string())],
                    ))),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_scenes_of(folder.as_deref(), cx)))
    }
}

impl crate::browser::Browser {
    pub(crate) fn render_scene_list(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) -> AnyElement {
        // The sidebar, which does it otherwise, may be hidden.
        if self.counts_are_old() {
            self.count_narrowed(base);
        }
        if base.scenes.lists.is_empty() {
            return div()
                .flex_grow_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_center()
                .text_color(theme::text_dim())
                .child(t("scenes.none"))
                .into_any_element();
        }
        let room = self.grid.tiles_w();
        let cols = (((room + GAP) / (WIDE + GAP)) as usize).max(1);
        base.scenes.cols = cols;
        let w = ((room + GAP) / cols as f32 - GAP).floor();
        // The list goes to its row as it is laid out, which is after this.
        let to = base.scenes.at.filter(|_| std::mem::take(&mut base.scenes.at_moved)).map(|at| at / cols);
        if let Some(row) = to {
            base.scenes.scroll.scroll_to_item(row);
        }
        let pitch = (w - 2.0 * EDGE) * HIGH + 2.0 * EDGE + LINE + GAP;
        // The rows in sight and one either way. Only they ask for their pictures.
        let top = -f32::from(base.scenes.scroll.offset().y);
        // Not known before it is drawn once.
        let high = match f32::from(base.scenes.scroll.bounds().size.height) {
            0.0 => 2000.0,
            high => high,
        };
        let seen = ((top / pitch) as usize).saturating_sub(1)..((top + high) / pitch) as usize + 2;
        let around = seen.len();
        let seen = |r: usize| seen.contains(&r) || to.is_some_and(|row| r.abs_diff(row) < around);
        let lists = std::mem::take(&mut base.scenes.lists);
        let mut rows = Vec::new();
        for (r, row) in lists.chunks(cols).enumerate() {
            let line = div().flex().flex_row().flex_none().gap(px(GAP)).h(px(pitch - GAP));
            if !seen(r) {
                rows.push(line);
                continue;
            }
            for i in row.iter().filter_map(|l| base.lib.find_id(l.face)) {
                base.pictures.saw(i);
            }
            rows.push(line.children(row.iter().enumerate().map(|(k, l)| base.scene_tile(r * cols + k, l, w, cx))));
        }
        base.scenes.lists = lists;
        base.flush_wanted();
        div()
            .id("scene-list")
            .flex_grow_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&base.scenes.scroll)
            .flex()
            .flex_col()
            .gap(px(GAP))
            .p(px(theme::GRID_PAD))
            .children(rows)
            .into_any_element()
    }
}

impl Rosier {
    /// Which scene plays in pane `ix` and of what, over the left end of the player bar.
    /// A click goes on with that video.
    pub(crate) fn scene_label(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = &self.viewer.panes[ix];
        pane.reel.as_ref()?;
        let name =
            pane.current().and_then(|i| self.base.lib.path(i)).and_then(|path| self.base.names().file_name_of(path));
        let shown = self.bar_visible(ix);
        Some(
            identified(gpui::SharedString::from(format!("scene-label-{ix}")))
                .absolute()
                .left(px(8.0))
                .bottom(px(theme::PILL_H + 8.0))
                .max_w(gpui::relative(0.7))
                .px_2()
                .py_1()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .rounded_full()
                .bg(theme::scrim())
                .text_xs()
                .text_color(gpui::white())
                .cursor_pointer()
                .hover(|s| s.bg(theme::scrim_light()))
                .when(shown, |d| d.tooltip(crate::ui::tip(t("tip.scene-video"))))
                .child(div().flex_none().child(self.viewer.panes[ix].pages(&self.base.lib).counter()))
                .children(name.map(|name| div().min_w_0().truncate().text_color(gpui::rgba(0xffffffc8)).child(name)))
                .child(icon(Icon::External, 12.0, gpui::rgba(0xffffffc8)))
                .on_click(cx.listener(move |this, _, _, cx| this.leave_scenes(ix, cx)))
                .into_any_element(),
        )
    }
}
