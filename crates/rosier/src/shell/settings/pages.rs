//! The pages of the settings that set something.

use gpui::{Context, Div, Stateful, div, img, prelude::*, px};

use super::super::Lock;
use super::moving::s;
use super::{SettingsWindow, cards, group, heading, moving, row, section, switch};
use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{self, t, tf};
use crate::lock::builtin_small;
use crate::prefs::{Background, ScenesOf, Settings, TileMotion};
use crate::private_mode::PrivateMode;
use crate::render_images::{Drawable, to_render_image};
use crate::theme;
use crate::ui::{DrawnAs as _, button, icon, shortcut_key};
use crate::viewer::ui::controls::slider;
use crate::viewer::ui::menus::menu_row;
use crate::viewer::{Look, Slider};
use crate::window::MainWindow;
use rosier_media::book::{FirstBook, FirstView};
use rosier_media::media::Kind;

/// Two cards for a setting that is on or off, each with a drawing of how it looks then: on first.
/// Their ids are `id`-0 and `id`-1.
fn on_off<D: IntoElement>(
    id: &'static str,
    on: bool,
    labels: [&'static str; 2],
    cx: &mut Context<Rosier>,
    drawing: impl Fn(bool) -> D,
    set: impl Fn(&mut Rosier, bool, &mut Context<Rosier>) + Copy + 'static,
) -> Div {
    let [yes, no] = labels.map(t);
    cards((id, on), &[(true, yes), (false, no)], false, cx, move |on, _| drawing(on), set)
}

/// The names of the two cards of most settings that are on or off.
const USE: [&str; 2] = ["settings.use", "settings.unused"];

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

/// The narrowest card with the longest choice of any language on one line under
/// its drawing.
const CARD_MIN: f32 = 160.0;

/// The size of the picture the sizes on the Viewer page are shown on.
const SAMPLE: (f32, f32) = moving::DRAWING;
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
        let row = div().flex().flex_row().items_center().gap(s(5.0)).h(s(15.0));
        row.child(icon(Icon::Folder, 11.0 * moving::scale(), theme::text_faint())).child(name)
    });
    let list = div().flex_none().w(s(w)).h(s(h)).px(s(8.0)).rounded(s(4.0)).bg(side).overflow_hidden();
    let list = list
        .border_1()
        .border_color(theme::line())
        .flex()
        .flex_col()
        .justify_center()
        .text_size(s(10.0))
        .line_height(s(15.0));
    list.text_color(theme::text()).children(rows)
}

/// `picture` with less color and darker, so that what a drawing shows stands out on it and the
/// words beside it read easily.
fn calm(mut picture: rosier_media::pixels::Bgra) -> rosier_media::pixels::Bgra {
    let (pixels, _) = picture.pixels.as_chunks_mut::<4>();
    for px in pixels {
        let gray = 0.11 * f32::from(px[0]) + 0.59 * f32::from(px[1]) + 0.30 * f32::from(px[2]);
        for c in &mut px[..3] {
            *c = ((gray + (f32::from(*c) - gray) * 0.3) * 0.72) as u8;
        }
    }
    picture
}

/// The pictures the drawings on the pages are made of.
pub(super) struct Samples {
    /// With less color (see `calm`).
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
                .filter_map(|b| to_render_image(calm(builtin_small(b)?)))
                .collect(),
            soft: soft_sample().map(calm).and_then(to_render_image),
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
        let picture = picture.map(calm);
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
        let line = |w: f32| div().w(s(w)).h(s(2.0)).rounded_full().bg(ink);
        let bar = div().w(s(22.0)).h_full().flex_none().rounded(s(2.0)).bg(side).p(s(4.0));
        let bar = bar.flex().flex_col().gap(s(4.0)).children([12.0, 9.0, 13.0, 8.0].map(line));
        let tiles = (0..9).map(|k| div().w(s(21.0)).h(s(15.0)).overflow_hidden().children(self.over_all(k % 2)));
        let grid = div().flex_1().flex().flex_row().flex_wrap().content_start().gap(s(2.0)).children(tiles);
        let window = div().relative().flex_none().w(s(w)).h(s(h)).p(s(3.0)).rounded(s(4.0)).overflow_hidden();
        window.flex().flex_row().gap(s(3.0)).bg(back).child(bar).child(grid)
    }

    /// The same with a picture open.
    fn viewer_drawing(&self) -> Div {
        let (w, h) = moving::DRAWING;
        let pill = div().w(s(34.0)).h(s(7.0)).rounded_full().bg(gpui::rgba(0x000000a0));
        let over = div().absolute().left_0().bottom(s(5.0)).w_full().flex().justify_center().child(pill);
        let window = div().relative().flex_none().w(s(w)).h(s(h)).rounded(s(4.0)).overflow_hidden();
        window.children(self.over_all(0)).child(over)
    }

    /// A picture with the next one ready behind it, or on its own.
    fn memory_drawing(&self, ahead: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let (pw, ph) = (w * 0.66, h * 0.72);
        let card = |k: usize, x: f32, y: f32| {
            let place = div().absolute().left(s(x)).top(s(y)).w(s(pw)).h(s(ph)).rounded(s(4.0));
            place.overflow_hidden().children(self.over_all(k))
        };
        let (far, low) = (w - pw, h - ph);
        let frame = div().relative().flex_none().w(s(w)).h(s(h));
        if ahead {
            let next = card(1, far, 0.0).opacity(0.75);
            return frame.child(next).child(card(0, 0.0, low));
        }
        frame.child(card(0, far / 2.0, low / 2.0))
    }

    /// A tile under the pointer, with its file's name or without.
    fn file_name_drawing(&self, hidden: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let words = div().absolute().left_0().bottom_0().w_full().px(s(6.0)).pb(s(3.0)).pt(s(8.0));
        let words = words.text_size(s(9.0)).line_height(s(12.0)).text_color(gpui::white()).text_left();
        let words = words.bg(gpui::linear_gradient(
            0.0,
            gpui::linear_color_stop(gpui::rgba(0x000000d0), 0.0),
            gpui::linear_color_stop(gpui::rgba(0x00000000), 1.0),
        ));
        let words = words.when(!hidden, |d| d.child("IMG_0412.jpg"));
        let words = words.child(div().text_color(gpui::rgba(0xffffffb0)).child(crate::i18n::human_size(3_400_000)));
        let tile = div().relative().flex_none().w(s(w)).h(s(h)).rounded(s(4.0)).overflow_hidden();
        tile.children(self.over_all(0)).child(words)
    }

    /// The window in a scheme, or half in each for the system's.
    fn scheme_drawing(&self, light: Option<bool>) -> Div {
        let (w, h) = moving::DRAWING;
        let Some(light) = light else {
            let half = |light: bool| {
                let at = if light { 0.0 } else { -w / 2.0 };
                let whole = div().absolute().top_0().left(s(at)).child(self.library_drawing(light));
                div().relative().w(s(w / 2.0)).h_full().overflow_hidden().child(whole)
            };
            return div().flex_none().w(s(w)).h(s(h)).flex().flex_row().child(half(true)).child(half(false));
        };
        self.library_drawing(light)
    }

    /// What the wheel does to a picture, `at` of the way (0 to 1). It makes it
    /// larger, or brings the next one.
    fn wheel_drawing(&self, zoom: bool, at: f32) -> Div {
        let (w, h) = moving::DRAWING;
        let put = |k: usize, (x, y, w, h): (f32, f32, f32, f32)| {
            let picture = img(self.pictures.get(k)?.clone()).object_fit(gpui::ObjectFit::Cover);
            Some(picture.absolute().left(s(x)).top(s(y)).w(s(w)).h(s(h)))
        };
        let frame = div().relative().flex_none().w(s(w)).h(s(h)).overflow_hidden().bg(theme::sunken());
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
            .w(s(SAMPLE.0))
            .h(s(SAMPLE.1))
            .rounded(s(5.0))
            .overflow_hidden()
            .children(self.sample_picture(1.0, SAMPLE))
            .child(over)
    }

    /// The picture `k` times as large, its middle in the middle of a box of
    /// this size.
    fn sample_picture(&self, k: f32, (w, h): (f32, f32)) -> Option<gpui::Img> {
        let image = self.pictures.first()?.clone();
        let (iw, ih) = (SAMPLE.0 * k, SAMPLE.1 * k);
        let picture = img(image).absolute().rounded(s(5.0)).w(s(iw)).h(s(ih));
        Some(picture.left(s((w - iw) / 2.0)).top(s((h - ih) / 2.0)))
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
    fn language_choice(&self, window: &MainWindow, cx: &mut Context<Rosier>) -> Div {
        let current = i18n::current();
        let name = if window.lang_system() { t("lang.system") } else { i18n::LANGS[current].1 };
        self.choice_list("settings-language", name, cx, |cx| {
            // First: follow the system.
            let system = menu_row("lang-system".into(), t("lang.system").into(), window.lang_system()).on_click(
                cx.listener(|this, _, _, cx| {
                    this.base.window.follow_system_language(&this.base.home, cx);
                    this.shell.close_list(cx);
                }),
            );
            let line = div().my_1().h(px(1.0)).bg(theme::line());
            let languages = i18n::LANGS.iter().enumerate().map(|(i, (_, name, _))| {
                let on = i == current && !window.lang_system();
                menu_row(format!("lang-{i}").into(), (*name).into(), on).on_click(cx.listener(move |this, _, _, cx| {
                    this.base.window.set_language(i, &this.base.home, cx);
                    this.shell.close_list(cx);
                }))
            });
            div().child(system).child(line).children(languages)
        })
    }

    pub(super) fn general_page(&self, settings: &Settings, window: &MainWindow, cx: &mut Context<Rosier>) -> Div {
        let scheme = cards(
            ("settings-scheme", window.scheme()),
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
            |center, _| self.samples.window_place_drawing(center),
            |this, center, cx| this.set_settings(|s| s.center_window = center, cx),
        );
        div()
            .child(group(vec![row(
                "settings-row-language",
                t("settings.language"),
                None,
                self.language_choice(window, cx),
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
            .child(heading(t("settings.filmstrip")))
            .child(self.samples.filmstrip_cards(settings, cx))
            .children(
                settings.filmstrip.then(|| group(vec![self.samples.filmstrip_size_row(settings, cx)]).mt(px(8.0))),
            )
            .child(heading(t("settings.magnifier")))
            .child(group(vec![self.samples.magnifier_row(settings, cx)]))
            .child(heading(t("fit.sharp")))
            .child(self.samples.sharp_cards("settings-sharp-photos", settings.sharp_photos, false, cx))
            .child(heading(t("settings.seek-frames")))
            .child(self.samples.seek_frames_cards(settings, cx))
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
            |motion, _| self.samples.tiles_drawing(Kind::Video, motion, frame),
            |this, motion, cx| this.set_settings(|s| s.video_tiles = motion, cx),
        );
        let books = cards(
            ("settings-book-tiles", settings.book_tiles),
            &choices,
            stacked,
            cx,
            |motion, _| self.samples.tiles_drawing(Kind::Book, motion, frame),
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
            |of, _| self.samples.scenes_drawing(of, frame),
            |this, of, cx| this.set_settings(|s| s.scenes = of, cx),
        );
        let together = ["settings.together", "settings.apart"];
        let pairs = on_off(
            "settings-raw-jpeg",
            settings.raw_with_jpeg,
            together,
            cx,
            |on| self.samples.group_drawing(on, 2),
            |this, on, cx| {
                this.set_settings(|s| s.raw_with_jpeg = on, cx);
            },
        );
        let bursts = on_off(
            "settings-bursts",
            settings.stack_bursts,
            together,
            cx,
            |on| self.samples.group_drawing(on, 3),
            |this, on, cx| {
                this.set_settings(|s| s.stack_bursts = on, cx);
            },
        );
        div()
            .child(heading(t("settings.video-tiles")).pt_0())
            .child(videos)
            .child(heading(t("settings.book-tiles")))
            .child(books)
            .child(heading(t("settings.scenes")))
            .child(scenes)
            .child(section(t("settings.group-photos")))
            .child(heading(t("settings.raw-jpeg")))
            .child(pairs)
            .child(heading(t("settings.bursts")))
            .child(bursts)
            .child(section(t("settings.organize")))
            .children(self.organize_cards(settings, cx))
    }

    pub(super) fn privacy_page(
        &self,
        settings: &Settings,
        private: &PrivateMode,
        lock: &Lock,
        cx: &mut Context<Rosier>,
    ) -> Div {
        let private = switch("settings-private", private.on(), cx, Rosier::toggle_private);
        let blur = on_off(
            "settings-blur",
            settings.blur_thumbs,
            USE,
            cx,
            |on| self.samples.blur_drawing(on),
            |this, on, cx| {
                this.set_settings(|s| s.blur_thumbs = on, cx);
            },
        );
        let strength = settings.blur_thumbs.then(|| {
            let control = div().flex().flex_none().flex_row().items_center().gap(px(14.0));
            let control = control.child(self.samples.blur_drawing(true)).child(blur_slider(settings, cx));
            group(vec![row("settings-row-blur-strength", t("settings.strength"), None, control)]).mt(px(8.0))
        });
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
            .child(self.lock.render(settings, lock, self.lock_after_choice(settings, cx), cx))
            .child(heading(t("lock.blur")))
            .child(blur)
            .children(strength)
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
    /// Whether there is a filmstrip, with a picture with it and one without.
    /// A picture with the filmstrip over it as large as it is set, or without.
    fn filmstrip_drawing(&self, settings: &Settings, on: bool) -> Div {
        let side = 7.5 * settings.filmstrip_scale();
        let strip = on.then(|| {
            let colors = [0xf4c06a, 0x5aa9ff, 0xff7fa8, 0x3ecf8e, 0xc9a7ff];
            let pictures = colors.map(|c| div().size(s(side)).rounded(s(1.0)).bg(gpui::rgb(c)));
            let glass = div().flex().flex_row().gap(s(1.5)).p(s(1.5));
            let glass = glass.rounded(s(2.5)).bg(gpui::rgba(0x000000a0)).children(pictures);
            div().absolute().left_0().bottom(s(5.0)).w_full().flex().justify_center().child(glass)
        });
        self.sample(div().absolute().size_full().children(strip))
    }

    fn filmstrip_cards(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Div {
        let drawing = move |on: bool| self.filmstrip_drawing(settings, on);
        on_off("settings-filmstrip", settings.filmstrip, USE, cx, drawing, |this, on, cx| {
            this.set_settings(|s| s.filmstrip = on, cx);
        })
    }

    /// How large the filmstrip is, while there is one.
    fn filmstrip_size_row(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Stateful<Div> {
        let at = f64::from(settings.filmstrip_size) / 100.0;
        let set = |this: &mut Rosier, f: f64| {
            this.base.settings.change_alone(|s| s.filmstrip_size = (f * 100.0).round() as u8);
        };
        let slider = slider(Slider::FilmstripSize, at, cx, set);
        let slider = div().drawn_as(|| "settings-filmstrip-size".into()).w(s(SIZE_W)).child(slider);
        let sample = self.filmstrip_drawing(settings, true).drawn_as(|| "filmstrip-drawing".into());
        let control = div().flex().flex_none().flex_row().items_center().gap(s(14.0)).child(sample).child(slider);
        row("settings-row-filmstrip", t("settings.size"), None, control)
    }

    /// The size of the magnifier, with a picture and how much of it that covers.
    fn magnifier_row(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Stateful<Div> {
        let wide = SAMPLE.0 * crate::viewer::loupe::SHARE * settings.magnifier_scale();
        let tall = wide * crate::viewer::loupe::TALL;
        let glass = div()
            .drawn_as(|| "magnifier-drawing".into())
            .absolute()
            .left(s((SAMPLE.0 - wide) / 2.0))
            .top(s((SAMPLE.1 - tall) / 2.0))
            .w(s(wide))
            .h(s(tall))
            .overflow_hidden()
            .children(self.sample_picture(2.0, (wide, tall)))
            .child(div().absolute().top_0().left_0().size_full().border_1().border_color(gpui::white()));
        let sample = self.sample(glass);
        let at = f64::from(settings.magnifier) / 100.0;
        let set =
            |this: &mut Rosier, f: f64| this.base.settings.change_alone(|s| s.magnifier = (f * 100.0).round() as u8);
        let slider = slider(Slider::MagnifierSize, at, cx, set);
        let slider = div().drawn_as(|| "settings-magnifier".into()).w(s(SIZE_W)).child(slider);
        let control = div().flex().flex_none().flex_row().items_center().gap(s(14.0));
        let control = control.child(sample).child(slider);
        row("settings-row-magnifier", t("settings.size"), None, control)
    }

    /// Whether small photos or the pages of books are enlarged sharply: the picture soft, as it is
    /// when it is enlarged, or sharp.
    fn sharp_cards(&self, id: &'static str, on: bool, books: bool, cx: &mut Context<Rosier>) -> Div {
        let drawing = move |on: bool| {
            let soft = (!on).then(|| self.soft.clone()).flatten();
            let soft = soft.map(|p| img(p).absolute().top_0().left_0().w(s(SAMPLE.0)).h(s(SAMPLE.1)).rounded(s(5.0)));
            self.sample(div().absolute().size_full().children(soft))
        };
        on_off(id, on, USE, cx, drawing, move |this, _, cx| this.base.toggle_sharp(books, cx))
    }

    /// Whether the seek bar of a video shows the frame under the pointer. The sample has the bar,
    /// and the frame over the place the pointer is at.
    fn seek_frames_cards(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Div {
        let drawing = |on: bool| {
            let (w, h) = SAMPLE;
            let at = w * 0.6;
            let bar = div().absolute().left(s(6.0)).bottom(s(6.0)).w(s(w - 12.0)).h(s(3.0)).rounded(s(1.5));
            let bar =
                bar.bg(gpui::rgba(0xffffff70)).child(div().h_full().w(s(at - 6.0)).rounded(s(1.5)).bg(theme::accent()));
            let (fw, fh) = (w * 0.34, h * 0.34);
            let frame = div().absolute().left(s(at - fw / 2.0)).bottom(s(14.0)).w(s(fw)).h(s(fh)).rounded(s(2.0));
            let frame = frame.border_1().border_color(gpui::white()).bg(gpui::rgba(0x00000040));
            self.sample(div().absolute().size_full().child(bar).children(on.then_some(frame)))
        };
        on_off("settings-seek-frames", settings.seek_frames, USE, cx, drawing, |this, on, cx| {
            this.set_settings(|s| s.seek_frames = on, cx);
        })
    }

    /// A thumbnail clear, or blurred as the thumbnails are now.
    fn blur_drawing(&self, on: bool) -> Div {
        let picture = if on { self.blurred.as_ref().map(|(_, p)| p.clone()) } else { self.pictures.first().cloned() };
        let picture = picture.map(|p| img(p).size_full().object_fit(gpui::ObjectFit::Cover));
        let (w, h) = moving::DRAWING;
        div()
            .drawn_as(move || if on { "blur-drawing".into() } else { "clear-drawing".into() })
            .flex_none()
            .w(s(w))
            .h(s(h))
            .rounded(s(4.0))
            .overflow_hidden()
            .children(picture)
    }

    /// A tile of the library under the pointer, as a tile has its marks: the eye at the top
    /// right, and at the bottom `stars` of five lit on the left if it has stars and the heart on
    /// the right if it has one, with the name and size over the stars, or beside the heart alone.
    fn tile_drawing(&self, stars: Option<u8>, heart: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let (white, mark) = (gpui::rgba(0xffffffe0), 7.5 * moving::scale());
        let star = move |n: u8| crate::ui::star(stars.is_some_and(|s| n <= s), mark, crate::ui::Backdrop::Picture);
        let eye = div().absolute().top(s(3.0)).right(s(3.0)).child(icon(Icon::Eye, mark, white));
        let row = stars.map(|_| {
            div().absolute().left(s(4.0)).bottom(s(3.0)).flex().flex_row().gap(s(1.5)).children((1..=5).map(star))
        });
        let heart = heart.then(|| div().absolute().right(s(3.0)).bottom(s(3.0)).child(icon(Icon::Heart, mark, white)));
        let words = div().text_size(s(6.0)).line_height(s(7.5)).text_left().text_color(gpui::white());
        let info = words.absolute().left(s(4.0)).bottom(s(if stars.is_some() { 13.0 } else { 3.0 }));
        let info = info.child("IMG_0412.jpg").child(div().text_color(gpui::rgba(0xffffffb0)).child("3.4 MB"));
        let shade = div().absolute().left_0().bottom_0().w_full().h(s(h * 0.55)).bg(gpui::linear_gradient(
            0.0,
            gpui::linear_color_stop(gpui::rgba(0x000000c0), 0.0),
            gpui::linear_color_stop(gpui::rgba(0x00000000), 1.0),
        ));
        let tile = div().relative().flex_none().w(s(w)).h(s(h)).rounded(s(4.0)).overflow_hidden();
        tile.children(self.over_all(0)).child(shade).child(eye).child(info).children(row).children(heart)
    }

    /// The sidebar's rows, each with its icon, the color tag it has and its name, beside a tile.
    fn side_drawing(&self, rows: &[(Icon, Option<gpui::Rgba>, &'static str)]) -> Div {
        let (w, h) = moving::DRAWING;
        let [_, side, _] = theme::window_sketch(theme::is_light());
        let rows = rows.iter().map(|&(ic, color, name)| {
            let dot = color.map(|c| div().flex_none().size(s(5.0)).rounded_full().bg(c));
            let row = div().flex().flex_row().items_center().gap(s(3.0)).h(s(12.0));
            row.child(icon(ic, 9.0, theme::text_faint())).children(dot).child(name)
        });
        let list = div().flex_none().w(s(w * 0.56)).h_full().px(s(5.0)).rounded(s(4.0)).bg(side).overflow_hidden();
        let list = list.border_1().border_color(theme::line()).flex().flex_col().justify_center();
        let list = list.text_size(s(8.0)).line_height(s(12.0)).text_color(theme::text()).children(rows);
        let tile = div().flex_1().h_full().rounded(s(4.0)).overflow_hidden().children(self.over_all(0));
        div().flex_none().w(s(w)).h(s(h)).flex().flex_row().gap(s(3.0)).child(list).child(tile)
    }

    /// rosier's window, with the board beside it in a window of its own, where pictures lie where
    /// they were put, or without it.
    fn board_drawing(&self, on: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let [back, side, ink] = theme::window_sketch(theme::is_light());
        let tiles = (0..9)
            .map(|k| div().w(s(14.0)).h(s(10.0)).rounded(s(1.0)).overflow_hidden().children(self.over_all(k % 2)));
        let grid = div().flex_1().flex().flex_row().flex_wrap().content_start().gap(s(2.0)).children(tiles);
        let bar = div().w(s(12.0)).h_full().flex_none().rounded(s(2.0)).bg(side);
        let library =
            div().absolute().left_0().top_0().w(s(if on { w * 0.58 } else { w })).h_full().p(s(3.0)).rounded(s(4.0));
        let library = library.overflow_hidden().bg(back).flex().flex_row().gap(s(3.0)).child(bar).child(grid);
        let board = on.then(|| {
            let put = |k: usize, (x, y, pw, ph): (f32, f32, f32, f32)| {
                let place = div().absolute().left(s(x)).top(s(y)).w(s(pw)).h(s(ph)).rounded(s(1.5));
                place.overflow_hidden().border_1().border_color(gpui::rgba(0xffffffc0)).children(self.over_all(k))
            };
            let title = div().absolute().top_0().left_0().w_full().h(s(8.0)).bg(side);
            let name = div().absolute().top(s(3.0)).left(s(4.0)).w(s(14.0)).h(s(2.0)).rounded_full().bg(ink);
            let window = div().absolute().top(s(4.0)).right(s(0.0)).w(s(w * 0.44)).h(s(h - 8.0)).rounded(s(3.0));
            let window = window.overflow_hidden().bg(back).border_1().border_color(theme::text_faint());
            window
                .child(title)
                .child(name)
                .child(put(0, (3.0, 10.0, 20.0, 14.0)))
                .child(put(1, (17.0, 19.0, 22.0, 15.0)))
                .child(put(0, (5.0, 30.0, 15.0, 11.0)))
        });
        div().relative().flex_none().w(s(w)).h(s(h)).child(library).children(board)
    }

    /// `n` photos of one shot (a RAW file and its JPEG, or a burst) as one tile or side by side.
    fn group_drawing(&self, together: bool, n: usize) -> Div {
        let (w, h) = moving::DRAWING;
        let (pw, ph) = (30.0, h);
        let badge = |text: String| {
            let words = div().text_size(s(7.0)).line_height(s(9.0)).text_color(gpui::white()).child(text);
            div().absolute().top(s(3.0)).left(s(3.0)).px(s(2.0)).rounded(s(2.0)).bg(gpui::rgba(0x000000a0)).child(words)
        };
        let name = |k: usize| if n == 2 { ["RAW", "JPG"][k].to_string() } else { format!("{}", k + 1) };
        let tile = |text: String| {
            let tile = div().relative().flex_none().w(s(pw)).h(s(ph)).rounded(s(3.0)).overflow_hidden();
            tile.children(self.over_all(1)).child(badge(text))
        };
        let row = div().flex_none().w(s(w)).h(s(h)).flex().flex_row().justify_center().gap(s(3.0));
        if together {
            let text = if n == 2 { "RAW".to_string() } else { format!("×{n}") };
            return row.child(tile(text));
        }
        row.children((0..n).map(|k| tile(name(k))))
    }

    /// A page of a book: the picture `k`, the number `n` on it if any, and a white margin round
    /// the picture unless it is cropped.
    fn page_drawing(&self, k: usize, n: Option<u8>, (w, h): (f32, f32), margin: f32) -> Div {
        let picture = div().absolute().left(s(margin)).top(s(margin)).w(s(w - 2.0 * margin)).h(s(h - 2.0 * margin));
        let picture = picture.overflow_hidden().children(self.over_all(k));
        let number = n.map(|n| {
            let words = div().text_size(s(10.0)).line_height(s(12.0)).text_color(gpui::white()).child(n.to_string());
            div().absolute().top(s(2.0)).left_0().w_full().flex().justify_center().child(words)
        });
        let page = div().relative().flex_none().w(s(w)).h(s(h)).rounded(s(2.0)).overflow_hidden().bg(gpui::white());
        page.child(picture).children(number)
    }

    /// Two pages read to the left or to the right, numbered in the order they are read.
    fn direction_drawing(&self, rtl: bool) -> Div {
        let page = (28.0, 40.0);
        let (left, right) = if rtl { (2, 1) } else { (1, 2) };
        let pages = div().flex().flex_row().gap(s(2.0));
        let pages = pages.child(self.page_drawing(0, Some(left), page, 0.0)).child(self.page_drawing(
            1,
            Some(right),
            page,
            0.0,
        ));
        let arrow = div().text_size(s(11.0)).line_height(s(12.0)).text_color(theme::text_dim()).child(if rtl {
            "←"
        } else {
            "→"
        });
        let (w, h) = moving::DRAWING;
        div()
            .flex_none()
            .w(s(w))
            .h(s(h))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(s(2.0))
            .child(pages)
            .child(arrow)
    }

    /// A book one page at a time, two at a time, or pages one under another.
    fn view_drawing(&self, view: FirstView) -> Div {
        let (w, h) = moving::DRAWING;
        let frame = div().flex_none().w(s(w)).h(s(h)).flex().items_center().justify_center().gap(s(2.0));
        match view {
            FirstView::Single => frame.child(self.page_drawing(0, None, (36.0, 52.0), 0.0)),
            FirstView::Spread => frame.child(self.page_drawing(0, None, (36.0, 52.0), 0.0)).child(self.page_drawing(
                1,
                None,
                (36.0, 52.0),
                0.0,
            )),
            FirstView::Vertical => {
                let strips = div()
                    .flex()
                    .flex_col()
                    .gap(s(2.0))
                    .children((0..3).map(|k| self.page_drawing(k % 2, None, (44.0, 16.0), 0.0)));
                let arrow = div().text_size(s(12.0)).text_color(theme::text_dim()).child("↓");
                frame.child(strips).child(arrow)
            }
        }
    }

    /// A wide page as it is, or cut into its two halves.
    fn split_drawing(&self, on: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let frame = div().flex_none().w(s(w)).h(s(h)).flex().items_center().justify_center().gap(s(3.0));
        if !on {
            return frame.child(self.page_drawing(0, None, (72.0, 48.0), 0.0));
        }
        let half = |left: bool| {
            let whole = div()
                .absolute()
                .top_0()
                .left(s(if left { 0.0 } else { -34.0 }))
                .w(s(68.0))
                .h(s(48.0))
                .overflow_hidden()
                .children(self.over_all(0));
            div().relative().flex_none().w(s(34.0)).h(s(48.0)).rounded(s(2.0)).overflow_hidden().child(whole)
        };
        frame.child(half(true)).child(half(false))
    }

    /// A search for "fox": the AI picture whose prompt has the word is found, with the prompt
    /// under it, or nothing is.
    fn prompt_drawing(&self, on: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let field = div().flex().flex_row().items_center().gap(s(3.0)).h(s(16.0)).px(s(5.0)).rounded(s(8.0));
        let field = field
            .border_1()
            .border_color(theme::text_faint())
            .bg(theme::raised())
            .text_size(s(10.0))
            .text_color(theme::text())
            .child(icon(Icon::Search, 10.0 * moving::scale(), theme::text_dim()))
            .child("fox");
        // What it finds: the picture with its prompt under it, the word in it marked.
        let found = if on {
            let tile =
                div().relative().w(s(60.0)).h(s(32.0)).rounded(s(3.0)).overflow_hidden().children(self.over_all(0));
            let word = div().px(s(1.5)).rounded(s(1.5)).bg(theme::star()).text_color(gpui::black()).child("fox");
            let prompt = div().absolute().left_0().bottom_0().w_full().h(s(13.0)).px(s(3.0)).bg(gpui::rgba(0x000000c0));
            let prompt =
                prompt.flex().flex_row().items_center().gap(s(2.0)).text_size(s(9.0)).text_color(gpui::white());
            tile.child(prompt.child("a").child(word).child("in snow"))
        } else {
            let none = div().text_size(s(10.0)).text_color(theme::text_faint()).child("0");
            let empty = div().w(s(60.0)).h(s(32.0)).rounded(s(3.0)).border_1().border_color(theme::line());
            empty.flex().items_center().justify_center().child(none)
        };
        let frame = div().flex_none().w(s(w)).h(s(h)).flex().flex_col().items_center().justify_center().gap(s(4.0));
        frame.child(field).child(found)
    }
}

impl Samples {
    /// Six tiles of `kind`, those moving that `motion` moves, in `frame`: a video goes by, and a
    /// book turns its pages.
    fn tiles_drawing(&self, kind: Kind, motion: TileMotion, frame: u32) -> Div {
        let (w, h) = moving::DRAWING;
        let tiles = (0..6u8).map(|k| {
            let ((x, y), (tw, th)) = moving::tile_at(k);
            let round = moving::tile_round(motion, frame, k);
            let place = div().absolute().left(s(x)).top(s(y)).w(s(tw)).h(s(th)).rounded(s(2.5)).overflow_hidden();
            let still = round.is_none() && motion != TileMotion::All;
            let place = place.when(still, |d| d.opacity(0.55));
            if kind == Kind::Book {
                // Not all of them turn at the same time.
                let ahead = if motion == TileMotion::All { f32::from(k) * 0.083 } else { 0.0 };
                let turned = round.map_or(0.0, |r| moving::page_turned((r + ahead).fract()));
                let page = |n: usize, left: bool| {
                    let half = div().absolute().top_0().w(s(tw / 2.0)).h_full().overflow_hidden();
                    let half = if left { half.left_0() } else { half.right_0() };
                    half.children(self.over_all(n % 2))
                };
                let leaf = (turned > 0.0 && turned < 1.0).then(|| {
                    let wide = tw / 2.0 * (1.0 - 2.0 * turned).abs();
                    let from = if turned < 0.5 { tw / 2.0 } else { tw / 2.0 - wide };
                    div().absolute().top_0().left(s(from)).w(s(wide)).h_full().bg(gpui::rgba(0xfafafaff))
                });
                let gutter =
                    div().absolute().top_0().left(s(tw / 2.0 - 0.5)).w(s(1.0)).h_full().bg(gpui::rgba(0x00000060));
                let next = usize::from(turned >= 0.5);
                return place
                    .child(page(usize::from(k) + next, true))
                    .child(page(usize::from(k) + 1 + next, false))
                    .child(gutter)
                    .children(leaf);
            }
            // The picture is wider than the tile and goes by.
            let far = round.map_or(0.0, |r| ((r + f32::from(k) * 0.17).fract() * 2.0 - 1.0).abs());
            let picture = self.pictures.get(usize::from(k) % 2).cloned().map(|p| {
                img(p).absolute().top_0().left(s(-far * tw)).w(s(tw * 2.0)).h_full().object_fit(gpui::ObjectFit::Cover)
            });
            place.children(picture)
        });
        let frame_div = div().relative().flex_none().w(s(w)).h(s(h)).children(tiles);
        frame_div.when(motion == TileMotion::Pointed, |d| d.child(moving::pointer(frame)))
    }

    /// A long video, the picture with its seek bar, and the parts of it that `of` picks, which come
    /// down one after another to play as one.
    fn scenes_drawing(&self, of: ScenesOf, frame: u32) -> Div {
        let (w, h) = moving::DRAWING;
        let parts = moving::scenes_drawing(of, frame).absolute().top_0().left_0();
        let veil = div().absolute().top_0().left_0().size_full().bg(gpui::rgba(0x00000050));
        let frame_div = div().relative().flex_none().w(s(w)).h(s(h)).rounded(s(4.0)).overflow_hidden();
        frame_div.children(self.over_all(0)).child(veil).child(parts)
    }
}

impl SettingsWindow {
    pub(super) fn books_page(&self, settings: &Settings, look: Look, cx: &mut Context<Rosier>) -> Div {
        let first = settings.first_book;
        let direction = cards(
            ("settings-direction", first.rtl),
            &[(true, t("settings.rtl")), (false, t("settings.ltr"))],
            false,
            cx,
            |rtl, _| self.samples.direction_drawing(rtl),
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
            |view, _| self.samples.view_drawing(view),
            move |this, view, cx| this.set_settings(|s| s.first_book = FirstBook { view, ..first }, cx),
        );
        let page = (38.0, 54.0);
        let crop = on_off(
            "settings-crop",
            look.crop_margins,
            USE,
            cx,
            |on| self.samples.page_drawing(0, None, page, if on { 0.0 } else { 5.0 }),
            |this, on, cx| {
                if this.viewer.look().crop_margins != on {
                    this.viewer.toggle_crop(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        cx,
                    );
                }
            },
        );
        let split = on_off(
            "settings-split",
            look.split_wide,
            USE,
            cx,
            |on| self.samples.split_drawing(on),
            |this, on, cx| {
                if this.viewer.look().split_wide != on {
                    this.viewer.toggle_split_wide(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        cx,
                    );
                }
            },
        );
        let sharp = self.samples.sharp_cards("settings-sharp-books", settings.sharp_books, true, cx);
        div()
            .child(heading(t("settings.direction")).pt_0())
            .child(direction)
            .child(heading(t("settings.first-view")))
            .child(view)
            .child(section(t("settings.all-books")))
            .child(heading(t("settings.crop-others")))
            .child(crop)
            .child(heading(t("book.split")))
            .child(split)
            .child(heading(t("fit.sharp")))
            .child(sharp)
    }

    pub(super) fn search_page(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Div {
        let prompts = on_off(
            "settings-prompts",
            settings.search_prompts,
            USE,
            cx,
            |on| self.samples.prompt_drawing(on),
            |this, on, cx| {
                this.set_settings(|s| s.search_prompts = on, cx);
            },
        );
        div().child(heading(t("settings.search-prompts")).pt_0()).child(prompts)
    }

    /// What files and folders can be given: the heart, stars, tags, the color tags of folders, and
    /// the boards. Each has the look of the library with it and without it.
    fn organize_cards(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Vec<Div> {
        use crate::folder_colors::Color;
        let samples = &self.samples;
        let folders = |colored: bool| -> Vec<(Icon, Option<gpui::Rgba>, &'static str)> {
            let color = |c: Color| colored.then(|| theme::folder_color(c));
            vec![
                (Icon::Folder, color(Color::Red), "2024"),
                (Icon::Folder, color(Color::Green), "2025"),
                (Icon::Folder, color(Color::Blue), "2026"),
            ]
        };
        let tags = |on: bool| -> Vec<(Icon, Option<gpui::Rgba>, &'static str)> {
            let mut rows = vec![(Icon::Folder, None, "2024"), (Icon::Folder, None, "2025")];
            if on {
                rows.extend([(Icon::Tag, None, "owl"), (Icon::Tag, None, "sea")]);
            } else {
                rows.push((Icon::Folder, None, "2026"));
            }
            rows
        };
        let pair = |name: &'static str, cards: Div| div().child(heading(t(name))).child(cards);
        vec![
            pair(
                "side.favorites",
                on_off(
                    "settings-favorites",
                    settings.favorites,
                    USE,
                    cx,
                    |on| samples.tile_drawing(None, on),
                    |this, on, cx| this.set_settings(|s| s.favorites = on, cx),
                ),
            ),
            pair(
                "settings.stars",
                on_off(
                    "settings-stars",
                    settings.stars,
                    USE,
                    cx,
                    |on| samples.tile_drawing(on.then_some(3), true),
                    |this, on, cx| this.set_settings(|s| s.stars = on, cx),
                ),
            ),
            pair(
                "side.tags",
                on_off(
                    "settings-tags",
                    settings.tags,
                    USE,
                    cx,
                    |on| samples.side_drawing(&tags(on)),
                    |this, on, cx| this.set_settings(|s| s.tags = on, cx),
                ),
            ),
            pair(
                "settings.folder-colors",
                on_off(
                    "settings-folder-colors",
                    settings.folder_colors,
                    USE,
                    cx,
                    |on| samples.side_drawing(&folders(on)),
                    |this, on, cx| this.set_settings(|s| s.folder_colors = on, cx),
                ),
            ),
            pair(
                "side.boards",
                on_off(
                    "settings-boards",
                    settings.boards,
                    USE,
                    cx,
                    |on| samples.board_drawing(on),
                    |this, on, cx| this.set_settings(|s| s.boards = on, cx),
                ),
            ),
        ]
    }
}

/// How much the thumbnails are blurred, from the lightest on the left.
fn blur_slider(settings: &Settings, cx: &mut Context<Rosier>) -> Div {
    let at = f64::from(settings.blur_strength) / 100.0;
    let set =
        |this: &mut Rosier, f: f64| this.base.settings.change_alone(|s| s.blur_strength = (f * 100.0).round() as u8);
    let slider = slider(Slider::Blur, at, cx, set);
    div().drawn_as(|| "settings-blur-strength".into()).w(px(SIZE_W)).child(slider)
}

impl Samples {
    /// A screen with rosier's window on it, where it was closed (to the upper right) or in the
    /// middle.
    fn window_place_drawing(&self, center: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let (ww, wh) = (w * 0.5, h * 0.54);
        let (x, y) = if center { ((w - ww) / 2.0, (h - wh) / 2.0) } else { (w - ww - 5.0, 5.0) };
        let [back, side, _] = theme::window_sketch(theme::is_light());
        let tiles = (0..6).map(|k| div().w(s(9.0)).h(s(7.0)).overflow_hidden().children(self.over_all(k % 2)));
        let grid = div().flex_1().flex().flex_row().flex_wrap().content_start().gap(s(1.5)).children(tiles);
        let bar = div().w(s(8.0)).h_full().flex_none().rounded(s(1.0)).bg(side);
        let window = div().absolute().left(s(x)).top(s(y)).w(s(ww)).h(s(wh)).p(s(2.0)).rounded(s(2.5));
        let window = window.overflow_hidden().bg(back).border_1().border_color(theme::text_faint());
        let window = window.flex().flex_row().gap(s(2.0)).child(bar).child(grid);
        let screen = div().relative().w(s(w)).h(s(h)).rounded(s(3.0)).overflow_hidden().border_1();
        div().flex_none().child(screen.border_color(theme::line()).bg(theme::sunken()).child(window))
    }
}
