//! The geometry and drawing of the row of folders and books opened last, at the
//! bottom of an empty pane. What it does is in `viewer::recent`.

use std::path::Path;

use gpui::{AnyElement, Context, HoverListenerMode, MouseButton, MouseMoveEvent, Window, div, img, prelude::*, px};

use crate::app::{Base, Rosier};
use crate::browser::Browser;
use crate::entries::EntryIx;
use crate::fan;
use crate::i18n::t;
use crate::render_images::to_render_image;
use crate::theme;
use crate::ui::DrawnAs as _;
use crate::viewer::{Fan, RecentRow};

/// The height of an item, the width of a book's cover, and from one item to
/// the next.
pub(crate) const SIDE: f32 = 78.0;
pub(crate) const COVER_W: f32 = SIDE * fan::CARD_W;
const GAP: f32 = 18.0;
pub(crate) const PITCH: f32 = SIDE + GAP;
/// The height of a fan's cards, a little lower than a cover, as turned they
/// reach as far.
const CARD_H: f32 = 70.0;
/// Room beside the outermost items, for the fan that is wider than its place.
const MARGIN: f32 = 16.0;
/// The row's height, and how far its items are above the pane's bottom.
const ROW_H: f32 = 124.0;
const BOTTOM: f32 = 28.0;
/// The narrowest pane that gets a row, so that "Choose from library" stays
/// clear.
const MIN_W: f32 = 320.0;
const MIN_H: f32 = 340.0;
/// The widest a name gets.
const NAME_W: f32 = 300.0;

/// The part of the row in sight, with how wide it is and how far it slides.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Track {
    pub(crate) w: f32,
    pub(crate) max: f32,
}

impl Track {
    /// Lays out `n` items in a pane `pane_w` wide. All of them show, or as many
    /// as fit and half of the next, which shows that the row goes on.
    pub(crate) fn new(pane_w: f32, n: usize) -> Track {
        let room = pane_w - 2.0 * (MARGIN + 16.0);
        let all = n as f32 * PITCH - GAP;
        if all <= room {
            return Track { w: all, max: 0.0 };
        }
        let w = ((room - PITCH / 2.0) / PITCH).floor().max(1.0) * PITCH + PITCH / 2.0;
        Track { w, max: (all - w).max(0.0) }
    }

    /// The item at `x`, with the row slid `scroll`.
    pub(crate) fn item_at(&self, x: f32, scroll: f32, n: usize) -> Option<usize> {
        let at = x + scroll + GAP / 2.0;
        (at >= 0.0 && x > -MARGIN && x < self.w + MARGIN).then_some((at / PITCH) as usize).filter(|&k| k < n)
    }

    /// The end `x` is on, -1 or 1, where the row goes on with its half-shown
    /// item. 0 when on neither.
    pub(crate) fn end_at(&self, x: f32, scroll: f32) -> i8 {
        if x < PITCH / 2.0 && scroll > 0.0 {
            -1
        } else if x > self.w - PITCH / 2.0 && scroll < self.max {
            1
        } else {
            0
        }
    }

    /// How far to slide it from `scroll` so that item `k` shows whole.
    pub(crate) fn showing(&self, k: usize, scroll: f32) -> f32 {
        let left = k as f32 * PITCH;
        // Clear of the half-shown item at an end.
        let first = if k == 0 { 0.0 } else { left - PITCH / 2.0 };
        scroll.clamp((left + SIDE + PITCH / 2.0 - self.w).min(first), first).clamp(0.0, self.max)
    }

    /// How much of item `k` is in sight, 0 to 1.
    fn in_sight(&self, k: usize, scroll: f32) -> f32 {
        let left = k as f32 * PITCH - scroll;
        ((left + SIDE).min(self.w) - left.max(0.0)).clamp(0.0, SIDE) / SIDE
    }
}

/// Items a second the row slides after `held` seconds, as the filmstrip does.
/// It is 2 at first, then faster and faster (the gain itself grows), at most
/// 24.
pub(crate) fn slide_speed(held: f32) -> f32 {
    (2.0 + 4.0 * held + 3.0 * held * held).min(24.0)
}

impl crate::pictures::Pictures {
    /// The fan of the folder or book `path` from the thumbnails of `files`,
    /// once all of them are there, its cards `card_h` high.
    fn recent_fan(
        &mut self,
        (path, files): (&Path, &[EntryIx]),
        card_h: f32,
        on: bool,
        scale: f32,
        fans: &mut std::collections::HashMap<std::path::PathBuf, Fan>,
    ) -> AnyElement {
        let thumbs = self.viewer_thumbs();
        let waits = files.iter().any(|&i| thumbs.get(i).is_none() && !thumbs.failed(i));
        let pictures: Vec<_> = files.iter().filter_map(|&i| thumbs.get(i).cloned()).collect();
        let card = (card_h * scale).round() as u32;
        let of = (pictures.iter().map(|p| p.id).collect::<Vec<_>>(), card, on);
        if !waits && !pictures.is_empty() && fans.get(path).is_none_or(|f| f.of != of) {
            let cards: Vec<_> = pictures
                .iter()
                .filter_map(|p| {
                    let s = p.size(0);
                    Some((p.as_bytes(0)?, (i32::from(s.width) as u32, i32::from(s.height) as u32)))
                })
                .collect();
            if let Some(image) = fan::draw(&cards, card, on).ok().and_then(to_render_image) {
                fans.insert(path.to_path_buf(), Fan { of, image });
            }
        }
        let (w, h) = fan::size(card_h);
        match fans.get(path) {
            Some(f) => img(f.image.clone()).w(px(w)).h(px(h)).flex_none().into_any_element(),
            None => div()
                .w(px(card_h * fan::CARD_W))
                .h(px(card_h))
                .rounded(px(card_h * fan::ROUND))
                .bg(gpui::rgba(0xffffff18))
                .into_any_element(),
        }
    }
}

impl crate::viewer::recent::Recent {
    /// The menu of an item, where it was right-clicked.
    fn menu_el(&self, cx: &mut Context<Rosier>) -> Option<AnyElement> {
        let (path, at) = self.menu.clone()?;
        let forget = crate::viewer::ui::menus::menu_row("recent-forget".into(), t("recent.forget").to_string(), false)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.viewer.forget_recent(&mut this.base.lib, &mut this.base.record, &this.base.ingest, &path, cx);
            }));
        let menu =
            crate::ui::menu_surface().id("recent-menu").occlude().w(px(240.0)).p_1().child(forget).on_mouse_down_out(
                cx.listener(|this, ev, _, cx| {
                    this.base.input.menu_closed_by(ev, "recent-menu");
                    this.viewer.recent.menu = None;
                    cx.notify();
                }),
            );
        let placed = gpui::anchored().snap_to_window_with_margin(px(8.0)).position(at).child(menu);
        Some(gpui::deferred(placed).into_any_element())
    }
}

impl Base {
    /// The name of the item `k` of `row`, which starts at x `left` in a pane
    /// `rw` wide.
    fn recent_name(&self, row: &RecentRow, k: usize, left: f32, rw: f32) -> gpui::Div {
        let path = &row.items[k];
        let book = self.lib.find(path).is_some();
        let name =
            if book { self.names().file_name_of(path).unwrap_or_default() } else { self.names().folder_title(path) };
        let middle = left + k as f32 * PITCH - row.scroll + SIDE / 2.0;
        // Below its item, as wide as the nearer edge of the pane allows.
        let w = NAME_W.min(2.0 * (middle.min(rw - middle) - 8.0)).max(PITCH);
        div()
            .absolute()
            .left(px(middle - w / 2.0))
            .bottom(px(6.0))
            .w(px(w))
            .text_xs()
            .text_center()
            .truncate()
            .text_color(theme::text_dim())
            .child(name)
    }
}

impl Browser {
    /// The items of `row` in sight, and a little past its ends.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    fn recent_items(
        &mut self,
        lib: &crate::library::Library,
        settings: &crate::prefs::Settings,
        record: &crate::record::Record,
        nav: &crate::navigation::Navigation,
        pictures: &mut crate::pictures::Pictures,
        row: &mut RecentRow,
        scale: f32,
        cx: &mut Context<Rosier>,
    ) -> Vec<gpui::Stateful<gpui::Div>> {
        let (track, marked) = (row.track, row.marked());
        let near = |k: usize| {
            let left = k as f32 * PITCH - row.scroll;
            left + PITCH > -PITCH && left < track.w + PITCH
        };
        // As the filmstrip does: only what the row shows is asked for.
        pictures.begin_viewer_frame();
        let mut items = Vec::new();
        for (k, path) in row.items.iter().enumerate().filter(|&(k, _)| near(k)) {
            let files = lib.stand_for(path).take(3).collect::<Vec<_>>();
            for &i in &files {
                pictures.viewer_saw(i);
            }
            let on = marked == Some(k);
            let book = files.first().copied().filter(|&i| lib.path(i) == Some(path));
            let picture = match book {
                Some(i) if self.plays.frame(settings, nav, i).is_some() => self.recent_flipping(settings, nav, i),
                // A cover is a fan of one, as high as the row.
                Some(_) => pictures.recent_fan((path, &files), SIDE, on, scale, &mut row.fans),
                None => pictures.recent_fan((path, &files), CARD_H, on, scale, &mut row.fans),
            };
            let in_sight = track.in_sight(k, row.scroll);
            let (opens, menu) = (path.clone(), path.clone());
            items.push(
                div()
                    .drawn_as(|| format!("recent-{k}"))
                    .id(("recent", k))
                    .absolute()
                    .left(px(MARGIN + k as f32 * PITCH - row.scroll))
                    .bottom(px(BOTTOM))
                    .w(px(SIDE))
                    .h(px(SIDE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .opacity(0.35 + 0.65 * ((in_sight - 0.6) / 0.4).clamp(0.0, 1.0))
                    .child(picture)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // An item half shown slides the row and stays shut.
                        if !this.viewer.recent.row.as_ref().is_some_and(|row| row.track.in_sight(k, row.scroll) > 0.99)
                        {
                            return;
                        }
                        this.viewer.recent.clicked = Some(std::time::Instant::now());
                        this.open_recent(&opens, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            this.viewer.recent.menu = Some((menu.clone(), ev.position));
                            cx.notify();
                        }),
                    ),
            );
        }
        pictures.flush_wanted(lib, record.private());
        items
    }

    /// The book `i` while it flips, each page whole in the cover's place. It
    /// has the white edge, as the pointer is on it.
    fn recent_flipping(
        &self,
        settings: &crate::prefs::Settings,
        nav: &crate::navigation::Navigation,
        i: EntryIx,
    ) -> AnyElement {
        div()
            .w(px(COVER_W))
            .h(px(SIDE))
            .rounded(px(SIDE * fan::ROUND))
            .overflow_hidden()
            .bg(gpui::rgba(0xffffff18))
            .border_2()
            .border_color(gpui::white())
            .flex()
            .items_center()
            .justify_center()
            .children(self.plays.frame(settings, nav, i).map(|page| {
                let (w, h) = crate::render_images::size_of(page);
                let k = ((COVER_W - 4.0) / w).min((SIDE - 4.0) / h);
                img(page.clone()).w(px(w * k)).h(px(h * k)).flex_none()
            }))
            .into_any_element()
    }
}

impl Rosier {
    /// The row for the empty pane `ix`, with the name of the item chosen and
    /// its menu, placed over the pane at `rect`.
    pub(crate) fn recent_row(
        &mut self,
        ix: usize,
        rect: (f32, f32, f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (rx, ry, rw, rh) = rect;
        if rw < MIN_W || rh < MIN_H || !self.offers().ready(ix, rw, cx) {
            self.offers().close(cx);
            return None;
        }
        let scale = window.scale_factor();
        if self.offers().tick(scale, cx) {
            window.request_animation_frame();
        }
        let row = self.viewer.recent.row.as_mut()?;
        let track = row.track;
        let items = self.browser.recent_items(
            &self.base.lib,
            &self.base.settings,
            &self.base.record,
            &self.base.nav,
            &mut self.base.pictures,
            row,
            scale,
            cx,
        );
        let left = (rw - track.w) / 2.0;
        let name = row.marked().map(|k| self.base.recent_name(row, k, left, rw));
        let origin = rx + left;
        let view = div()
            .drawn_as(|| "recent-row".to_string())
            .id("recent-row")
            .absolute()
            .left(px(left - MARGIN))
            .bottom_0()
            .w(px(track.w + 2.0 * MARGIN))
            .h(px(ROW_H))
            .overflow_hidden()
            .occlude()
            .on_drop(cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
                this.viewer.dropped(
                    this.base.record.private(),
                    &mut this.base.input,
                    &mut this.base.ingest,
                    paths.paths(),
                    Some(ix),
                    cx,
                );
            }))
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                this.viewer.pointer_moved(&this.base.tagging, Some(ix), cx);
                this.offers().point(Some(f32::from(ev.position.x) - origin), true, scale, cx);
            }))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, on: &bool, window, cx| {
                // It can come up under a resting pointer, as the filmstrip.
                let x = on.then(|| f32::from(window.mouse_position().x) - origin);
                if *on {
                    this.viewer.controls.pane = Some(ix);
                }
                this.offers().point(x, false, scale, cx);
            }))
            .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
                // The wheel, or two fingers either way: down or to the left
                // goes on.
                let by = match ev.delta {
                    gpui::ScrollDelta::Lines(l) => {
                        let d = if l.x.abs() > l.y.abs() { l.x } else { l.y };
                        if d == 0.0 { 0.0 } else { -d.signum() * PITCH }
                    }
                    gpui::ScrollDelta::Pixels(p) => {
                        let (x, y) = (f32::from(p.x), f32::from(p.y));
                        if x.abs() > y.abs() { -x } else { -y }
                    }
                };
                this.offers().scroll(by, scale, cx);
            }))
            .children(items);
        Some(
            div()
                .id("recent")
                .absolute()
                .left(px(rx))
                .top(px(ry))
                .w(px(rw))
                .h(px(rh))
                .child(view)
                .children(name)
                .children(self.viewer.recent.menu_el(cx))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_item_shows_by_half_where_the_row_goes_on() {
        assert_eq!(Track::new(640.0, 3), Track { w: 3.0 * PITCH - GAP, max: 0.0 }, "all fit");
        let t = Track::new(640.0, 14);
        assert_eq!(t.w, 5.5 * PITCH);
        assert_eq!([t.in_sight(4, 0.0), t.in_sight(6, 0.0)], [1.0, 0.0]);
        assert!((0.5..0.7).contains(&t.in_sight(5, 0.0)));
        // At the other end the last one is whole and one at the left is not.
        assert_eq!(t.in_sight(13, t.max), 1.0);
        assert!((0..14).any(|k| (0.1..0.9).contains(&t.in_sight(k, t.max))));
        assert!(Track::new(320.0, 14).w > PITCH);
    }

    #[test]
    fn an_end_slides_only_where_the_row_goes_on() {
        let t = Track::new(640.0, 14);
        assert_eq!([t.end_at(5.0, 0.0), t.end_at(t.w - 5.0, 0.0)], [0, 1]);
        assert_eq!([t.end_at(5.0, 50.0), t.end_at(t.w - 5.0, 50.0), t.end_at(t.w / 2.0, 50.0)], [-1, 1, 0]);
        assert_eq!([t.end_at(5.0, t.max), t.end_at(t.w - 5.0, t.max)], [-1, 0]);
        let all = Track::new(640.0, 3);
        assert_eq!([all.end_at(0.0, 0.0), all.end_at(all.w, 0.0)], [0, 0]);
    }

    #[test]
    fn the_item_under_the_pointer_follows_the_slide() {
        let t = Track::new(640.0, 14);
        assert_eq!(t.item_at(SIDE / 2.0, 0.0, 14), Some(0));
        assert_eq!(t.item_at(SIDE / 2.0, 2.0 * PITCH, 14), Some(2));
        assert_eq!(t.item_at(-40.0, 0.0, 14), None);
        assert_eq!(Track::new(640.0, 2).item_at(250.0, 0.0, 2), None);
    }

    #[test]
    fn a_chosen_item_shows_whole() {
        let t = Track::new(640.0, 14);
        for from in [0.0, t.max / 2.0, t.max] {
            for k in 0..14 {
                assert_eq!(t.in_sight(k, t.showing(k, from)), 1.0, "{k} from {from}");
            }
        }
        assert_eq!(t.showing(2, 0.0), 0.0, "in sight already");
        assert_eq!([t.showing(0, 300.0), t.showing(13, 0.0)], [0.0, t.max]);
    }
}
