//! The settings window, with its pages in a column on the left. A change takes
//! effect at once, so it has no button to save.
//!
//! What a page sets is how something is at first. The menus over a picture or
//! a book still set it for the one on screen.

use gpui::{AnyElement, Context, Div, ScrollHandle, SharedString, Stateful, Window, div, prelude::*, px};

mod about;
mod moving;
mod pages;
mod password;
mod reset;
mod support;

use crate::app::{Rosier, Screen};
use crate::assets::Icon;
use crate::i18n::t;
use crate::theme;
use crate::ui::{DrawnAs as _, glass, glass_sheen, icon, identified, modal_backdrop, round_button};
use crate::ui_scrollbar::Bar;

pub(crate) use pages::BLUR_SLIDER;
#[cfg(test)]
pub(crate) use password::Change;
#[cfg(test)]
pub(crate) use support::STORE_REVIEW_URL;

/// The window's size, less where rosier's own window is smaller.
const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 600.0;
/// The width of the column of pages with their names, and of the icons alone.
const NAV_W: f32 = 190.0;
const NAV_ICONS_W: f32 = 56.0;
/// A window narrower than this shows the icons alone.
const NARROW_W: f32 = 700.0;
/// Room left around the settings in a small window.
const MARGIN: f32 = 16.0;
/// Radius of the parts that lie in the corners, inside the edge.
const R_INNER: f32 = theme::R_PANEL - 1.0;
const PAD: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    General,
    Viewer,
    Books,
    Library,
    Search,
    Privacy,
    Support,
    About,
}

impl Page {
    pub(crate) const ALL: [Page; 8] = [
        Page::General,
        Page::Viewer,
        Page::Books,
        Page::Library,
        Page::Search,
        Page::Privacy,
        Page::Support,
        Page::About,
    ];

    fn name(self) -> &'static str {
        t(match self {
            Page::General => "settings.general",
            Page::Viewer => "settings.viewer",
            Page::Books => "settings.books",
            Page::Library => "side.library",
            Page::Search => "settings.search",
            Page::Privacy => "settings.privacy",
            Page::Support => "settings.support",
            Page::About => "settings.about",
        })
    }

    /// Its icon, and the two colors the square under it goes between.
    fn look(self) -> (Icon, [u32; 2]) {
        match self {
            Page::General => (Icon::Settings, [0x7d8597, 0x5b6275]),
            Page::Viewer => (Icon::Image, [0xf6b83d, 0xe08a1e]),
            Page::Books => (Icon::Book, [0xffa24a, 0xf0603a]),
            Page::Library => (Icon::Grid, [0x3ecf8e, 0x159a83]),
            Page::Search => (Icon::Search, [0x5aa9ff, 0x2f74e6]),
            Page::Privacy => (Icon::EyeOff, [0x9a7bff, 0x6a4df0]),
            Page::Support => (Icon::Heart, [0xff7fa8, 0xe0356f]),
            Page::About => (Icon::Info, [0x58b7c4, 0x2c6f7f]),
        }
    }
}

/// The settings window while it is open.
pub(crate) struct SettingsWindow {
    pub(crate) page: Page,
    scroll: ScrollHandle,
    /// The list of languages is open.
    pub(crate) languages: bool,
    pub(crate) support: support::Support,
    /// The drawings that move, while the page with them is open.
    pub(crate) moving: Option<moving::Moving>,
    /// The licenses, while they are open from the About page.
    pub(crate) licenses: Option<about::LicenseList>,
    /// The privacy policy is open from the About page.
    pub(crate) policy: bool,
    pub(crate) lock: password::LockPage,
    /// The two pictures the drawings on the Viewer page are made of.
    samples: Vec<std::sync::Arc<gpui::RenderImage>>,
    /// A photo and a drawing, small and enlarged as it is set now, with that.
    sharp: [Option<(bool, std::sync::Arc<gpui::RenderImage>)>; 2],
    /// One as the thumbnails are blurred now, and how.
    blurred: Option<(Option<u32>, std::sync::Arc<gpui::RenderImage>)>,
    /// How the page was before it was put back to how rosier comes.
    undo: Option<reset::Kept>,
}

/// What of the settings a click can take from under the pointer or bring
/// there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Shown(Page, bool, bool, Option<bool>, bool);

impl SettingsWindow {
    fn new() -> Self {
        Self {
            page: Page::General,
            sharp: [None, None],
            blurred: None,
            undo: None,
            samples: [crate::prefs::Background::Mist, crate::prefs::Background::Dunes]
                .into_iter()
                .filter_map(|b| crate::render_images::to_render_image(crate::lock::builtin_small(b)?))
                .collect(),
            scroll: ScrollHandle::new(),
            languages: false,
            support: support::Support::new(),
            moving: None,
            licenses: None,
            policy: false,
            lock: Default::default(),
        }
    }

    pub(crate) fn shown(&self) -> Shown {
        Shown(
            self.page,
            self.languages,
            self.policy,
            self.licenses.as_ref().map(|l| l.text.is_some()),
            self.lock.dialog.is_some(),
        )
    }

    /// Whether something the page shows is still being read, for the screenshot
    /// tests.
    #[cfg(feature = "devtools")]
    pub(crate) fn loading(&self) -> bool {
        self.support.loading || self.lock.loading || self.licenses.as_ref().is_some_and(|l| l.all.is_none())
    }
}

impl Rosier {
    /// Opens the settings, from the library or the player.
    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        let covered = self.settings_window.is_some() || self.confirm_remove.is_some() || self.locked.is_some();
        if covered || self.screen == Screen::Onboarding {
            return;
        }
        self.close_menus();
        self.close_loupe(cx);
        self.show_help = false;
        self.settings_window = Some(SettingsWindow::new());
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.leave_support(cx);
        self.leave_lock_page(cx);
        // The search box of the licenses may have had the keys.
        if let Some(window) = self.settings_window.take() {
            self.keys_back = true;
            crate::render_images::drop_images(window.samples, cx);
            crate::render_images::drop_images(window.sharp.into_iter().flatten().map(|s| s.1).collect(), cx);
            crate::render_images::drop_images(window.blurred.into_iter().map(|b| b.1).collect(), cx);
        }
        cx.notify();
    }

    pub(crate) fn show_settings_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.leave_support(cx);
        self.leave_lock_page(cx);
        let Some(window) = &mut self.settings_window else { return };
        self.keys_back = true;
        window.page = page;
        window.languages = false;
        window.licenses = None;
        window.policy = false;
        window.undo = None;
        window.moving = matches!(page, Page::Library | Page::Viewer).then(|| moving::Moving::start(cx));
        window.scroll.set_offset(gpui::Point::default());
        match page {
            Page::Support => self.load_support(cx),
            Page::Privacy => {
                self.password = crate::lock::read_again(&self.db_path, self.password.take());
                self.load_lock_previews(cx);
                self.check_lock_picture(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Goes one step back, which closes the settings from any of their pages.
    pub(crate) fn settings_back(&mut self, cx: &mut Context<Self>) {
        let Some(window) = &mut self.settings_window else { return };
        if window.lock.dialog.is_some() {
            self.close_password_dialog(cx);
        } else if window.languages {
            window.languages = false;
        } else if window.policy {
            self.show_settings_page(Page::About, cx);
        } else if let Some(licenses) = &mut window.licenses {
            if licenses.text.take().is_none() {
                window.licenses = None;
            }
        } else {
            self.close_settings(cx);
        }
        cx.notify();
    }

    /// Handles a key while the settings are open. They keep every key but full
    /// screen's.
    pub(crate) fn settings_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let Some(settings) = &self.settings_window else { return };
        let scroll = crate::ui::key_scroll(key, settings.view_height());
        if let Some(licenses) = &settings.licenses {
            let search = licenses.search.clone();
            // The box has its own keys, all but the page keys.
            if search.read(cx).is_focused(window) {
                if key.starts_with("page") {
                    licenses.scroll(scroll);
                    cx.notify();
                }
                return;
            }
            if key == "f" && crate::keys::shortcut(&ev.keystroke.modifiers) && licenses.text.is_none() {
                search.update(cx, |s, cx| s.focus(window, cx));
                return;
            }
        }
        match key {
            "escape" if ev.is_held => return,
            "escape" => self.settings_back(cx),
            _ if settings.lock.dialog.is_some() => return,
            "up" | "down" if settings.licenses.is_none() && !settings.policy => {
                if !settings.languages {
                    let at = Page::ALL.iter().position(|p| *p == settings.page).unwrap_or(0);
                    let to = if key == "down" { at + 1 } else { at.saturating_sub(1) };
                    if to != at && to < Page::ALL.len() {
                        self.show_settings_page(Page::ALL[to], cx);
                    }
                }
            }
            _ => match (&settings.licenses, scroll) {
                (Some(licenses), scroll) => licenses.scroll(scroll),
                (None, Some(by)) => crate::ui::scroll_by_key(&settings.scroll, by),
                (None, None) => return,
            },
        }
        cx.notify();
    }

    pub(crate) fn render_settings(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let settings = self.settings_window.as_ref()?;
        let page = settings.page;
        let narrow = f32::from(window.viewport_size().width) < NARROW_W;
        let nav_w = if narrow { NAV_ICONS_W } else { NAV_W };
        // Inside the window's margins, the edge and the line beside the pages.
        let content_w = (f32::from(window.viewport_size().width) - 2.0 * MARGIN).min(WIDTH) - nav_w - 2.0;
        let content = match (page, &settings.licenses) {
            (Page::About, Some(_)) => self.render_licenses(cx),
            (Page::About, None) if settings.policy => self.render_policy(cx),
            (Page::Support, _) => self.render_support(content_w, cx),
            _ => {
                let body = match page {
                    Page::General => self.general_page(cx),
                    Page::Viewer => self.viewer_page(cx),
                    Page::Books => self.books_page(cx),
                    Page::Library => self.library_page(content_w - 2.0 * PAD, cx),
                    Page::Search => self.search_page(cx),
                    Page::Privacy => self.privacy_page(cx),
                    _ => self.about_page(cx),
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.settings_header(page.name().into(), None, cx))
                    .child(self.settings_scrolled(body, cx))
                    .into_any_element()
            }
        };
        let nav = div()
            .id("settings-nav")
            .overflow_y_scroll()
            .w(px(nav_w))
            .flex_none()
            .h_full()
            .pt(px(20.0))
            .px(px(if narrow { 9.0 } else { 10.0 }))
            .rounded_l(px(R_INNER))
            .bg(theme::sunken())
            .border_r_1()
            .border_color(theme::line())
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .flex_none()
                    .h(px(28.0))
                    .mb(px(12.0))
                    .px(px(9.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .when(!narrow, |d| d.child(t("settings.title"))),
            )
            .children(Page::ALL.into_iter().map(|p| {
                nav_row(p, p == page, narrow).on_click(cx.listener(move |this, _, _, cx| {
                    this.show_settings_page(p, cx);
                }))
            }));
        Some(
            modal_backdrop("settings")
                .p(px(MARGIN))
                .overflow_hidden()
                .on_click(cx.listener(|this, _, _, cx| this.close_settings(cx)))
                .child(
                    glass(theme::R_PANEL)
                        .drawn_as(|| "settings-window".into())
                        .id("settings-window")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        // Opaque, as it is read rather than glanced at.
                        .bg(gpui::Rgba { a: 1.0, ..theme::card() })
                        .w_full()
                        .max_w(px(WIDTH))
                        .h_full()
                        .max_h(px(HEIGHT))
                        .flex()
                        .flex_row()
                        .child(glass_sheen(theme::R_PANEL))
                        .child(nav)
                        .child(div().relative().flex_1().min_w_0().h_full().child(content))
                        .children(self.render_password_dialog(window, cx)),
                )
                .into_any_element(),
        )
    }

    /// A page's name and the button that closes the settings. `back` is the id
    /// of the arrow before the name on what a page opened.
    fn settings_header(&self, name: SharedString, back: Option<&'static str>, cx: &mut Context<Self>) -> Div {
        div()
            .flex_none()
            .pt(px(18.0))
            .pb(px(12.0))
            .pl(px(PAD))
            .pr(px(20.0))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .children(back.map(|id| {
                round_button(id, 28.0)
                    .ml(px(-6.0))
                    .hover(|s| s.bg(theme::raised_hover()))
                    .child(
                        icon(Icon::Chevron, 18.0, theme::text_dim())
                            .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.5))),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.settings_back(cx)))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(18.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(name),
            )
            // Not over what is opened from a page.
            .children(back.is_none().then(|| self.reset_button(cx)).flatten())
            .child(self.settings_close(theme::text_dim(), cx))
    }

    /// Keeps the picture beside the blur on the Privacy page as the thumbnails
    /// are.
    pub(crate) fn blur_sample(&mut self, cx: &mut Context<Self>) {
        let blur = self.settings.blur();
        let Some(window) = self.settings_window.as_mut().filter(|w| w.page == Page::Privacy) else { return };
        if window.blurred.as_ref().is_some_and(|b| b.0 == blur) {
            return;
        }
        let picture = crate::lock::builtin_small(crate::prefs::Background::Mist).map(|p| match blur {
            Some(side) => crate::glass::blurred(&p, side, (p.width, p.height)),
            None => p,
        });
        let new = picture.and_then(crate::render_images::to_render_image).map(|p| (blur, p));
        let old = std::mem::replace(&mut window.blurred, new);
        crate::render_images::drop_images(old.into_iter().map(|b| b.1).collect(), cx);
    }

    /// Keeps the pictures beside the switches for enlarging sharply as those
    /// are, on the pages they are on.
    pub(crate) fn sharp_samples(&mut self, cx: &mut Context<Self>) {
        let on = [self.settings.sharp_photos, self.settings.sharp_books];
        let Some(window) = self.settings_window.as_mut() else { return };
        let k = match window.page {
            Page::Viewer => 0,
            Page::Books => 1,
            _ => return,
        };
        if window.sharp[k].as_ref().is_some_and(|s| s.0 == on[k]) {
            return;
        }
        let new = pages::enlarged_sample(k == 1, on[k]).and_then(crate::render_images::to_render_image);
        let old = std::mem::replace(&mut window.sharp[k], new.map(|p| (on[k], p)));
        crate::render_images::drop_images(old.into_iter().map(|s| s.1).collect(), cx);
    }

    fn settings_close(&self, color: gpui::Rgba, cx: &mut Context<Self>) -> Stateful<Div> {
        round_button("settings-close", 28.0)
            .hover(|s| s.bg(theme::raised_hover()))
            .child(icon(Icon::Close, 18.0, color))
            .on_click(cx.listener(|this, _, _, cx| this.close_settings(cx)))
    }

    /// The part of a page that scrolls when the window is too low for it.
    fn settings_scroll(&self) -> Stateful<Div> {
        let area = div().id("settings-scroll").flex_1().min_h_0().overflow_y_scroll();
        match &self.settings_window {
            Some(window) => area.track_scroll(&window.scroll),
            None => area,
        }
    }

    /// `body` with room around it, and a scrollbar once it is too tall.
    fn settings_scrolled(&self, body: Div, cx: &mut Context<Self>) -> Div {
        let area = self.settings_scroll().px(px(PAD)).pb(px(PAD)).child(body);
        let bar = self.settings_window.as_ref().map(|window| {
            let (at, to) = (window.scroll.clone(), window.scroll.clone());
            let measure = move || {
                let seen = f32::from(at.bounds().size.height);
                (seen, seen + f32::from(at.max_offset().y), -f32::from(at.offset().y))
            };
            let scroll_to = move |top: f32| to.set_offset(gpui::point(px(0.0), px(-top)));
            self.scrollbar_for(Bar::Settings, measure, cx, scroll_to).top_0().bottom(px(8.0)).right(px(5.0))
        });
        div().relative().flex_1().min_h_0().flex().flex_col().child(area).children(bar)
    }

    /// The choices of one setting as cards side by side, each with a drawing of
    /// what it does over its name. `now` is marked.
    ///
    /// With `stacked` they are one under another, each with its name beside the
    /// drawing.
    fn cards<T: Copy + PartialEq + 'static, D: IntoElement>(
        &self,
        (id, now): (&'static str, T),
        all: &[(T, &'static str)],
        stacked: bool,
        cx: &mut Context<Self>,
        drawing: impl Fn(T, bool) -> D,
        set: impl Fn(&mut Self, T, &mut Context<Self>) + Copy + 'static,
    ) -> Div {
        let cards = all.iter().enumerate().map(|(k, &(choice, label))| {
            let on = choice == now;
            identified(SharedString::from(format!("{id}-{k}")))
                .min_w_0()
                .flex()
                .items_center()
                .map(|d| {
                    if stacked {
                        d.flex_row().gap(px(14.0)).px(px(12.0))
                    } else {
                        d.flex_1().flex_col().gap(px(6.0)).py(px(8.0)).text_center()
                    }
                })
                .rounded(px(theme::R_MENU))
                .border_2()
                .border_color(if on { theme::text_dim() } else { theme::line() })
                .bg(if on { theme::raised_hover() } else { theme::raised() })
                .text_size(px(13.0))
                .text_color(if on { theme::text() } else { theme::text_dim() })
                .cursor_pointer()
                .hover(|s| s.bg(theme::raised_hover()))
                .child(drawing(choice, on))
                .child(div().drawn_as(|| format!("{id}-{k}-name")).min_w_0().child(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    set(this, choice, cx);
                    cx.notify();
                }))
        });
        div().flex().gap(px(if stacked { 6.0 } else { 10.0 })).when(stacked, |d| d.flex_col()).children(cards)
    }

    /// A switch that `set` turns the other way.
    fn switch(
        &self,
        id: &'static str,
        on: bool,
        cx: &mut Context<Self>,
        set: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        identified(id)
            .flex_none()
            .w(px(38.0))
            .h(px(22.0))
            .p(px(3.0))
            .rounded_full()
            .bg(if on { theme::accent() } else { theme::switch_off() })
            .cursor_pointer()
            .flex()
            .when(on, |d| d.justify_end())
            .child(div().size(px(16.0)).rounded_full().bg(if on { gpui::rgb(0xffffff) } else { theme::switch_knob() }))
            .on_click(cx.listener(move |this, _, _, cx| {
                set(this, cx);
                cx.notify();
            }))
    }
}

impl SettingsWindow {
    /// The height of what the page keys go through.
    fn view_height(&self) -> f32 {
        let bounds = match &self.licenses {
            Some(licenses) => licenses.list().viewport_bounds(),
            None => self.scroll.bounds(),
        };
        f32::from(bounds.size.height)
    }
}

fn nav_row(page: Page, on: bool, narrow: bool) -> Stateful<Div> {
    let (ic, [from, to]) = page.look();
    identified(SharedString::from(format!("settings-{page:?}")))
        .min_h(px(36.0))
        .px(px(if narrow { 7.0 } else { 8.0 }))
        // Room for the longest name in a wide font.
        .when(!narrow, |d| d.pr(px(4.0)))
        .flex()
        .flex_none()
        .flex_row()
        .items_center()
        .gap(px(9.0))
        .rounded(px(9.0))
        .cursor_pointer()
        .text_sm()
        .text_color(if on { theme::text() } else { theme::text_dim() })
        .when(on, |d| d.bg(theme::raised_active()))
        .when(!on, |d| d.hover(|s| s.bg(theme::raised_hover())))
        .child(
            div()
                .size(px(24.0))
                .flex_none()
                .rounded(px(7.0))
                .bg(gpui::linear_gradient(
                    145.0,
                    gpui::linear_color_stop(gpui::rgb(from), 0.0),
                    gpui::linear_color_stop(gpui::rgb(to), 1.0),
                ))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(ic, 15.0, gpui::white())),
        )
        .map(|d| {
            if narrow {
                d.tooltip(crate::ui::tip(page.name()))
            } else {
                d.child(div().min_w_0().truncate().child(page.name()))
            }
        })
}

/// A small heading over a `group`.
fn heading(text: impl Into<SharedString>) -> Div {
    div().px_1().pt(px(12.0)).pb(px(5.0)).text_xs().text_color(theme::text_faint()).child(text.into())
}

/// Rows in one box, with a line between them.
fn group(rows: Vec<Stateful<Div>>) -> Div {
    let last = rows.len().saturating_sub(1);
    let round = px(theme::R_MENU - 1.0);
    div()
        .rounded(px(theme::R_MENU))
        .bg(theme::raised())
        .border_1()
        .border_color(theme::line())
        .flex()
        .flex_col()
        .children(rows.into_iter().enumerate().map(|(k, row)| {
            row.when(k > 0, |d| d.border_t_1().border_color(theme::line()))
                .when(k == 0, |d| d.rounded_t(round))
                .when(k == last, |d| d.rounded_b(round))
        }))
}

/// A row of a `group`, with a name, a line about it and what sets it.
///
/// Where the two do not fit side by side, what sets it goes under the name.
fn row(
    id: &'static str,
    name: impl Into<SharedString>,
    about: Option<SharedString>,
    control: impl IntoElement,
) -> Stateful<Div> {
    identified(id)
        .min_h(px(52.0))
        .px(px(14.0))
        .py_2()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(16.0))
        .gap_y(px(6.0))
        .child(name_and_about(name, about).flex_basis(px(170.0)))
        .child(control)
}

/// A row with a drawing of what its switch does.
fn drawn_row(id: &'static str, ic: Icon, name: impl Into<SharedString>, control: impl IntoElement) -> Stateful<Div> {
    picture_row(id, drawing(ic, (88.0, 42.0), theme::text_dim()), name, control)
}

/// The same with a picture of any kind.
fn picture_row(
    id: &'static str,
    picture: impl IntoElement,
    name: impl Into<SharedString>,
    control: impl IntoElement,
) -> Stateful<Div> {
    identified(id)
        .min_h(px(56.0))
        .px(px(14.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(16.0))
        .child(picture)
        .child(name_and_about(name, None))
        .child(control)
}

/// One of the wide drawings among the icons.
fn drawing(ic: Icon, (w, h): (f32, f32), color: gpui::Rgba) -> gpui::Svg {
    gpui::svg().path(ic.path()).w(px(w)).h(px(h)).flex_none().text_color(color)
}

/// A row that opens something, wherever on it the click lands.
fn link_row(id: &'static str) -> Stateful<Div> {
    identified(id)
        .min_h(px(50.0))
        .px(px(14.0))
        .py(px(5.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .cursor_pointer()
        .hover(|s| s.bg(theme::raised_hover()))
}

fn name_and_about(name: impl Into<SharedString>, about: Option<SharedString>) -> Div {
    div()
        .flex_grow_1()
        .min_w_0()
        .text_sm()
        .line_height(px(21.0))
        .child(name.into())
        .children(about.map(|about| div().text_xs().line_height(px(18.0)).text_color(theme::text_faint()).child(about)))
}
