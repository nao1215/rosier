//! The glass controls floating over a pane: the player bar with its seek
//! bar, stars and buttons, the view settings of the top bar, and the slider
//! the seek bar and volume share.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnimationExt, AnyElement, Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, SharedString,
    canvas, div, img, prelude::*, px,
};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::mpv::TrackKind;
use crate::pane::clock;
use crate::theme;
use crate::ui::icon;
use crate::ui_split::notches;

pub(crate) const PILL_H: f32 = 48.0;

/// Colors for `slider`.
#[derive(Clone, Copy)]
pub(crate) struct SliderStyle {
    pub track: gpui::Rgba,
    pub fill: gpui::Rgba,
    pub knob: gpui::Rgba,
}

impl SliderStyle {
    /// White on glass, for the player controls.
    pub fn on_glass() -> Self {
        SliderStyle { track: gpui::rgba(0xffffff40), fill: gpui::rgba(0xffffffff), knob: gpui::rgba(0xffffffff) }
    }
    /// Accent on chrome, for toolbars.
    pub fn on_chrome() -> Self {
        SliderStyle { track: theme::raised_hover(), fill: theme::accent(), knob: gpui::rgba(0xf4f4f8ff) }
    }
}

/// Top and width (a video's; a picture's bar fits its buttons) of the glass
/// controls in a `w`x`h` pane. Fixed to the bottom of the pane: it must not
/// follow the media when the user zooms or pans.
fn pill_geometry(w: f32, h: f32) -> (f32, f32) {
    let pill_w = (w - 24.0).clamp(120.0, 840.0);
    let top = (h - PILL_H - 16.0).max(8.0);
    (top, pill_w)
}

/// Width of the frame shown over the seek bar.
const PREVIEW_W: f32 = 168.0;

/// What sits on the seek bar besides the position: the parts watched most,
/// as a soft ridge just above it (one column per stretch, its height the
/// share of the most watched), and a notch where each chapter starts.
fn seek_marks(profile: Option<Vec<f32>>, chapters: &[f64], dur: f64) -> AnyElement {
    let ridge = profile.map(|p| {
        div()
            .absolute()
            .left_0()
            .bottom(px(14.0))
            .w_full()
            .h(px(9.0))
            .flex()
            .flex_row()
            .items_end()
            .children(p.into_iter().map(|v| div().flex_1().h(px(9.0 * v.max(0.08))).bg(gpui::rgba(0xffffff73))))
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
    div().absolute().top_0().left_0().size_full().children(ridge).children(notches).into_any_element()
}

impl Rosier {
    /// Five stars on the control bar of pane `ix`: clicking the nth gives
    /// the shown file n stars, clicking its own rating again takes it away.
    pub(crate) fn star_row(&self, ix: usize, stars: u8, cx: &mut Context<Self>) -> AnyElement {
        let open = self.stars_open == Some(ix);
        let row = div()
            .id(SharedString::from(format!("stars-{ix}")))
            .occlude()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .px_1()
            .h(px(24.0))
            // Opens under the pointer; moving on to anything else over the
            // pane closes it (see pointer_moved).
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered && this.stars_open != Some(ix) {
                    this.stars_open = Some(ix);
                    this.star_hover = None;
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
        let upto = self.star_hover.unwrap_or(stars);
        let five = div().flex().flex_row().items_center().overflow_hidden().children((1..=5u8).map(|n| {
            let lit = n <= upto;
            div()
                .id(SharedString::from(format!("star-{ix}-{n}")))
                .flex_none()
                .size(px(22.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .child(icon(
                    if lit { Icon::StarFill } else { Icon::Star },
                    15.0,
                    if lit { theme::star() } else { gpui::rgba(0xffffffa0) },
                ))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.star_hover = Some(n);
                    } else if this.star_hover == Some(n) {
                        this.star_hover = None;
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

    /// The floating glass pill: transport, seek bar (video), toggles, volume.
    pub(crate) fn glass_controls(&self, ix: usize, w: f32, h: f32, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let (pill_top, pill_w) = pill_geometry(w, h);
        let is_video = pane.video.is_some();

        // Tooltips only while the bar is on screen: one left over from a
        // pointer that stopped on a button would float over a faded bar.
        let shown = self.bar_visible(ix);
        let round_btn = |id: SharedString, ic: Icon, size: f32, tip: &'static str| {
            crate::ui::round_button(id, 32.0)
                .when(shown, |d| d.tooltip(crate::ui::tip(t(tip))))
                .hover(|s| s.bg(gpui::rgba(0xffffff24)))
                .child(icon(ic, size, gpui::white()))
        };
        let toggle_btn = |id: SharedString, ic: Icon, on: bool, tip: &'static str| {
            crate::ui::round_button(id, 32.0)
                .when(shown, |d| d.tooltip(crate::ui::tip(t(tip))))
                .when(on, |d| d.bg(gpui::rgba(0xffffff26)))
                .hover(|s| s.bg(gpui::rgba(0xffffff30)))
                .child(icon(ic, 17.0, if on { theme::accent_hover() } else { gpui::rgba(0xffffffd0) }))
        };

        let playing = pane.playing();
        // The bar's parts, in groups: what always stays, and what a pane too
        // narrow for all of it leaves out (first the slideshow's, then
        // favourite and stars).
        // Read right to left, the left button goes on and the right one back.
        let rtl = self.reads_rtl(ix);
        let (left_tip, right_tip) = if rtl { ("tip.next", "tip.prev") } else { ("tip.prev", "tip.next") };
        let mut core: Vec<AnyElement> = vec![
            round_btn(format!("prev-{ix}").into(), Icon::Prev, 16.0, left_tip)
                .on_click(cx.listener(move |this, _, _, cx| this.advance(ix, this.screen_step(ix, false), cx)))
                .into_any_element(),
            round_btn(format!("play-{ix}").into(), if playing { Icon::Pause } else { Icon::Play }, 18.0, "help.play")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.panes[ix].play_pause();
                    cx.notify();
                }))
                .into_any_element(),
            round_btn(format!("next-{ix}").into(), Icon::Next, 16.0, right_tip)
                .on_click(cx.listener(move |this, _, _, cx| this.advance(ix, this.screen_step(ix, true), cx)))
                .into_any_element(),
        ];
        let mut slides: Vec<AnyElement> = Vec::new();
        let mut marks: Vec<AnyElement> = Vec::new();
        let mut sound: Vec<AnyElement> = Vec::new();

        let has_tracks = pane.tracks.iter().filter(|t| t.kind == TrackKind::Audio).count() > 1
            || pane.tracks.iter().any(|t| t.kind == TrackKind::Sub);
        if is_video {
            let (pos, dur) = pane.time;
            core.push(div().flex_none().w(px(52.0)).text_right().child(clock(pos)).into_any_element());
            core.push(self.seek_bar(ix, cx));
            core.push(
                div().flex_none().w(px(52.0)).text_color(gpui::rgba(0xffffffb0)).child(clock(dur)).into_any_element(),
            );
            // The speed: a button opening the speeds where there is room
            // (with the sound's controls), else only when it is not normal.
            if pane.speed != 1.0 && !bar_fits(is_video, has_tracks, w).0 {
                core.push(div().flex_none().text_sm().child(format!("{}×", pane.speed)).into_any_element());
            }
            let open = self.speed_menu == Some(ix);
            sound.push(
                div()
                    .id(("speed", ix))
                    .when(shown, |d| d.tooltip(crate::ui::tip(t("tip.speed"))))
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
                    .when(open, |d| d.bg(gpui::rgba(0xffffff26)))
                    .hover(|s| s.bg(gpui::rgba(0xffffff30)))
                    .text_color(if pane.speed != 1.0 { theme::accent_hover() } else { gpui::rgba(0xffffffd0) })
                    .child(format!("{}×", pane.speed))
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        this.bar_more = None;
                        this.toggle_menu(ev, ix, |r| &mut r.speed_menu, cx);
                    }))
                    .into_any_element(),
            );
        } else {
            // Position, then the slideshow interval with -/+ right beside it.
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
                        if !this.interval_repeated {
                            this.panes[ix].step_interval(dir);
                        }
                        cx.notify();
                    }))
                    // Held down: keeps stepping (see hold_interval).
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| this.hold_interval(ix, dir, cx)),
                    )
                    .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.interval_held = None))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _, _, _| this.interval_held = None))
            };
            core.push(
                div()
                    .flex_none()
                    .min_w(px(48.0))
                    .px_2()
                    .text_color(gpui::rgba(0xffffffd0))
                    .child(self.counter(ix))
                    .into_any_element(),
            );
            slides.push(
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
                    .child(step("slower", Icon::Minus, -1))
                    .child(icon(Icon::Timer, 14.0, gpui::rgba(0xffffffb0)))
                    .child(div().w(px(36.0)).text_center().child(tf("pane.secs", &[("n", secs.to_string())])))
                    .child(step("faster", Icon::Plus, 1))
                    .into_any_element(),
            );
        }

        let fav = pane.current().is_some_and(|i| self.lib.is_favorite(i));
        marks.push(
            toggle_btn(format!("fav-{ix}").into(), if fav { Icon::HeartFill } else { Icon::Heart }, fav, "help.fav")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(i) = this.mark_target(ix) {
                        this.toggle_favorite(i, cx);
                    }
                }))
                .into_any_element(),
        );
        if let Some(i) = pane.current() {
            marks.push(self.star_row(ix, self.lib.rating(i), cx));
        }
        // The play order, one button through them in turn: in order, shuffled,
        // round and round, and for a video that one again and again. Play
        // starts and stops the pictures.
        // None of the three is "on": its icon says which it is, unlit.
        let (order_icon, order_tip) = match pane.mode(is_video) {
            crate::pane::PlayOrder::InOrder => (Icon::InOrder, "help.in-order"),
            crate::pane::PlayOrder::Shuffle => (Icon::Shuffle, "help.shuffle"),
            crate::pane::PlayOrder::Loop => (Icon::Repeat, "help.order"),
            crate::pane::PlayOrder::RepeatOne => (Icon::RepeatOne, "help.repeat-one"),
        };
        slides.push(
            toggle_btn(format!("shuffle-{ix}").into(), order_icon, false, order_tip)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.cycle_play_order(ix, cx);
                }))
                .into_any_element(),
        );
        if !is_video {
            slides.push(
                toggle_btn(format!("fade-{ix}").into(), Icon::Fade, self.fade, "tip.fade")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fade ^= true;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if is_video && has_tracks {
            let open = self.track_menu == Some(ix);
            sound.push(
                toggle_btn(format!("tracks-{ix}").into(), Icon::Captions, open, "tip.tracks")
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        this.bar_more = None;
                        this.toggle_menu(ev, ix, |r| &mut r.track_menu, cx);
                    }))
                    .into_any_element(),
            );
        }
        if is_video {
            let muted = pane.muted || pane.volume <= 0.0;
            core.push(
                toggle_btn(
                    format!("mute-{ix}").into(),
                    if muted { Icon::Mute } else { Icon::Volume },
                    false,
                    "help.mute",
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_mute(ix, cx)))
                .into_any_element(),
            );
            sound.push(
                div()
                    .id(("vol-wrap", ix))
                    .flex_none()
                    .w(px(72.0))
                    .child(self.slider(
                        format!("vol-{ix}").into(),
                        pane.volume / 100.0,
                        SliderStyle::on_glass(),
                        None,
                        cx,
                        move |this, f| this.panes[ix].set_volume(f * 100.0),
                    ))
                    // Wheel over the slider: louder or quieter by 5.
                    .on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
                        cx.stop_propagation();
                        let n = notches(&mut this.wheel_rest, &ev.delta);
                        if n != 0 {
                            let p = &mut this.panes[ix];
                            p.set_volume(p.volume + 5.0 * n as f64);
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
        }

        // What a narrow bar has no room for goes into the "…" menu at its
        // end, so every control can still be reached.
        let (keep_slides, keep_marks) = bar_fits(is_video, has_tracks, w);
        let mut row_items = core;
        let mut more: Vec<AnyElement> = Vec::new();
        if keep_marks {
            row_items.extend(marks);
        } else {
            more.extend(marks);
        }
        if keep_slides {
            row_items.extend(slides);
            row_items.extend(sound);
        } else {
            more.extend(slides);
            more.extend(sound);
        }
        let more_open = self.bar_more == Some(ix) && !more.is_empty();
        if !more.is_empty() {
            row_items.push(
                toggle_btn(format!("more-{ix}").into(), Icon::More, more_open, "tip.more")
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        this.speed_menu = None;
                        this.track_menu = None;
                        this.toggle_menu(ev, ix, |r| &mut r.bar_more, cx);
                    }))
                    .into_any_element(),
            );
        }
        let more_menu = more_open.then(|| self.more_menu_el(ix, (w - 16.0).min(320.0), more, cx));
        let row = div()
            .relative()
            .h_full()
            // A video's bar has its width (the seek bar stretches); a
            // picture's fits its buttons, so it grows when the stars open.
            .when(is_video, |d| d.w_full())
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .text_xs()
            .text_color(gpui::white())
            .children(row_items);

        let pill = crate::ui::media_glass(pane.glass.clone(), crate::ui::GlassShape::Pill)
            .id(("pill", ix))
            // Clicks on the bar stay on it: two quick clicks on a button were
            // a double click on the pane under it, which goes full screen.
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.bar_hover = Some(ix);
                } else if this.bar_hover == Some(ix) {
                    this.bar_hover = None;
                }
                cx.notify();
            }))
            .relative()
            .when(is_video, |d| d.w(px(pill_w)))
            .max_w(px(w - 16.0))
            .h(px(PILL_H))
            .when(!self.bar_visible(ix), |d| d.opacity(0.0))
            .child(row)
            .children((self.track_menu == Some(ix) && is_video).then(|| self.track_menu_el(ix, cx)))
            .children((self.speed_menu == Some(ix) && is_video).then(|| self.speed_menu_el(ix, cx)))
            .children(more_menu);
        // Centred across the area: grows to both sides alike.
        div().absolute().left_0().top(px(pill_top)).w(px(w)).flex().justify_center().child(pill).into_any_element()
    }

    /// The seek bar of video pane `ix`, with what was watched most, the
    /// chapters, and the frame under the pointer while it hovers.
    pub(crate) fn seek_bar(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let (pos, dur) = pane.time;
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let b1 = bounds.clone();
        let at = move |x: Pixels| {
            let b = bounds.get();
            crate::pane::fraction_at(f32::from(x), f32::from(b.origin.x), f32::from(b.size.width))
        };
        let preview = pane.seek_hover.filter(|_| dur > 0.0).map(|f| {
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
                .children(pane.preview.as_ref().map(|(_, image)| {
                    let sz = image.size(0);
                    let (w, h) = (i32::from(sz.width).max(1) as f32, i32::from(sz.height).max(1) as f32);
                    img(image.clone()).w(px(PREVIEW_W)).h(px(PREVIEW_W * h / w)).rounded(px(theme::R_SMALL))
                }))
                .child(div().text_xs().text_color(gpui::white()).child(clock(f as f64 * dur)))
        });
        div()
            .id(("seek-wrap", ix))
            .relative()
            .flex_grow()
            .min_w(px(40.0))
            .mx_1()
            .child(canvas(move |b, _, _| b1.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(self.slider(
                format!("seek-{ix}").into(),
                if dur > 0.0 { pos / dur } else { 0.0 },
                SliderStyle::on_glass(),
                Some(seek_marks(pane.current().and_then(|i| self.lib.heat_profile(i)), &pane.chapters, dur)),
                cx,
                move |this, f| this.seek_pane(ix, f),
            ))
            .children(preview)
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                this.hover_seek(ix, Some(at(ev.position.x)), cx);
            }))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.hover_seek(ix, None, cx);
                }
            }))
            // Wheel over the seek bar: 5 s forward (up) or back (down).
            .on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
                cx.stop_propagation();
                let n = notches(&mut this.wheel_rest, &ev.delta);
                if n != 0 {
                    this.seek_pane_by(ix, 5.0 * n as f64);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// "LIVE" in the corner of a motion photo: plays its motion again.
    pub(crate) fn live_chip(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let playing = self.panes[ix].motion.is_some();
        div()
            .id(("live", ix))
            .absolute()
            .top_4()
            .right_4()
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
                if this.panes[ix].motion.is_none() {
                    this.start_motion(ix, cx);
                }
            }))
            .into_any_element()
    }

    /// A horizontal slider (seek or volume). `on_set` gets 0..=1 on click
    /// and while dragging.
    pub(crate) fn slider(
        &self,
        id: SharedString,
        value: f64,
        style: SliderStyle,
        under: Option<AnyElement>,
        cx: &mut Context<Self>,
        on_set: impl Fn(&mut Self, f64) + Clone + 'static,
    ) -> AnyElement {
        let value = value.clamp(0.0, 1.0) as f32;
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let b1 = bounds.clone();
        let b2 = bounds.clone();
        let b3 = bounds.clone();
        let set_down = on_set.clone();
        let frac = move |b: &Rc<Cell<Bounds<Pixels>>>, x: Pixels| -> f64 {
            let b = b.get();
            crate::pane::fraction_at(f32::from(x), f32::from(b.origin.x), f32::from(b.size.width)) as f64
        };
        div()
            .id(id)
            .relative()
            .h(px(24.0))
            .w_full()
            .flex()
            .items_center()
            .cursor_pointer()
            .child(canvas(move |b, _, _| b1.set(b), |_, _, _, _| {}).absolute().size_full())
            .children(under)
            .child(div().relative().w_full().h(px(4.0)).rounded_full().bg(style.track).child(
                div().absolute().left_0().top_0().h_full().rounded_full().bg(style.fill).w(gpui::relative(value)),
            ))
            .child(
                div()
                    .absolute()
                    .left(gpui::relative(value))
                    .ml(px(-6.0))
                    .size(px(12.0))
                    .rounded_full()
                    .bg(style.knob)
                    .shadow_sm(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    set_down(this, frac(&b2, ev.position.x));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    on_set(this, frac(&b3, ev.position.x));
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// Seeks video pane `ix` by `secs` (negative goes back).
    pub(crate) fn seek_pane_by(&mut self, ix: usize, secs: f64) {
        self.panes[ix].seek_by(secs);
    }

    pub(crate) fn seek_pane(&mut self, ix: usize, f: f64) {
        self.panes[ix].seek(f);
    }
}

/// Which parts of the player bar fit a pane `w` wide: the slideshow's (and
/// a video's sound), and favourite and stars. Prev, play, next and the
/// position always stay. Widths: buttons 36 px with their gap, the interval
/// control 124, the stars at rest 44, a video's seek bar at least 120 with
/// its times.
pub(crate) fn bar_fits(is_video: bool, has_tracks: bool, w: f32) -> (bool, bool) {
    let room = w - 24.0;
    let core = if is_video { 16.0 + 108.0 + 104.0 + 120.0 + 36.0 } else { 16.0 + 108.0 + 60.0 };
    let marks = 36.0 + 44.0;
    let slides = if is_video { 72.0 } else { 124.0 + 108.0 };
    let sound = if is_video { 76.0 + 44.0 + if has_tracks { 36.0 } else { 0.0 } } else { 0.0 };
    if core + marks + slides + sound <= room {
        return (true, true);
    }
    // Something goes into the "…" menu: its button takes room too.
    (false, core + marks + MORE_W <= room)
}

/// The "…" button's width in the bar.
const MORE_W: f32 = 36.0;

impl Rosier {
    /// The view settings of pane `ix` for the top bar: how the picture fits,
    /// view lock and book view.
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
            tb("top-fit".into(), Icon::Fit, self.fit_menu == Some(ix), "tip.fit")
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    this.toggle_menu(ev, ix, |r| &mut r.fit_menu, cx);
                }))
                .into_any_element(),
        );
        if !is_video {
            v.push(
                tb("top-lock".into(), Icon::Lock, pane.lock_view, "help.lockview")
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_lock_view(ix, cx)))
                    .into_any_element(),
            );
            let on = pane.layout.is_some() || self.book_menu == Some(ix);
            v.push(
                tb("top-book".into(), Icon::Book, on, "tip.book")
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        this.top_more = false;
                        this.toggle_menu(ev, ix, |r| &mut r.book_menu, cx);
                    }))
                    .into_any_element(),
            );
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A narrower pane drops the slideshow's controls first, then favourite
    /// and stars; prev, play, next and the position always stay.
    #[test]
    fn a_narrow_bar_leaves_out_parts_in_order() {
        assert_eq!(bar_fits(false, false, 640.0), (true, true));
        assert_eq!(bar_fits(false, false, 400.0), (false, true));
        assert_eq!(bar_fits(false, false, 250.0), (false, false));
        // A video's bar is longer: at 640 its sound and slideshow go.
        assert_eq!(bar_fits(true, true, 640.0), (false, true));
        assert_eq!(bar_fits(true, false, 900.0), (true, true));
        assert_eq!(bar_fits(true, false, 420.0), (false, false));
        // The "…" button needs its room too: just wide enough for core and
        // marks without it is not enough with it.
        let core_and_marks = 16.0 + 108.0 + 60.0 + 36.0 + 44.0 + 24.0;
        assert_eq!(bar_fits(false, false, core_and_marks), (false, false));
        assert_eq!(bar_fits(false, false, core_and_marks + MORE_W), (false, true));
    }
}
