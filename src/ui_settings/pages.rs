//! The pages of the settings that set something.

use gpui::{Context, Div, Stateful, div, img, prelude::*, px};

use super::{drawing, drawn_row, group, heading, moving, row};
use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{self, t, tf};
use crate::media::Kind;
use crate::prefs::{FirstBook, FirstView, TileMotion};
use crate::theme;
use crate::ui::{DrawnAs as _, button, icon, shortcut_key};
use crate::ui_controls::SliderStyle;
use crate::ui_menus::menu_row;

/// A quiet button in a row.
pub(super) fn small_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    button(id)
        .h(px(30.0))
        .text_size(px(13.0))
        .text_color(theme::text())
        .bg(theme::raised())
        .border_1()
        .border_color(theme::line())
        .child(label)
}

/// The drawing of a choice of `cards`, `on` when it is the one set.
fn choice_drawing(ic: Icon, on: bool) -> gpui::Svg {
    drawing(ic, (96.0, 58.0), if on { theme::text() } else { theme::text_faint() })
}

/// The narrowest card with the longest choice of any language on one line under
/// its drawing.
const CARD_MIN: f32 = 160.0;

/// The size of the picture the sizes on the Viewer page are shown on.
const SAMPLE: (f32, f32) = (112.0, 70.0);
/// How wide a switch is.
const SWITCH_W: f32 = 38.0;
/// How long their sliders are.
const SIZE_W: f32 = 110.0;
/// The slider of the blur's strength.
pub(crate) const BLUR_SLIDER: &str = "blur-strength";

impl Rosier {
    pub(super) fn general_page(&self, cx: &mut Context<Self>) -> Div {
        let scheme = self.choices(
            "settings-scheme",
            self.scheme_choice,
            &[
                (None, t("settings.scheme-system")),
                (Some(true), t("settings.scheme-light")),
                (Some(false), t("settings.scheme-dark")),
            ],
            cx,
            |this, choice, _| this.scheme_choice = choice,
        );
        let start = self.choices(
            "settings-start",
            self.settings.start_in_library,
            &[(false, t("settings.start-last")), (true, t("side.library"))],
            cx,
            |this, library, _| this.settings.start_in_library = library,
        );
        div().child(group(vec![
            row("settings-row-language", t("settings.language"), None, self.language_choice(cx)),
            row("settings-row-scheme", t("settings.scheme"), None, scheme),
            row("settings-row-start", t("settings.start"), None, start),
        ]))
    }

    pub(super) fn viewer_page(&self, cx: &mut Context<Self>) -> Div {
        // What one does not do the other does, so setting either moves both.
        let zooms = self.settings.wheel_zooms;
        let what = [(false, t("settings.wheel-step")), (true, t("settings.wheel-zoom"))];
        let wheel =
            self.choices("settings-wheel", zooms, &what, cx, |this, zooms, _| this.settings.wheel_zooms = zooms);
        let with_ctrl =
            self.choices("settings-ctrl-wheel", !zooms, &what, cx, |this, zooms, _| this.settings.wheel_zooms = !zooms);
        let ctrl = tf("settings.wheel-ctrl", &[("ctrl", shortcut_key())]);
        div()
            .child(heading(t("settings.wheel")).pt_0())
            .child(group(vec![
                row("settings-row-wheel", t("settings.wheel-alone"), None, wheel),
                row("settings-row-ctrl-wheel", ctrl, None, with_ctrl),
            ]))
            .child(heading(t("settings.sizes")))
            .child(group(vec![self.filmstrip_row(cx), self.magnifier_row(cx)]))
    }

    /// The picture the sizes are shown on, with `over` on it.
    fn sample(&self, over: impl IntoElement) -> Div {
        div()
            .relative()
            .flex_none()
            .w(px(SAMPLE.0))
            .h(px(SAMPLE.1))
            .rounded(px(5.0))
            .overflow_hidden()
            .children(self.sample_picture(1.0, SAMPLE))
            .child(over)
    }

    /// The picture `k` times as large, its middle in the middle of a box of
    /// this size.
    fn sample_picture(&self, k: f32, (w, h): (f32, f32)) -> Option<gpui::Img> {
        let image = self.settings_window.as_ref()?.sample.clone()?;
        let (iw, ih) = (SAMPLE.0 * k, SAMPLE.1 * k);
        let picture = img(image).absolute().rounded(px(5.0)).w(px(iw)).h(px(ih));
        Some(picture.left(px((w - iw) / 2.0)).top(px((h - ih) / 2.0)))
    }

    /// Whether there is a filmstrip, and its size.
    fn filmstrip_row(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.settings.filmstrip;
        let side = 9.0 * self.settings.filmstrip_scale();
        let strip = on.then(|| {
            let colors = [0xf4c06a, 0x5aa9ff, 0xff7fa8, 0x3ecf8e, 0xc9a7ff];
            let pictures = colors.map(|c| div().size(px(side)).rounded(px(1.0)).bg(gpui::rgb(c)));
            let glass = div().drawn_as(|| "filmstrip-drawing".into()).flex().flex_row().gap(px(1.5)).p(px(1.5));
            let glass = glass.rounded(px(2.5)).bg(gpui::rgba(0x000000a0)).children(pictures);
            div().absolute().left_0().bottom(px(5.0)).w_full().flex().justify_center().child(glass)
        });
        let sample = self.sample(div().absolute().size_full().children(strip));
        let at = f64::from(self.settings.filmstrip_size) / 100.0;
        let set = |this: &mut Self, f: f64| this.settings.filmstrip_size = (f * 100.0).round() as u8;
        let slider = self.slider("filmstrip-size".into(), at, SliderStyle::on_chrome(), None, cx, set);
        // Its place stays while it is off.
        let slider = div().drawn_as(|| "settings-filmstrip-size".into()).w(px(SIZE_W)).children(on.then_some(slider));
        let switch = self.switch("settings-filmstrip", on, cx, |this, _| this.settings.filmstrip ^= true);
        let control = div().flex().flex_none().flex_row().items_center().gap(px(14.0));
        let control = control.child(sample).child(slider).child(switch);
        row("settings-row-filmstrip", t("settings.filmstrip"), None, control)
    }

    /// The size of the magnifier, with a picture and how much of it that covers.
    fn magnifier_row(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let wide = SAMPLE.0 * crate::viewer::loupe::SHARE * self.settings.magnifier_scale();
        let tall = wide * crate::viewer::loupe::TALL;
        let glass = div()
            .drawn_as(|| "magnifier-drawing".into())
            .absolute()
            .left(px((SAMPLE.0 - wide) / 2.0))
            .top(px((SAMPLE.1 - tall) / 2.0))
            .w(px(wide))
            .h(px(tall))
            .overflow_hidden()
            .children(self.sample_picture(2.0, (wide, tall)))
            .child(div().absolute().top_0().left_0().size_full().border_1().border_color(gpui::white()));
        let sample = self.sample(glass);
        let at = f64::from(self.settings.magnifier) / 100.0;
        let set = |this: &mut Self, f: f64| this.settings.magnifier = (f * 100.0).round() as u8;
        let slider = self.slider("magnifier-size".into(), at, SliderStyle::on_chrome(), None, cx, set);
        let slider = div().drawn_as(|| "settings-magnifier".into()).w(px(SIZE_W)).child(slider);
        // Under those of the filmstrip, which has a switch after them.
        let control = div().flex().flex_none().flex_row().items_center().gap(px(14.0));
        let control = control.child(sample).child(slider).child(div().w(px(SWITCH_W)));
        row("settings-row-magnifier", t("settings.magnifier"), None, control)
    }

    /// The language in use, and the list of them under it while it is open.
    fn language_choice(&self, cx: &mut Context<Self>) -> Div {
        let current = i18n::current();
        let name = if self.lang_system { t("lang.system") } else { i18n::LANGS[current].1 };
        let open = self.settings_window.as_ref().is_some_and(|w| w.languages);
        let close = |this: &mut Self, cx: &mut Context<Self>| {
            if let Some(window) = &mut this.settings_window {
                window.languages = false;
            }
            cx.notify();
        };
        let list = open.then(|| {
            crate::ui::menu_surface()
                .id("lang-menu")
                .drawn_as(|| "lang-menu".into())
                .occlude()
                .w(px(208.0))
                .p_1()
                .flex()
                .flex_col()
                .on_mouse_down_out(cx.listener(move |this, ev, _, cx| {
                    // Its button too: that press only closes it.
                    this.keep_from_tiles(ev, cx);
                    close(this, cx);
                }))
                // First: follow the system.
                .child(menu_row("lang-system".into(), t("lang.system").into(), self.lang_system).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.follow_system_language(cx);
                        close(this, cx);
                    },
                )))
                .child(div().my_1().h(px(1.0)).bg(theme::line()))
                .children(i18n::LANGS.iter().enumerate().map(|(i, (_, name, _))| {
                    let on = i == current && !self.lang_system;
                    menu_row(format!("lang-{i}").into(), (*name).into(), on).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.set_language(i, cx);
                            close(this, cx);
                        },
                    ))
                }))
        });
        let list = list.map(|list| {
            gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(px(8.0)).child(list)
        });
        div()
            .relative()
            .flex_none()
            .child(
                small_button("settings-language", name)
                    .child(
                        icon(Icon::Chevron, 14.0, theme::text_dim())
                            .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.25))),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(window) = &mut this.settings_window {
                            window.languages = true;
                        }
                        cx.notify();
                    })),
            )
            .children(list.map(|list| div().absolute().right_0().top(px(34.0)).child(gpui::deferred(list))))
    }

    pub(super) fn books_page(&self, cx: &mut Context<Self>) -> Div {
        let first = self.settings.first_book;
        let direction = self.cards(
            ("settings-direction", first.rtl),
            &[(true, t("settings.rtl")), (false, t("settings.ltr"))],
            false,
            cx,
            |rtl, on| choice_drawing(if rtl { Icon::BookRtl } else { Icon::BookLtr }, on),
            move |this, rtl, cx| this.set_first_book(FirstBook { rtl, ..first }, cx),
        );
        let view = self.cards(
            ("settings-first-view", first.view),
            &[
                (FirstView::Single, t("book.single")),
                (FirstView::Spread, t("book.spread")),
                (FirstView::Vertical, t("book.vertical")),
            ],
            false,
            cx,
            |view, on| {
                let ic = match view {
                    FirstView::Single => Icon::BookOne,
                    FirstView::Spread => Icon::BookPair,
                    FirstView::Vertical => Icon::BookScroll,
                };
                choice_drawing(ic, on)
            },
            move |this, view, cx| this.set_first_book(FirstBook { view, ..first }, cx),
        );
        let crop = self.switch("settings-crop", self.crop_margins, cx, Self::toggle_crop);
        let split = self.switch("settings-split", self.split_wide, cx, Self::toggle_split_wide);
        div()
            .child(heading(t("settings.direction")).pt_0())
            .child(direction)
            .child(heading(t("settings.first-view")))
            .child(view)
            .child(heading(t("settings.all-books")))
            .child(group(vec![
                drawn_row("settings-row-crop", Icon::BookCrop, t("book.crop"), crop),
                drawn_row("settings-row-split", Icon::BookHalves, t("book.split"), split),
            ]))
    }

    /// The page in a space `w` wide.
    pub(super) fn library_page(&self, w: f32, cx: &mut Context<Self>) -> Div {
        let frame = self.settings_window.as_ref().and_then(|w| w.moving.as_ref()).map_or(0, |m| m.frame);
        let choices = [
            (TileMotion::Never, t("settings.move-never")),
            (TileMotion::Pointed, t("settings.move-pointed")),
            (TileMotion::All, t("settings.move-all")),
        ];
        let stacked = (w - 20.0) / 3.0 < CARD_MIN;
        let videos = self.cards(
            ("settings-video-tiles", self.settings.video_tiles),
            &choices,
            stacked,
            cx,
            |motion, _| moving::drawing(Kind::Video, motion, frame),
            |this, motion, cx| {
                this.settings.video_tiles = motion;
                this.hover_tile(None, (0, 0), cx);
            },
        );
        let books = self.cards(
            ("settings-book-tiles", self.settings.book_tiles),
            &choices,
            stacked,
            cx,
            |motion, _| moving::drawing(Kind::Book, motion, frame),
            |this, motion, cx| {
                this.settings.book_tiles = motion;
                this.hover_tile(None, (0, 0), cx);
            },
        );
        div()
            .child(heading(t("settings.video-tiles")).pt_0())
            .child(videos)
            .child(heading(t("settings.book-tiles")))
            .child(books)
    }

    pub(super) fn search_page(&self, cx: &mut Context<Self>) -> Div {
        let prompts = self.switch("settings-prompts", self.settings.search_prompts, cx, Self::toggle_search_prompts);
        let name = t("settings.search-prompts");
        div().child(group(vec![drawn_row("settings-row-prompts", Icon::PromptSearch, name, prompts)]))
    }

    /// How much the thumbnails are blurred, from the lightest on the left.
    fn blur_slider(&self, cx: &mut Context<Self>) -> Div {
        let at = f64::from(self.settings.blur_strength) / 100.0;
        let set = |this: &mut Self, f: f64| this.settings.blur_strength = (f * 100.0).round() as u8;
        let slider = self.slider(BLUR_SLIDER.into(), at, SliderStyle::on_chrome(), None, cx, set);
        div().drawn_as(|| "settings-blur-strength".into()).w(px(130.0)).child(slider)
    }

    pub(super) fn privacy_page(&self, cx: &mut Context<Self>) -> Div {
        let private = self.switch("settings-private", self.private, cx, Self::toggle_private);
        let blur = self.switch("settings-blur", self.settings.blur_thumbs, cx, |this, cx| {
            this.settings.blur_thumbs ^= true;
            this.hover_tile(None, (0, 0), cx);
        });
        // Beside its switch, so that the rows below stay where they are.
        let level = self.settings.blur_thumbs.then(|| self.blur_slider(cx));
        let blur = div().flex().flex_none().flex_row().items_center().gap(px(14.0)).children(level).child(blur);
        let about = tf("settings.private-about", &[("ctrl", shortcut_key())]);
        div()
            .child(self.lock_settings(cx))
            .child(heading(t("lock.thumbs")))
            .child(group(vec![row("settings-row-blur", t("lock.blur"), Some(t("lock.blur-about").into()), blur)]))
            .child(heading(t("lock.history")))
            .child(group(vec![row("settings-row-private", t("status.private"), Some(about.into()), private)]))
    }
}
