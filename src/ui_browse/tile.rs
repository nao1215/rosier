//! A tile of the library, with its marks and buttons.

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::clock;
use crate::i18n::human_size;
use crate::i18n::t;
use crate::library::Scope;
use crate::media::Kind;
use crate::theme;
use crate::ui::DrawnAs as _;
use crate::ui::icon;
use crate::ui_board::TileDrag;
use crate::ui_board::TileGhost;
use gpui::AnyElement;
use gpui::ClickEvent;
use gpui::Context;
use gpui::Div;
use gpui::HoverListenerMode;
use gpui::Window;
use gpui::div;
use gpui::img;
use gpui::prelude::*;
use gpui::px;
use std::path::Path;

/// A round button at the top of the tile of `file`. Unless it `stays`, it shows
/// while the pointer is on the tile.
fn tile_button(id: (&'static str, usize), right: gpui::Pixels, stays: bool, mark: gpui::Svg) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .top_2()
        .right(right)
        .p_1()
        .rounded_full()
        .bg(theme::scrim_light())
        .cursor_pointer()
        .hover(|s| s.bg(theme::scrim()))
        .when(!stays, |d| d.opacity(0.0).group_hover("tile", |s| s.opacity(1.0)))
        .child(mark)
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Does `what` to the file of a tile when its button is clicked.
fn on_file(
    file: &std::rc::Rc<Path>,
    view: &gpui::WeakEntity<Rosier>,
    what: fn(&mut Rosier, usize, &mut Context<Rosier>),
) -> impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let (file, view) = (file.clone(), view.clone());
    move |_, _, cx| {
        cx.stop_propagation();
        let _ = view.update(cx, |this, cx| {
            if let Some(i) = this.lib.find(&file) {
                what(this, i, cx);
            }
        });
    }
}

/// The heart of tile `i`. A click makes its file a favorite, or no longer.
pub(super) fn heart(
    i: usize,
    file: &std::rc::Rc<Path>,
    is_fav: bool,
    view: &gpui::WeakEntity<Rosier>,
) -> gpui::Stateful<Div> {
    let mark = icon(
        if is_fav { Icon::HeartFill } else { Icon::Heart },
        14.0,
        if is_fav { theme::heart() } else { gpui::rgba(0xffffffe0) },
    );
    tile_button(("tile-fav", i), px(8.0), is_fav, mark).floats_as(|| format!("tile-fav-{i}")).on_click(on_file(
        file,
        view,
        |this, i, cx| {
            // The heart's tile becomes the selected one, so the keys pressed
            // next (Ctrl+5) act on it too.
            this.select(i);
            this.toggle_favorite(i, cx);
        },
    ))
}

/// The eye left of the heart, crossed out on a hidden file. A click hides the
/// file from the library or shows it again. The tile stays until the grid
/// changes list.
fn hide_button(
    i: usize,
    file: &std::rc::Rc<Path>,
    hidden: bool,
    view: &gpui::WeakEntity<Rosier>,
) -> gpui::Stateful<Div> {
    let mark = icon(if hidden { Icon::EyeOff } else { Icon::Eye }, 14.0, gpui::rgba(0xffffffe0));
    tile_button(("tile-hide", i), px(36.0), hidden, mark).floats_as(|| format!("tile-hide-{i}")).on_click(on_file(
        file,
        view,
        |this, i, cx| this.toggle_tile_hidden(i, cx),
    ))
}

/// Says that the picture is on the board already.
fn board_mark(i: usize) -> Div {
    div()
        .floats_as(move || format!("tile-board-{i}"))
        .absolute()
        .top(px(40.0))
        .right(px(10.0))
        .p(px(3.0))
        .rounded_full()
        .bg(theme::media_accent())
        .child(icon(Icon::Check, 12.0, gpui::white()))
}

/// The × left of the eye, in Continue watching only. A click takes the file off
/// the list.
fn drop_button(i: usize, file: &std::rc::Rc<Path>, view: &gpui::WeakEntity<Rosier>) -> gpui::Stateful<Div> {
    tile_button(("tile-drop", i), px(64.0), false, icon(Icon::Close, 14.0, gpui::rgba(0xffffffe0)))
        .tooltip(crate::ui::tip(t("tip.drop-continue")))
        .on_click(on_file(file, view, |this, i, cx| this.drop_from_continue(i, cx)))
}

/// The name of a tile's file, unless names are hidden, over its size.
fn name_and_size(file: &Path, named: bool, size: u64) -> Div {
    let name = file.file_name().filter(|_| named).map(|name| name.to_string_lossy().into_owned());
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .px_2()
        .py_2()
        // As dark behind the size alone as behind both lines.
        .when(name.is_none(), |d| d.pt(px(24.0)))
        .bg(gpui::linear_gradient(
            0.0,
            gpui::linear_color_stop(gpui::rgba(0x000000d0), 0.0),
            gpui::linear_color_stop(gpui::rgba(0x00000000), 1.0),
        ))
        .text_xs()
        .text_color(gpui::white())
        .opacity(0.0)
        .group_hover("tile", |s| s.opacity(1.0))
        .children(name.map(|name| div().truncate().child(name)))
        .child(div().text_color(gpui::rgba(0xffffffb0)).child(human_size(size)))
}

/// The mark in a tile's corner, an icon and, once known, a label.
pub(crate) fn tile_badge(ic: Icon, size: f32, label: Option<String>) -> gpui::Div {
    div()
        .absolute()
        .top_2()
        .left_2()
        .p_1()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .rounded(px(theme::R_BADGE))
        .bg(theme::scrim_light())
        .child(icon(ic, size, gpui::white()))
        .children(
            label.map(|l| div().pr_0p5().text_size(px(11.0)).line_height(px(12.0)).text_color(gpui::white()).child(l)),
        )
}

/// How wide a tile is that has room for the whole RAW + JPEG badge.
const RAW_BADGE_ROOM: f32 = 180.0;

/// How much a picture `w` x `h` is scaled in a tile `tile_w` x `side`. It
/// covers the tile, 2 px over on every side, or with `whole` fits inside it.
pub(crate) fn tile_scale(tile_w: f32, side: f32, w: f32, h: f32, whole: bool) -> f32 {
    if whole { (tile_w / w).min(side / h) } else { ((tile_w + 4.0) / w).max((side + 4.0) / h) }
}

impl Rosier {
    /// The check in the badge of tile `i`, the file at `file`, once it was
    /// watched or read to its end. A click takes it off.
    fn finished_check(
        &self,
        i: usize,
        file: &std::rc::Rc<Path>,
        tip: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let file = file.clone();
        self.lib.is_finished(i).then(|| {
            div()
                .id(("tile-finished", i))
                .cursor_pointer()
                .tooltip(crate::ui::tip(t(tip)))
                .child(icon(Icon::Check, 12.0, gpui::white()))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(i) = this.lib.find(&file) {
                        this.unfinish(i, cx);
                    }
                }))
        })
    }

    /// One tile, square or (justified) as wide as its slot. It has the
    /// thumbnail cropped to fill it, name and size on hover, a ring when
    /// selected and a heart when it is a favorite.
    pub(super) fn tile(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let entry = &self.lib.entries[i];
        // What a click acts on. A rescan can land after the tiles were drawn
        // and before the click is delivered, which leaves `i` to another
        // file, so the listeners look the file up again.
        let file: std::rc::Rc<Path> = entry.path.as_path().into();
        let side = self.cell_w - theme::TILE_GAP;
        let (tile_w, px_size) = self.tile_size_of(i);
        // Heart and eye: always shown on a favorite and on a hidden file, else on
        // hover, with the name and size.
        let (is_fav, is_hidden) = (self.lib.is_favorite(i), self.lib.is_hidden(i));
        let view = cx.entity().downgrade();
        let board = self.board_open().then(|| self.tile_on_board(i));
        let always =
            [is_hidden.then(|| hide_button(i, &file, true, &view)), is_fav.then(|| heart(i, &file, true, &view))];
        let over = crate::ui::under_pointer({
            let (file, view) = (file.clone(), view);
            let named = !self.settings.hide_file_names;
            let (size, of_continue) = (entry.size, self.scope == Scope::Continue);
            move || {
                let all = div().size_full().relative();
                all.children((!is_hidden).then(|| hide_button(i, &file, false, &view)))
                    .children((!is_fav).then(|| heart(i, &file, false, &view)))
                    .children(of_continue.then(|| drop_button(i, &file, &view)))
                    .child(name_and_size(&file, named, size))
                    .into_any_element()
            }
        });
        // A hidden file shows dimmed while it is still in the grid.
        let veil = is_hidden.then(|| div().absolute().top_0().left_0().size_full().bg(gpui::rgba(0x000000a0)));
        let selected = self.selected == Some(i);
        let picked = self.tiles_picked.contains(&entry.path);
        // With some chosen all of those have the frame, and where the keys are has a thin one.
        let (frame, keys_here) = (picked || selected && self.tiles_picked.is_empty(), selected && !picked);
        div()
            .drawn_as(|| format!("tile-{i}"))
            .id(("tile", i))
            .group("tile")
            .relative()
            .flex_none()
            .w(px(tile_w))
            .h(px(side))
            .mr(px(theme::TILE_GAP))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(px(theme::R_TILE))
            .bg(theme::raised())
            .cursor_pointer()
            .child(self.tile_picture(i, tile_w, side))
            .children(veil)
            .children(self.tile_mark(i, &file, tile_w, cx))
            .children(self.tile_progress(i, tile_w))
            .children(self.tile_stars(i))
            .children(always.into_iter().flatten())
            .children((board == Some(true)).then(|| board_mark(i)))
            .children(picked.then(|| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(px(theme::R_TILE))
                    .bg(theme::media_accent())
                    .opacity(0.35)
            }))
            .child(over)
            .children((keys_here && !frame).then(|| {
                let here = div().absolute().top_0().left_0().size_full().rounded(px(theme::R_TILE));
                here.border_1().border_color(gpui::rgba(0xffffffc0))
            }))
            .children(frame.then(|| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(px(theme::R_TILE))
                    .border_3()
                    .border_color(theme::media_accent())
                    .child(div().size_full().border_1().border_color(gpui::rgba(0x00000080)))
            }))
            // A video plays and a book flips through its pages under the
            // resting pointer.
            .when(matches!(entry.kind, Kind::Video | Kind::Book), |d| {
                d.hover_listener_mode(HoverListenerMode::InputModalityIndependent).on_hover(cx.listener(
                    move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.hover_tile(Some(i), px_size, cx);
                        } else if this.pointed.tile == Some(i) {
                            this.hover_tile(None, (0, 0), cx);
                        }
                    },
                ))
            })
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.tile_pressed_at = ev.position;
                    this.press_picture(i, cx);
                }),
            )
            .when(board.is_some(), |d| self.tile_drag(d, i, &file, cx))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.tile_clicked(&file, ev.modifiers(), cx)))
            .into_any_element()
    }

    /// Has tile `d` of `file` be dragged to the board. Let go of where it was taken, it
    /// was a click all the same, as a pen slips a little.
    fn tile_drag(
        &self,
        d: gpui::Stateful<Div>,
        i: usize,
        file: &std::rc::Rc<Path>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        const SLIP: f32 = 10.0;
        let (image, view) = (self.thumbs.get(i).cloned(), cx.entity().downgrade());
        let own = file.clone();
        d.on_drag(TileDrag { own: file.to_path_buf() }, move |tile, _, window, app| {
            let dragged = view.update(app, |this, cx| {
                let all = this.dragged_with(&tile.own);
                let many = all.len();
                this.boards.dragged = Some((all, image.clone()));
                cx.notify();
                many
            });
            let many = dragged.unwrap_or(1);
            let rosier = view.clone();
            app.new(|_| TileGhost { image: image.clone(), many, of: window.window_handle().window_id(), rosier })
        })
        .on_drop(cx.listener(move |this, tile: &TileDrag, window, cx| {
            this.boards.dragged = None;
            cx.notify();
            let by = window.mouse_position() - this.tile_pressed_at;
            if *tile.own == *own && f32::from(by.x).hypot(f32::from(by.y)) < SLIP {
                this.tile_clicked(&own, window.modifiers(), cx);
            }
        }))
    }

    /// What is dragged with the tile of `file`, which is all picked when it is one of
    /// them. It is the first, which goes where it is let go of, and the others come in the
    /// order of the library.
    fn dragged_with(&self, file: &Path) -> Vec<std::path::PathBuf> {
        let mut all = if self.tiles_picked.contains(file) { self.picked_tiles() } else { Vec::new() };
        all.retain(|p| p != file);
        all.insert(0, file.to_path_buf());
        all
    }

    /// A tile was clicked. With Ctrl it is picked with others or no more, with Shift
    /// all from the last one to it are. Else it opens.
    fn tile_clicked(&mut self, file: &Path, m: gpui::Modifiers, cx: &mut Context<Self>) {
        let at = |p: &Path| self.shown.iter().position(|&i| self.lib.path(i) == Some(p));
        if m.shift {
            let selected = self.selected.and_then(|i| self.lib.path(i)).map(Path::to_path_buf);
            let from = self.tiles_from.clone().or(selected);
            if let (Some(a), Some(b)) = (from.as_deref().and_then(at), at(file)) {
                let range = self.shown[a.min(b)..=a.max(b)].iter();
                let new: Vec<_> = range.filter_map(|&i| self.lib.path(i)).map(Path::to_path_buf).collect();
                self.tiles_picked.extend(new);
            }
        } else if crate::keys::shortcut(&m) {
            if !self.tiles_picked.remove(file) {
                // The one with the frame before looks chosen, and is. Only the first tile of
                // a list has it of itself.
                let framed = self.selected.filter(|_| self.tiles_picked.is_empty() && !self.selected_first);
                let framed = framed.filter(|i| self.shown.contains(i)).and_then(|i| self.lib.path(i));
                self.tiles_picked.extend(framed.map(Path::to_path_buf));
                self.tiles_picked.insert(file.to_path_buf());
            }
            self.tiles_from = Some(file.to_path_buf());
        } else {
            self.pick_no_tiles();
            return self.open_tile(file, cx);
        }
        self.selected = self.lib.find(file);
        // The last one taken out again keeps the frame, and is not chosen by it.
        self.selected_first = self.tiles_picked.is_empty();
        cx.notify();
    }

    /// Plays `file` in the pane being picked for, or else in the focused pane.
    fn open_tile(&mut self, file: &Path, cx: &mut Context<Self>) {
        let Some(i) = self.lib.find(file) else { return };
        self.selected = Some(i);
        self.selected_first = false;
        self.sidebar.cursor = None;
        self.open(i, cx);
        cx.notify();
    }

    /// What tile `i` shows, which is its thumbnail, or the video or book that moves in
    /// its place.
    fn tile_picture(&self, i: usize, tile_w: f32, side: f32) -> AnyElement {
        let entry = &self.lib.entries[i];
        let playing = self.tile_frame(i);
        match playing.or(self.thumbs.get(i)) {
            Some(image) => {
                // Cover: the shorter side fills the tile and the tile clips
                // the rest. Sized by hand; object_fit did not constrain.
                let (w, h) = crate::render_images::size_of(image);
                // 2 px over on every side: the GPU samples the outermost
                // texels of a scaled sprite together with its neighbor in
                // the texture atlas, which showed as a line of another
                // picture's color along the tile's edge (and differed from
                // one Mesa build to the next). The tile clips the overscan.
                // A book flipping under the pointer shows each page whole,
                // in either layout: covered, a page as tall as its frame lost
                // the overscan's 2 px at its edges.
                let whole = playing.is_some() && entry.kind == Kind::Book;
                let scale = tile_scale(tile_w, side, w, h, whole);
                let (iw, ih) = (w * scale, h * scale);
                let pic = img(image.clone()).w(px(iw)).h(px(ih)).flex_none();
                if self.justified {
                    // Placed by hand in the middle: flex centering put a
                    // picture taller than its tile at the top, cropping its
                    // bottom only. (Square tiles overscan 4 px and keep
                    // that, so their approved shots stay as they are.)
                    pic.absolute().left(px((tile_w - iw) / 2.0)).top(px((side - ih) / 2.0)).into_any_element()
                } else {
                    pic.into_any_element()
                }
            }
            None if self.thumbs.failed(i) => {
                div().text_xs().text_color(theme::text_faint()).child(t("grid.unreadable")).into_any_element()
            }
            None => div().into_any_element(),
        }
    }

    /// The mark at the corner of tile `i`. A video shows its length and a book its page
    /// count, once known.
    fn tile_mark(&self, i: usize, file: &std::rc::Rc<Path>, tile_w: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let entry = &self.lib.entries[i];
        match entry.kind {
            // A check after it when it was watched to its end.
            Kind::Video => {
                Some(tile_badge(Icon::Play, 10.0, self.lib.duration(i).map(clock)).children(self.finished_check(
                    i,
                    file,
                    "tip.watched",
                    cx,
                )))
            }
            // Books: a book mark with the page count once it is known.
            // A small bookmark in the accent after it when a page is bookmarked, and a
            // check when it was read to its end.
            Kind::Book => Some(
                tile_badge(
                    Icon::Book,
                    12.0,
                    self.lib.duration(i).filter(|&n| n > 0.0).map(|n| crate::i18n::thousands(n as usize)),
                )
                .when(self.lib.bookmarks.contains_key(&entry.path), |d| {
                    d.child(icon(Icon::Ribbon, 12.0, theme::media_accent()).w(px(7.5)).h(px(12.0)))
                })
                .children(self.finished_check(i, file, "tip.finished", cx)),
            ),
            // How many photos of a burst the tile stands for, or that it is
            // also for a photo's RAW file.
            Kind::Image => match self.stacks.burst(i) {
                Some(photos) => Some(tile_badge(Icon::Library, 14.0, Some(crate::i18n::thousands(photos.len())))),
                None => self.stacks.has_raw(i).then(|| {
                    // Left of the heart and the eye, also on the smallest tile.
                    let label = if tile_w < RAW_BADGE_ROOM { "RAW" } else { "RAW + JPEG" };
                    tile_badge(Icon::Image, 12.0, Some(label.into()))
                }),
            },
        }
    }

    /// How far the video or book of tile `i` was watched or read, along the bottom.
    fn tile_progress(&self, i: usize, tile_w: f32) -> Option<gpui::Div> {
        self.lib.progress(i).map(|f| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(3.0))
                .bg(gpui::rgba(0xffffff40))
                .child(div().h_full().w(px(tile_w * f)).bg(theme::media_accent()))
        })
    }

    /// The stars of a rated file, at the bottom right of tile `i`.
    fn tile_stars(&self, i: usize) -> Option<gpui::Div> {
        let stars = self.lib.rating(i);
        (stars > 0).then(|| {
            div()
                .absolute()
                .bottom(px(8.0))
                .right_2()
                .px_1()
                .py_0p5()
                .flex()
                .flex_row()
                .gap_0p5()
                .rounded(px(theme::R_BADGE))
                .bg(theme::scrim_light())
                .children((0..stars).map(|_| icon(Icon::StarFill, 10.0, theme::star())))
        })
    }
}

#[cfg(test)]
mod tile_scale_tests {
    use super::tile_scale;

    #[test]
    fn a_flipping_page_fits_a_narrow_tile_and_a_cover_fills_it() {
        // A square frame in a tile half as wide as tall.
        let fit = tile_scale(100.0, 200.0, 400.0, 400.0, true);
        assert!(400.0 * fit <= 100.0, "fits the width");
        let cover = tile_scale(100.0, 200.0, 400.0, 400.0, false);
        assert!(400.0 * cover >= 204.0, "covers the height, 2 px over");
    }
}
