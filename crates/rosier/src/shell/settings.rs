//! The settings window, with its pages in a column on the left. A change takes
//! effect at once, so it has no button to save.
//!
//! What a page sets is how something is at first. The menus over a picture or
//! a book still set it for the one on screen.

use crate::prefs::Settings;
use gpui::{AnyElement, Context, Div, ScrollHandle, SharedString, Stateful, Window, div, prelude::*, px};

mod about;
mod change;
mod moving;
mod pages;
mod password;
mod reset;
mod support;

use super::Lock;
use crate::app::{Base, Rosier, Screen};
use crate::assets::Icon;
use crate::i18n::t;
use crate::theme;
use crate::ui::{DrawnAs as _, glass, glass_sheen, icon, identified, modal_backdrop, round_button};
use crate::ui_scrollbar::{Bar, Bars};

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
            Page::Support => (Icon::Heart, [0xff8a80, 0xd93a3a]),
            Page::About => (Icon::Info, [0x58b7c4, 0x2c6f7f]),
        }
    }
}

/// The settings window while it is open.
pub(crate) struct SettingsWindow {
    pub(crate) page: Page,
    scroll: ScrollHandle,
    /// The list that is open under a button, by the button's name.
    pub(crate) list: Option<&'static str>,
    pub(crate) support: support::Support,
    /// The drawings that move, while the page with them is open.
    pub(crate) moving: Option<moving::Moving>,
    /// The licenses, while they are open from the About page.
    pub(crate) licenses: Option<about::LicenseList>,
    /// The privacy policy is open from the About page.
    pub(crate) policy: bool,
    pub(crate) lock: password::LockPage,
    samples: pages::Samples,
    /// How the page was before it was put back to how rosier comes.
    undo: Option<reset::Kept>,
}

/// What of the settings a click can take from under the pointer or bring
/// there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Shown(Page, Option<&'static str>, bool, Option<bool>, bool);

impl SettingsWindow {
    fn new() -> Self {
        Self {
            page: Page::General,
            undo: None,
            samples: pages::Samples::new(),
            scroll: ScrollHandle::new(),
            list: None,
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
            self.list,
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

impl SettingsWindow {
    fn show_page(&mut self, page: Page, base: &mut Base, lock: &mut Lock, cx: &mut Context<Rosier>) {
        self.support.leave();
        self.lock.leave();
        base.window.give_keys_back();
        self.page = page;
        self.list = None;
        self.licenses = None;
        self.policy = false;
        self.undo = None;
        self.moving = matches!(page, Page::Library | Page::Viewer).then(|| moving::Moving::start(cx));
        self.scroll.set_offset(gpui::Point::default());
        match page {
            Page::Support => self.support.load(cx),
            Page::Privacy => {
                let db_path = base.saver.db_path();
                lock.read_password_again(db_path);
                self.lock.load_previews(db_path, lock.pick(), cx);
                lock.check_picture(db_path, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Goes one step back. Returns whether that is out of the settings, as from any of their
    /// pages.
    fn back(&mut self, base: &mut Base, lock: &mut Lock, cx: &mut Context<Rosier>) -> bool {
        cx.notify();
        if self.lock.dialog.is_some() {
            self.lock.close_dialog(&mut base.window, cx);
        } else if self.list.is_some() {
            self.list = None;
        } else if self.policy {
            self.show_page(Page::About, base, lock, cx);
        } else if let Some(licenses) = &mut self.licenses {
            if licenses.text.take().is_none() {
                self.licenses = None;
            }
        } else {
            return true;
        }
        false
    }

    /// Handles a key. Returns whether it closes the settings.
    fn key(
        &mut self,
        base: &mut Base,
        lock: &mut Lock,
        ev: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Rosier>,
    ) -> bool {
        let key = ev.keystroke.key.as_str();
        let scroll = crate::ui::key_scroll(key, self.view_height());
        if let Some(licenses) = &self.licenses {
            // The box has its own keys, all but the page keys.
            if licenses.search.read(cx).is_focused(window) {
                if key.starts_with("page") {
                    licenses.scroll(scroll);
                    cx.notify();
                }
                return false;
            }
            if key == "f" && crate::keys::shortcut(&ev.keystroke.modifiers) && licenses.text.is_none() {
                licenses.search.clone().update(cx, |s, cx| s.focus(window, cx));
                return false;
            }
        }
        match key {
            "escape" if ev.is_held => return false,
            "escape" => return self.back(base, lock, cx),
            _ if self.lock.dialog.is_some() => return false,
            "up" | "down" if self.licenses.is_none() && !self.policy => {
                if self.list.is_none() {
                    let at = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
                    let to = if key == "down" { at + 1 } else { at.saturating_sub(1) };
                    if to != at && to < Page::ALL.len() {
                        self.show_page(Page::ALL[to], base, lock, cx);
                    }
                }
            }
            _ => match (&self.licenses, scroll) {
                (Some(licenses), scroll) => licenses.scroll(scroll),
                (None, Some(by)) => crate::ui::scroll_by_key(&self.scroll, by),
                (None, None) => return false,
            },
        }
        cx.notify();
        false
    }

    /// The part of a page that scrolls when the window is too low for it.
    fn scrolls(&self) -> Stateful<Div> {
        div().id("settings-scroll").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll)
    }

    /// `body` with room around it, and a scrollbar once it is too tall.
    fn scrolled(&self, body: Div, bars: &Bars, cx: &mut Context<Rosier>) -> Div {
        let area = self.scrolls().px(px(PAD)).pb(px(PAD)).child(body);
        let (at, to) = (self.scroll.clone(), self.scroll.clone());
        let measure = move || {
            let seen = f32::from(at.bounds().size.height);
            (seen, seen + f32::from(at.max_offset().y), -f32::from(at.offset().y))
        };
        let scroll_to = move |top: f32| to.set_offset(gpui::point(px(0.0), px(-top)));
        let bar = bars.draw(Bar::Settings, measure, cx, scroll_to).top_0().bottom(px(8.0)).right(px(5.0));
        div().relative().flex_1().min_h_0().flex().flex_col().child(area).child(bar)
    }

    /// The height of what the page keys go through.
    fn view_height(&self) -> f32 {
        let bounds = match &self.licenses {
            Some(licenses) => licenses.list().viewport_bounds(),
            None => self.scroll.bounds(),
        };
        f32::from(bounds.size.height)
    }
}

impl super::Shell {
    pub(crate) fn close_settings(&mut self, base: &mut Base, cx: &mut Context<Rosier>) {
        if self.settings_window.take().is_some() {
            // The search box of the licenses may have had the keys.
            base.window.give_keys_back();
        }
        cx.notify();
    }

    pub(crate) fn show_settings_page(&mut self, base: &mut Base, page: Page, cx: &mut Context<Rosier>) {
        if let Some(window) = &mut self.settings_window {
            window.show_page(page, base, &mut self.lock, cx);
        }
    }

    fn settings_back(&mut self, base: &mut Base, cx: &mut Context<Rosier>) {
        if self.settings_window.as_mut().is_some_and(|w| w.back(base, &mut self.lock, cx)) {
            self.close_settings(base, cx);
        }
    }

    /// Handles a key while the settings are open. They keep every key but full
    /// screen's.
    pub(crate) fn settings_key(
        &mut self,
        base: &mut Base,
        ev: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Rosier>,
    ) {
        if self.settings_window.as_mut().is_some_and(|w| w.key(base, &mut self.lock, ev, window, cx)) {
            self.close_settings(base, cx);
        }
    }

    /// Keeps the picture beside the blur on the Privacy page as the thumbnails
    /// are.
    pub(crate) fn blur_sample(&mut self, settings: &Settings) {
        if let Some(window) = self.settings_window.as_mut().filter(|w| w.page == Page::Privacy) {
            window.samples.blur(settings.blur());
        }
    }

    /// Closes the list open under a button.
    fn close_list(&mut self, cx: &mut Context<Rosier>) {
        if let Some(window) = &mut self.settings_window {
            window.list = None;
        }
        cx.notify();
    }

    pub(super) fn lock_page_mut(&mut self) -> Option<&mut password::LockPage> {
        self.settings_window.as_mut().map(|w| &mut w.lock)
    }
}

impl Rosier {
    /// Opens the settings, from the library or the player.
    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        let covered =
            self.shell.settings_window.is_some() || self.shell.confirm_remove.is_some() || self.shell.lock.is_locked();
        if covered || self.base.screen == Screen::Onboarding {
            return;
        }
        self.close_menus();
        self.viewer.magnifier.close(cx);
        self.shell.close_help();
        self.shell.settings_window = Some(SettingsWindow::new());
        cx.notify();
    }

    pub(crate) fn render_settings(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let settings = self.shell.settings_window.as_ref()?;
        let (page, base, bars) = (settings.page, &self.base, &self.shell.bars);
        let reset = settings.reset_button(self.viewer.kept(base), cx);
        let narrow = f32::from(window.viewport_size().width) < NARROW_W;
        let nav_w = if narrow { NAV_ICONS_W } else { NAV_W };
        // Inside the window's margins, the edge and the line beside the pages.
        let content_w = (f32::from(window.viewport_size().width) - 2.0 * MARGIN).min(WIDTH) - nav_w - 2.0;
        let content = match (page, &settings.licenses) {
            (Page::About, Some(licenses)) => licenses.render(bars, cx),
            (Page::About, None) if settings.policy => settings.render_policy(bars, cx),
            (Page::Support, _) => settings.render_support(content_w, cx),
            _ => {
                let body = match page {
                    Page::General => settings.general_page(base, cx),
                    Page::Viewer => settings.viewer_page(&base.settings, cx),
                    Page::Books => pages::books_page(&base.settings, self.viewer.look(), cx),
                    Page::Library => settings.library_page(&base.settings, content_w - 2.0 * PAD, cx),
                    Page::Search => pages::search_page(&base.settings, cx),
                    Page::Privacy => settings.privacy_page(base, &self.shell.lock, cx),
                    _ => about::about_page(cx),
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(header(page.name().into(), None, reset, cx))
                    .child(settings.scrolled(body, bars, cx))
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
                    this.shell.show_settings_page(&mut this.base, p, cx);
                }))
            }));
        Some(
            modal_backdrop("settings")
                .p(px(MARGIN))
                .overflow_hidden()
                .on_click(cx.listener(|this, _, _, cx| this.shell.close_settings(&mut this.base, cx)))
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
                        .children(settings.lock.render_dialog(&self.shell.lock, window, cx)),
                )
                .into_any_element(),
        )
    }
}

/// A page's name and the button that closes the settings. `back` is the id
/// of the arrow before the name on what a page opened, and `reset` the button that puts a page
/// back.
fn header(
    name: SharedString,
    back: Option<&'static str>,
    reset: Option<Stateful<Div>>,
    cx: &mut Context<Rosier>,
) -> Div {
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
                .on_click(cx.listener(|this, _, _, cx| this.shell.settings_back(&mut this.base, cx)))
        }))
        .child(
            div().flex_1().min_w_0().truncate().text_size(px(18.0)).font_weight(gpui::FontWeight::MEDIUM).child(name),
        )
        .children(reset)
        .child(close_button(theme::text_dim(), cx))
}

fn close_button(color: gpui::Rgba, cx: &mut Context<Rosier>) -> Stateful<Div> {
    round_button("settings-close", 28.0)
        .hover(|s| s.bg(theme::raised_hover()))
        .child(icon(Icon::Close, 18.0, color))
        .on_click(cx.listener(|this, _, _, cx| this.shell.close_settings(&mut this.base, cx)))
}

/// The choices of one setting as cards side by side, each with a drawing of
/// what it does over its name. `now` is marked.
///
/// With `stacked` they are one under another, each with its name beside the
/// drawing.
fn cards<T: Copy + PartialEq + 'static, D: IntoElement>(
    (id, now): (&'static str, T),
    all: &[(T, &'static str)],
    stacked: bool,
    cx: &mut Context<Rosier>,
    drawing: impl Fn(T, bool) -> D,
    set: impl Fn(&mut Rosier, T, &mut Context<Rosier>) + Copy + 'static,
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
            .border(px(1.5))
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
    id: &'static str,
    on: bool,
    cx: &mut Context<Rosier>,
    set: impl Fn(&mut Rosier, &mut Context<Rosier>) + 'static,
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
    identified(id)
        .min_h(px(56.0))
        .px(px(14.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(16.0))
        .child(drawing(ic, (88.0, 42.0), theme::text_dim()))
        .child(name_and_about(name, None))
        .child(control)
}

/// A row like `drawn_row` whose drawing has parts of their own colors over the gray, the heart
/// or the stars, which show only while it is `on`.
fn layered_row(
    id: &'static str,
    (ic, colored): (Icon, &[(Icon, gpui::Rgba)]),
    name: impl Into<SharedString>,
    on: bool,
    control: impl IntoElement,
) -> Stateful<Div> {
    let (w, h) = (88.0, 42.0);
    let parts =
        colored.iter().filter(|_| on).map(|&(ic, color)| drawing(ic, (w, h), color).absolute().top_0().left_0());
    let picture = div().relative().flex_none().w(px(w)).h(px(h)).child(drawing(ic, (w, h), theme::text_dim()));
    identified(id)
        .min_h(px(56.0))
        .px(px(14.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(16.0))
        .child(picture.children(parts))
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
