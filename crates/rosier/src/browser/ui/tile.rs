//! A tile of the library, with its marks and buttons.

use crate::app::marks;
use std::path::Path;

use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, Div, HoverListenerMode, Window, div, img, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::boards::{TileDrag, TileGhost};
use crate::browser::Browser;
use crate::entries::EntryIx;
use crate::features::{Favorites, On, Stars, Tags};
use crate::i18n::{clock, human_size, t};
use crate::library::{Library, Scope};
use crate::navigation::Navigation;
use crate::pictures::Pictures;
use crate::prefs::Settings;
use crate::theme;
use crate::ui::STAR;
use crate::ui::{DrawnAs as _, icon};
use rosier_media::media::Kind;

/// Where a button of a tile is: at its top or its bottom, `right` from its right.
#[derive(Clone, Copy)]
enum At {
    Top(f32),
    Bottom(f32),
}

/// A round button of the tile of `file`. One that shows only while the pointer is on the tile is
/// made only then, by `ui::under_pointer`, which asks where the pointer is at each frame: so it
/// is right after the tiles moved under a pointer that stayed, as after Page Down.
fn tile_button(id: (&'static str, usize), at: At, mark: impl IntoElement) -> gpui::Stateful<Div> {
    let button = div().id(id).absolute();
    let button = match at {
        At::Top(right) => button.top(px(BUTTON_TOP)).right(px(right)),
        At::Bottom(right) => button.bottom(px(BUTTON_BOTTOM)).right(px(right)),
    };
    button
        .p(px(BUTTON_PAD))
        .rounded_full()
        .bg(theme::scrim_light())
        .cursor_pointer()
        .hover(|s| s.bg(theme::scrim()))
        .child(mark)
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Does `what` to the file of a tile when its button is clicked.
fn on_file(
    file: &std::rc::Rc<Path>,
    view: &gpui::WeakEntity<Rosier>,
    what: impl Fn(&mut Rosier, EntryIx, &mut Context<Rosier>) + 'static,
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

/// The heart of tile `i`, `right` from its right. A click makes its file a favorite, or no
/// longer.
fn heart(
    on: On<Favorites>,
    i: EntryIx,
    file: &std::rc::Rc<Path>,
    (is_fav, right): (bool, f32),
    view: &gpui::WeakEntity<Rosier>,
) -> gpui::Stateful<Div> {
    let group = format!("tile-fav-{i}");
    let mark = crate::ui::heart(is_fav, ICON, group.clone(), gpui::rgba(0xffffffe0));
    tile_button(("tile-fav", i.row()), At::Bottom(right), mark)
        .group(group)
        .floats_as(|| format!("tile-fav-{i}"))
        .on_click(on_file(file, view, move |this, i, cx| {
            // The heart's tile becomes the selected one, so the keys pressed
            // next (Ctrl+5) act on it too.
            this.browser.select(i);
            marks::toggle_favorite(this, on, i, cx);
        }))
}

/// The tag of tile `i`, right of the heart. A click opens the tags of its file over the tile, and
/// closes them again. It stays while they are open and while the file has a tag, as the heart of
/// a favorite does.
fn tag_button(
    on: On<Tags>,
    i: EntryIx,
    file: &std::rc::Rc<Path>,
    (open, tagged): (bool, bool),
    view: &gpui::WeakEntity<Rosier>,
) -> gpui::Stateful<Div> {
    let group = format!("tile-tags-{i}");
    let mark = crate::ui::tag_mark((open, tagged), ICON, group.clone(), (gpui::rgba(0xffffffe0), theme::accent()));
    let (file, view) = (file.clone(), view.clone());
    tile_button(("tile-tags", i.row()), At::Bottom(EYE_RIGHT), mark)
        .group(group)
        .floats_as(move || format!("tile-tags-{i}"))
        .when(!open, |d| d.tooltip(crate::ui::tip(t("side.tags"))))
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            let _ = view.update(cx, |this, cx| {
                let Some(i) = this.lib.find(&file) else { return };
                // As the heart's, its tile becomes the selected one.
                this.browser.select(i);
                if !this.input.click_closed(ev, "tag-list") {
                    this.open_tag_list(on, crate::tagging::TagsOf::Tile(file.to_path_buf()), window, cx);
                }
                cx.notify();
            });
        })
}

/// How far from a tile's right the heart is: in line with the eye, or left of the tag.
fn heart_right(tags: bool) -> f32 {
    if tags { EYE_RIGHT + 2.0 * BUTTON_PAD + ICON + ICON_GAP } else { EYE_RIGHT }
}

/// How wide a tile is at least that has stars to click.
const STARS_FROM: f32 = 130.0;

/// The eye is at a tile's top right, `EYE_RIGHT` from the right. At the bottom are the five stars
/// on the left and the heart and the tag on the right, the tag in line with the eye, and the
/// file's name and size over them. Each button has `BUTTON_PAD` round its icon.
const EYE_RIGHT: f32 = 8.0;
const BUTTON_TOP: f32 = 8.0;
const BUTTON_PAD: f32 = 2.0;
const ICON: f32 = 14.0;
const ICON_GAP: f32 = 4.0;

/// How far up a tile the bottom of the heart's button is, and the middle of the row of the heart
/// and the stars.
const BUTTON_BOTTOM: f32 = 6.0;
const ROW_MIDDLE: f32 = BUTTON_BOTTOM + BUTTON_PAD + ICON / 2.0;

/// How far up a tile the name and size end: over the row of the stars, or at the bottom where the
/// tile has no stars, the heart then being at the end of the line of the size.
const INFO_BOTTOM: f32 = BUTTON_BOTTOM + 2.0 * BUTTON_PAD + ICON + ICON_GAP;
const INFO_LOW: f32 = 8.0;

/// Each star has `STAR_PAD` round it, where the pointer lights it, and the next star's box
/// follows at once, so the stars are `ICON_GAP` apart.
const STAR_PAD: f32 = ICON_GAP / 2.0;
const STAR_BOX: f32 = STAR + 2.0 * STAR_PAD;

/// Where the stars of a tile are: at its bottom left, the first as far in from the left as the
/// heart is from the right.
fn star_row() -> Div {
    let left = EYE_RIGHT + BUTTON_PAD - STAR_PAD;
    div().absolute().bottom(px(ROW_MIDDLE - STAR_BOX / 2.0)).left(px(left)).flex().flex_row()
}

/// Star `n` of a tile whose `lit` stars are lit, in its box.
fn star_box(n: u8, lit: u8) -> Div {
    let star = crate::ui::star(n <= lit, STAR, crate::ui::Backdrop::Picture);
    div().flex_none().p(px(STAR_PAD)).child(star)
}

/// The five stars of tile `i`, rated `stars`, which show under the pointer. They light up to the
/// one under the pointer, `over`, and a click on one gives its file that many, and on the one it
/// has, none.
fn star_buttons(
    on: On<Stars>,
    i: EntryIx,
    file: &std::rc::Rc<Path>,
    (stars, over): (u8, Option<u8>),
    view: &gpui::WeakEntity<Rosier>,
) -> Div {
    use crate::stars::{Row, after_click, lit};
    let lit = lit(stars, over);
    let star = |n: u8| {
        let hover = view.clone();
        star_box(n, lit)
            .id(("tile-star", i.row() * 8 + usize::from(n)))
            .floats_as(move || format!("tile-star-{i}-{n}"))
            .cursor_pointer()
            .on_hover(move |hovered: &bool, _, cx| {
                let _ = hover.update(cx, |this, cx| {
                    this.input.stars_mut().hover(Row::Tile(i), n, *hovered);
                    cx.notify();
                });
            })
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(on_file(file, view, move |this, i, cx| {
                // As the heart's, its tile becomes the selected one.
                this.browser.select(i);
                let to = after_click(this.lib.rating(i), n);
                marks::set_rating(this, on, i, to, cx);
            }))
    };
    star_row().children((1..=5).map(star))
}

/// The eye right of the heart, crossed out on a hidden file. A click hides the
/// file from the library or shows it again. The tile stays until the grid
/// changes list.
fn hide_button(
    i: EntryIx,
    file: &std::rc::Rc<Path>,
    hidden: bool,
    view: &gpui::WeakEntity<Rosier>,
) -> gpui::Stateful<Div> {
    let mark = icon(if hidden { Icon::EyeOff } else { Icon::Eye }, 14.0, gpui::rgba(0xffffffe0));
    tile_button(("tile-hide", i.row()), At::Top(EYE_RIGHT), mark)
        .floats_as(|| format!("tile-hide-{i}"))
        .on_click(on_file(file, view, marks::toggle_tile_hidden))
}

/// Says that the picture is on the board already.
fn board_mark(i: EntryIx) -> Div {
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
fn drop_button(i: EntryIx, file: &std::rc::Rc<Path>, view: &gpui::WeakEntity<Rosier>) -> gpui::Stateful<Div> {
    // Its icon `ICON_GAP` left of the eye's.
    let right = EYE_RIGHT + 2.0 * BUTTON_PAD + ICON + ICON_GAP;
    tile_button(("tile-drop", i.row()), At::Top(right), icon(Icon::Close, ICON, gpui::rgba(0xffffffe0)))
        .tooltip(crate::ui::tip(t("tip.drop-continue")))
        .on_click(on_file(file, view, marks::drop_from_continue))
}

/// The name of a tile's file, unless names are hidden, over its size.
fn name_and_size(file: &Path, named: bool, size: u64, over_stars: bool) -> Div {
    let name = file.file_name().filter(|_| named).map(|name| name.to_string_lossy().into_owned());
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .w_full()
        .px_2()
        .pb(px(if over_stars { INFO_BOTTOM } else { INFO_LOW }))
        // As dark behind the size alone as behind both lines.
        .pt(px(if name.is_none() { 24.0 } else { 8.0 }))
        .bg(gpui::linear_gradient(
            0.0,
            gpui::linear_color_stop(gpui::rgba(0x000000d0), 0.0),
            gpui::linear_color_stop(gpui::rgba(0x00000000), 1.0),
        ))
        .text_xs()
        .text_color(gpui::white())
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
fn tile_scale(tile_w: f32, side: f32, w: f32, h: f32, whole: bool) -> f32 {
    if whole { (tile_w / w).min(side / h) } else { ((tile_w + 4.0) / w).max((side + 4.0) / h) }
}

impl crate::pictures::Pictures {
    /// Has tile `d` of `file` be dragged to the board. Let go of where it was taken, it
    /// was a click all the same, as a pen slips a little.
    fn tile_drag(
        &self,
        d: gpui::Stateful<Div>,
        i: EntryIx,
        file: &std::rc::Rc<Path>,
        cx: &mut Context<Rosier>,
    ) -> gpui::Stateful<Div> {
        const SLIP: f32 = 10.0;
        let (image, view) = (self.grid().get(i).cloned(), cx.entity().downgrade());
        let own = file.clone();
        d.on_drag(TileDrag { own: file.to_path_buf() }, move |tile, _, window, app| {
            let dragged = view.update(app, |this, cx| {
                let all = this.browser.tiles.dragged_with(&this.lib, &tile.own);
                let many = all.len();
                // With the boards turned off, there is nothing to take it to.
                if this.settings.features().boards().is_some() {
                    this.boards.carried.drag(all, image.clone());
                }
                cx.notify();
                many
            });
            let many = dragged.unwrap_or(1);
            let rosier = view.clone();
            app.new(|_| TileGhost { image: image.clone(), many, of: window.window_handle().window_id(), rosier })
        })
        .on_drop(cx.listener(move |this, tile: &TileDrag, window, cx| {
            this.boards.carried.let_go();
            cx.notify();
            let by = window.mouse_position() - this.input.tile_pressed_at();
            if *tile.own == *own && f32::from(by.x).hypot(f32::from(by.y)) < SLIP {
                this.tile_clicked(&own, window.modifiers(), cx);
            }
        }))
    }
}

/// The check in the badge of tile `i`, the file at `file`, once it was
/// watched or read to its end. A click takes it off.
fn finished_check(
    lib: &Library,
    i: EntryIx,
    file: &std::rc::Rc<Path>,
    tip: &'static str,
    cx: &mut Context<Rosier>,
) -> Option<gpui::Stateful<gpui::Div>> {
    let file = file.clone();
    lib.is_finished(i).then(|| {
        div()
            .id(("tile-finished", i.row()))
            .cursor_pointer()
            .tooltip(crate::ui::tip(t(tip)))
            .child(icon(Icon::Check, 12.0, gpui::white()))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if let Some(i) = this.lib.find(&file) {
                    marks::unfinish(this, i, cx);
                }
            }))
    })
}

/// How far the video or book of tile `i` was watched or read, along the bottom.
fn tile_progress(lib: &Library, i: EntryIx, tile_w: f32) -> Option<gpui::Div> {
    lib.progress(i).map(|f| {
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

/// The stars of a rated file on tile `i`, `tile_w` wide. They are where the pointer has the
/// five to click, so that they stay put. A small tile has them at its bottom right, with no five to click.
fn tile_stars(lib: &Library, i: EntryIx, tile_w: f32) -> Option<gpui::Div> {
    let stars = lib.rating(i);
    if stars > 0 && tile_w >= STARS_FROM {
        return Some(star_row().children((1..=5).map(|n| star_box(n, stars).when(n > stars, |d| d.opacity(0.0)))));
    }
    // Where the five are on a larger tile.
    (stars > 0).then(|| {
        div()
            .absolute()
            .bottom(px(BUTTON_BOTTOM))
            .left(px(EYE_RIGHT))
            .px_1()
            .py_0p5()
            .flex()
            .flex_row()
            .gap_0p5()
            .rounded(px(theme::R_BADGE))
            .bg(theme::scrim_light())
            .children((0..stars).map(|_| crate::ui::star(true, 10.0, crate::ui::Backdrop::Picture)))
    })
}

impl Browser {
    /// What tile `i` shows, which is its thumbnail, or the video or book that moves in
    /// its place.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    fn tile_picture(
        &self,
        lib: &Library,
        settings: &Settings,
        nav: &Navigation,
        pictures: &Pictures,
        i: EntryIx,
        tile_w: f32,
        side: f32,
    ) -> AnyElement {
        let entry = &lib.entries()[i];
        let playing = self.plays.frame(settings, nav, i);
        match playing.or(pictures.grid().get(i)) {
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
                if self.grid.justified {
                    // Placed by hand in the middle: flex centering put a
                    // picture taller than its tile at the top, cropping its
                    // bottom only. (Square tiles overscan 4 px and keep
                    // that, so their approved shots stay as they are.)
                    pic.absolute().left(px((tile_w - iw) / 2.0)).top(px((side - ih) / 2.0)).into_any_element()
                } else {
                    pic.into_any_element()
                }
            }
            None if pictures.grid().failed(i) => {
                div().text_xs().text_color(theme::text_faint()).child(t("grid.unreadable")).into_any_element()
            }
            None => div().into_any_element(),
        }
    }
}

impl crate::browser::picks::Tiles {
    /// The mark at the corner of tile `i`. A video shows its length and a book its page
    /// count, once known.
    fn tile_mark(
        &self,
        lib: &Library,
        i: EntryIx,
        file: &std::rc::Rc<Path>,
        tile_w: f32,
        cx: &mut Context<Rosier>,
    ) -> Option<gpui::Div> {
        let entry = &lib.entries()[i];
        match entry.kind {
            // A check after it when it was watched to its end.
            Kind::Video => Some(tile_badge(Icon::Play, 10.0, lib.duration(i).map(clock)).children(finished_check(
                lib,
                i,
                file,
                "tip.watched",
                cx,
            ))),
            // Books: a book mark with the page count once it is known.
            // A small bookmark in the accent after it when a page is bookmarked, and a
            // check when it was read to its end.
            Kind::Book => Some(
                tile_badge(
                    Icon::Book,
                    12.0,
                    lib.duration(i).filter(|&n| n > 0.0).map(|n| crate::i18n::thousands(n as usize)),
                )
                .when(lib.kept.has_bookmarks(&entry.path), |d| {
                    d.child(icon(Icon::Ribbon, 12.0, theme::media_accent()).w(px(7.5)).h(px(12.0)))
                })
                .children(finished_check(lib, i, file, "tip.finished", cx)),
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
}

impl Rosier {
    /// One tile, square or (justified) as wide as its slot. It has the
    /// thumbnail cropped to fill it, name and size on hover, a ring when
    /// selected and a heart when it is a favorite.
    pub(super) fn tile(&self, i: EntryIx, cx: &mut Context<Self>) -> AnyElement {
        let entry = &self.lib.entries()[i];
        // What a click acts on. A rescan can land after the tiles were drawn
        // and before the click is delivered, which leaves `i` to another
        // file, so the listeners look the file up again.
        let file: std::rc::Rc<Path> = entry.path.as_path().into();
        let side = self.browser.grid.cell_w - theme::TILE_GAP;
        let (tile_w, px_size) = self.browser.grid.tile_size_of(i);
        // Heart, tag and eye: always shown on a favorite, a tagged and a hidden file, else on
        // hover, with the name and size.
        let features = self.settings.features();
        let (favorites, stars) = (features.favorites(), features.stars().map(|on| (on, self.lib.rating(i))));
        let tags = features.tags();
        let right = heart_right(tags.is_some());
        let tags_open = self.tagging.open_for_tile(&entry.path);
        let tagged = tags.is_some() && self.lib.marks.tags().any_on(entry.id);
        let (is_fav, is_hidden) = (favorites.is_some() && self.lib.is_favorite(i), self.lib.is_hidden(i));
        // Too small a tile has no room for them.
        let stars = stars.filter(|_| tile_w >= STARS_FROM);
        let over_star = self.input.stars().at(crate::stars::Row::Tile(i));
        let view = cx.entity().downgrade();
        let board =
            self.boards.stand.is_open().then(|| self.boards.holds_all(&self.browser.tiles.sources_of(&self.lib, i)));
        let always = [
            is_hidden.then(|| hide_button(i, &file, true, &view).into_any_element()),
            favorites.filter(|_| is_fav).map(|on| heart(on, i, &file, (true, right), &view).into_any_element()),
            // With its list, which stays while the pointer is on it.
            tags.filter(|_| tags_open || tagged).map(|on| {
                let list = tags_open.then(|| super::tags::tag_list(on, &self.lib, &self.tagging, &[i], cx));
                tag_button(on, i, &file, (tags_open, tagged), &view).children(list).into_any_element()
            }),
        ];
        // The name and size under the pointer, under all that is clicked on the tile.
        let info = crate::ui::under_pointer({
            let file = file.clone();
            let (named, size, over_stars) = (!self.settings.hide_file_names, entry.size, stars.is_some());
            move || name_and_size(&file, named, size, over_stars).into_any_element()
        });
        let over = crate::ui::under_pointer({
            let (file, view) = (file.clone(), view);
            let of_continue = self.browser.listing.scope == Scope::Continue;
            move || {
                let all = div().size_full().relative();
                all.children((!is_hidden).then(|| hide_button(i, &file, false, &view)))
                    .children(favorites.filter(|_| !is_fav).map(|on| heart(on, i, &file, (false, right), &view)))
                    .children(
                        tags.filter(|_| !tags_open && !tagged)
                            .map(|on| tag_button(on, i, &file, (false, false), &view)),
                    )
                    .children(stars.map(|(on, stars)| star_buttons(on, i, &file, (stars, over_star), &view)))
                    .children(of_continue.then(|| drop_button(i, &file, &view)))
                    .into_any_element()
            }
        });
        // A hidden file shows dimmed while it is still in the grid.
        let veil = is_hidden.then(|| div().absolute().top_0().left_0().size_full().bg(gpui::rgba(0x000000a0)));
        let selected = self.browser.tiles.selected == Some(i);
        let picked = self.browser.tiles.picks.files.contains(&entry.path);
        // With some chosen all of those have the frame, and where the keys are has a thin one.
        let (frame, keys_here) = (picked || selected && self.browser.tiles.picks.files.is_empty(), selected && !picked);
        div()
            .drawn_as(|| format!("tile-{i}"))
            .id(("tile", i.row()))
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
            .child(self.browser.tile_picture(&self.lib, &self.settings, &self.nav, &self.pictures, i, tile_w, side))
            .children(veil)
            .children(self.browser.tiles.tile_mark(&self.lib, i, &file, tile_w, cx))
            .children(tile_progress(&self.lib, i, tile_w))
            .child(info)
            .children(features.stars().and_then(|_| tile_stars(&self.lib, i, tile_w)))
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
            .children((entry.kind == Kind::Video && self.browser.plays.pointed.over == Some(i)).then(|| {
                let drawn = self.browser.plays.pointed.drawn.clone();
                gpui::canvas(move |bounds, _, _| drawn.set(Some((i, bounds))), |_, _, _, _| {}).absolute().size_full()
            }))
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
                            this.browser
                                .tile_player(&this.lib, &this.settings, &this.nav, &this.window, &this.pictures)
                                .hover(Some(i), px_size, cx);
                        } else if this.browser.plays.pointed.tile == Some(i) {
                            this.browser
                                .tile_player(&this.lib, &this.settings, &this.nav, &this.window, &this.pictures)
                                .hover(None, (0, 0), cx);
                        }
                    },
                ))
            })
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    this.input.tile_pressed(ev.position);
                    // Pressed to choose it among others, it does not open: nothing is read ahead.
                    if !(ev.modifiers.shift || crate::keys::shortcut(&ev.modifiers)) {
                        this.viewer.press_tile(&this.lib, i, cx);
                    }
                }),
            )
            // Let go of away from the tile, the video opened for the press does not play.
            .when(self.viewer.holds_pressed_video(&file), |d| {
                d.on_mouse_up_out(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, _| this.viewer.let_go_of_pressed_video()),
                )
            })
            .when(board.is_some(), |d| self.pictures.tile_drag(d, i, &file, cx))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.tile_clicked(&file, ev.modifiers(), cx)))
            .into_any_element()
    }

    /// Picks the tile that was clicked, or plays it in the pane being picked for, or else in the
    /// focused one.
    fn tile_clicked(&mut self, file: &Path, m: gpui::Modifiers, cx: &mut Context<Self>) {
        if !self.browser.tiles.pick_tile(&self.lib, file, m) {
            let Some(i) = self.lib.find(file) else { return };
            self.browser.tiles.choose(i);
            self.browser.sidebar.give_keys_back();
            self.open(i, cx);
        }
        cx.notify();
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
