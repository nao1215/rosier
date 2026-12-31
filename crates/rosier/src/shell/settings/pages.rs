//! The pages of the settings that set something.

use gpui::{Context, Div, Stateful, div, img, prelude::*, px};

use super::super::Lock;
use super::{SettingsWindow, cards, drawing, drawn_row, group, heading, layered_row, moving, row, switch};
use crate::app::{Base, Rosier};
use crate::assets::Icon;
use crate::i18n::{self, t, tf};
use crate::lock::builtin_small;
use crate::prefs::{Background, ScenesOf, Settings, TileMotion};
use crate::render_images::{Drawable, to_render_image};
use crate::theme;
use crate::ui::{DrawnAs as _, button, icon, shortcut_key};
use crate::viewer::ui::controls::slider;
use crate::viewer::ui::menus::menu_row;
use crate::viewer::{Look, Slider};
use rosier_media::book::{FirstBook, FirstView};
use rosier_media::media::Kind;

/// A quiet button in a row.
pub(super) fn small_button(id: &'static str, label: impl Into<gpui::SharedString>) -> Stateful<Div> {
    button(id)
        .h(px(30.0))
        .text_size(px(13.0))
        .text_color(theme::text())
        .bg(theme::raised())
        .border_1()
        .border_color(theme::line())
        .child(label.into())
}

/// The drawing of a choice of `cards`, `on` when it is the one set.
fn choice_drawing(ic: Icon, on: bool) -> gpui::Svg {
    drawing(ic, (96.0, 58.0), if on { theme::text() } else { theme::text_faint() })
}

/// The narrowest card with the longest choice of any language on one line under
/// its drawing.
const CARD_MIN: f32 = 160.0;

/// The size of the picture the sizes on the Viewer page are shown on.
const SAMPLE: (f32, f32) = (90.0, 56.0);
/// How wide a switch is.
const SWITCH_W: f32 = 38.0;
/// How long their sliders are.
const SIZE_W: f32 = 110.0;
/// The picture of the drawings as it is when it was small and is enlarged.
fn soft_sample() -> Option<rosier_media::pixels::Bgra> {
    let whole = crate::lock::builtin_small(crate::prefs::Background::Mist)?;
    let all = [0.0, 0.0, 1.0, 1.0];
    let tiny = rosier_media::resize::cut(&whole, all, (whole.width / 9, whole.height / 9), false).ok()?;
    rosier_media::resize::cut(&tiny, all, (whole.width, whole.height), false).ok()
}

/// Three folders of the sidebar, by their names or by number.
fn folder_names_drawing(hidden: bool) -> Div {
    let (w, h) = moving::DRAWING;
    let [_, side, _] = theme::window_sketch(theme::is_light());
    let rows = ["2024", "2025", "2026"].into_iter().enumerate().map(|(k, name)| {
        let name = if hidden { tf("names.folder", &[("n", (k + 1).to_string())]) } else { name.to_string() };
        let row = div().flex().flex_row().items_center().gap(px(5.0)).h(px(15.0));
        row.child(icon(Icon::Folder, 11.0, theme::text_faint())).child(name)
    });
    let list = div().flex_none().w(px(w)).h(px(h)).px(px(8.0)).rounded(px(4.0)).bg(side).overflow_hidden();
    let list = list
        .border_1()
        .border_color(theme::line())
        .flex()
        .flex_col()
        .justify_center()
        .text_size(px(10.0))
        .line_height(px(15.0));
    list.text_color(theme::text()).children(rows)
}

/// The pictures the drawings on the pages are made of.
pub(super) struct Samples {
    pictures: Vec<Drawable>,
    /// The first of them soft, as a small one is when it is enlarged.
    soft: Option<Drawable>,
    /// One blurred as the thumbnails are now, and by how much.
    blurred: Option<(Option<u32>, Drawable)>,
}

impl Samples {
    pub(super) fn new() -> Self {
        Self {
            pictures: [Background::Mist, Background::Dunes]
                .into_iter()
                .filter_map(|b| to_render_image(builtin_small(b)?))
                .collect(),
            soft: soft_sample().and_then(to_render_image),
            blurred: None,
        }
    }

    /// Blurs the sample for the Privacy page as `blur` says.
    pub(super) fn blur(&mut self, blur: Option<u32>) {
        if self.blurred.as_ref().is_some_and(|b| b.0 == blur) {
            return;
        }
        let picture = builtin_small(Background::Mist).map(|p| match blur {
            Some(side) => rosier_media::glass::blurred(&p, side, (p.width, p.height)),
            None => p,
        });
        self.blurred = picture.and_then(to_render_image).map(|p| (blur, p));
    }

    /// One of the pictures the drawings are made of, over the whole of a box.
    fn over_all(&self, k: usize) -> Option<gpui::Img> {
        let image = self.pictures.get(k)?.clone();
        Some(img(image).size_full().object_fit(gpui::ObjectFit::Cover))
    }

    /// rosier's window with the library in it, light or dark.
    fn library_drawing(&self, light: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let [back, side, ink] = theme::window_sketch(light);
        let line = |w: f32| div().w(px(w)).h(px(2.0)).rounded_full().bg(ink);
        let bar = div().w(px(22.0)).h_full().flex_none().rounded(px(2.0)).bg(side).p(px(4.0));
        let bar = bar.flex().flex_col().gap(px(4.0)).children([12.0, 9.0, 13.0, 8.0].map(line));
        let tiles = (0..9).map(|k| div().w(px(21.0)).h(px(15.0)).overflow_hidden().children(self.over_all(k % 2)));
        let grid = div().flex_1().flex().flex_row().flex_wrap().content_start().gap(px(2.0)).children(tiles);
        let window = div().relative().flex_none().w(px(w)).h(px(h)).p(px(3.0)).rounded(px(4.0)).overflow_hidden();
        window.flex().flex_row().gap(px(3.0)).bg(back).child(bar).child(grid)
    }

    /// The same with a picture open.
    fn viewer_drawing(&self) -> Div {
        let (w, h) = moving::DRAWING;
        let pill = div().w(px(34.0)).h(px(7.0)).rounded_full().bg(gpui::rgba(0x000000a0));
        let over = div().absolute().left_0().bottom(px(5.0)).w_full().flex().justify_center().child(pill);
        let window = div().relative().flex_none().w(px(w)).h(px(h)).rounded(px(4.0)).overflow_hidden();
        window.children(self.over_all(0)).child(over)
    }

    /// A picture with the next one ready behind it, or on its own.
    fn memory_drawing(&self, ahead: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let (pw, ph) = (w * 0.66, h * 0.72);
        let card = |k: usize, x: f32, y: f32| {
            let place = div().absolute().left(px(x)).top(px(y)).w(px(pw)).h(px(ph)).rounded(px(4.0));
            place.overflow_hidden().children(self.over_all(k))
        };
        let (far, low) = (w - pw, h - ph);
        let frame = div().relative().flex_none().w(px(w)).h(px(h));
        if ahead {
            let next = card(1, far, 0.0).opacity(0.75);
            return frame.child(next).child(card(0, 0.0, low));
        }
        frame.child(card(0, far / 2.0, low / 2.0))
    }

    /// A tile under the pointer, with its file's name or without.
    fn file_name_drawing(&self, hidden: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let words = div().absolute().left_0().bottom_0().w_full().px(px(6.0)).pb(px(3.0)).pt(px(8.0));
        let words = words.text_size(px(9.0)).line_height(px(12.0)).text_color(gpui::white()).text_left();
        let words = words.bg(gpui::linear_gradient(
            0.0,
            gpui::linear_color_stop(gpui::rgba(0x000000d0), 0.0),
            gpui::linear_color_stop(gpui::rgba(0x00000000), 1.0),
        ));
        let words = words.when(!hidden, |d| d.child("IMG_0412.jpg"));
        let words = words.child(div().text_color(gpui::rgba(0xffffffb0)).child(crate::i18n::human_size(3_400_000)));
        let tile = div().relative().flex_none().w(px(w)).h(px(h)).rounded(px(4.0)).overflow_hidden();
        tile.children(self.over_all(0)).child(words)
    }

    /// The window in a scheme, or half in each for the system's.
    fn scheme_drawing(&self, light: Option<bool>) -> Div {
        let (w, h) = moving::DRAWING;
        let Some(light) = light else {
            let half = |light: bool| {
                let at = if light { 0.0 } else { -w / 2.0 };
                let whole = div().absolute().top_0().left(px(at)).child(self.library_drawing(light));
                div().relative().w(px(w / 2.0)).h_full().overflow_hidden().child(whole)
            };
            return div().flex_none().w(px(w)).h(px(h)).flex().flex_row().child(half(true)).child(half(false));
        };
        self.library_drawing(light)
    }

    /// What the wheel does to a picture, `at` of the way (0 to 1). It makes it
    /// larger, or brings the next one.
    fn wheel_drawing(&self, zoom: bool, at: f32) -> Div {
        let (w, h) = moving::DRAWING;
        let put = |k: usize, (x, y, w, h): (f32, f32, f32, f32)| {
            let picture = img(self.pictures.get(k)?.clone()).object_fit(gpui::ObjectFit::Cover);
            Some(picture.absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)))
        };
        let frame = div().relative().flex_none().w(px(w)).h(px(h)).overflow_hidden().bg(theme::sunken());
        if zoom {
            let k = 1.0 + at;
            return frame.children(put(0, ((w - w * k) / 2.0, (h - h * k) / 2.0, w * k, h * k)));
        }
        // A little apart, as they pass.
        let far = (w + 4.0) * at;
        frame.children(put(0, (-far, 0.0, w, h))).children(put(1, (w + 4.0 - far, 0.0, w, h)))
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
        let image = self.pictures.first()?.clone();
        let (iw, ih) = (SAMPLE.0 * k, SAMPLE.1 * k);
        let picture = img(image).absolute().rounded(px(5.0)).w(px(iw)).h(px(ih));
        Some(picture.left(px((w - iw) / 2.0)).top(px((h - ih) / 2.0)))
    }
}

impl SettingsWindow {
    /// A button with what is chosen now, and the list to choose from under it
    /// while that is open.
    pub(super) fn choice_list(
        &self,
        id: &'static str,
        now: impl Into<gpui::SharedString>,
        cx: &mut Context<Rosier>,
        rows: impl FnOnce(&mut Context<Rosier>) -> Div,
    ) -> Div {
        let list = (self.list == Some(id)).then(|| {
            let list = crate::ui::menu_surface()
                .id("settings-list")
                .drawn_as(|| "settings-list".into())
                .occlude()
                .w(px(208.0))
                .p_1()
                .on_mouse_down_out(cx.listener(|this, ev, _, cx| {
                    // Its button too: that press only closes it.
                    crate::app::keep_from_tiles(ev, cx);
                    this.shell.close_list(cx);
                }))
                .child(rows(cx).flex().flex_col());
            gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(px(8.0)).child(list)
        });
        div()
            .relative()
            .flex_none()
            .child(
                small_button(id, now)
                    .child(
                        icon(Icon::Chevron, 14.0, theme::text_dim())
                            .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.25))),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(window) = &mut this.shell.settings_window {
                            window.list = Some(id);
                        }
                        cx.notify();
                    })),
            )
            .children(list.map(|list| div().absolute().right_0().top(px(34.0)).child(gpui::deferred(list))))
    }

    /// The language in use, with the list of them.
    fn language_choice(&self, base: &Base, cx: &mut Context<Rosier>) -> Div {
        let current = i18n::current();
        let name = if base.window.lang_system() { t("lang.system") } else { i18n::LANGS[current].1 };
        self.choice_list("settings-language", name, cx, |cx| {
            // First: follow the system.
            let system = menu_row("lang-system".into(), t("lang.system").into(), base.window.lang_system()).on_click(
                cx.listener(|this, _, _, cx| {
                    this.base.follow_system_language(cx);
                    this.shell.close_list(cx);
                }),
            );
            let line = div().my_1().h(px(1.0)).bg(theme::line());
            let languages = i18n::LANGS.iter().enumerate().map(|(i, (_, name, _))| {
                let on = i == current && !base.window.lang_system();
                menu_row(format!("lang-{i}").into(), (*name).into(), on).on_click(cx.listener(move |this, _, _, cx| {
                    this.base.set_language(i, cx);
                    this.shell.close_list(cx);
                }))
            });
            div().child(system).child(line).children(languages)
        })
    }

    pub(super) fn general_page(&self, base: &Base, cx: &mut Context<Rosier>) -> Div {
        let settings = &base.settings;
        let scheme = cards(
            ("settings-scheme", base.window.scheme()),
            &[
                (None, t("settings.scheme-system")),
                (Some(true), t("settings.scheme-light")),
                (Some(false), t("settings.scheme-dark")),
            ],
            false,
            cx,
            |light, _| self.samples.scheme_drawing(light),
            |this, choice, _| this.base.window.choose_scheme(choice),
        );
        let light = theme::is_light();
        let start = cards(
            ("settings-start", settings.start_in_library),
            &[(false, t("settings.start-last")), (true, t("side.library"))],
            false,
            cx,
            |library, _| if library { self.samples.library_drawing(light) } else { self.samples.viewer_drawing() },
            |this, library, cx| this.set_settings(|s| s.start_in_library = library, cx),
        );
        let memory = cards(
            ("settings-memory", settings.save_memory),
            &[(false, t("settings.memory-fast")), (true, t("settings.memory-small"))],
            false,
            cx,
            |small, _| self.samples.memory_drawing(!small),
            |this, small, cx| this.set_settings(|s| s.save_memory = small, cx),
        );
        let place = cards(
            ("settings-window-place", settings.center_window),
            &[(false, t("settings.window-last")), (true, t("settings.window-center"))],
            false,
            cx,
            |center, _| window_place_drawing(center),
            |this, center, cx| this.set_settings(|s| s.center_window = center, cx),
        );
        div()
            .child(group(vec![row(
                "settings-row-language",
                t("settings.language"),
                None,
                self.language_choice(base, cx),
            )]))
            .child(heading(t("settings.scheme")))
            .child(scheme)
            .child(heading(t("settings.start")))
            .child(start)
            .child(heading(t("settings.memory")))
            .child(memory)
            .child(heading(t("settings.window")))
            .child(place)
    }

    pub(super) fn viewer_page(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Div {
        // What one does not do the other does, so setting either moves both.
        let zooms = settings.wheel_zooms;
        let what = [(false, t("settings.wheel-step")), (true, t("settings.wheel-zoom"))];
        let at = self.moving.as_ref().map_or(0.0, moving::Moving::there);
        let drawing = |zoom: bool, _: bool| self.samples.wheel_drawing(zoom, at);
        let wheel = cards(("settings-wheel", zooms), &what, false, cx, drawing, |this, zooms, cx| {
            this.set_settings(|s| s.wheel_zooms = zooms, cx);
        });
        let with_ctrl = cards(("settings-ctrl-wheel", !zooms), &what, false, cx, drawing, |this, zooms, cx| {
            this.set_settings(|s| s.wheel_zooms = !zooms, cx);
        });
        div()
            .child(heading(t("settings.wheel-alone")).pt_0())
            .child(wheel)
            .child(heading(tf("settings.wheel-ctrl", &[("ctrl", shortcut_key())])))
            .child(with_ctrl)
            .child(div().h(px(14.0)))
            .child(group(vec![
                self.samples.filmstrip_row(settings, cx),
                self.samples.magnifier_row(settings, cx),
                self.samples.sharp_row(settings, cx),
                self.samples.seek_frames_row(settings, cx),
            ]))
    }

    /// The page in a space `w` wide.
    pub(super) fn library_page(&self, settings: &Settings, w: f32, cx: &mut Context<Rosier>) -> Div {
        let frame = self.moving.as_ref().map_or(0, |m| m.frame);
        let choices = [
            (TileMotion::Never, t("settings.move-never")),
            (TileMotion::Pointed, t("settings.move-pointed")),
            (TileMotion::All, t("settings.move-all")),
        ];
        let stacked = (w - 20.0) / 3.0 < CARD_MIN;
        let videos = cards(
            ("settings-video-tiles", settings.video_tiles),
            &choices,
            stacked,
            cx,
            |motion, _| moving::drawing(Kind::Video, motion, frame),
            |this, motion, cx| this.set_settings(|s| s.video_tiles = motion, cx),
        );
        let books = cards(
            ("settings-book-tiles", settings.book_tiles),
            &choices,
            stacked,
            cx,
            |motion, _| moving::drawing(Kind::Book, motion, frame),
            |this, motion, cx| this.set_settings(|s| s.book_tiles = motion, cx),
        );
        let scenes = cards(
            ("settings-scenes", settings.scenes),
            &[
                (ScenesOf::None, t("settings.scenes-none")),
                (ScenesOf::Loops, t("settings.scenes-loops")),
                (ScenesOf::Watched, t("settings.scenes-watched")),
                (ScenesOf::Both, t("settings.scenes-both")),
            ],
            stacked,
            cx,
            |of, _| moving::scenes_drawing(of, frame),
            |this, of, cx| this.set_settings(|s| s.scenes = of, cx),
        );
        let pairs = switch("settings-raw-jpeg", settings.raw_with_jpeg, cx, |this, cx| {
            this.set_settings(|s| s.raw_with_jpeg ^= true, cx);
        });
        let bursts = switch("settings-bursts", settings.stack_bursts, cx, |this, cx| {
            this.set_settings(|s| s.stack_bursts ^= true, cx);
        });
        div()
            .child(heading(t("settings.video-tiles")).pt_0())
            .child(videos)
            .child(heading(t("settings.book-tiles")))
            .child(books)
            .child(heading(t("settings.scenes")))
            .child(scenes)
            .child(heading(t("settings.group-photos")))
            .child(group(vec![
                drawn_row("settings-row-raw", Icon::RawJpeg, t("settings.raw-jpeg"), pairs),
                drawn_row("settings-row-bursts", Icon::Burst, t("settings.bursts"), bursts),
            ]))
            .child(heading(t("settings.organize")))
            .child(group(organize_rows(settings, cx)))
    }

    pub(super) fn privacy_page(&self, base: &Base, lock: &Lock, cx: &mut Context<Rosier>) -> Div {
        let settings = &base.settings;
        let private = switch("settings-private", base.saver.private(), cx, Rosier::toggle_private);
        let switch = switch("settings-blur", settings.blur_thumbs, cx, |this, cx| {
            this.set_settings(|s| s.blur_thumbs ^= true, cx);
        });
        // Beside its switch, so that the rows below stay where they are.
        let level = settings.blur_thumbs.then(|| blur_slider(settings, cx));
        let sample = self.samples.blurred.as_ref().map(|(_, p)| {
            let picture = img(p.clone()).size_full().object_fit(gpui::ObjectFit::Cover);
            div()
                .drawn_as(|| "blur-drawing".into())
                .flex_none()
                .w(px(90.0))
                .h(px(56.0))
                .overflow_hidden()
                .child(picture)
        });
        let blur = div().flex().flex_none().flex_row().items_center().gap(px(14.0));
        let blur = blur.children(sample).children(level).child(switch);
        let shown = [(false, t("names.show")), (true, t("names.hide"))];
        let files = cards(
            ("settings-file-names", settings.hide_file_names),
            &shown,
            false,
            cx,
            |hidden, _| self.samples.file_name_drawing(hidden),
            |this, hidden, cx| this.set_settings(|s| s.hide_file_names = hidden, cx),
        );
        let folders = cards(
            ("settings-folder-names", settings.hide_folder_names),
            &shown,
            false,
            cx,
            |hidden, _| folder_names_drawing(hidden),
            |this, hidden, cx| this.set_settings(|s| s.hide_folder_names = hidden, cx),
        );
        let about = tf("settings.private-about", &[("ctrl", shortcut_key())]);
        div()
            .child(self.lock.render(base, lock, self.lock_after_choice(&base.settings, cx), cx))
            .child(heading(t("lock.thumbs")))
            .child(group(vec![row("settings-row-blur", t("lock.blur"), Some(t("lock.blur-about").into()), blur)]))
            .child(heading(t("names.files")))
            .child(files)
            .child(heading(t("names.folders")))
            .child(folders)
            .child(heading(t("lock.history")))
            .child(group(vec![row("settings-row-private", t("status.private"), Some(about.into()), private)]))
    }
}

/// The rows with a picture of what they set.
impl Samples {
    /// Whether there is a filmstrip, and its size.
    fn filmstrip_row(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Stateful<Div> {
        let on = settings.filmstrip;
        let side = 7.5 * settings.filmstrip_scale();
        let strip = on.then(|| {
            let colors = [0xf4c06a, 0x5aa9ff, 0xff7fa8, 0x3ecf8e, 0xc9a7ff];
            let pictures = colors.map(|c| div().size(px(side)).rounded(px(1.0)).bg(gpui::rgb(c)));
            let glass = div().drawn_as(|| "filmstrip-drawing".into()).flex().flex_row().gap(px(1.5)).p(px(1.5));
            let glass = glass.rounded(px(2.5)).bg(gpui::rgba(0x000000a0)).children(pictures);
            div().absolute().left_0().bottom(px(5.0)).w_full().flex().justify_center().child(glass)
        });
        let sample = self.sample(div().absolute().size_full().children(strip));
        let at = f64::from(settings.filmstrip_size) / 100.0;
        let set = |this: &mut Rosier, f: f64| {
            this.base.settings.change_alone(|s| s.filmstrip_size = (f * 100.0).round() as u8);
        };
        let slider = slider(Slider::FilmstripSize, at, cx, set);
        // Its place stays while it is off.
        let slider = div().drawn_as(|| "settings-filmstrip-size".into()).w(px(SIZE_W)).children(on.then_some(slider));
        let switch = switch("settings-filmstrip", on, cx, |this, cx| this.set_settings(|s| s.filmstrip ^= true, cx));
        let control = div().flex().flex_none().flex_row().items_center().gap(px(14.0));
        let control = control.child(sample).child(slider).child(switch);
        row("settings-row-filmstrip", t("settings.filmstrip"), None, control)
    }

    /// The size of the magnifier, with a picture and how much of it that covers.
    fn magnifier_row(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Stateful<Div> {
        let wide = SAMPLE.0 * crate::viewer::loupe::SHARE * settings.magnifier_scale();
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
        let at = f64::from(settings.magnifier) / 100.0;
        let set =
            |this: &mut Rosier, f: f64| this.base.settings.change_alone(|s| s.magnifier = (f * 100.0).round() as u8);
        let slider = slider(Slider::MagnifierSize, at, cx, set);
        let slider = div().drawn_as(|| "settings-magnifier".into()).w(px(SIZE_W)).child(slider);
        // Under those of the filmstrip, which has a switch after them.
        let control = div().flex().flex_none().flex_row().items_center().gap(px(14.0));
        let control = control.child(sample).child(slider).child(div().w(px(SWITCH_W)));
        row("settings-row-magnifier", t("settings.magnifier"), None, control)
    }

    /// Whether small photos are enlarged sharply, with a picture that is soft on
    /// the left and sharp on the right.
    fn sharp_row(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Stateful<Div> {
        let half = SAMPLE.0 / 2.0;
        let soft = self.soft.clone();
        let soft = soft.map(|p| img(p).absolute().top_0().left_0().w(px(SAMPLE.0)).h(px(SAMPLE.1)).rounded(px(5.0)));
        let left = div().absolute().top_0().left_0().w(px(half)).h_full().overflow_hidden().children(soft);
        let line = div().absolute().top_0().left(px(half - 0.5)).w(px(1.0)).h_full().bg(gpui::white());
        let sample = self.sample(div().absolute().size_full().child(left).child(line));
        let on = settings.sharp_photos;
        let switch = switch("settings-sharp-photos", on, cx, |this, cx| this.base.toggle_sharp(false, cx));
        // In line with those above.
        let control = div().flex().flex_none().flex_row().items_center().gap(px(14.0));
        let control = control.child(sample).child(div().w(px(SIZE_W))).child(switch);
        row("settings-row-sharp-photos", t("fit.sharp"), None, control)
    }

    /// Whether the seek bar of a video shows the frame under the pointer. The sample has the bar,
    /// and the frame over the place the pointer is at.
    fn seek_frames_row(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Stateful<Div> {
        let on = settings.seek_frames;
        let (w, h) = SAMPLE;
        let at = w * 0.6;
        let bar = div().absolute().left(px(6.0)).bottom(px(6.0)).w(px(w - 12.0)).h(px(3.0)).rounded(px(1.5));
        let bar =
            bar.bg(gpui::rgba(0xffffff70)).child(div().h_full().w(px(at - 6.0)).rounded(px(1.5)).bg(theme::accent()));
        let (fw, fh) = (w * 0.34, h * 0.34);
        let frame = div().absolute().left(px(at - fw / 2.0)).bottom(px(14.0)).w(px(fw)).h(px(fh)).rounded(px(2.0));
        let frame = frame.border_1().border_color(gpui::white()).bg(gpui::rgba(0x00000040));
        let sample = self.sample(div().absolute().size_full().child(bar).children(on.then_some(frame)));
        let switch =
            switch("settings-seek-frames", on, cx, |this, cx| this.set_settings(|s| s.seek_frames ^= true, cx));
        // In line with those above.
        let control = div().flex().flex_none().flex_row().items_center().gap(px(14.0));
        let control = control.child(sample).child(div().w(px(SIZE_W))).child(switch);
        row("settings-row-seek-frames", t("settings.seek-frames"), None, control)
    }
}

pub(super) fn books_page(settings: &Settings, look: Look, cx: &mut Context<Rosier>) -> Div {
    let first = settings.first_book;
    let direction = cards(
        ("settings-direction", first.rtl),
        &[(true, t("settings.rtl")), (false, t("settings.ltr"))],
        false,
        cx,
        |rtl, on| choice_drawing(if rtl { Icon::BookRtl } else { Icon::BookLtr }, on),
        move |this, rtl, cx| this.set_settings(|s| s.first_book = FirstBook { rtl, ..first }, cx),
    );
    let view = cards(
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
        move |this, view, cx| this.set_settings(|s| s.first_book = FirstBook { view, ..first }, cx),
    );
    let crop = switch("settings-crop", look.crop_margins, cx, |this, cx| this.viewer.toggle_crop(&mut this.base, cx));
    let split =
        switch("settings-split", look.split_wide, cx, |this, cx| this.viewer.toggle_split_wide(&mut this.base, cx));
    let on = settings.sharp_books;
    let sharp = switch("settings-sharp-books", on, cx, |this, cx| this.base.toggle_sharp(true, cx));
    div()
        .child(heading(t("settings.direction")).pt_0())
        .child(direction)
        .child(heading(t("settings.first-view")))
        .child(view)
        .child(heading(t("settings.all-books")))
        .child(group(vec![
            drawn_row("settings-row-crop", Icon::BookCrop, t("settings.crop-others"), crop),
            drawn_row("settings-row-split", Icon::BookHalves, t("book.split"), split),
            drawn_row("settings-row-sharp-books", Icon::BookSharp, t("fit.sharp"), sharp),
        ]))
}

pub(super) fn search_page(settings: &Settings, cx: &mut Context<Rosier>) -> Div {
    let prompts = switch("settings-prompts", settings.search_prompts, cx, |this, cx| {
        this.set_settings(|s| s.search_prompts ^= true, cx);
    });
    let name = t("settings.search-prompts");
    div().child(group(vec![drawn_row("settings-row-prompts", Icon::PromptSearch, name, prompts)]))
}

/// How much the thumbnails are blurred, from the lightest on the left.
fn blur_slider(settings: &Settings, cx: &mut Context<Rosier>) -> Div {
    let at = f64::from(settings.blur_strength) / 100.0;
    let set =
        |this: &mut Rosier, f: f64| this.base.settings.change_alone(|s| s.blur_strength = (f * 100.0).round() as u8);
    let slider = slider(Slider::Blur, at, cx, set);
    div().drawn_as(|| "settings-blur-strength".into()).w(px(SIZE_W)).child(slider)
}

/// One switch under Organize: its ids, its name, its drawing with the parts that have colors,
/// whether it is on, and what turns it over.
struct Organize {
    ids: [&'static str; 2],
    name: &'static str,
    drawing: (Icon, Vec<(Icon, gpui::Rgba)>),
    on: bool,
    flip: fn(&mut Settings),
}

/// The switches of what files and folders can be given: the heart, stars, tags, the color tags of
/// folders, and the boards. Off, the drawing has no colors, as the files then show none.
fn organize_rows(settings: &Settings, cx: &mut Context<Rosier>) -> Vec<Stateful<Div>> {
    use crate::folder_colors::Color;
    let rows = [
        Organize {
            ids: ["settings-favorites", "settings-row-favorites"],
            name: "side.favorites",
            drawing: (Icon::SetFavorites, vec![(Icon::SetFavoritesOn, theme::heart())]),
            on: settings.favorites,
            flip: |s| s.favorites ^= true,
        },
        Organize {
            ids: ["settings-stars", "settings-row-stars"],
            name: "settings.stars",
            drawing: (Icon::SetStars, vec![(Icon::SetStarsOn, theme::star())]),
            on: settings.stars,
            flip: |s| s.stars ^= true,
        },
        Organize {
            ids: ["settings-tags", "settings-row-tags"],
            name: "side.tags",
            drawing: (Icon::SetTags, Vec::new()),
            on: settings.tags,
            flip: |s| s.tags ^= true,
        },
        Organize {
            ids: ["settings-folder-colors", "settings-row-folder-colors"],
            name: "settings.folder-colors",
            drawing: (
                Icon::SetFolderColors,
                vec![
                    (Icon::SetDotRed, theme::folder_color(Color::Red)),
                    (Icon::SetDotBlue, theme::folder_color(Color::Blue)),
                    (Icon::SetDotGreen, theme::folder_color(Color::Green)),
                ],
            ),
            on: settings.folder_colors,
            flip: |s| s.folder_colors ^= true,
        },
        Organize {
            ids: ["settings-boards", "settings-row-boards"],
            name: "side.boards",
            drawing: (Icon::SetBoards, Vec::new()),
            on: settings.boards,
            flip: |s| s.boards ^= true,
        },
    ];
    rows.into_iter()
        .map(|Organize { ids: [id, row_id], name, drawing: (ic, colored), on, flip }| {
            let control = switch(id, on, cx, move |this, cx| this.set_settings(flip, cx));
            layered_row(row_id, (ic, &colored), t(name), on, control)
        })
        .collect()
}

/// A screen with the window on it, where it was closed (to the upper right) or in the middle.
fn window_place_drawing(center: bool) -> Div {
    let (w, h) = moving::DRAWING;
    let (ww, wh) = (w * 0.42, h * 0.46);
    let (x, y) = if center { ((w - ww) / 2.0, (h - wh) / 2.0) } else { (w - ww - 5.0, 5.0) };
    let window = div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(ww))
        .h(px(wh))
        .rounded(px(2.0))
        .bg(theme::text_faint())
        .child(div().w_full().h(px(4.0)).rounded_t(px(2.0)).bg(theme::text_dim()));
    let screen = div().relative().w(px(w)).h(px(h)).rounded(px(3.0)).border_1().border_color(theme::line());
    div().flex_none().child(screen.bg(theme::raised()).child(window))
}
