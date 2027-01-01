//! The pages of the settings that set something.

use gpui::{Context, Div, Stateful, div, img, prelude::*, px};

use super::super::Lock;
use super::{SettingsWindow, cards, group, heading, moving, row, switch};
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
const SAMPLE: (f32, f32) = (90.0, 56.0);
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
            .child(heading(of_group("settings.group-photos", "settings.raw-jpeg")))
            .child(pairs)
            .child(heading(of_group("settings.group-photos", "settings.bursts")))
            .child(bursts)
            .children(self.organize_cards(settings, cx))
    }

    pub(super) fn privacy_page(&self, base: &Base, lock: &Lock, cx: &mut Context<Rosier>) -> Div {
        let settings = &base.settings;
        let private = switch("settings-private", base.private.on(), cx, Rosier::toggle_private);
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
            group(vec![row("settings-row-blur-strength", t("settings.strength"), None, blur_slider(settings, cx))])
                .mt(px(8.0))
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
            .child(self.lock.render(base, lock, self.lock_after_choice(&base.settings, cx), cx))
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
    fn filmstrip_cards(&self, settings: &Settings, cx: &mut Context<Rosier>) -> Div {
        let side = 7.5 * settings.filmstrip_scale();
        let drawing = move |on: bool| {
            let strip = on.then(|| {
                let colors = [0xf4c06a, 0x5aa9ff, 0xff7fa8, 0x3ecf8e, 0xc9a7ff];
                let pictures = colors.map(|c| div().size(px(side)).rounded(px(1.0)).bg(gpui::rgb(c)));
                let glass = div().drawn_as(|| "filmstrip-drawing".into()).flex().flex_row().gap(px(1.5)).p(px(1.5));
                let glass = glass.rounded(px(2.5)).bg(gpui::rgba(0x000000a0)).children(pictures);
                div().absolute().left_0().bottom(px(5.0)).w_full().flex().justify_center().child(glass)
            });
            self.sample(div().absolute().size_full().children(strip))
        };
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
        let slider = div().drawn_as(|| "settings-filmstrip-size".into()).w(px(SIZE_W)).child(slider);
        row("settings-row-filmstrip", t("settings.size"), None, slider)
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
        let control = div().flex().flex_none().flex_row().items_center().gap(px(14.0));
        let control = control.child(sample).child(slider);
        row("settings-row-magnifier", t("settings.size"), None, control)
    }

    /// Whether small photos or the pages of books are enlarged sharply: the picture soft, as it is
    /// when it is enlarged, or sharp.
    fn sharp_cards(&self, id: &'static str, on: bool, books: bool, cx: &mut Context<Rosier>) -> Div {
        let drawing = move |on: bool| {
            let soft = (!on).then(|| self.soft.clone()).flatten();
            let soft =
                soft.map(|p| img(p).absolute().top_0().left_0().w(px(SAMPLE.0)).h(px(SAMPLE.1)).rounded(px(5.0)));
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
            let bar = div().absolute().left(px(6.0)).bottom(px(6.0)).w(px(w - 12.0)).h(px(3.0)).rounded(px(1.5));
            let bar = bar
                .bg(gpui::rgba(0xffffff70))
                .child(div().h_full().w(px(at - 6.0)).rounded(px(1.5)).bg(theme::accent()));
            let (fw, fh) = (w * 0.34, h * 0.34);
            let frame = div().absolute().left(px(at - fw / 2.0)).bottom(px(14.0)).w(px(fw)).h(px(fh)).rounded(px(2.0));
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
            .w(px(w))
            .h(px(h))
            .rounded(px(4.0))
            .overflow_hidden()
            .children(picture)
    }

    /// A tile of the library with the marks at its top right, in the order a tile has them:
    /// `stars` of five lit if it has stars, the heart if it has one, and the eye.
    fn tile_drawing(&self, stars: Option<u8>, heart: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let white = gpui::rgba(0xffffffe0);
        let star = move |n: u8| {
            let lit = stars.is_some_and(|s| n <= s);
            crate::ui::star(lit, 8.0, crate::ui::Backdrop::Picture)
        };
        let marks = div().absolute().top(px(4.0)).right(px(4.0)).flex().flex_row().items_center().gap(px(2.0));
        let marks = marks
            .children(stars.map(|_| (1..=5).map(star)).into_iter().flatten())
            .children(heart.then(|| icon(Icon::Heart, 8.0, white)))
            .child(icon(Icon::Eye, 8.0, white));
        let tile = div().relative().flex_none().w(px(w)).h(px(h)).rounded(px(4.0)).overflow_hidden();
        tile.children(self.over_all(0)).child(marks)
    }

    /// The sidebar's rows, each with its icon, the color tag it has and its name, beside a tile.
    fn side_drawing(&self, rows: &[(Icon, Option<gpui::Rgba>, &'static str)]) -> Div {
        let (w, h) = moving::DRAWING;
        let [_, side, _] = theme::window_sketch(theme::is_light());
        let rows = rows.iter().map(|&(ic, color, name)| {
            let dot = color.map(|c| div().flex_none().size(px(5.0)).rounded_full().bg(c));
            let row = div().flex().flex_row().items_center().gap(px(3.0)).h(px(12.0));
            row.child(icon(ic, 9.0, theme::text_faint())).children(dot).child(name)
        });
        let list = div().flex_none().w(px(w * 0.56)).h_full().px(px(5.0)).rounded(px(4.0)).bg(side).overflow_hidden();
        let list = list.border_1().border_color(theme::line()).flex().flex_col().justify_center();
        let list = list.text_size(px(8.0)).line_height(px(12.0)).text_color(theme::text()).children(rows);
        let tile = div().flex_1().h_full().rounded(px(4.0)).overflow_hidden().children(self.over_all(0));
        div().flex_none().w(px(w)).h(px(h)).flex().flex_row().gap(px(3.0)).child(list).child(tile)
    }

    /// The library, with a board beside it or without.
    fn board_drawing(&self, on: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let [_, side, _] = theme::window_sketch(theme::is_light());
        let board = on.then(|| {
            let put = |k: usize, (x, y, pw, ph): (f32, f32, f32, f32)| {
                let place = div().absolute().left(px(x)).top(px(y)).w(px(pw)).h(px(ph)).rounded(px(2.0));
                place.overflow_hidden().children(self.over_all(k))
            };
            let panel = div().absolute().top(px(3.0)).right(px(3.0)).w(px(34.0)).h(px(h - 6.0)).rounded(px(3.0));
            panel
                .bg(side)
                .border_1()
                .border_color(theme::line())
                .child(put(0, (3.0, 4.0, 22.0, 15.0)))
                .child(put(1, (9.0, 22.0, 20.0, 14.0)))
        });
        div().relative().flex_none().w(px(w)).h(px(h)).child(self.library_drawing(theme::is_light())).children(board)
    }

    /// `n` photos of one shot (a RAW file and its JPEG, or a burst) as one tile or side by side.
    fn group_drawing(&self, together: bool, n: usize) -> Div {
        let (w, h) = moving::DRAWING;
        let (pw, ph) = (30.0, h);
        let badge = |text: String| {
            let words = div().text_size(px(7.0)).line_height(px(9.0)).text_color(gpui::white()).child(text);
            div()
                .absolute()
                .top(px(3.0))
                .left(px(3.0))
                .px(px(2.0))
                .rounded(px(2.0))
                .bg(gpui::rgba(0x000000a0))
                .child(words)
        };
        let name = |k: usize| if n == 2 { ["RAW", "JPG"][k].to_string() } else { format!("{}", k + 1) };
        let tile = |text: String| {
            let tile = div().relative().flex_none().w(px(pw)).h(px(ph)).rounded(px(3.0)).overflow_hidden();
            tile.children(self.over_all(1)).child(badge(text))
        };
        let row = div().flex_none().w(px(w)).h(px(h)).flex().flex_row().justify_center().gap(px(3.0));
        if together {
            let text = if n == 2 { "RAW".to_string() } else { format!("×{n}") };
            return row.child(tile(text));
        }
        row.children((0..n).map(|k| tile(name(k))))
    }

    /// A page of a book: the picture `k`, the number `n` on it if any, and a white margin round
    /// the picture unless it is cropped.
    fn page_drawing(&self, k: usize, n: Option<u8>, (w, h): (f32, f32), margin: f32) -> Div {
        let picture = div().absolute().left(px(margin)).top(px(margin)).w(px(w - 2.0 * margin)).h(px(h - 2.0 * margin));
        let picture = picture.overflow_hidden().children(self.over_all(k));
        let number = n.map(|n| {
            let words = div().text_size(px(10.0)).line_height(px(12.0)).text_color(gpui::white()).child(n.to_string());
            div().absolute().top(px(2.0)).left_0().w_full().flex().justify_center().child(words)
        });
        let page = div().relative().flex_none().w(px(w)).h(px(h)).rounded(px(2.0)).overflow_hidden().bg(gpui::white());
        page.child(picture).children(number)
    }

    /// Two pages read to the left or to the right, numbered in the order they are read.
    fn direction_drawing(&self, rtl: bool) -> Div {
        let page = (28.0, 40.0);
        let (left, right) = if rtl { (2, 1) } else { (1, 2) };
        let pages = div().flex().flex_row().gap(px(2.0));
        let pages = pages.child(self.page_drawing(0, Some(left), page, 0.0)).child(self.page_drawing(
            1,
            Some(right),
            page,
            0.0,
        ));
        let arrow = div().text_size(px(11.0)).line_height(px(12.0)).text_color(theme::text_dim()).child(if rtl {
            "←"
        } else {
            "→"
        });
        let (w, h) = moving::DRAWING;
        div()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(2.0))
            .child(pages)
            .child(arrow)
    }

    /// A book one page at a time, two at a time, or pages one under another.
    fn view_drawing(&self, view: FirstView) -> Div {
        let (w, h) = moving::DRAWING;
        let frame = div().flex_none().w(px(w)).h(px(h)).flex().items_center().justify_center().gap(px(2.0));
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
                    .gap(px(2.0))
                    .children((0..3).map(|k| self.page_drawing(k % 2, None, (44.0, 16.0), 0.0)));
                let arrow = div().text_size(px(12.0)).text_color(theme::text_dim()).child("↓");
                frame.child(strips).child(arrow)
            }
        }
    }

    /// A wide page as it is, or cut into its two halves.
    fn split_drawing(&self, on: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let frame = div().flex_none().w(px(w)).h(px(h)).flex().items_center().justify_center().gap(px(3.0));
        if !on {
            return frame.child(self.page_drawing(0, None, (72.0, 48.0), 0.0));
        }
        let half = |left: bool| {
            let whole = div()
                .absolute()
                .top_0()
                .left(px(if left { 0.0 } else { -34.0 }))
                .w(px(68.0))
                .h(px(48.0))
                .overflow_hidden()
                .children(self.over_all(0));
            div().relative().flex_none().w(px(34.0)).h(px(48.0)).rounded(px(2.0)).overflow_hidden().child(whole)
        };
        frame.child(half(true)).child(half(false))
    }

    /// The search box with a word in it, and the AI picture whose prompt has it found or not.
    fn prompt_drawing(&self, on: bool) -> Div {
        let (w, h) = moving::DRAWING;
        let words = div().text_size(px(8.0)).line_height(px(10.0)).text_color(theme::text()).child("fox");
        let field = div().flex().flex_row().items_center().gap(px(3.0)).h(px(14.0)).px(px(4.0)).rounded(px(7.0));
        let field = field
            .border_1()
            .border_color(theme::line())
            .bg(theme::raised())
            .child(icon(Icon::Search, 8.0, theme::text_faint()))
            .child(words);
        let found = div().flex_1().flex().items_center().justify_center();
        let found = if on {
            let tile =
                div().relative().w(px(44.0)).h(px(30.0)).rounded(px(3.0)).overflow_hidden().children(self.over_all(0));
            let prompt = div().absolute().left_0().bottom_0().w_full().px(px(2.0)).bg(gpui::rgba(0x000000a0));
            let prompt =
                prompt.text_size(px(6.0)).line_height(px(8.0)).text_color(gpui::white()).child("a fox in the snow");
            found.child(tile.child(prompt))
        } else {
            found.child(div().text_size(px(10.0)).text_color(theme::text_faint()).child("0"))
        };
        div().flex_none().w(px(w)).h(px(h)).flex().flex_col().gap(px(3.0)).child(field).child(found)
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
            let place = div().absolute().left(px(x)).top(px(y)).w(px(tw)).h(px(th)).rounded(px(2.5)).overflow_hidden();
            let still = round.is_none() && motion != TileMotion::All;
            let place = place.when(still, |d| d.opacity(0.55));
            if kind == Kind::Book {
                // Not all of them turn at the same time.
                let ahead = if motion == TileMotion::All { f32::from(k) * 0.083 } else { 0.0 };
                let turned = round.map_or(0.0, |r| moving::page_turned((r + ahead).fract()));
                let page = |n: usize, left: bool| {
                    let half = div().absolute().top_0().w(px(tw / 2.0)).h_full().overflow_hidden();
                    let half = if left { half.left_0() } else { half.right_0() };
                    half.children(self.over_all(n % 2))
                };
                let leaf = (turned > 0.0 && turned < 1.0).then(|| {
                    let wide = tw / 2.0 * (1.0 - 2.0 * turned).abs();
                    let from = if turned < 0.5 { tw / 2.0 } else { tw / 2.0 - wide };
                    div().absolute().top_0().left(px(from)).w(px(wide)).h_full().bg(gpui::rgba(0xfafafaff))
                });
                let gutter =
                    div().absolute().top_0().left(px(tw / 2.0 - 0.5)).w(px(1.0)).h_full().bg(gpui::rgba(0x00000060));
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
                img(p)
                    .absolute()
                    .top_0()
                    .left(px(-far * tw))
                    .w(px(tw * 2.0))
                    .h_full()
                    .object_fit(gpui::ObjectFit::Cover)
            });
            place.children(picture)
        });
        let frame_div = div().relative().flex_none().w(px(w)).h(px(h)).children(tiles);
        frame_div.when(motion == TileMotion::Pointed, |d| d.child(moving::pointer(frame)))
    }

    /// A long video, the picture with its seek bar, and the parts of it that `of` picks, which come
    /// down one after another to play as one.
    fn scenes_drawing(&self, of: ScenesOf, frame: u32) -> Div {
        let (w, h) = moving::DRAWING;
        let parts = moving::scenes_drawing(of, frame).absolute().top_0().left_0();
        let veil = div().absolute().top_0().left_0().size_full().bg(gpui::rgba(0x00000050));
        let frame_div = div().relative().flex_none().w(px(w)).h(px(h)).rounded(px(4.0)).overflow_hidden();
        frame_div.children(self.over_all(0)).child(veil).child(parts)
    }
}

/// The name of one setting of a group, for its heading.
fn of_group(group: &'static str, name: &'static str) -> String {
    format!("{} · {}", t(group), t(name))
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
                    this.viewer.toggle_crop(&mut this.base, cx);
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
                    this.viewer.toggle_split_wide(&mut this.base, cx);
                }
            },
        );
        let sharp = self.samples.sharp_cards("settings-sharp-books", settings.sharp_books, true, cx);
        div()
            .child(heading(t("settings.direction")).pt_0())
            .child(direction)
            .child(heading(t("settings.first-view")))
            .child(view)
            .child(heading(of_group("settings.all-books", "settings.crop-others")))
            .child(crop)
            .child(heading(of_group("settings.all-books", "book.split")))
            .child(split)
            .child(heading(of_group("settings.all-books", "fit.sharp")))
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
        let pair =
            |name: &'static str, cards: Div| div().child(heading(of_group("settings.organize", name))).child(cards);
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
