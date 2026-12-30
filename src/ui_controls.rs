//! The glass controls floating over a pane. They are the player bar with its
//! seek bar, stars, volume and buttons, the view settings of the top bar, and
//! the slider the seek bar and volume share.

use crate::app::WheelOver;
use crate::i18n;
use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnimationExt, AnyElement, Bounds, Context, HoverListenerMode, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    SharedString, canvas, div, img, prelude::*, px,
};

use crate::app::{PaneMenu, Rosier};
use crate::assets::Icon;
use crate::i18n::clock;
use crate::i18n::{t, tf};
use crate::mpv::TrackKind;
use crate::pane::MAX_VOLUME;
use crate::theme;
use crate::ui::{DrawnAs as _, FloatsOver as _, icon};

pub(crate) const PILL_H: f32 = 48.0;

/// Colors for `slider`.
#[derive(Clone, Copy)]
pub(crate) struct SliderStyle {
    pub track: gpui::Rgba,
    pub fill: gpui::Rgba,
    pub knob: gpui::Rgba,
    pub knob_rim: gpui::Rgba,
}

impl SliderStyle {
    /// White on glass, for the player controls.
    pub fn on_glass() -> Self {
        SliderStyle {
            track: gpui::rgba(0xffffff40),
            fill: gpui::rgba(0xffffffff),
            knob: gpui::rgba(0xffffffff),
            knob_rim: gpui::rgba(0x00000000),
        }
    }
    /// Accent on chrome, for toolbars.
    pub fn on_chrome() -> Self {
        SliderStyle {
            track: theme::raised_hover(),
            fill: theme::accent(),
            knob: theme::knob(),
            knob_rim: theme::knob_rim(),
        }
    }
}

/// Top and width of the glass controls in a `w`x`h` pane. The width is a
/// video's, as a picture's bar fits its buttons.
///
/// They are fixed to the bottom of the pane and must not follow the media when
/// the user zooms or pans.
fn pill_geometry(w: f32, h: f32) -> (f32, f32) {
    let pill_w = (w - 24.0).clamp(120.0, 840.0);
    let top = (h - PILL_H - 16.0).max(8.0);
    (top, pill_w)
}

/// Width of the frame shown over the seek bar.
const PREVIEW_W: f32 = 168.0;

/// The ridge of `profile` along the bottom of `b`. It is as high over the middle of
/// each stretch as that was watched, and curves from one to the next.
fn ridge_over(profile: &[f32], b: Bounds<Pixels>) -> Option<gpui::Path> {
    let (w, h) = (f32::from(b.size.width) / profile.len() as f32, f32::from(b.size.height));
    let at = |x: f32, v: f32| b.origin + gpui::point(px(x * w), px(h * (1.0 - v)));
    let mut path = gpui::PathBuilder::fill();
    path.move_to(at(0.0, 0.0));
    path.line_to(at(0.0, *profile.first()?));
    for (k, pair) in profile.windows(2).enumerate() {
        path.curve_to(at(k as f32 + 1.0, f32::midpoint(pair[0], pair[1])), at(k as f32 + 0.5, pair[0]));
    }
    let (n, last) = (profile.len() as f32, *profile.last()?);
    path.curve_to(at(n, last), at(n - 0.5, last));
    path.line_to(at(n, 0.0));
    path.close();
    path.build().ok()
}

/// What sits on the seek bar besides the position.
///
/// It is the parts watched most, as a soft ridge just above the bar (see
/// `ridge_over`), and a notch where each chapter starts.
fn seek_marks(profile: Option<Vec<f32>>, chapters: &[f64], dur: f64, ab: Option<(f64, f64)>) -> AnyElement {
    let ridge = profile.map(|p| {
        canvas(
            |_, _, _| (),
            move |b, (), window, _| {
                if let Some(path) = ridge_over(&p, b) {
                    window.paint_path(path, gpui::rgba(0xffffff73));
                }
            },
        )
        .absolute()
        .left_0()
        .bottom(px(14.0))
        .w_full()
        .h(px(9.0))
    });
    let notches = chapters.iter().filter(|&&t| dur > 0.0 && t > 0.0 && t < dur).map(|&t| {
        div()
            .absolute()
            .top(px(8.0))
            .left(gpui::relative((t / dur) as f32))
            .w(px(2.0))
            .h(px(8.0))
            .rounded_full()
            .bg(gpui::rgba(0x000000d0))
    });
    // The A-B loop: its stretch of the track in the accent (the marks to drag
    // go over the track, see ab_marks).
    let at = |t: f64| if dur > 0.0 { (t / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let span = match ab {
        Some((a, b)) if dur > 0.0 => Some(
            div()
                .absolute()
                // Wider than the 4 px track it lies under, so it shows past
                // the played part too.
                .top(px(7.0))
                .left(gpui::relative(at(a)))
                .w(gpui::relative(at(b) - at(a)))
                .h(px(10.0))
                .rounded_full()
                .bg(gpui::rgba(0x588fe4b0)),
        ),
        _ => None,
    };
    div().absolute().top_0().left_0().size_full().children(ridge).children(notches).children(span).into_any_element()
}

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

/// A button of the bar. Its tooltip is there only while the bar is on screen
/// (`shown`), as one left over from a pointer that stopped on a button would
/// float over a faded bar.
fn bar_button(shown: bool, id: SharedString, ic: Icon, size: f32, tip: &'static str) -> gpui::Stateful<gpui::Div> {
    crate::ui::round_button(id, 32.0)
        .when(shown, |d| d.tooltip(crate::ui::tip(t(tip))))
        .hover(|s| s.bg(gpui::rgba(0xffffff24)))
        .child(icon(ic, size, gpui::white()))
}

/// The same for what is on or off, which is lit while it is on.
fn bar_toggle(
    shown: bool,
    id: SharedString,
    ic: Icon,
    on: bool,
    tip: Option<&'static str>,
) -> gpui::Stateful<gpui::Div> {
    crate::ui::round_button(id, 32.0)
        .when_some(tip.filter(|_| shown), |d, tip| d.tooltip(crate::ui::tip(t(tip))))
        .when(on, |d| d.bg(gpui::rgba(0xffffff26)))
        .hover(|s| s.bg(gpui::rgba(0xffffff30)))
        .child(icon(
            ic,
            17.0,
            match on {
                true if matches!(ic, Icon::HeartFill) => theme::heart(),
                true => theme::accent_hover(),
                false => gpui::rgba(0xffffffd0),
            },
        ))
}

impl Rosier {
    /// Five stars on the control bar of pane `ix`. Clicking the nth gives the
    /// shown file n stars, clicking its own rating again takes it away.
    pub(crate) fn star_row(&self, ix: usize, stars: u8, cx: &mut Context<Self>) -> AnyElement {
        let open = self.controls.stars == Some(ix);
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
                if *hovered && this.controls.stars != Some(ix) {
                    this.controls.stars = Some(ix);
                    this.controls.star = None;
                    cx.notify();
                }
            }));
        if !open {
            // At rest: one star, lit with the rating beside it when the file
            // has one.
            return row
                .gap_0p5()
                .child(icon(
                    if stars > 0 { Icon::StarFill } else { Icon::Star },
                    15.0,
                    if stars > 0 { theme::star() } else { gpui::rgba(0xffffffa0) },
                ))
                .children(
                    (stars > 0).then(|| div().text_xs().text_color(gpui::rgba(0xffffffd0)).child(stars.to_string())),
                )
                .into_any_element();
        }
        // Open: the bar grows to both sides to hold all five (it is centred),
        // which leaves the pointer over the middle one. Lit up to the star
        // under the pointer: what a click would give.
        let upto = self.controls.star.unwrap_or(stars);
        let five = div().flex().flex_row().items_center().overflow_hidden().children((1..=5u8).map(|n| {
            let lit = n <= upto;
            crate::ui::round_button(SharedString::from(format!("star-{ix}-{n}")), 22.0)
                .child(icon(
                    if lit { Icon::StarFill } else { Icon::Star },
                    15.0,
                    if lit { theme::star() } else { gpui::rgba(0xffffffa0) },
                ))
                .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.controls.star = Some(n);
                    } else if this.controls.star == Some(n) {
                        this.controls.star = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(i) = this.mark_target(ix) {
                        let now = this.lib.rating(i);
                        this.set_rating(i, if now == n { 0 } else { n }, cx);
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

    /// The floating glass pill of pane `ix`, with transport, the seek bar and
    /// volume (video), and toggles.
    pub(crate) fn glass_controls(&self, ix: usize, w: f32, h: f32, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let is_video = pane.video.is_some();
        // An animated picture has a video's bar, with its frames for the time.
        let moves = is_video || pane.is_animation();
        let has_tracks = has_tracks(pane);
        // What a narrow bar has no room for goes into the "…" menu at its
        // end, so every control can still be reached.
        let (keep_slides, keep_marks) = bar_fits(moves, has_tracks, w - contents_w(self.has_contents(ix)));
        // The bar's parts, in groups: what always stays, and what a pane too
        // narrow for all of it leaves out (first the slideshow's, then
        // favourite and stars).
        let mut core = self.transport(ix, cx);
        let marks = self.mark_buttons(ix, keep_marks, cx);
        let mut slides: Vec<AnyElement> = Vec::new();
        let mut sound: Vec<AnyElement> = Vec::new();
        if is_video {
            core.extend(self.video_time(ix, w, cx));
            core.push(self.speaker(ix, cx));
        } else if moves {
            core.push(self.frame_bar(ix, cx));
            core.push(self.frame_steps(ix, self.bar_visible(ix), cx));
        } else {
            core.push(self.page_number(ix, cx));
            slides.push(self.interval_steps(ix, cx));
        }
        if pane.reel.is_none() {
            slides.push(self.order_button(ix, cx));
        }
        if moves {
            sound.push(self.speed_button(ix, cx));
        } else {
            slides.push(self.fade_button(ix, cx));
        }
        if is_video && has_tracks {
            sound.push(self.tracks_button(ix, cx));
        }

        let mut row_items = core;
        let mut more: Vec<AnyElement> = Vec::new();
        if keep_marks {
            row_items.extend(marks);
        } else {
            more.extend(marks);
            // The "…" menu its button is in gives way to it.
            if let Some(i) = pane.current().filter(|_| self.pane_tags_open(ix)) {
                row_items.push(div().relative().child(self.tag_list(&[i], cx)).into_any_element());
            }
        }
        if keep_slides {
            row_items.extend(slides);
            row_items.extend(sound);
        } else {
            more.extend(slides);
            more.extend(sound);
        }
        let more_open = self.menu_of(ix, PaneMenu::More) && !more.is_empty();
        if !more.is_empty() {
            row_items.push(
                bar_toggle(self.bar_visible(ix), format!("more-{ix}").into(), Icon::More, more_open, Some("tip.more"))
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        this.toggle_menu(ev, ix, PaneMenu::More, cx);
                    }))
                    .into_any_element(),
            );
        }
        let more_menu = more_open.then(|| self.more_menu_el(ix, (w - 16.0).min(320.0), more, cx));
        self.bar_glass(ix, (w, h), moves, row_items, more_menu, cx)
    }

    /// The glass of the bar over pane `ix` with `items` in it, and the menu
    /// that is open above it.
    fn bar_glass(
        &self,
        ix: usize,
        (w, h): (f32, f32),
        moves: bool,
        items: Vec<AnyElement>,
        more_menu: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pane = &self.panes[ix];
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
                if *hovered {
                    this.controls.on_bar = Some(ix);
                    // The bar can come up under a resting pointer, which then
                    // leaves the pane with no move over the bar to say where
                    // it is (gpui 0.3).
                    this.controls.pane = Some(ix);
                } else if this.controls.on_bar == Some(ix) {
                    this.controls.on_bar = None;
                }
                cx.notify();
            }))
            .relative()
            .when(moves, |d| d.w(px(pill_w)))
            .max_w(px(w - 16.0))
            .h(px(PILL_H))
            .when(!self.bar_visible(ix), |d| d.opacity(0.0))
            .child(row)
            .children(self.scene_label(ix, cx))
            .children((self.menu_of(ix, PaneMenu::Tracks) && pane.video.is_some()).then(|| self.track_menu_el(ix, cx)))
            .children((self.menu_of(ix, PaneMenu::Speed) && moves).then(|| self.speed_menu_el(ix, cx)))
            // Over the filmstrip, which is drawn after the bar.
            .children(
                (self.menu_of(ix, PaneMenu::Contents) && !moves)
                    .then(|| gpui::deferred(self.contents_menu_el(ix, w, cx))),
            )
            .children(more_menu);
        // Centred across the area: grows to both sides alike.
        div().absolute().left_0().top(px(pill_top)).w(px(w)).flex().justify_center().child(pill).into_any_element()
    }

    /// Back, play or pause, and on.
    fn transport(&self, ix: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shown = self.bar_visible(ix);
        let playing = self.panes[ix].playing();
        // Read right to left, the left button goes on and the right one back.
        let rtl = self.reads_rtl(ix);
        let (left_tip, right_tip) = if rtl { ("tip.next", "tip.prev") } else { ("tip.prev", "tip.next") };
        vec![
            bar_button(shown, format!("prev-{ix}").into(), Icon::Prev, 16.0, left_tip)
                .on_click(cx.listener(move |this, _, _, cx| this.step_by_hand(ix, this.screen_step(ix, false), cx)))
                .into_any_element(),
            bar_button(
                shown,
                format!("play-{ix}").into(),
                if playing { Icon::Pause } else { Icon::Play },
                18.0,
                "help.play",
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let Some(p) = this.panes.get_mut(ix) else { return };
                p.play_pause();
                cx.notify();
            }))
            .into_any_element(),
            bar_button(shown, format!("next-{ix}").into(), Icon::Next, 16.0, right_tip)
                .on_click(cx.listener(move |this, _, _, cx| this.step_by_hand(ix, this.screen_step(ix, true), cx)))
                .into_any_element(),
        ]
    }

    /// The time of the video in pane `ix`, its seek bar and length, and the A-B loop.
    fn video_time(&self, ix: usize, w: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pane = &self.panes[ix];
        let shown = self.bar_visible(ix);
        let mut out: Vec<AnyElement> = Vec::new();
        let (pos, dur) = pane.bar_time();
        out.push(div().flex_none().w(px(52.0)).text_right().child(clock(pos)).into_any_element());
        out.push(self.seek_bar(ix, cx));
        out.push(div().flex_none().w(px(52.0)).text_color(gpui::rgba(0xffffffb0)).child(clock(dur)).into_any_element());
        // A-B loop, right of the length: on (A and B marks on the seek
        // bar to drag), then off. Lit while on.
        // Scenes are such stretches themselves.
        let on = pane.ab.is_some();
        out.extend(pane.reel.is_none().then(|| {
            text_button(("ab", ix))
                .when(shown, |d| d.tooltip(crate::ui::tip(t("tip.ab"))))
                .text_color(if on { theme::accent_hover() } else { gpui::rgba(0xffffffd0) })
                .child("A-B")
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_ab(ix, cx)))
                .into_any_element()
        }));
        // The speed: a button opening the speeds where there is room
        // (with the sound's controls), else only when it is not normal.
        if pane.speed != 1.0 && !bar_fits(true, has_tracks(pane), w).0 {
            out.push(div().flex_none().text_sm().child(i18n::times(pane.speed)).into_any_element());
        }
        out
    }

    /// The speed of what moves, which opens the speeds.
    fn speed_button(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let shown = self.bar_visible(ix);
        let open = self.menu_of(ix, PaneMenu::Speed);
        text_button(("speed", ix))
            .when(shown, |d| d.tooltip(crate::ui::tip(t("tip.speed"))))
            .when(open, |d| d.bg(gpui::rgba(0xffffff26)))
            .text_color(if pane.speed != 1.0 { theme::accent_hover() } else { gpui::rgba(0xffffffd0) })
            .child(i18n::times(pane.speed))
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                this.toggle_menu(ev, ix, PaneMenu::Speed, cx);
            }))
            .into_any_element()
    }

    /// The page number of pane `ix`. In a book with a table of contents it opens that.
    fn page_number(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.bar_visible(ix);
        if self.has_contents(ix) {
            // The page number opens the table of contents.
            let open = self.menu_of(ix, PaneMenu::Contents);
            return text_button(("contents", ix))
                .drawn_as(|| "contents-button".into())
                .when(shown && !open, |d| d.tooltip(crate::ui::tip(t("tip.contents"))))
                .when(open, |d| d.bg(gpui::rgba(0xffffff26)))
                .gap(px(5.0))
                .text_xs()
                .text_color(gpui::rgba(0xffffffd0))
                .child(icon(Icon::Contents, 14.0, gpui::rgba(0xffffffd0)))
                .child(self.counter(ix))
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    this.toggle_menu(ev, ix, PaneMenu::Contents, cx);
                    if this.menu_of(ix, PaneMenu::Contents) {
                        this.open_contents(ix, cx);
                    }
                }))
                .into_any_element();
        }
        div()
            .flex_none()
            .min_w(px(48.0))
            .px_2()
            .text_color(gpui::rgba(0xffffffd0))
            .child(self.counter(ix))
            .into_any_element()
    }

    /// The seconds a picture stays in the slideshow, with - and + beside them.
    fn interval_steps(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let shown = self.bar_visible(ix);
        let secs = pane.interval.as_secs();
        let step_btn = |id: SharedString, ic: Icon, tip: &'static str| {
            div()
                .id(id)
                .when(shown, |d| d.tooltip(crate::ui::tip(t(tip))))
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
                    if !this.controls.interval_repeated
                        && let Some(p) = this.panes.get_mut(ix)
                    {
                        p.step_interval(dir);
                    }
                    cx.notify();
                }))
                // Held down: keeps stepping (see hold_interval).
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| this.hold_interval(ix, dir, cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.controls.interval = None))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.controls.interval = None))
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
    fn mark_buttons(&self, ix: usize, with_list: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pane = &self.panes[ix];
        let shown = self.bar_visible(ix);
        let fav = pane.current().is_some_and(|i| self.lib.is_favorite(i));
        let mut marks = vec![
            bar_toggle(
                shown,
                format!("fav-{ix}").into(),
                if fav { Icon::HeartFill } else { Icon::Heart },
                fav,
                Some("help.fav"),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(i) = this.mark_target(ix) {
                    this.toggle_favorite(i, cx);
                }
            }))
            .into_any_element(),
        ];
        if let Some(i) = pane.current() {
            marks.push(self.star_row(ix, self.lib.rating(i), cx));
            if let Some(e) = self.lib.entries.get(i).filter(|e| crate::library::kept(e.id)) {
                let (open, on) = (self.pane_tags_open(ix), self.lib.tags.any_on(e.id));
                marks.push(
                    div()
                        .drawn_as(|| format!("tags-{ix}"))
                        .relative()
                        .child(
                            bar_toggle(shown, format!("tags-{ix}").into(), Icon::Tag, open || on, Some("side.tags"))
                                .on_click(cx.listener(move |this, ev, window, cx| {
                                    if !this.click_closed(ev, "tag-list") {
                                        this.open_pane_tags(ix, window, cx);
                                    }
                                })),
                        )
                        .children((open && with_list).then(|| self.tag_list(&[i], cx)))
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
    fn order_button(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let shown = self.bar_visible(ix);
        let (order_icon, order_tip) = match pane.mode(pane.video.is_some()) {
            crate::prefs::PlayOrder::InOrder => (Icon::InOrder, "help.in-order"),
            crate::prefs::PlayOrder::Shuffle => (Icon::Shuffle, "help.shuffle"),
            crate::prefs::PlayOrder::Loop => (Icon::Repeat, "help.order"),
            crate::prefs::PlayOrder::RepeatOne => (Icon::RepeatOne, "help.repeat-one"),
        };
        bar_toggle(shown, format!("shuffle-{ix}").into(), order_icon, false, Some(order_tip))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cycle_play_order(ix, cx);
            }))
            .into_any_element()
    }

    /// Whether one picture fades into the next.
    fn fade_button(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.bar_visible(ix);
        bar_toggle(shown, format!("fade-{ix}").into(), Icon::Fade, self.fade, Some("tip.fade"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.fade ^= true;
                cx.notify();
            }))
            .into_any_element()
    }

    /// Opens the video's sound and subtitle tracks.
    fn tracks_button(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.bar_visible(ix);
        let open = self.menu_of(ix, PaneMenu::Tracks);
        bar_toggle(shown, format!("tracks-{ix}").into(), Icon::Captions, open, Some("tip.tracks"))
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                this.toggle_menu(ev, ix, PaneMenu::Tracks, cx);
            }))
            .into_any_element()
    }

    /// The speaker: a click mutes; resting on it brings up the volume
    /// above it (see volume_column), and the wheel over either turns
    /// it up or down.
    fn speaker(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let shown = self.bar_visible(ix);
        let muted = pane.muted || pane.volume <= 0.0;
        div()
            .id(("speaker", ix))
            .relative()
            .flex_none()
            // Moving over it is not moving over the pane, which would
            // close the volume (see pointer_moved).
            .occlude()
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                // Not under an open menu of the bar, which would cover it.
                let menu = this.pane_menu.is_some_and(|(at, menu)| at == ix && !menu.below_top_bar());
                if *hovered && !menu && this.controls.volume != Some(ix) {
                    this.controls.volume = Some(ix);
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |this, ev, _, cx| this.wheel_volume(ix, ev, cx)))
            .child(
                bar_toggle(
                    shown,
                    format!("mute-{ix}").into(),
                    if muted { Icon::Mute } else { Icon::Volume },
                    false,
                    // The volume above it says what it is; the tip
                    // would cover the seek bar under it.
                    (self.controls.volume != Some(ix)).then_some("help.mute"),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_mute(ix, cx))),
            )
            .children((self.controls.volume == Some(ix)).then(|| self.volume_column(ix, cx)))
            .into_any_element()
    }

    /// The seek bar of video pane `ix`, with what was watched most, the
    /// chapters, and the frame under the pointer while it hovers.
    pub(crate) fn seek_bar(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let (pos, dur) = pane.bar_time();
        // Scenes have a notch where each begins, as chapters do.
        let marks = match &pane.reel {
            Some(playing) => seek_marks(None, &playing.reel.cuts(), dur, None),
            None => seek_marks(pane.current().and_then(|i| self.lib.heat_profile(i)), &pane.chapters, dur, pane.ab),
        };
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let b1 = bounds.clone();
        let at = move |x: Pixels| {
            let b = bounds.get();
            crate::pane::fraction_at(f32::from(x), f32::from(b.origin.x), f32::from(b.size.width))
        };
        let preview = pane.seek_preview.at.filter(|_| dur > 0.0).map(|f| {
            div()
                .absolute()
                .bottom(px(30.0))
                .left(gpui::relative(f))
                .ml(px(-PREVIEW_W / 2.0 - 4.0))
                .p_1()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .rounded(px(theme::RADIUS))
                .bg(gpui::rgba(0x1c1c21f2))
                .border_1()
                .border_color(theme::glass_edge())
                .shadow_lg()
                .children(pane.seek_preview.image.as_ref().map(|(_, image)| {
                    let (w, h) = crate::render_images::size_of(image);
                    img(image.clone()).w(px(PREVIEW_W)).h(px(PREVIEW_W * h / w)).rounded(px(theme::R_SMALL))
                }))
                .child(div().text_xs().text_color(gpui::white()).child(clock(f64::from(f) * dur)))
        });
        div()
            .id(("seek-wrap", ix))
            .relative()
            .flex_grow_1()
            .min_w(px(40.0))
            .mx_1()
            .child(canvas(move |b, _, _| b1.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(self.slider_along(
                format!("seek-{ix}").into(),
                if dur > 0.0 { pos / dur } else { 0.0 },
                // In a loop, what plays starts at A.
                pane.ab.filter(|_| dur > 0.0).map_or(0.0, |(a, _)| a / dur),
                SliderStyle::on_glass(),
                Some(marks),
                false,
                cx,
                move |this, f| this.seek_pane(ix, f),
            ))
            .children(preview)
            .children(match pane.ab_marks() {
                Some((a, b)) if dur > 0.0 => Some(self.ab_marks(ix, (a / dur) as f32, (b / dur) as f32, cx)),
                _ => None,
            })
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if this.controls.slider.as_ref().is_some_and(|h| h.starts_with("ab-")) {
                    return;
                }
                this.hover_seek(ix, Some(at(ev.position.x)), cx);
            }))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.hover_seek(ix, None, cx);
                }
            }))
            // Wheel over the seek bar: 5 s forward (up) or back (down).
            .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
                cx.stop_propagation();
                let n = this.notches(WheelOver::SeekBar(ix), &ev.delta);
                if n != 0 {
                    this.seek_pane_by(ix, 5.0 * f64::from(n));
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// The seek bar of an animation in pane `ix`, over its frames. The wheel over
    /// it steps through them.
    fn frame_bar(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let n = pane.animation().map_or(1, |image| image.frame_count());
        div()
            .id(("frame-wrap", ix))
            .relative()
            .flex_grow_1()
            .min_w(px(40.0))
            .mx_1()
            .child(self.slider_along(
                format!("frames-{ix}").into(),
                pane.frames.at(n) as f64 / (n.max(2) - 1) as f64,
                0.0,
                SliderStyle::on_glass(),
                None,
                false,
                cx,
                move |this, f| {
                    if let Some(p) = this.panes.get_mut(ix) {
                        p.seek_frame(f);
                    }
                },
            ))
            .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
                cx.stop_propagation();
                let n = this.notches(WheelOver::SeekBar(ix), &ev.delta);
                if n != 0
                    && let Some(p) = this.panes.get_mut(ix)
                {
                    p.frame_step(n > 0);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// The number of the frame on screen in pane `ix`, between buttons to the
    /// one before and after it.
    fn frame_steps(&self, ix: usize, shown: bool, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let count = pane.animation().map(|image| image.frame_count());
        let label = count.map_or_else(|| "…".into(), |n| format!("{} / {n}", pane.frames.at(n) + 1));
        let step = |forward: bool| {
            let turn = gpui::Transformation::rotate(gpui::percentage(if forward { 0.0 } else { 0.5 }));
            crate::ui::round_button(
                SharedString::from(format!("frame-{}-{ix}", if forward { "on" } else { "back" })),
                24.0,
            )
            .when(shown, |d| d.tooltip(crate::ui::tip(t("help.frame"))))
            .hover(|s| s.bg(gpui::rgba(0xffffff24)))
            .child(icon(Icon::Chevron, 14.0, gpui::rgba(0xffffffd0)).with_transformation(turn))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(p) = this.panes.get_mut(ix) {
                    p.frame_step(forward);
                }
                cx.notify();
            }))
        };
        crate::ui::control_group()
            .child(step(false))
            // As wide for the first frame as for the last, so nothing moves.
            .child(div().min_w(px(frames_w(count.unwrap_or(1)))).text_center().child(label))
            .child(step(true))
            .into_any_element()
    }

    /// The A-B loop's ends over the seek bar of pane `ix`, at fractions `a` and
    /// `b` of the video. Each is a mark in the accent with its letter above, dragged
    /// along the bar to set where the loop starts and ends.
    fn ab_marks(&self, ix: usize, a: f32, b: f32, cx: &mut Context<Self>) -> AnyElement {
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let b1 = bounds.clone();
        let view = cx.entity().downgrade();
        let id = move |end: bool| SharedString::from(format!("ab-{}-{ix}", if end { "b" } else { "a" }));
        let mark = |end: bool, f: f32| {
            let held = id(end);
            div()
                .id(held.clone())
                .absolute()
                .top(px(-12.0))
                .left(gpui::relative(f))
                .ml(px(-8.0))
                .w(px(16.0))
                .h(px(36.0))
                .flex()
                .flex_col()
                .items_center()
                .cursor_ew_resize()
                .child(
                    div()
                        .h(px(12.0))
                        .text_size(px(11.0))
                        .line_height(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(gpui::white())
                        .child(if end { "B" } else { "A" }),
                )
                .child(div().w(px(4.0)).h(px(18.0)).rounded_full().bg(theme::accent()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        this.controls.slider = Some(held.clone());
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                canvas(
                    move |bb, _, _| b1.set(bb),
                    // Held: followed over the whole window, as a slider is.
                    move |_, _, window, _| {
                        let held = move |this: &Rosier| {
                            this.controls.slider.as_ref().is_some_and(|h| *h == id(false) || *h == id(true))
                        };
                        let b2 = bounds.clone();
                        follow_drag(
                            window,
                            view.clone(),
                            held,
                            move |this, at, cx| {
                                let bb = b2.get();
                                let f = f64::from(crate::pane::fraction_at(
                                    f32::from(at.x),
                                    f32::from(bb.origin.x),
                                    f32::from(bb.size.width),
                                ));
                                let end = this.controls.slider.as_ref() == Some(&id(true));
                                this.drag_ab(ix, end, f, cx);
                            },
                            move |this, cx| this.ab_dropped(ix, cx),
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(mark(false, a))
            .child(mark(true, b))
            .into_any_element()
    }

    /// "LIVE" in the corner of a motion photo, which plays its motion again.
    /// None while the info panel covers the width of a narrow pane.
    pub(crate) fn live_chip(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let playing = self.panes[ix].motion.video.is_some();
        // Clear of the bar along the top, and of the info panel below that.
        let top = if self.panes[ix].rect.1 == 0.0 { 52.0 + theme::GUTTER } else { 16.0 };
        let right = live_right(self.panes[ix].rect.2, self.show_info)?;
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
                if this.panes.get(ix).is_some_and(|p| p.motion.video.is_none()) {
                    this.start_motion(ix, cx);
                }
            }));
        Some(chip.into_any_element())
    }

    /// The volume of video pane `ix`, standing over its speaker button and
    /// touching it, so the pointer goes up onto it without leaving both.
    ///
    /// It is none at the bottom and `MAX_VOLUME` at the top, with a mark at 100
    /// (as recorded, above which it is boosted).
    fn volume_column(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let full = (100.0 / MAX_VOLUME) as f32;
        let mark = div()
            .absolute()
            .left(px(4.0))
            .w(px(16.0))
            .h(px(2.0))
            .bottom(gpui::relative(full))
            .mb(px(-1.0))
            .rounded_full()
            .bg(gpui::rgba(0xffffffa0));
        crate::ui::menu_surface()
            .id(("vol-col", ix))
            .floats_as(|| "volume".into())
            .occlude()
            .absolute()
            .left_0()
            .bottom(px(32.0))
            .w(px(32.0))
            .h(px(140.0))
            .py(px(12.0))
            .flex()
            .justify_center()
            .on_scroll(cx.listener(move |this, ev, _, cx| this.wheel_volume(ix, ev, cx)))
            .child(self.slider_along(
                format!("vol-{ix}").into(),
                self.panes[ix].volume / MAX_VOLUME,
                0.0,
                SliderStyle::on_chrome(),
                Some(mark.into_any_element()),
                true,
                cx,
                move |this, f| {
                    if let Some(p) = this.panes.get_mut(ix) {
                        p.set_volume(f * MAX_VOLUME);
                    }
                },
            ))
            .into_any_element()
    }

    /// Makes the video louder (wheel up) or quieter by 5, for the wheel over
    /// the speaker or its volume.
    fn wheel_volume(&mut self, ix: usize, ev: &gpui::ScrollEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let n = self.notches(WheelOver::Volume(ix), &ev.delta);
        if n != 0 {
            let Some(p) = self.panes.get_mut(ix) else { return };
            p.set_volume(p.volume + 5.0 * f64::from(n));
            cx.notify();
        }
    }

    /// A horizontal slider. `on_set` gets 0..=1 on click and while dragging.
    pub(crate) fn slider(
        &self,
        id: SharedString,
        value: f64,
        style: SliderStyle,
        under: Option<AnyElement>,
        cx: &mut Context<Self>,
        on_set: impl Fn(&mut Self, f64) + Clone + 'static,
    ) -> AnyElement {
        self.slider_along(id, value, 0.0, style, under, false, cx, on_set)
    }

    /// A slider, `vertical` (0 at the bottom) or horizontal (0 at the left),
    /// with `under` drawn beneath its track. It is filled from `from` to `value`.
    #[expect(clippy::too_many_arguments, reason = "each slider sets all of them")]
    fn slider_along(
        &self,
        id: SharedString,
        value: f64,
        from: f64,
        style: SliderStyle,
        under: Option<AnyElement>,
        vertical: bool,
        cx: &mut Context<Self>,
        on_set: impl Fn(&mut Self, f64) + Clone + 'static,
    ) -> AnyElement {
        let value = value.clamp(0.0, 1.0) as f32;
        let from = from.clamp(0.0, 1.0) as f32;
        let filled = gpui::relative((value - from).max(0.0));
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let b1 = bounds.clone();
        let b2 = bounds.clone();
        let set_down = on_set.clone();
        let down_id = id.clone();
        let held_id = id.clone();
        let view = cx.entity().downgrade();
        let frac = move |b: &Rc<Cell<Bounds<Pixels>>>, at: gpui::Point<Pixels>| -> f64 {
            let b = b.get();
            let f = if vertical {
                1.0 - crate::pane::fraction_at(f32::from(at.y), f32::from(b.origin.y), f32::from(b.size.height))
            } else {
                crate::pane::fraction_at(f32::from(at.x), f32::from(b.origin.x), f32::from(b.size.width))
            };
            f64::from(f)
        };
        let track = div().relative().rounded_full().bg(style.track);
        let fill = div().absolute().rounded_full().bg(style.fill);
        let knob = div()
            .absolute()
            .size(px(12.0))
            .rounded_full()
            .bg(style.knob)
            .border_1()
            .border_color(style.knob_rim)
            .shadow_sm();
        let (frame, track, knob) = if vertical {
            (
                div().w(px(24.0)).h_full().justify_center(),
                track.w(px(4.0)).h_full().child(fill.left_0().bottom(gpui::relative(from)).w_full().h(filled)),
                knob.left(px(6.0)).bottom(gpui::relative(value)).mb(px(-6.0)),
            )
        } else {
            (
                div().h(px(24.0)).w_full(),
                track.w_full().h(px(4.0)).child(fill.top_0().left(gpui::relative(from)).h_full().w(filled)),
                knob.left(gpui::relative(value)).ml(px(-6.0)),
            )
        };
        let name = id.clone();
        frame
            .id(id)
            .drawn_as(move || name.to_string())
            .relative()
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                canvas(
                    move |b, _, _| b1.set(b),
                    // Held: the pointer is followed over the whole window, so
                    // a drag that strays off the slider, or past its end to
                    // none or full, still sets it. Listening on every frame,
                    // and asking at each move whether this slider is held,
                    // also catches moves that come before the next frame.
                    move |_, _, window, _| {
                        let held_id = held_id.clone();
                        let bounds = bounds.clone();
                        let on_set = on_set.clone();
                        follow_drag(
                            window,
                            view.clone(),
                            move |this| this.controls.slider.as_ref() == Some(&held_id),
                            move |this, at, _| on_set(this, frac(&bounds, at)),
                            |_, _| {},
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(under)
            .child(track)
            .child(knob)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    set_down(this, frac(&b2, ev.position));
                    this.controls.slider = Some(down_id.clone());
                    this.controls.slider_at = Some(ev.position);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// Seeks video pane `ix` by `secs` (negative goes back).
    pub(crate) fn seek_pane_by(&mut self, ix: usize, secs: f64) {
        if let Some(p) = self.panes.get_mut(ix) {
            p.seek_by(secs);
        }
    }

    /// Seeks video pane `ix` to the fraction `f` of its length.
    pub(crate) fn seek_pane(&mut self, ix: usize, f: f64) {
        if let Some(p) = self.panes.get_mut(ix) {
            p.seek(f);
        }
    }
}

/// How wide "12 / 48" is at most, for `count` frames.
fn frames_w(count: usize) -> f32 {
    20.0 + 14.0 * count.to_string().len() as f32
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
    pane.tracks.iter().filter(|t| t.kind == TrackKind::Audio).count() > 1
        || pane.tracks.iter().any(|t| t.kind == TrackKind::Sub)
}

/// Whether the player bar of `pane` leaves something for its "…" menu.
pub(crate) fn bar_has_more(pane: &crate::pane::Pane) -> bool {
    let moves = pane.video.is_some() || pane.is_animation();
    let contents = pane.book.as_ref().is_some_and(|b| !b.contents().is_empty());
    bar_fits(moves, has_tracks(pane), pane.rect.2 - contents_w(contents)) != (true, true)
}

/// What the mark of a table of contents adds to the page number, if there is one.
fn contents_w(has: bool) -> f32 {
    if has { 20.0 } else { 0.0 }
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

impl Rosier {
    /// The view settings of pane `ix` for the top bar, which are how the
    /// picture fills it, view lock and book view.
    pub(crate) fn view_settings(&self, ix: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(pane) = self.panes.get(ix) else { return Vec::new() };
        let is_video = pane.video.is_some();
        let tb = |id: SharedString, ic: Icon, on: bool, tip: &'static str| {
            crate::ui::button(id).tooltip(crate::ui::tip(t(tip))).child(icon(
                ic,
                16.0,
                if on { theme::accent() } else { theme::text_dim() },
            ))
        };
        let mut v: Vec<AnyElement> = Vec::new();
        v.push(
            tb("top-fit".into(), Icon::Fit, self.menu_of(ix, PaneMenu::Fit), "tip.fit")
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    this.toggle_menu(ev, ix, PaneMenu::Fit, cx);
                }))
                .into_any_element(),
        );
        if !is_video {
            v.push(
                tb("top-lock".into(), Icon::Lock, pane.lock_view, "help.lockview")
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_lock_view(ix, cx)))
                    .into_any_element(),
            );
            let on = pane.layout.is_some() || self.menu_of(ix, PaneMenu::Book);
            v.push(
                tb("top-book".into(), Icon::Book, on, "tip.book")
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        this.toggle_menu(ev, ix, PaneMenu::Book, cx);
                        if this.menu_of(ix, PaneMenu::Book) {
                            this.make_bookmark_thumbs(ix, cx);
                        }
                    }))
                    .into_any_element(),
            );
        }
        v
    }
}

/// Follows a drag held on a slider, an A-B mark or the sidebar's edge over the
/// whole window, so one that strays off it, or past its end, still sets it.
///
/// Listening on every frame, and asking at each move whether it is `held`, also
/// catches moves that come before the next frame. `on_move` gets where the
/// pointer is while the left button is down, and where it was let go. `on_release` runs once when it is
/// let go (a button up, or a move with no button down), after `slider_held` is
/// cleared.
pub(crate) fn follow_drag(
    window: &mut gpui::Window,
    view: gpui::WeakEntity<Rosier>,
    held: impl Fn(&Rosier) -> bool + Clone + 'static,
    on_move: impl Fn(&mut Rosier, gpui::Point<Pixels>, &mut Context<Rosier>) + 'static,
    on_release: impl Fn(&mut Rosier, &mut Context<Rosier>) + Clone + 'static,
) {
    let on_move = std::rc::Rc::new(on_move);
    let (v, held_now, release, moved) = (view.clone(), held.clone(), on_release.clone(), on_move.clone());
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
        if phase != gpui::DispatchPhase::Bubble {
            return;
        }
        let _ = v.update(cx, |this, cx| {
            if !held_now(this) {
                return;
            }
            if ev.pressed_button == Some(MouseButton::Left) {
                this.controls.slider_at = Some(ev.position);
                moved(this, ev.position, cx);
            } else {
                this.let_go_of_slider();
                this.settle_scenes(cx);
                release(this, cx);
            }
            cx.notify();
        });
    });
    window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, _, cx| {
        if phase == gpui::DispatchPhase::Bubble && ev.button == MouseButton::Left {
            let _ = view.update(cx, |this, cx| {
                if held(this) {
                    // The last move may not have been told.
                    if this.controls.slider_at.take().is_some_and(|at| at != ev.position) {
                        on_move(this, ev.position, cx);
                    }
                    this.let_go_of_slider();
                    this.settle_scenes(cx);
                    on_release(this, cx);
                    cx.notify();
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ridge is drawn for any number of stretches, and none without one. The shape
    /// is in the screenshots of the controls.
    #[test]
    fn the_ridge_takes_any_number_of_stretches() {
        let place = Bounds::new(gpui::point(px(100.0), px(50.0)), gpui::size(px(400.0), px(9.0)));
        assert!([1, 2, 100].iter().all(|&n| ridge_over(&vec![0.5; n], place).is_some()));
        assert!(ridge_over(&[], place).is_none());
    }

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
