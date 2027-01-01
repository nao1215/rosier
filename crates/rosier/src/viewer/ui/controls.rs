//! The glass controls floating over a pane. They are the player bar with its
//! seek bar, stars, volume and buttons, the view settings of the top bar, and
//! the slider the seek bar and volume share.

use super::menus::{contents_menu_el, more_menu_el, speed_menu_el, track_menu_el};
use crate::browser::tag_list;
use crate::i18n;
use crate::scene_lists::ui::scene_label;
use crate::viewer::Viewer;
use seek::{frame_bar, seek_bar};
use sound::speaker;

use gpui::{AnimationExt, AnyElement, Context, HoverListenerMode, MouseButton, SharedString, div, prelude::*, px};

use crate::app::{PaneMenu, Rosier};
use crate::assets::Icon;
use crate::features::{On, Stars};
use crate::i18n::clock;
use crate::i18n::{t, tf};
use crate::pane::Pane;
use crate::theme;
use crate::ui::{DrawnAs as _, FloatsOver as _, icon};
use rosier_media::mpv::TrackKind;

mod seek;
mod slider;
mod sound;

use slider::pill_geometry;
pub(crate) use slider::{SliderStyle, slider};

/// How far from the right edge of a pane `w` wide LIVE sits, which is left of
/// the info panel when that shows. None when that leaves no room for it.
fn live_right(w: f32, info: bool) -> Option<f32> {
    if !info {
        return Some(16.0);
    }
    let right = theme::INFO_W + 2.0 * theme::GUTTER;
    (w - right >= LIVE_ROOM).then_some(right)
}

/// The width LIVE takes, in any language, with a gutter.
const LIVE_ROOM: f32 = 80.0;

/// A button of the bar.
fn bar_button(id: SharedString, ic: Icon, size: f32, tip: &'static str) -> gpui::Stateful<gpui::Div> {
    crate::ui::round_button(id, 32.0)
        .tooltip(crate::ui::tip(t(tip)))
        .hover(|s| s.bg(gpui::rgba(0xffffff24)))
        .child(icon(ic, size, gpui::white()))
}

/// The same for what is on or off, which is lit while it is on.
fn bar_toggle(id: SharedString, ic: Icon, on: bool, tip: Option<&'static str>) -> gpui::Stateful<gpui::Div> {
    let button = crate::ui::round_button(id.clone(), 32.0)
        .when_some(tip, |d, tip| d.tooltip(crate::ui::tip(t(tip))))
        .when(on, |d| d.bg(gpui::rgba(0xffffff26)))
        .hover(|s| s.bg(gpui::rgba(0xffffff30)));
    match ic {
        Icon::Heart => button.group(id.clone()).child(crate::ui::heart(on, 17.0, id, gpui::rgba(0xffffffd0))),
        _ => button.child(icon(ic, 17.0, if on { theme::accent_hover() } else { gpui::rgba(0xffffffd0) })),
    }
}

impl crate::viewer::details::Details {
    /// "LIVE" in the corner of a motion photo, which plays its motion again.
    /// None while the info panel covers the width of a narrow pane.
    pub(crate) fn live_chip(&self, pane: &Pane, ix: usize, cx: &mut Context<Rosier>) -> Option<AnyElement> {
        let playing = pane.motion.video.is_some();
        // Clear of the bar along the top, and of the info panel below that.
        let top = if pane.view.rect.1 == 0.0 { 52.0 + theme::GUTTER } else { 16.0 };
        let right = live_right(pane.view.rect.2, self.show_info)?;
        let chip = div()
            .id(("live", ix))
            .floats_as(|| "live".into())
            .absolute()
            .top(px(top))
            .right(px(right))
            .keeps_presses()
            .px_2()
            .py_1()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .rounded_full()
            .bg(theme::scrim())
            .text_xs()
            .text_color(if playing { theme::accent().into() } else { gpui::white() })
            .cursor_pointer()
            .child(icon(Icon::Play, 10.0, if playing { theme::accent().into() } else { gpui::white() }))
            .child(t("motion.live"))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.viewer.panes.get(ix).is_some_and(|p| p.motion.video.is_none()) {
                    // The motion is drawn over the whole picture, not over a part of it.
                    this.viewer.panes[ix].view_mut().reset();
                    this.viewer
                        .sight_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .update_detail(cx);
                    this.viewer
                        .sight_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .mirror_view(cx);
                    this.viewer
                        .opener_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .start_motion(cx);
                }
            }));
        Some(chip.into_any_element())
    }
}

impl crate::viewer::controls::Controls {
    /// Five stars on the control bar of pane `ix`. Clicking the nth gives the
    /// shown file n stars, clicking its own rating again takes it away.
    fn star_row(
        &self,
        on: On<Stars>,
        ix: usize,
        (stars, over): (u8, Option<u8>),
        cx: &mut Context<Rosier>,
    ) -> AnyElement {
        use crate::stars::{Row, after_click, lit};
        use crate::ui::{Backdrop, STAR, star};
        let open = self.stars == Some(ix);
        let row = crate::ui::identified(SharedString::from(format!("stars-{ix}")))
            .occlude()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .px_1()
            .h(px(24.0))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            // Opens under the pointer; moving on to anything else over the
            // pane closes it (see pointer_moved).
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered && this.viewer.controls.stars != Some(ix) {
                    this.viewer.controls.open_stars(ix);
                    this.base.input.stars_mut().leave_row(Row::Pane(ix));
                    cx.notify();
                }
            }));
        if !open {
            // At rest: one star, lit with the rating beside it when the file
            // has one.
            return row
                .gap_0p5()
                .child(star(stars > 0, STAR, Backdrop::Picture))
                .children(
                    (stars > 0).then(|| div().text_xs().text_color(gpui::rgba(0xffffffd0)).child(stars.to_string())),
                )
                .into_any_element();
        }
        // Open: the bar grows to both sides to hold all five (it is centred),
        // which leaves the pointer over the middle one. Lit up to the star
        // under the pointer: what a click would give.
        let upto = lit(stars, over);
        let five = div().flex().flex_row().items_center().overflow_hidden().children((1..=5u8).map(|n| {
            crate::ui::round_button(SharedString::from(format!("star-{ix}-{n}")), 22.0)
                .child(star(n <= upto, STAR, Backdrop::Picture))
                .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.base.input.stars_mut().hover(Row::Pane(ix), n, *hovered);
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(i) = this.viewer.panes.pages(&this.base.lib, ix).and_then(|p| p.mark_target()) {
                        let now = this.base.lib.rating(i);
                        this.browser.set_rating(on, &mut this.base, i, after_click(now, n), cx);
                    }
                }))
        }));
        row.child(five.with_animation(
            SharedString::from(format!("stars-grow-{ix}")),
            gpui::Animation::new(std::time::Duration::from_millis(150)).with_easing(gpui::ease_out_quint()),
            |d, t| d.w(px(22.0 + (5.0 * 22.0 - 22.0) * t)),
        ))
        .into_any_element()
    }
}

/// A button in the player bar that shows text, as A-B and the speed do.
fn text_button(id: impl Into<gpui::ElementId>) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(28.0))
        .min_w(px(40.0))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .text_sm()
        .hover(|s| s.bg(gpui::rgba(0xffffff30)))
}

/// Whether there are tracks to choose from in the video of `pane`.
fn has_tracks(pane: &crate::pane::Pane) -> bool {
    pane.play.tracks.iter().filter(|t| t.kind == TrackKind::Audio).count() > 1
        || pane.play.tracks.iter().any(|t| t.kind == TrackKind::Sub)
}

/// Whether the player bar of `pane` leaves something for its "…" menu.
pub(crate) fn bar_has_more(pane: &crate::pane::Pane) -> bool {
    bar_parts(pane, pane.view.rect.2) != (true, true)
}

/// Which parts of the player bar of `pane` fit it, `w` wide (see `bar_fits`).
fn bar_parts(pane: &crate::pane::Pane, w: f32) -> (bool, bool) {
    // An animated picture has a video's bar, with its frames for the time.
    let moves = pane.play.video.is_some() || pane.is_animation();
    // The mark of a table of contents beside the page number.
    let contents = if pane.reading.has_contents() { 20.0 } else { 0.0 };
    bar_fits(moves, has_tracks(pane), w - contents)
}

/// Which parts of the player bar fit a pane `w` wide, as the slideshow's (and a
/// video's speed and tracks), and favourite and stars. Prev, play, next, the
/// position and a video's speaker always stay.
///
/// A button takes 36 px with its gap, the interval control 124, the stars at
/// rest 44, the tags 36, the speed 44, a video's seek bar at least 120 with its times, and
/// the A-B button 44.
pub(crate) fn bar_fits(is_video: bool, has_tracks: bool, w: f32) -> (bool, bool) {
    let room = w - 24.0;
    let core = if is_video { 16.0 + 108.0 + 104.0 + 120.0 + 36.0 + 44.0 } else { 16.0 + 108.0 + 60.0 };
    let marks = 36.0 + 44.0 + 36.0;
    let slides = if is_video { 72.0 } else { 124.0 + 108.0 };
    let sound = if is_video { 44.0 + if has_tracks { 36.0 } else { 0.0 } } else { 0.0 };
    if core + marks + slides + sound <= room {
        return (true, true);
    }
    // Something goes into the "…" menu: its button takes room too.
    (false, core + marks + MORE_W <= room)
}

/// The "…" button's width in the bar.
const MORE_W: f32 = 36.0;

/// The floating glass pill of pane `ix`, with transport, the seek bar and
/// volume (video), and toggles.
#[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
pub(crate) fn glass_controls(
    viewer: &Viewer,
    lib: &crate::library::Library,
    settings: &crate::prefs::Settings,
    tagging: &crate::tagging::Tagging,
    input: &crate::input::Input,
    pictures: &crate::pictures::Pictures,
    ix: usize,
    (w, h): (f32, f32),
    cx: &mut Context<Rosier>,
) -> AnyElement {
    let pane = &viewer.panes[ix];
    let is_video = pane.play.video.is_some();
    // An animated picture has a video's bar, with its frames for the time.
    let moves = is_video || pane.is_animation();
    let has_tracks = has_tracks(pane);
    // What a narrow bar has no room for goes into the "…" menu at its
    // end, so every control can still be reached.
    let (keep_slides, keep_marks) = bar_parts(pane, w);
    // The bar's parts, in groups: what always stays, and what a pane too
    // narrow for all of it leaves out (first the slideshow's, then
    // favourite and stars).
    let mut core = transport(viewer, lib, ix, cx);
    let marks = mark_buttons(viewer, lib, settings, tagging, input, ix, keep_marks, cx);
    let mut slides: Vec<AnyElement> = Vec::new();
    let mut sound: Vec<AnyElement> = Vec::new();
    if is_video {
        core.extend(video_time(viewer, lib, ix, w, cx));
        core.push(speaker(viewer, ix, cx));
    } else if moves {
        core.push(frame_bar(viewer, ix, cx));
        core.push(viewer.frame_steps(ix, cx));
    } else {
        core.push(page_number(viewer, lib, ix, cx));
        slides.push(interval_steps(viewer, ix, cx));
    }
    if pane.play.reel.is_none() {
        slides.push(order_button(viewer, ix, cx));
    }
    if moves {
        sound.push(speed_button(viewer, ix, cx));
    } else {
        slides.push(fade_button(viewer, ix, cx));
    }
    if is_video && has_tracks {
        sound.push(tracks_button(viewer, ix, cx));
    }

    let mut row_items = core;
    let mut more: Vec<AnyElement> = Vec::new();
    if keep_marks {
        row_items.extend(marks);
    } else {
        more.extend(marks);
        // The "…" menu its button is in gives way to it.
        let open = pane.current().filter(|_| tagging.open_for_pane(ix));
        if let Some((on, i)) = settings.features().tags().zip(open) {
            row_items.push(div().relative().child(tag_list(on, lib, tagging, &[i], cx)).into_any_element());
        }
    }
    if keep_slides {
        row_items.extend(slides);
        row_items.extend(sound);
    } else {
        more.extend(slides);
        more.extend(sound);
    }
    let more_open = viewer.controls.menu_of(ix, PaneMenu::More) && !more.is_empty();
    if !more.is_empty() {
        row_items.push(
            bar_toggle(format!("more-{ix}").into(), Icon::More, more_open, Some("tip.more"))
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    let closed = this.base.input.click_closed(ev, PaneMenu::More.id());
                    this.viewer.controls.toggle_menu(ix, PaneMenu::More, closed);
                    cx.notify();
                }))
                .into_any_element(),
        );
    }
    let more_menu = more_open.then(|| more_menu_el(ix, (w - 16.0).min(320.0), more, cx));
    bar_glass(viewer, lib, settings, pictures, ix, (w, h), (row_items, more_menu), cx)
}

/// The glass of the bar over pane `ix` with `items` in it, and the menu
/// that is open above it.
#[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
fn bar_glass(
    viewer: &Viewer,
    lib: &crate::library::Library,
    settings: &crate::prefs::Settings,
    pictures: &crate::pictures::Pictures,
    ix: usize,
    (w, h): (f32, f32),
    (items, more_menu): (Vec<AnyElement>, Option<AnyElement>),
    cx: &mut Context<Rosier>,
) -> AnyElement {
    let pane = &viewer.panes[ix];
    let moves = pane.play.video.is_some() || pane.is_animation();
    let (pill_top, pill_w) = pill_geometry(w, h);
    let row = div()
        .relative()
        .h_full()
        // A video's bar has its width (the seek bar stretches); a
        // picture's fits its buttons, so it grows when the stars open.
        .when(moves, |d| d.w_full())
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .px_2()
        .text_xs()
        .text_color(gpui::white())
        .children(items);

    let pill = crate::ui::media_glass(pane.blur_under_bars(), crate::ui::GlassShape::Pill)
        .id(("pill", ix))
        .floats_as(|| "pill".into())
        .keeps_presses()
        // The wheel on the seek bar seeks. A little beside it, it went to
        // the next file.
        .when(moves, |d| d.on_scroll(|_, _, cx| cx.stop_propagation()))
        .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
            this.viewer.controls.over_bar(ix, *hovered);
            cx.notify();
        }))
        .relative()
        .when(moves, |d| d.w(px(pill_w)))
        .max_w(px(w - 16.0))
        .h(px(theme::PILL_H))
        .child(row)
        .children(scene_label(viewer, lib, settings, ix, cx))
        .children(
            (viewer.controls.menu_of(ix, PaneMenu::Tracks) && pane.play.video.is_some())
                .then(|| track_menu_el(viewer, ix, cx)),
        )
        .children((viewer.controls.menu_of(ix, PaneMenu::Speed) && moves).then(|| speed_menu_el(viewer, ix, cx)))
        // Over the filmstrip, which is drawn after the bar.
        .children(
            (viewer.controls.menu_of(ix, PaneMenu::Contents) && !moves)
                .then(|| gpui::deferred(contents_menu_el(viewer, lib, pictures, ix, w, cx))),
        )
        .children(more_menu);
    // Centred across the area: grows to both sides alike.
    div().absolute().left_0().top(px(pill_top)).w(px(w)).flex().justify_center().child(pill).into_any_element()
}

/// Back, play or pause, and on.
fn transport(viewer: &Viewer, lib: &crate::library::Library, ix: usize, cx: &mut Context<Rosier>) -> Vec<AnyElement> {
    let playing = viewer.panes[ix].playing();
    // Read right to left, the left button goes on and the right one back.
    let rtl = viewer.panes.pages(lib, ix).is_some_and(|p| p.reads_rtl());
    let (left_tip, right_tip) = if rtl { ("tip.next", "tip.prev") } else { ("tip.prev", "tip.next") };
    vec![
        bar_button(format!("prev-{ix}").into(), Icon::Prev, 16.0, left_tip)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.viewer
                    .stepper_of(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        ix,
                    )
                    .sideways(false, cx);
            }))
            .into_any_element(),
        bar_button(format!("play-{ix}").into(), if playing { Icon::Pause } else { Icon::Play }, 18.0, "help.play")
            .on_click(cx.listener(move |this, _, _, cx| {
                let Some(p) = this.viewer.panes.get_mut(ix) else { return };
                p.play_pause();
                cx.notify();
            }))
            .into_any_element(),
        bar_button(format!("next-{ix}").into(), Icon::Next, 16.0, right_tip)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.viewer
                    .stepper_of(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        ix,
                    )
                    .sideways(true, cx);
            }))
            .into_any_element(),
    ]
}

/// The time of the video in pane `ix`, its seek bar and length, and the A-B loop.
fn video_time(
    viewer: &Viewer,
    lib: &crate::library::Library,
    ix: usize,
    w: f32,
    cx: &mut Context<Rosier>,
) -> Vec<AnyElement> {
    let pane = &viewer.panes[ix];
    let mut out: Vec<AnyElement> = Vec::new();
    let (pos, dur) = pane.play.bar_time();
    out.push(div().flex_none().w(px(52.0)).text_right().child(clock(pos)).into_any_element());
    out.push(seek_bar(viewer, lib, ix, cx));
    out.push(div().flex_none().w(px(52.0)).text_color(gpui::rgba(0xffffffb0)).child(clock(dur)).into_any_element());
    // A-B loop, right of the length: on (A and B marks on the seek
    // bar to drag), then off. Lit while on.
    // Scenes are such stretches themselves.
    let on = pane.play.ab.is_some();
    out.extend(pane.play.reel.is_none().then(|| {
        text_button(("ab", ix))
            .tooltip(crate::ui::tip(t("tip.ab")))
            .text_color(if on { theme::accent_hover() } else { gpui::rgba(0xffffffd0) })
            .child("A-B")
            .on_click(cx.listener(move |this, _, _, cx| {
                this.viewer
                    .film_of(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        &mut this.base.input,
                        ix,
                    )
                    .toggle_ab(cx);
            }))
            .into_any_element()
    }));
    // The speed: a button opening the speeds where there is room
    // (with the sound's controls), else only when it is not normal.
    if pane.play.speed != 1.0 && !bar_parts(pane, w).0 {
        out.push(div().flex_none().text_sm().child(i18n::times(pane.play.speed)).into_any_element());
    }
    out
}

/// The speed of what moves, which opens the speeds.
fn speed_button(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
    let pane = &viewer.panes[ix];
    let open = viewer.controls.menu_of(ix, PaneMenu::Speed);
    text_button(("speed", ix))
        .tooltip(crate::ui::tip(t("tip.speed")))
        .when(open, |d| d.bg(gpui::rgba(0xffffff26)))
        .text_color(if pane.play.speed != 1.0 { theme::accent_hover() } else { gpui::rgba(0xffffffd0) })
        .child(i18n::times(pane.play.speed))
        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
            let closed = this.base.input.click_closed(ev, PaneMenu::Speed.id());
            this.viewer.controls.toggle_menu(ix, PaneMenu::Speed, closed);
            cx.notify();
        }))
        .into_any_element()
}

/// The page number of pane `ix`. In a book with a table of contents it opens that.
fn page_number(viewer: &Viewer, lib: &crate::library::Library, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
    if viewer.panes.get(ix).is_some_and(|p| p.reading.has_contents()) {
        // The page number opens the table of contents.
        let open = viewer.controls.menu_of(ix, PaneMenu::Contents);
        return text_button(("contents", ix))
            .drawn_as(|| "contents-button".into())
            .when(!open, |d| d.tooltip(crate::ui::tip(t("tip.contents"))))
            .when(open, |d| d.bg(gpui::rgba(0xffffff26)))
            .gap(px(5.0))
            .text_xs()
            .text_color(gpui::rgba(0xffffffd0))
            .child(icon(Icon::Contents, 14.0, gpui::rgba(0xffffffd0)))
            .child(viewer.panes[ix].pages(lib).counter())
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                let closed = this.base.input.click_closed(ev, PaneMenu::Contents.id());
                this.viewer.controls.toggle_menu(ix, PaneMenu::Contents, closed);
                cx.notify();
                if this.viewer.controls.menu_of(ix, PaneMenu::Contents) {
                    this.viewer.books.open_contents(&this.viewer.panes, &this.base.lib, ix, cx);
                }
            }))
            .into_any_element();
    }
    div()
        .flex_none()
        .min_w(px(48.0))
        .px_2()
        .text_color(gpui::rgba(0xffffffd0))
        .child(viewer.panes[ix].pages(lib).counter())
        .into_any_element()
}

/// The seconds a picture stays in the slideshow, with - and + beside them.
fn interval_steps(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
    let pane = &viewer.panes[ix];
    let secs = pane.play.interval.as_secs();
    let step_btn = |id: SharedString, ic: Icon, tip: &'static str| {
        div()
            .id(id)
            .tooltip(crate::ui::tip(t(tip)))
            .size(px(24.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(|s| s.bg(gpui::rgba(0xffffff24)))
            .child(icon(ic, 14.0, gpui::rgba(0xffffffd0)))
    };
    let step = |name: &str, ic: Icon, dir: i32| {
        step_btn(format!("{name}-{ix}").into(), ic, "help.interval")
            .on_click(cx.listener(move |this, _, _, cx| {
                // A press that repeated has stepped enough.
                if !this.viewer.controls.interval_repeated
                    && let Some(p) = this.viewer.panes.get_mut(ix)
                {
                    p.play_mut().step_interval(dir);
                }
                cx.notify();
            }))
            // Held down: keeps stepping (see hold_interval).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.viewer.controls.hold_interval(ix, dir, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.viewer.controls.let_go_of_interval();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.viewer.controls.let_go_of_interval();
                }),
            )
    };
    crate::ui::control_group()
        .child(step("slower", Icon::Minus, -1))
        .child(icon(Icon::Timer, 14.0, gpui::rgba(0xffffffb0)))
        .child(div().w(px(36.0)).text_center().child(tf("pane.secs", &[("n", secs.to_string())])))
        .child(step("faster", Icon::Plus, 1))
        .into_any_element()
}

/// The heart, the stars and the tags, whose list opens over their button where
/// `with_list`.
#[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
fn mark_buttons(
    viewer: &Viewer,
    lib: &crate::library::Library,
    settings: &crate::prefs::Settings,
    tagging: &crate::tagging::Tagging,
    input: &crate::input::Input,
    ix: usize,
    with_list: bool,
    cx: &mut Context<Rosier>,
) -> Vec<AnyElement> {
    let pane = &viewer.panes[ix];
    let fav = pane.current().is_some_and(|i| lib.is_favorite(i));
    let features = settings.features();
    let heart = features.favorites().map(|on| {
        bar_toggle(format!("fav-{ix}").into(), Icon::Heart, fav, Some("help.fav"))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(i) = this.viewer.panes.pages(&this.base.lib, ix).and_then(|p| p.mark_target()) {
                    this.marker().toggle_favorite(on, i, cx);
                }
            }))
            .into_any_element()
    });
    let mut marks: Vec<AnyElement> = heart.into_iter().collect();
    if let Some(i) = pane.current() {
        if let Some(on) = features.stars() {
            marks.push(viewer.controls.star_row(
                on,
                ix,
                (lib.rating(i), input.stars().at(crate::stars::Row::Pane(ix))),
                cx,
            ));
        }
        let kept = |e: &&rosier_media::media::Entry| crate::library::kept(e.id);
        if let Some((tags, e)) = features.tags().zip(lib.entries().get(i).filter(kept)) {
            let (open, on) = (tagging.open_for_pane(ix), lib.marks.tags().any_on(e.id));
            marks.push(
                div()
                    .drawn_as(|| format!("tags-{ix}"))
                    .relative()
                    .child(bar_toggle(format!("tags-{ix}").into(), Icon::Tag, open || on, Some("side.tags")).on_click(
                        cx.listener(move |this, ev, window, cx| {
                            if !this.base.input.click_closed(ev, "tag-list") {
                                this.open_pane_tags(tags, ix, window, cx);
                            }
                        }),
                    ))
                    .children((open && with_list).then(|| tag_list(tags, lib, tagging, &[i], cx)))
                    .into_any_element(),
            );
        }
    }
    marks
}

/// The play order, one button through them in turn: in order, shuffled,
/// round and round, and for a video that one again and again. Play
/// starts and stops the pictures.
/// None of the three is "on": its icon says which it is, unlit.
fn order_button(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
    let pane = &viewer.panes[ix];
    let (order_icon, order_tip) = match pane.mode(pane.play.video.is_some()) {
        crate::prefs::PlayOrder::InOrder => (Icon::InOrder, "help.in-order"),
        crate::prefs::PlayOrder::Shuffle => (Icon::Shuffle, "help.shuffle"),
        crate::prefs::PlayOrder::Loop => (Icon::Repeat, "help.order"),
        crate::prefs::PlayOrder::RepeatOne => (Icon::RepeatOne, "help.repeat-one"),
    };
    bar_toggle(format!("shuffle-{ix}").into(), order_icon, false, Some(order_tip))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.viewer
                .stepper_of(
                    &mut this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &this.base.nav,
                    &mut this.base.ingest,
                    &this.base.home,
                    &mut this.base.window,
                    &mut this.base.tagging,
                    ix,
                )
                .cycle_play_order(cx);
        }))
        .into_any_element()
}

/// Whether one picture fades into the next.
fn fade_button(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
    bar_toggle(format!("fade-{ix}").into(), Icon::Fade, viewer.fade, Some("tip.fade"))
        .on_click(cx.listener(|this, _, _, cx| {
            this.viewer.fade ^= true;
            cx.notify();
        }))
        .into_any_element()
}

/// Opens the video's sound and subtitle tracks.
fn tracks_button(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
    let open = viewer.controls.menu_of(ix, PaneMenu::Tracks);
    bar_toggle(format!("tracks-{ix}").into(), Icon::Captions, open, Some("tip.tracks"))
        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
            let closed = this.base.input.click_closed(ev, PaneMenu::Tracks.id());
            this.viewer.controls.toggle_menu(ix, PaneMenu::Tracks, closed);
            cx.notify();
        }))
        .into_any_element()
}

/// The view settings of pane `ix` for the top bar, which are how the
/// picture fills it, view lock and book view.
pub(crate) fn view_settings(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> Vec<AnyElement> {
    let Some(pane) = viewer.panes.get(ix) else { return Vec::new() };
    let is_video = pane.play.video.is_some();
    let tb = |id: SharedString, ic: Icon, on: bool, tip: &'static str| {
        crate::ui::button(id).tooltip(crate::ui::tip(t(tip))).child(icon(
            ic,
            16.0,
            if on { theme::accent() } else { theme::text_dim() },
        ))
    };
    let mut v: Vec<AnyElement> = Vec::new();
    v.push(
        tb("top-fit".into(), Icon::Fit, viewer.controls.menu_of(ix, PaneMenu::Fit), "tip.fit")
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                let closed = this.base.input.click_closed(ev, PaneMenu::Fit.id());
                this.viewer.controls.toggle_menu(ix, PaneMenu::Fit, closed);
                cx.notify();
            }))
            .into_any_element(),
    );
    if !is_video {
        v.push(
            tb("top-lock".into(), Icon::Lock, pane.view.lock_view, "help.lockview")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(p) = this.viewer.panes.get_mut(ix) {
                        p.view_mut().toggle_lock();
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        let on = pane.reading.layout.is_some() || viewer.controls.menu_of(ix, PaneMenu::Book);
        v.push(
            tb("top-book".into(), Icon::Book, on, "tip.book")
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    let closed = this.base.input.click_closed(ev, PaneMenu::Book.id());
                    this.viewer.controls.toggle_menu(ix, PaneMenu::Book, closed);
                    cx.notify();
                    if this.viewer.controls.menu_of(ix, PaneMenu::Book) {
                        crate::viewer::books::Books::make_bookmark_thumbs(
                            &this.viewer.panes,
                            &this.base.lib,
                            &mut this.base.pictures,
                            &this.base.record,
                            ix,
                            cx,
                        );
                    }
                }))
                .into_any_element(),
        );
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A narrower pane drops the slideshow's controls first, then favourite and
    /// stars. Prev, play, next and the position always stay.
    #[test]
    fn a_narrow_bar_leaves_out_parts_in_order() {
        assert_eq!(bar_fits(false, false, 640.0), (true, true));
        assert_eq!(bar_fits(false, false, 400.0), (false, true));
        assert_eq!(bar_fits(false, false, 250.0), (false, false));
        // A video's bar is longer (with the A-B button): at 660 its speed,
        // tracks and slideshow go; at 720 all of it fits.
        assert_eq!(bar_fits(true, true, 660.0), (false, true));
        assert_eq!(bar_fits(true, true, 720.0), (true, true));
        assert_eq!(bar_fits(true, false, 900.0), (true, true));
        assert_eq!(bar_fits(true, false, 464.0), (false, false));
        // The "…" button needs its room too: just wide enough for core and
        // marks without it is not enough with it.
        let core_and_marks = 16.0 + 108.0 + 60.0 + 36.0 + 44.0 + 36.0 + 24.0;
        assert_eq!(bar_fits(false, false, core_and_marks), (false, false));
        assert_eq!(bar_fits(false, false, core_and_marks + MORE_W), (false, true));
    }

    #[test]
    fn live_leaves_a_narrow_pane_to_the_info_panel() {
        assert_eq!(super::live_right(256.0, false), Some(16.0));
        assert_eq!(super::live_right(256.0, true), None);
        assert_eq!(super::live_right(300.0, true), None);
        assert!(super::live_right(640.0, true).is_some_and(|r| r > 260.0 && r < 560.0));
    }
}
