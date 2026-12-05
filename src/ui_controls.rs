//! The glass controls floating over a pane: the player bar with its seek
//! bar, stars and buttons, the filmstrip over a picture, the view settings
//! of the top bar, and the slider the seek bar and volume share.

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

fn glass_tint() -> gpui::Rgba {
    // A little smoke keeps white text readable over bright video.
    gpui::rgba(0x0c0c1038)
}

fn glass_edge() -> gpui::Rgba {
    gpui::rgba(0xffffff3a)
}

fn glass_fallback() -> gpui::Rgba {
    gpui::rgba(0x1c1c22c0)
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
                    if let Some(i) = this.panes[ix].current() {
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

        // Frosted background: the slice of the blurred strip under the pill,
        // drawn with the pill's own rounded corners.
        // Fill: the strip is wide and short, so the default contain would
        // draw it as a band across the middle of the bar.
        let blur = pane.glass.as_ref().map(|g| {
            img(g.clone()).absolute().top_0().left_0().size_full().rounded_full().object_fit(gpui::ObjectFit::Fill)
        });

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
        let mut core: Vec<AnyElement> = vec![
            round_btn(format!("prev-{ix}").into(), Icon::Prev, 16.0, "tip.prev")
                .on_click(cx.listener(move |this, _, _, cx| this.advance(ix, -1, cx)))
                .into_any_element(),
            round_btn(format!("play-{ix}").into(), if playing { Icon::Pause } else { Icon::Play }, 18.0, "help.play")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.panes[ix].play_pause();
                    cx.notify();
                }))
                .into_any_element(),
            round_btn(format!("next-{ix}").into(), Icon::Next, 16.0, "tip.next")
                .on_click(cx.listener(move |this, _, _, cx| this.advance(ix, 1, cx)))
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
                    if let Some(i) = this.panes[ix].current() {
                        this.toggle_favorite(i, cx);
                    }
                }))
                .into_any_element(),
        );
        if let Some(i) = pane.current() {
            marks.push(self.star_row(ix, self.lib.rating(i), cx));
        }
        slides.push(
            toggle_btn(format!("shuffle-{ix}").into(), Icon::Shuffle, pane.shuffle, "help.shuffle")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.panes[ix].shuffle ^= true;
                    cx.notify();
                }))
                .into_any_element(),
        );
        slides.push(
            toggle_btn(format!("slides-{ix}").into(), Icon::Slideshow, pane.slideshow, "tip.slideshow")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.panes[ix].toggle_slideshow();
                    cx.notify();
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

        let (keep_slides, keep_marks) = bar_fits(is_video, has_tracks, w);
        let mut row_items = core;
        if keep_marks {
            row_items.extend(marks);
        }
        if keep_slides {
            row_items.extend(slides);
            row_items.extend(sound);
        }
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

        let pill = div()
            .id(("pill", ix))
            // Clicks on the bar stay on it: two quick clicks on a button were
            // a double click on the pane under it, which goes full screen.
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .relative()
            .when(is_video, |d| d.w(px(pill_w)))
            .max_w(px(w - 16.0))
            .h(px(PILL_H))
            .rounded_full()
            .bg(glass_fallback())
            .border_1()
            .border_color(glass_edge())
            .shadow(vec![gpui::BoxShadow {
                color: gpui::rgba(0x00000066).into(),
                offset: gpui::point(px(0.0), px(8.0)),
                blur_radius: px(24.0),
                spread_radius: px(0.0),
            }])
            .when(!self.bar_visible(ix), |d| d.opacity(0.0))
            .children(blur)
            // Tint plus a light rim along the top edge, like curved glass.
            .child(div().absolute().top_0().left_0().size_full().rounded_full().bg(glass_tint()))
            .child(div().absolute().top_0().left_0().size_full().rounded_full().bg(gpui::linear_gradient(
                180.0,
                gpui::linear_color_stop(gpui::rgba(0xffffff2a), 0.0),
                gpui::linear_color_stop(gpui::rgba(0xffffff00), 0.55),
            )))
            .child(row)
            .children((self.track_menu == Some(ix) && is_video).then(|| self.track_menu_el(ix, cx)))
            .children((self.speed_menu == Some(ix) && is_video).then(|| self.speed_menu_el(ix, cx)));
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
        let p = &mut self.panes[ix];
        let (pos, dur) = p.time;
        if let Some(v) = &p.video {
            v.seek(secs);
            p.time.0 = (pos + secs).clamp(0.0, dur.max(0.0));
        }
    }

    pub(crate) fn seek_pane(&mut self, ix: usize, f: f64) {
        let p = &mut self.panes[ix];
        let dur = p.time.1;
        if let Some(v) = &p.video
            && dur > 0.0
        {
            v.seek_to(f * dur);
            p.time.0 = f * dur;
        }
    }
}

/// Side of a filmstrip thumbnail at rest, the gap between two, and the two
/// steps up for the one under the pointer and its neighbours.
const STRIP_SIDE: f32 = 56.0;
const STRIP_GAP: f32 = 6.0;
/// Sizes by distance from the pointer: the one under it, its neighbours,
/// and so on, the last the size at rest.
const STRIP_STEPS: [f32; 6] = [140.0, 118.0, 98.0, 80.0, 66.0, 56.0];
/// Gaps by distance from the pointer: the pictures overlap next to it and
/// draw apart farther away, the last the gap at rest.
const STRIP_GAPS: [f32; 6] = [-24.0, -16.0, -8.0, -2.0, 3.0, 6.0];
/// Pictures each side of the centre, at most (fewer in a narrow window).
pub(crate) const STRIP_EACH_SIDE: usize = 7;
/// How far in from either end of the strip resting the pointer slides it.
const STRIP_EDGE: f32 = 24.0;
/// The smallest pane that gets a filmstrip.
const STRIP_MIN_W: f32 = 560.0;
const STRIP_MIN_H: f32 = 360.0;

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
    (core + marks + slides + sound <= room, core + marks <= room)
}

/// Slots in a filmstrip `w` wide over `n` pictures: as many as fit, odd,
/// at most 2 x STRIP_EACH_SIDE + 1.
pub(crate) fn strip_slots(w: f32, n: usize) -> usize {
    let fit = (((w - 80.0) / (STRIP_SIDE + STRIP_GAP)) as usize).max(3) | 1;
    fit.min(2 * STRIP_EACH_SIDE + 1).min(n)
}

/// The filmstrip's centre (in pictures) and the first and last picture to
/// draw (one more each side, for those sliding in), for picture `pos` of
/// `n`, `slots` wide, slid `shift` pictures. The centre keeps off the ends,
/// so every slot has a picture.
pub(crate) fn strip_window(pos: usize, n: usize, slots: usize, shift: f32) -> (f32, usize, usize) {
    let half = (slots / 2) as f32;
    let centre =
        if n <= slots { (n as f32 - 1.0) / 2.0 } else { (pos as f32 + shift).clamp(half, n as f32 - 1.0 - half) };
    let first = ((centre - half).floor() as isize - 1).max(0) as usize;
    let last = (((centre + half).ceil() as usize) + 1).min(n.saturating_sub(1));
    (centre, first, last)
}

/// `table` read at distance `d` from the pointer (in pictures), between its
/// steps in a straight line, its last value beyond them.
pub(crate) fn step_at(table: &[f32; 6], d: f32) -> f32 {
    let last = (table.len() - 1) as f32;
    let d = d.clamp(0.0, last);
    let i = d.floor() as usize;
    let f = d - i as f32;
    let next = table[(i + 1).min(table.len() - 1)];
    table[i] + (next - table[i]) * f
}

/// How far from the pointer a thumbnail `d` pictures away at rest sits:
/// each bit of the way is as wide as the size plus gap there.
pub(crate) fn strip_reach(d: f32) -> f32 {
    let density = |t: f32| step_at(&STRIP_STEPS, t) + step_at(&STRIP_GAPS, t);
    let last = (STRIP_STEPS.len() - 1) as f32;
    let whole = d.min(last);
    let mut x = 0.0;
    let mut t = 0.0;
    while t < whole {
        let dt = (whole - t).min(0.25);
        x += (density(t) + density(t + dt)) / 2.0 * dt;
        t += dt;
    }
    x + (d - whole).max(0.0) * (STRIP_SIDE + STRIP_GAP)
}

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
                        this.toggle_menu(ev, ix, |r| &mut r.book_menu, cx);
                    }))
                    .into_any_element(),
            );
        }
        v
    }

    /// The filmstrip of pane `ix` over its pictures, just above the player
    /// bar in an area `w` wide starting at window x `origin_x`: the pictures around the current one, the one
    /// under the pointer two steps bigger and its neighbours one. Resting on
    /// either end slides it that way (see tick_strip).
    pub(crate) fn filmstrip(&mut self, ix: usize, w: f32, origin_x: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = self.panes.get(ix)?;
        if pane.video.is_some() || pane.items.len() < 2 || pane.book.is_some() {
            return None;
        }
        // Not in a small pane: it would cover most of the picture.
        if pane.rect.2 < STRIP_MIN_W || pane.rect.3 < STRIP_MIN_H {
            return None;
        }
        let pitch = STRIP_SIDE + STRIP_GAP;
        let n = pane.items.len();
        let slots = strip_slots(w, n);
        let (centre, first, last) = strip_window(pane.pos, n, slots, self.strip_shift(ix));
        self.strip_slots = slots;
        let shown: Vec<(usize, usize)> = (first..=last).map(|k| (k, pane.items[k])).collect();
        let cur = pane.pos;
        let visible = self.bar_visible(ix);
        let blur = pane.glass.clone();
        // The strip is what shows thumbnails now: only its own are kept from
        // eviction and asked for (the grid starts its frames the same way).
        // Without it, every thumbnail slid past stayed "on screen" for good.
        self.thumbs.begin_frame();
        for &(_, i) in &shown {
            self.thumbs.saw(i);
        }
        self.flush_wanted();

        let glass_w = slots as f32 * pitch - STRIP_GAP + 20.0;
        let glass_left = (w - glass_w) / 2.0;
        let mid = w / 2.0;
        let top_room = STRIP_STEPS[0] - STRIP_SIDE;
        let height = STRIP_STEPS[0] + 12.0;
        let bottom = 16.0 + PILL_H + 10.0;
        // Where each shown picture would sit at rest, in the strip's own x.
        let rest = |k: usize| mid - glass_left + (k as f32 - centre) * pitch;
        // Sizes and gaps follow the distance from the pointer continuously
        // (in pictures, at rest), so a picture sliding past the pointer
        // grows and shrinks smoothly instead of jumping a step.
        // The middle of the magnification: the pointer, everywhere alike.
        // Only where the list ends (its first or last picture is in the
        // strip) is it kept off that end, so the biggest thumbnail stays
        // inside; more so over the last picture of the way there.
        let (a, b) = (10.0, glass_w - 10.0);
        let half = (slots / 2) as f32;
        let (lo_end, hi_end) = if n <= slots {
            (1.0, 1.0)
        } else {
            ((1.0 - (centre - half)).clamp(0.0, 1.0), (1.0 - (n as f32 - 1.0 - half - centre)).clamp(0.0, 1.0))
        };
        let margin = STRIP_STEPS[0] / 2.0;
        let px_in = self.strip_x.map(|x| {
            let x = x - glass_left;
            x + lo_end * (a + margin - x).max(0.0) - hi_end * (x - (b - margin)).max(0.0)
        });
        let dist = |k: usize| px_in.map_or(f32::MAX, |x| (rest(k) - x).abs() / pitch);
        let size = |k: usize| if px_in.is_some() { step_at(&STRIP_STEPS, dist(k)) } else { STRIP_SIDE };
        // Spread out from the middle of the magnification. Where the list
        // goes on past the glass, the outer ones slide out of it; where it
        // ends (the first or last picture is in the strip), that side is
        // drawn in so the end stays inside, more so over the last picture of
        // the way there, so it all moves smoothly.
        let centre_x = |k: usize| -> f32 {
            match px_in {
                Some(f) => {
                    let spread = |x: f32| (x - f).signum() * strip_reach((x - f).abs() / pitch);
                    let x = rest(k);
                    let (side, edge, end) =
                        if x >= f { (spread(b), b - f, hi_end) } else { (-spread(a), f - a, lo_end) };
                    let fit = (edge / side.max(1.0)).min(1.0);
                    f + spread(x) * (1.0 - end * (1.0 - fit))
                }
                None => rest(k),
            }
        };
        // Farthest first, so the ones nearer the pointer overlap them.
        let mut order: Vec<(usize, usize)> = shown.clone();
        order.sort_by(|a, b| dist(b.0).total_cmp(&dist(a.0)));
        let items: Vec<_> = order
            .iter()
            .map(|&(k, i)| {
                let side = size(k);
                let x = centre_x(k) - side / 2.0;
                let thumb = self.thumbs.get(i).map(|image| {
                    let sz = image.size(0);
                    let (iw, ih) = (i32::from(sz.width).max(1) as f32, i32::from(sz.height).max(1) as f32);
                    let fill = side + 4.0;
                    let scale = (fill / iw).max(fill / ih);
                    img(image.clone()).w(px(iw * scale)).h(px(ih * scale)).flex_none()
                });
                div()
                    .id(("strip", k))
                    .absolute()
                    .left(px(x))
                    .bottom(px(6.0))
                    .size(px(side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .rounded(px(theme::RADIUS))
                    .bg(gpui::rgba(0xffffff18))
                    .cursor_pointer()
                    .when(k == cur, |d| d.border_2().border_color(theme::accent()))
                    .when(k != cur, |d| d.opacity(0.85))
                    .children(thumb)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.panes[ix].pos != k {
                            // A jump by the user, like a key: shown at once, no fade.
                            this.panes[ix].jump(k);
                            this.load_current(ix, cx);
                        }
                    }))
            })
            .collect();
        Some(
            div()
                .id(("filmstrip", ix))
                .absolute()
                .left(px(glass_left))
                .bottom(px(bottom))
                .w(px(glass_w))
                .h(px(height))
                .when(!visible, |d| d.opacity(0.0))
                // Only while it shows: hidden, it must leave the pane under
                // it alone. Its clicks are for the strip, not that pane (in a
                // split view that pane would become the chosen one).
                .when(visible, |d| {
                    d.occlude()
                        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                            // In the area's own x (it starts at origin_x).
                            let x = f32::from(ev.position.x) - origin_x;
                            this.strip_x = Some(x);
                            this.pointer_moved(Some(ix), cx);
                            // At the very ends of the strip: slide that way.
                            // Only the outer edge, so moving over the end
                            // thumbnails to compare them does not slide.
                            let edge = if x < glass_left + STRIP_EDGE {
                                -1
                            } else if x > glass_left + glass_w - STRIP_EDGE {
                                1
                            } else {
                                0
                            };
                            this.rest_on_strip_edge(edge);
                            cx.notify();
                        }))
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            if !*hovered {
                                this.strip_x = None;
                                this.rest_on_strip_edge(0);
                                // Left alone, the strip centres on the picture again.
                                this.strip_shift = (0, 0, 0.0);
                                cx.notify();
                            }
                        }))
                })
                // Glass at the resting height, made like the player bar's.
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .bottom_0()
                        .w_full()
                        .h(px(STRIP_SIDE + 12.0))
                        .rounded(px(theme::R_PANEL))
                        .bg(glass_fallback())
                        .border_1()
                        .border_color(glass_edge())
                        .shadow(vec![gpui::BoxShadow {
                            color: gpui::rgba(0x00000066).into(),
                            offset: gpui::point(px(0.0), px(8.0)),
                            blur_radius: px(24.0),
                            spread_radius: px(0.0),
                        }])
                        .children(blur.map(|g| {
                            img(g)
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .rounded(px(theme::R_PANEL))
                                .object_fit(gpui::ObjectFit::Fill)
                        }))
                        .child(
                            div().absolute().top_0().left_0().size_full().rounded(px(theme::R_PANEL)).bg(glass_tint()),
                        )
                        .child(div().absolute().top_0().left_0().size_full().rounded(px(theme::R_PANEL)).bg(
                            gpui::linear_gradient(
                                180.0,
                                gpui::linear_color_stop(gpui::rgba(0xffffff2a), 0.0),
                                gpui::linear_color_stop(gpui::rgba(0xffffff00), 0.55),
                            ),
                        )),
                )
                // The pictures, cut off at the glass's ends as they slide.
                .child(
                    div()
                        .absolute()
                        .left(px(4.0))
                        .top(px(-top_room))
                        .w(px(glass_w - 8.0))
                        .h(px(height + top_room))
                        .overflow_hidden()
                        .child(div().relative().left(px(-4.0)).size_full().children(items)),
                )
                .into_any_element(),
        )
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
    }

    /// The strip shows as many as fit, odd, at most fifteen, never more
    /// than there are pictures.
    #[test]
    fn the_strip_has_as_many_slots_as_fit() {
        assert_eq!(strip_slots(1280.0, 100), 15);
        assert_eq!(strip_slots(640.0, 100), 9);
        assert_eq!(strip_slots(1280.0, 6), 6);
        assert_eq!(strip_slots(100.0, 100), 3);
        assert!((3..=15).all(|n| strip_slots(4000.0, 100) == 15 && strip_slots(n as f32 * 62.0 + 80.0, 100) % 2 == 1));
    }

    /// Centred on the current picture, but never past either end: every
    /// slot has a picture, and sliding stops at the folder's ends.
    #[test]
    fn the_strip_window_keeps_every_slot_filled() {
        assert_eq!(strip_window(20, 96, 15, 0.0), (20.0, 12, 28));
        assert_eq!(strip_window(3, 96, 15, 0.0).0, 7.0);
        assert_eq!(strip_window(95, 96, 15, 0.0).0, 88.0);
        assert_eq!(strip_window(20, 96, 15, 100.0).0, 88.0, "slid as far as it goes");
        assert_eq!(strip_window(20, 96, 15, -100.0).0, 7.0);
        assert_eq!(strip_window(20, 96, 15, 2.5).0, 22.5, "between pictures while sliding");
        // Fewer pictures than slots: all of them, centred.
        assert_eq!(strip_window(1, 6, 6, 0.0), (2.5, 0, 5));
        for pos in 0..96 {
            let (centre, first, last) = strip_window(pos, 96, 15, 0.0);
            assert!(centre - 7.0 >= first as f32 && centre + 7.0 <= last as f32, "pos {pos}");
        }
    }

    /// Sizes step down smoothly with the distance from the pointer, and the
    /// layout spreads out evenly: no jumps as a thumbnail slides past.
    #[test]
    fn the_strip_magnifies_smoothly() {
        assert_eq!(step_at(&STRIP_STEPS, 0.0), STRIP_STEPS[0]);
        assert_eq!(step_at(&STRIP_STEPS, 1.0), STRIP_STEPS[1]);
        assert_eq!(step_at(&STRIP_STEPS, 0.5), (STRIP_STEPS[0] + STRIP_STEPS[1]) / 2.0);
        assert_eq!(step_at(&STRIP_STEPS, 9.0), STRIP_SIDE, "far away: the size at rest");
        let mut last = 0.0;
        for i in 1..=400 {
            let d = i as f32 * 0.02;
            let (size, x) = (step_at(&STRIP_STEPS, d), strip_reach(d));
            assert!(x > last, "farther out at {d}");
            assert!((x - last) < 4.0, "no jump at {d}");
            assert!(size <= step_at(&STRIP_STEPS, d - 0.02), "smaller farther away at {d}");
            last = x;
        }
        // Beyond the steps, one slot per picture.
        assert!((strip_reach(9.0) - strip_reach(8.0) - (STRIP_SIDE + STRIP_GAP)).abs() < 0.01);
    }
}
