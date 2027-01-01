//! Small building blocks shared by every screen, so glass, buttons and
//! controls look the same everywhere.

use crate::render_images::Drawable;
use gpui::{
    AnyElement, Div, ElementId, MouseButton, SharedString, Stateful, Svg, Window, div, linear_color_stop,
    linear_gradient, prelude::*, px, svg,
};

use crate::assets::Icon;
use crate::i18n::t;
use crate::theme;

pub fn icon(i: Icon, size: f32, color: impl Into<gpui::Hsla>) -> Svg {
    svg().path(i.path()).size(px(size)).flex_none().text_color(color)
}

/// How many units of the desktop, which windows are compared in, one of `window` takes.
///
/// Windows has a scale for each screen, and gpui gives the place of a window in units of its
/// own. Elsewhere one scale is for all.
pub fn desk_scale(window: &Window) -> f32 {
    if cfg!(windows) { window.scale_factor() } else { 1.0 }
}

/// `b` of a window with the `desk_scale` `scale`, on the desktop.
pub fn on_desk(b: gpui::Bounds<gpui::Pixels>, scale: f32) -> gpui::Bounds<gpui::Pixels> {
    gpui::Bounds { origin: b.origin * scale, size: b.size.map(|n| n * scale) }
}

/// Names an element for the UI tests, which find where it was last drawn
/// with `drawn_bounds`. Outside tests it does nothing.
pub trait DrawnAs: ParentElement + Styled + Sized {
    fn drawn_as(self, name: impl FnOnce() -> String) -> Self;
    /// `drawn_as` for what floats over something else, placed `absolute`.
    /// The UI tests press every one of them and look at what is under it.
    fn floats_as(self, name: impl FnOnce() -> String) -> Self;
}

#[cfg(test)]
thread_local! {
    static DRAWN: std::cell::RefCell<std::collections::HashMap<String, gpui::Bounds<gpui::Pixels>>> =
        Default::default();
    static FLOATING: std::cell::RefCell<std::collections::BTreeMap<String, gpui::Bounds<gpui::Pixels>>> =
        Default::default();
}

/// Forgets where everything was drawn, as a new frame starts.
#[cfg(test)]
pub fn forget_drawn() {
    DRAWN.with_borrow_mut(|d| d.clear());
    FLOATING.with_borrow_mut(|d| d.clear());
}

/// What floats in the last frame, by name.
#[cfg(test)]
pub fn floating() -> Vec<(String, gpui::Bounds<gpui::Pixels>)> {
    FLOATING.with_borrow(|d| d.iter().map(|(name, bounds)| (name.clone(), *bounds)).collect())
}

impl<E: ParentElement + Styled + Sized> DrawnAs for E {
    #[cfg(test)]
    fn drawn_as(self, name: impl FnOnce() -> String) -> Self {
        let name = name();
        self.relative().child(
            gpui::canvas(move |bounds, _, _| DRAWN.with_borrow_mut(|d| d.insert(name, bounds)), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
    }

    #[cfg(not(test))]
    fn drawn_as(self, _: impl FnOnce() -> String) -> Self {
        self
    }

    #[cfg(test)]
    fn floats_as(self, name: impl FnOnce() -> String) -> Self {
        let name = name();
        self.child(
            gpui::canvas(move |bounds, _, _| FLOATING.with_borrow_mut(|d| d.insert(name, bounds)), |_, _, _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
    }

    #[cfg(not(test))]
    fn floats_as(self, _: impl FnOnce() -> String) -> Self {
        self
    }
}

/// Everything the last frame drew with `drawn_as`, by name.
#[cfg(test)]
pub fn drawn() -> Vec<(String, gpui::Bounds<gpui::Pixels>)> {
    let mut all: Vec<_> = DRAWN.with_borrow(|d| d.iter().map(|(name, bounds)| (name.clone(), *bounds)).collect());
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// Where the last frame drew the element named `name` with `drawn_as`.
#[cfg(test)]
pub fn drawn_bounds(name: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    DRAWN.with_borrow(|d| d.get(name).copied())
}

/// What `build` makes, over the whole of its parent, while the pointer is there.
///
/// What a tile shows on hover alone was laid out for each of a hundred tiles in
/// every frame, most of the time a screen of moving videos took to draw.
pub fn under_pointer(build: impl FnOnce() -> AnyElement + 'static) -> gpui::Canvas<Option<AnyElement>> {
    let made = move |bounds: gpui::Bounds<gpui::Pixels>, window: &mut Window, cx: &mut gpui::App| {
        bounds.contains(&window.mouse_position()).then(|| {
            let mut made = build();
            made.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
            made
        })
    };
    let draw =
        |bounds: gpui::Bounds<gpui::Pixels>, made: Option<AnyElement>, window: &mut Window, cx: &mut gpui::App| {
            let is_there = made.is_some();
            window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, window, _| {
                if phase == gpui::DispatchPhase::Capture && bounds.contains(&ev.position) != is_there {
                    window.refresh();
                }
            });
            if let Some(mut made) = made {
                made.paint(window, cx);
            }
        };
    gpui::canvas(made, draw).absolute().top_0().left_0().size_full()
}

/// Buttons that go together on the glass of the controls, on one dark rounded
/// ground.
pub fn control_group() -> Div {
    div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap_1()
        .px_1()
        .h(px(30.0))
        .rounded_full()
        .bg(gpui::rgba(0xffffff12))
}

/// A row of a menu to click, without what it says.
pub fn menu_item(id: impl Into<ElementId>) -> Stateful<Div> {
    identified(id)
        .h(px(theme::ROW_H))
        .px_2()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .rounded(px(theme::R_SMALL))
        .text_sm()
        .cursor_pointer()
        .hover(|s| s.bg(theme::raised_hover()))
}

/// An element of no size that has `listen` add its mouse listeners to the whole
/// window in every frame.
pub fn on_window(listen: impl FnOnce(&mut Window) + 'static) -> gpui::Canvas<()> {
    gpui::canvas(|_, _, _| {}, move |_, _, window, _| listen(window)).absolute().size_0()
}

/// A picture or video frame `w` by `h`, absolutely placed by the caller.
///
/// With `fill` it is drawn over the whole box whatever its shape (the Stretch
/// fit). Otherwise it keeps its proportions in it. Of an animation it draws the
/// frame `at`. When that is None gpui plays it, by an element id named after the
/// image, and a new image starts from its first frame.
pub fn media(frame: &Drawable, w: f32, h: f32, fill: bool, at: Option<usize>, gray: bool) -> Div {
    // A pixel over every side, cut off by the box: the GPU samples a scaled
    // sprite's outermost texels together with its neighbour in the texture
    // atlas, which drew a line of another picture's colour along the edge
    // (which neighbour depended on what loaded first, the filmstrip's
    // thumbnails included).
    //
    // Magnified, the blend reaches half a texel in, so the overscan grows
    // with the scale: drawn `w + 2p` wide over `n` texels, half a texel is
    // `(w + 2p) / 2n`, which `p = w / 2(n - 1)` covers.
    let size = frame.size(0);
    let pad = |shown: f32, texels: i32| {
        let n = texels.max(2) as f32;
        (shown / (2.0 * (n - 1.0))).ceil().max(1.0)
    };
    let (pw, ph) = (pad(w, i32::from(size.width)), pad(h, i32::from(size.height)));
    let object_fit = if fill { gpui::ObjectFit::Fill } else { gpui::ObjectFit::Contain };
    let (w2, h2) = (px(w + 2.0 * pw), px(h + 2.0 * ph));
    let image = match at.filter(|&k| k < frame.frame_count()) {
        Some(k) if frame.frame_count() > 1 => {
            let frame = frame.clone();
            let paint = move |bounds: gpui::Bounds<gpui::Pixels>, _, window: &mut gpui::Window, _: &mut gpui::App| {
                let inside = object_fit.get_bounds(bounds, frame.size(k));
                if let Err(e) = window.paint_image(bounds, inside, gpui::Corners::default(), frame.draw(), k, gray) {
                    log::warn!("could not draw frame {k}: {e}");
                }
            };
            gpui::canvas(|_, _, _| (), paint).absolute().left(px(-pw)).top(px(-ph)).w(w2).h(h2).into_any_element()
        }
        _ => {
            let image = gpui::img(frame.clone()).object_fit(object_fit).grayscale(gray);
            let image = image.absolute().left(px(-pw)).top(px(-ph)).w(w2).h(h2);
            if frame.frame_count() > 1 {
                image.id(("anim", frame.id.0)).into_any_element()
            } else {
                image.into_any_element()
            }
        }
    };
    div().absolute().w(px(w)).h(px(h)).overflow_hidden().child(image)
}

/// A floating glass panel with a translucent fill, a bright rim and a soft
/// shadow underneath. The caller adds `glass_sheen` as its first child, so
/// the sheen that fades down from the top edge sits behind the rest.
pub fn glass(radius: f32) -> Div {
    div().relative().rounded(px(radius)).bg(theme::glass_fill()).border_1().border_color(theme::glass_edge()).shadow(
        vec![gpui::BoxShadow {
            color: theme::panel_shadow().into(),
            offset: gpui::point(px(0.0), px(8.0)),
            blur_radius: px(24.0),
            spread_radius: px(0.0),
            inset: false,
        }],
    )
}

/// The sheen layer for a `glass` panel of the same radius.
pub fn glass_sheen(radius: f32) -> Div {
    div().absolute().top_0().left_0().size_full().rounded(px(radius)).bg(linear_gradient(
        180.0,
        linear_color_stop(theme::glass_sheen(), 0.0),
        linear_color_stop(gpui::rgba(0xffffff00), 0.45),
    ))
}

/// What floats over a pane and leaves it its hover, which keeps the bars up. It
/// cannot `occlude` for that reason.
pub trait FloatsOver: InteractiveElement + Sized {
    /// Keeps a press on it from what is under it.
    ///
    /// It went on to the pane there, which took the focus, panned, or with the
    /// right button opened the magnifier. The side buttons go on, as they step
    /// wherever the pointer is.
    fn keeps_presses(self) -> Self {
        self.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
    }
}

impl<E: InteractiveElement> FloatsOver for E {}

/// A `glass` bar that floats over the panes. A press, the wheel or a pinch
/// on it stays on it.
pub fn floating_bar() -> Div {
    glass(theme::R_PANEL)
        .keeps_presses()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_pinch(|_, _, cx| cx.stop_propagation())
        .child(glass_sheen(theme::R_PANEL))
}

/// The dimmed layer over the whole window behind a dialog. Nothing under it
/// hears the pointer or the wheel. The caller adds what a click on it does.
pub fn modal_backdrop(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::modal_dim())
}

/// How far Up and Down scroll what is open over the screen.
const KEY_LINE: f32 = 36.0;

/// How far `key` scrolls a page `height` high, if it is one of those that page
/// through a list. Home and End give an infinite way.
pub fn key_scroll(key: &str, height: f32) -> Option<f32> {
    let page = (height * 0.85).max(KEY_LINE);
    Some(match key {
        "down" | "j" => KEY_LINE,
        "up" | "k" => -KEY_LINE,
        "pagedown" | "space" => page,
        "pageup" => -page,
        "home" => f32::NEG_INFINITY,
        "end" => f32::INFINITY,
        _ => return None,
    })
}

/// Scrolls `handle` down by `by` pixels, as far as it goes.
pub fn scroll_by_key(handle: &gpui::ScrollHandle, by: f32) {
    let max = f32::from(handle.max_offset().y);
    let y = -f32::from(handle.offset().y) + by;
    handle.set_offset(gpui::point(px(0.0), px(-y.clamp(0.0, max))));
}

/// A dialog's card, 432 px wide, with its children in a column. Clicks
/// inside it do not reach the backdrop, so they do not close it.
pub fn dialog_card(id: &'static str) -> Stateful<Div> {
    glass(theme::R_PANEL)
        .id(id)
        .on_click(|_, _, cx| cx.stop_propagation())
        .bg(theme::card())
        .w(px(432.0))
        .p_6()
        .flex()
        .flex_col()
        .gap_4()
        .child(glass_sheen(theme::R_PANEL))
}

/// What the glass is for. The player's bar is fully rounded, and the filmstrip
/// has a panel's radius.
#[derive(Clone, Copy)]
pub enum GlassShape {
    Pill,
    Panel,
}

impl GlassShape {
    fn round<T: Styled>(self, element: T) -> T {
        match self {
            Self::Pill => element.rounded_full(),
            Self::Panel => element.rounded(px(theme::R_PANEL)),
        }
    }
}

/// Media-backed glass, in paint order a fallback, the blurred strip, a smoke
/// tint and the light rim. The caller adds its content after these layers.
pub fn media_glass(blur: Option<Drawable>, shape: GlassShape) -> Div {
    shape
        .round(div())
        .bg(gpui::rgba(0x1c1c22c0))
        .border_1()
        .border_color(gpui::rgba(0xffffff3a))
        .shadow(vec![gpui::BoxShadow {
            color: gpui::rgba(0x00000066).into(),
            offset: gpui::point(px(0.0), px(8.0)),
            blur_radius: px(24.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        // Fill the whole surface; contain would leave a band in the middle.
        .children(blur.map(|g| {
            shape.round(gpui::img(g).absolute().top_0().left_0().size_full()).object_fit(gpui::ObjectFit::Fill)
        }))
        // A little smoke keeps white text readable over bright video.
        .child(shape.round(div().absolute().top_0().left_0().size_full()).bg(gpui::rgba(0x0c0c1038)))
        .child(shape.round(div().absolute().top_0().left_0().size_full()).bg(linear_gradient(
            180.0,
            linear_color_stop(gpui::rgba(0xffffff2a), 0.0),
            linear_color_stop(gpui::rgba(0xffffff00), 0.55),
        )))
}

/// The menu face. Callers supply layout, positioning and input handlers.
pub fn menu_surface() -> Div {
    div().rounded(px(theme::R_MENU)).bg(theme::menu_fill()).border_1().border_color(theme::glass_edge()).shadow_lg()
}

/// An element named `id`, which the UI tests find by that name.
pub fn identified(id: impl Into<ElementId>) -> Stateful<Div> {
    let id = id.into();
    let name = id.clone();
    div().id(id).drawn_as(move || name.to_string())
}

/// The one filled button on a screen, off-white with dark text, the reverse in
/// the light scheme.
pub fn primary_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    identified(id)
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(40.0))
        .px_5()
        .rounded(px(theme::RADIUS))
        .bg(theme::primary())
        .text_color(theme::on_primary())
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|s| s.bg(theme::primary_hover()))
        .child(label.into())
}

/// Quiet glass button for secondary actions.
pub fn button(id: impl Into<ElementId>) -> Stateful<Div> {
    identified(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(theme::CONTROL_H))
        .px_3()
        .rounded(px(theme::RADIUS))
        .text_sm()
        .text_color(theme::text_dim())
        .cursor_pointer()
        .hover(|s| s.bg(theme::raised_hover()).text_color(theme::text()))
}

/// One option in a segmented control. `active` draws it as brighter glass.
pub fn segment(id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
    let base = identified(id)
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(theme::CONTROL_H - 6.0))
        .px_3()
        .rounded(px(theme::R_SMALL))
        .text_xs()
        .cursor_pointer();
    if active {
        base.bg(theme::raised_active())
            .border_1()
            .border_color(theme::glass_edge())
            .text_color(theme::text())
            .font_weight(gpui::FontWeight::MEDIUM)
    } else {
        base.border_1()
            .border_color(gpui::rgba(0x00000000))
            .text_color(theme::text_dim())
            .hover(|s| s.text_color(theme::text()))
    }
}

/// A round button holding one icon, for the controls over a picture. It is a
/// `size` px circle.
pub fn round_button(id: impl Into<ElementId>, size: f32) -> Stateful<Div> {
    identified(id).size(px(size)).flex_none().flex().items_center().justify_center().rounded_full().cursor_pointer()
}

/// Listens over the whole window for files dragged in from outside after a
/// key, and sends their move again as the mouse's.
///
/// gpui takes the pointer to be over nothing from a key until the mouse
/// moves, and does not count such a drag as moving it, so the files dropped
/// were lost.
pub fn files_after_a_key() -> impl gpui::IntoElement {
    on_window(|window| {
        window.on_mouse_event(|ev: &gpui::MouseMoveEvent, phase, window, app| {
            if phase == gpui::DispatchPhase::Capture && app.has_active_drag() && window.last_input_was_keyboard() {
                let ev = ev.clone();
                window.defer(app, move |window, app| {
                    window.dispatch_event(gpui::PlatformInput::MouseMove(ev), app);
                });
            }
        });
    })
}

/// Has the system move the window with the pointer.
pub fn move_window(window: &Window) {
    // gpui's test windows cannot be moved.
    if !cfg!(test) {
        window.start_window_move();
    }
}

/// Has the system make the window as large as the screen, or as it was.
fn zoom_window(window: &Window) {
    // Nor can they be enlarged.
    if !cfg!(test) {
        window.zoom_window();
    }
}

/// Container that groups `segment`s into one glass pill.
pub fn segmented() -> Div {
    div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap_0p5()
        .p(px(2.0))
        .rounded(px(theme::RADIUS))
        .bg(theme::raised())
        .border_1()
        .border_color(theme::line())
}

/// The decorations rosier asks the desktop for. It draws its own title bar on
/// every system, so the window looks the same everywhere instead of wearing
/// each desktop's (KDE's was a light gray strip over the dark window).
///
/// On Linux the desktop is asked to leave the title bar to rosier. An X11
/// session without a compositor, or a Wayland compositor that insists, keeps
/// its own, and rosier then draws none (see `own_titlebar`). macOS and Windows
/// hide theirs through `TitlebarOptions::appears_transparent`.
pub fn decorations() -> gpui::WindowDecorations {
    gpui::WindowDecorations::Client
}

/// The title bar options for the main window. The system's title bar is hidden
/// and rosier's drawn in its place. macOS keeps its traffic lights, set in the
/// middle of rosier's bar.
pub fn titlebar_options() -> gpui::TitlebarOptions {
    gpui::TitlebarOptions {
        title: Some(crate::i18n::t("app.title").into()),
        appears_transparent: true,
        traffic_light_position: Some(gpui::point(px(12.0), px((TITLEBAR_H - 14.0) / 2.0))),
    }
}

/// Whether rosier draws the title bar of `window` now. It always does on macOS
/// and Windows, on Linux when the desktop left it to rosier, and never in full
/// screen.
pub fn own_titlebar(window: &Window) -> bool {
    let left_to_us = cfg!(any(target_os = "macos", target_os = "windows"))
        || matches!(window.window_decorations(), gpui::Decorations::Client { .. });
    left_to_us && !window.is_fullscreen()
}

/// Whether rosier has to provide resize handles. It does only where it took the
/// decorations from a Linux or FreeBSD desktop (macOS and Windows keep their borders).
pub fn own_resize_edges(window: &Window) -> bool {
    cfg!(any(target_os = "linux", target_os = "freebsd")) && own_titlebar(window)
}

/// Height of the title bar rosier draws when the desktop does not.
pub const TITLEBAR_H: f32 = 36.0;

/// Width of each end of the title bar. It has room for four 26 px buttons
/// (help, minimize, maximize, close), and is the same on the left so the name
/// stays in the middle.
const SIDE_W: f32 = 116.0;
/// How much more those for the sidebar and the board take.
const PANELS_W: f32 = 64.0;

type OnClick = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>;

/// rosier's title bar, with `title` (a file's name and place) or rosier's own
/// name, the shortcuts (?), and minimize, maximize and close.
///
/// Drag to move, double-click to maximize, right-click for the window menu. On
/// Windows each part also tells the system what it is, so snapping and the
/// system menu work. On macOS the system's traffic lights take the left end and
/// rosier draws no buttons of its own.
/// Without `on_help` it has no button for the shortcuts.
pub fn titlebar(
    window: &Window,
    over_backdrop: bool,
    title: Option<(String, Option<String>)>,
    search: Option<AnyElement>,
    panels: Option<gpui::Div>,
    on_help: Option<OnClick>,
) -> AnyElement {
    use gpui::WindowControlArea as Area;
    let maximized = window.is_maximized();
    let mac = cfg!(target_os = "macos");
    let side_w = SIDE_W + if panels.is_some() { PANELS_W } else { 0.0 };
    let control = |id: &'static str, ic: Icon, area: Option<Area>| {
        round_button(id, 26.0)
            .when_some(area, |d, a| d.window_control_area(a))
            .hover(|s| s.bg(theme::raised_hover()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(icon(ic, 14.0, theme::text_dim()))
    };
    div()
        .id("titlebar")
        .flex_none()
        .h(px(TITLEBAR_H))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .px_2()
        .bg(if over_backdrop { theme::titlebar_glass() } else { theme::stage() })
        .border_b_1()
        .border_color(theme::line())
        .on_mouse_down(MouseButton::Left, |ev, window, _| {
            if ev.click_count == 2 {
                zoom_window(window);
            } else {
                move_window(window);
            }
        })
        .on_mouse_down(MouseButton::Right, |ev, window, _| window.show_window_menu(ev.position))
        .window_control_area(Area::Drag)
        // As wide as what is on the other side, so the name stays in the middle of the window.
        // It is the first to go in a narrow one.
        .child({
            let search = if search.is_some() { theme::SEARCH_W } else { 0.0 };
            let mut room = div().w(px(side_w + search)).min_w_0();
            room.style().flex_shrink = Some(1000.0);
            room
        })
        // It is cut before it runs under the search box.
        .child(
            div()
                .flex_grow_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .justify_center()
                .px_2()
                .text_sm()
                .text_color(theme::text_dim())
                .map(|d| match title {
                    // A long name is cut before the place in the list.
                    Some((name, place)) => d.child(div().min_w_0().truncate().child(name)).children(
                        place.map(|place| div().flex_none().whitespace_nowrap().child(format!("  —  {place}"))),
                    ),
                    None => d.child(div().drawn_as(|| "tb-name".into()).truncate().child(crate::i18n::t("app.title"))),
                }),
        )
        // The library's search box, left of the buttons. It gives up width
        // first in a narrow window.
        .children(search.map(|s| div().w(px(theme::SEARCH_W)).min_w(px(120.0)).flex_shrink_1().child(s)))
        .child(
            div()
                .w(px(side_w))
                .flex_none()
                .flex()
                .flex_row()
                .justify_end()
                .gap_1()
                .children(panels)
                .children(on_help.map(|on_help| {
                    control("tb-help", Icon::Help, None).tooltip(tip(crate::i18n::t("help.title"))).on_click(on_help)
                }))
                .when(!mac, |d| {
                    d.child(
                        control("tb-min", Icon::Minus, Some(Area::Min))
                            .on_click(|_, window, _| window.minimize_window()),
                    )
                    .child(
                        control("tb-max", if maximized { Icon::Split1 } else { Icon::Fullscreen }, Some(Area::Max))
                            .on_click(|_, window, _| zoom_window(window)),
                    )
                    .child(control("tb-close", Icon::Close, Some(Area::Close)).on_click(|_, _, cx| cx.quit()))
                }),
        )
        .into_any_element()
}

/// Invisible handles along the window's edges and corners for resizing,
/// needed when the app draws its own decorations.
pub fn resize_edges(window: &Window) -> Vec<AnyElement> {
    use gpui::{CursorStyle as C, ResizeEdge as E};
    if window.is_maximized() {
        return Vec::new();
    }
    const T: f32 = 6.0;
    let edge = |id: &'static str, e: E, cursor: C| {
        div().id(id).absolute().cursor(cursor).on_mouse_down(MouseButton::Left, move |_, window, cx| {
            cx.stop_propagation();
            window.start_window_resize(e);
        })
    };
    vec![
        edge("rz-t", E::Top, C::ResizeUpDown).top_0().left(px(T)).right(px(T)).h(px(T)).into_any_element(),
        edge("rz-b", E::Bottom, C::ResizeUpDown).bottom_0().left(px(T)).right(px(T)).h(px(T)).into_any_element(),
        edge("rz-l", E::Left, C::ResizeLeftRight).left_0().top(px(T)).bottom(px(T)).w(px(T)).into_any_element(),
        edge("rz-r", E::Right, C::ResizeLeftRight).right_0().top(px(T)).bottom(px(T)).w(px(T)).into_any_element(),
        edge("rz-tl", E::TopLeft, C::ResizeUpLeftDownRight).top_0().left_0().size(px(T)).into_any_element(),
        edge("rz-tr", E::TopRight, C::ResizeUpRightDownLeft).top_0().right_0().size(px(T)).into_any_element(),
        edge("rz-bl", E::BottomLeft, C::ResizeUpRightDownLeft).bottom_0().left_0().size(px(T)).into_any_element(),
        edge("rz-br", E::BottomRight, C::ResizeUpLeftDownRight).bottom_0().right_0().size(px(T)).into_any_element(),
    ]
}

/// A short label shown when the pointer rests on a button.
struct Tip(SharedString);

impl gpui::Render for Tip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        gpui::div()
            .px_2()
            .py_1()
            .rounded(gpui::px(theme::R_SMALL))
            .bg(theme::card())
            .border_1()
            .border_color(theme::glass_edge())
            .text_xs()
            .text_color(theme::text())
            .child(self.0.clone())
    }
}

/// Shows `text` by the button under the pointer, given to `.tooltip(..)`.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut gpui::Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let text: SharedString = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// A key drawn as a key, on the shortcut sheet and on buttons that a key
/// presses.
pub(crate) fn keycap(k: &str) -> gpui::Div {
    div()
        .flex_none()
        .min_w(px(22.0))
        .h(px(22.0))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(theme::R_SMALL))
        .bg(theme::raised())
        .border_1()
        .border_color(theme::glass_edge())
        .text_xs()
        .text_color(theme::text())
        .child(key_label(k))
}

/// The name of the key rosier's shortcuts use (see `keys::shortcut`). It is the
/// Command sign on macOS, and elsewhere Ctrl as the reader's keyboard prints it
/// (Strg in German).
pub(crate) fn shortcut_key() -> String {
    if cfg!(target_os = "macos") { "⌘".to_string() } else { t("key.ctrl").to_string() }
}

/// Key names as printed on the reader's keyboard (Strg, Entrée, …), and
/// "Wheel" in their language. "Ctrl" stands for the shortcut key.
fn key_label(k: &str) -> String {
    match k {
        "Ctrl" => return shortcut_key(),
        "Wheel" => t("key.wheel"),
        "Click" => t("key.click"),
        "Space" => t("key.space"),
        "Enter" => t("key.enter"),
        "Esc" => t("key.esc"),
        "PgUp" => t("key.pgup"),
        "PgDn" => t("key.pgdn"),
        "Home" => t("key.home"),
        "End" => t("key.end"),
        "Delete" => t("key.delete"),
        other => other,
    }
    .to_string()
}

/// The app icon at `size` px square (twice the size it is drawn, for
/// high-density screens), in BGRA, which gpui takes. It comes from the copy
/// scaled for it ahead (`APP_ICON_SMALL`), once per size.
pub(crate) fn app_icon(size: u32) -> Option<std::sync::Arc<gpui::RenderImage>> {
    use std::sync::{Arc, Mutex};
    static ICONS: Mutex<Vec<(u32, Option<Arc<gpui::RenderImage>>)>> = Mutex::new(Vec::new());
    let mut icons = ICONS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, i)) = icons.iter().find(|(s, _)| *s == size) {
        return i.clone();
    }
    // Pre-scaled: it decodes in microseconds, where shrinking the 1024 px
    // master took longer than a frame on the library's first screen.
    let png = crate::assets::APP_ICON_SMALL.iter().find(|(s, _)| *s == size).map(|(_, b)| *b)?;
    let made = image::load_from_memory(png).ok().map(|icon| {
        let mut rgba = icon.into_rgba8();
        for p in rgba.pixels_mut() {
            p.0.swap(0, 2);
        }
        Arc::new(gpui::RenderImage::new(vec![image::Frame::new(rgba)]))
    });
    icons.push((size, made.clone()));
    made
}

// The stars of the rows of five (see `stars`): the tiles, the bar of the files chosen and the
// player's bar draw theirs with these alone.

/// What a row of stars is drawn over.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Backdrop {
    /// A picture, light or dark: a star that is not lit is a white outline filled dark.
    Picture,
    /// The library's own panels.
    Panel,
}

/// How large a star is.
pub(crate) const STAR: f32 = 15.0;

/// One star, lit yellow or not, `size` large.
pub(crate) fn star(lit: bool, size: f32, over: Backdrop) -> Div {
    let at = |shape: gpui::Svg| shape.absolute().top_0().left_0();
    let (fill, line) = match (lit, over) {
        (true, _) => (theme::star(), theme::star()),
        (false, Backdrop::Picture) => (gpui::rgba(0x00000070), gpui::rgba(0xffffffe0)),
        (false, Backdrop::Panel) => (gpui::rgba(0x00000000), theme::text_dim()),
    };
    div().relative().flex_none().size(px(size)).child(at(icon(Icon::StarFill, size, fill))).child(at(icon(
        Icon::Star,
        size,
        line,
    )))
}

/// A mark of `size` that is `look(now)`, and under the pointer on what has the `group`, what a
/// click leaves: `look(after)`.
fn shows_the_click(
    (now, after): (bool, bool),
    size: f32,
    group: SharedString,
    look: impl Fn(bool) -> gpui::Svg,
) -> Div {
    let at = |lit: bool| div().absolute().top_0().left_0().child(look(lit));
    let mark = div().relative().flex_none().size(px(size));
    if now == after {
        return mark.child(at(now));
    }
    mark.child(at(now).group_hover(group.clone(), |s| s.opacity(0.0)))
        .child(at(after).opacity(0.0).group_hover(group, |s| s.opacity(1.0)))
}

/// The heart of a file, filled red on a favorite and an outline in `outline` on another. Under
/// the pointer on what has the `group`, it is what a click leaves: the other one.
pub(crate) fn heart(favorite: bool, size: f32, group: impl Into<SharedString>, outline: gpui::Rgba) -> Div {
    shows_the_click((favorite, !favorite), size, group.into(), move |fill| {
        if fill { icon(Icon::HeartFill, size, theme::heart()) } else { icon(Icon::Heart, size, outline) }
    })
}

/// The tag that opens the tag list of a file, filled in `lit` while the list is open or the file
/// has a tag, and an outline in `outline` otherwise. Under the pointer on what has the `group`, it
/// is what a click leaves, as the heart is: the list open, or closed again.
pub(crate) fn tag_mark(
    (open, tagged): (bool, bool),
    size: f32,
    group: impl Into<SharedString>,
    (outline, lit): (gpui::Rgba, gpui::Rgba),
) -> Div {
    let after = if open { tagged } else { true };
    shows_the_click((open || tagged, after), size, group.into(), move |on| {
        if on { icon(Icon::TagFill, size, lit) } else { icon(Icon::Tag, size, outline) }
    })
}
