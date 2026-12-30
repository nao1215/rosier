//! The split view of 1, 2 or 4 panes.
//!
//! The chosen pane, when it shows something, has the player bar and the
//! filmstrip along its bottom. The top bar holds the layout and how the chosen
//! pane shows pictures.

use crate::app::WheelOver;
use gpui::{
    AnyElement, Context, HoverListenerMode, MouseButton, MouseDownEvent, MouseMoveEvent, SharedString, Window, div,
    prelude::*, px,
};

use crate::app::{PaneMenu, Rosier};
use crate::assets::Icon;
use crate::i18n::t;
use crate::pane;
use crate::theme;
use crate::ui::{DrawnAs as _, FloatsOver as _, icon, primary_button};

mod info;
mod layers;
mod top;
mod wheel;

use wheel::notches;
pub(crate) use wheel::{pinch_factor, wheel_factor};

pub(crate) use layers::Layer;
use layers::magnifier;

/// A note over a pane `w` wide, below the top bar.
fn note_label(note: impl IntoElement, w: f32) -> gpui::Div {
    div().absolute().left_0().top(px(72.0)).w(px(w)).flex().justify_center().child(
        div()
            .max_w(px((w - 32.0).max(80.0)))
            .px_3()
            .py_1()
            .rounded(px(theme::RADIUS))
            .bg(gpui::rgba(0x000000b0))
            .text_sm()
            .text_color(gpui::white())
            .truncate()
            .child(note),
    )
}

impl Rosier {
    /// Listens to the whole window for a pan drag in pane `ix`. Element
    /// listeners hear the pointer only while it is over the element, not over
    /// the filmstrip or the controls on top of it.
    fn pan_drag_follower(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        crate::ui::on_window(move |window| {
            let moved = view.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, app| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                let size = window.viewport_size();
                let size = (f32::from(size.width), f32::from(size.height));
                let _ = moved.update(app, |this, cx| this.pan_drag_moved(ix, ev, size, cx));
            });
            let released = view.clone();
            window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, window, app| {
                if phase != gpui::DispatchPhase::Bubble || ev.button != MouseButton::Left {
                    return;
                }
                let size = window.viewport_size();
                let size = (f32::from(size.width), f32::from(size.height));
                let at = (f32::from(ev.position.x), f32::from(ev.position.y));
                let _ = released.update(app, |this, cx| {
                    // The last moves may not have come before the
                    // release (two of five on the Windows runner): the
                    // drag goes on to where the button was let go.
                    this.drag_to(ix, at, size, cx);
                    if let Some(p) = this.panes.get_mut(ix) {
                        p.drag = None;
                    }
                });
            });
        })
    }

    /// Takes pane `ix`'s drag on to `(x, y)` in a window `window` in size. The
    /// picture, or a 360° or 180° view, follows the pointer from where the drag
    /// last was. Nothing without a drag.
    fn drag_to(&mut self, ix: usize, (x, y): (f32, f32), window: (f32, f32), cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let Some((lx, ly)) = p.drag else { return };
        if (x, y) == (lx, ly) {
            return;
        }
        // Outside the window: left out, and the drag goes on from the last
        // point inside, so nothing of a real drag out and back is lost. On
        // the Windows runner one move of a drag came at the screen's (0, 0)
        // while the pointer stayed on its path; a turn stopped at its limit
        // on the way there did not come back, and the view ended turned
        // sideways.
        if x < 0.0 || y < 0.0 || x > window.0 || y > window.1 {
            log::info!("pane {ix}: drag move at ({x:.0}, {y:.0}) outside the window left out");
            return;
        }
        p.drag = Some((x, y));
        if p.around.mode.is_some() {
            self.turn_sphere(ix, x - lx, y - ly, cx);
            cx.notify();
            return;
        }
        p.pan.0 += x - lx;
        p.pan.1 += y - ly;
        p.keep_in_view();
        self.update_detail(ix, cx);
        self.mirror_view(ix, cx);
        cx.notify();
    }

    /// Makes the picture follow the pointer that moved during a pan drag in
    /// pane `ix`. A move with the button up (let go outside the window) ends
    /// the drag.
    fn pan_drag_moved(&mut self, ix: usize, ev: &MouseMoveEvent, window: (f32, f32), cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        match (p.drag, ev.pressed_button) {
            (Some(_), Some(MouseButton::Left)) => {
                self.drag_to(ix, (f32::from(ev.position.x), f32::from(ev.position.y)), window, cx);
            }
            (Some((lx, ly)), button) => {
                // A move without the button ends the drag. Logged so a drag
                // that turned or panned less than it should shows whether a
                // move came before the press was seen (Windows CI, sphere).
                log::warn!(
                    "pane {ix}: drag ended by a move at ({:.0}, {:.0}) with {button:?}, last at ({lx:.0}, {ly:.0})",
                    f32::from(ev.position.x),
                    f32::from(ev.position.y)
                );
                p.drag = None;
            }
            (None, Some(MouseButton::Left)) => {
                log::info!(
                    "pane {ix}: move at ({:.0}, {:.0}) with the button down and no drag",
                    f32::from(ev.position.x),
                    f32::from(ev.position.y)
                );
            }
            _ => {}
        }
    }

    pub(crate) fn render_split(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // Keep drawing while a picture fades in.
        if self.panes.iter().any(|p| p.fade_from.as_ref().is_some_and(|(_, at)| at.elapsed() < crate::app::FADE)) {
            window.request_animation_frame();
        }
        self.play_frames(window);
        if self.settings_differ() {
            cx.defer_in(window, |this, _, cx| this.share_settings(cx));
        }
        let (cols, rows) = self.lay_panes_out(window, cx);
        // A slideshow in vertical scroll glides a little every frame.
        self.glide_with(window, cx);
        self.controls.shown = (0..self.panes.len()).any(|i| self.controls_visible(i));
        let mut grid_rows = Vec::new();
        for r in 0..rows {
            let mut row = Vec::new();
            for c in 0..cols {
                let ix = r * cols + c;
                if ix < self.panes.len() {
                    let (_, _, w, h) = self.panes[ix].rect;
                    row.push(self.render_pane(ix, w, h, cx));
                }
            }
            grid_rows.push(div().flex().flex_row().children(row));
        }

        let tix = self.focused.min(self.panes.len().saturating_sub(1));
        let over = self.over_chosen(tix, window, cx);
        let top = self.top_zone(tix, f32::from(window.viewport_size().width) < NARROW_W, cx);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui::black())
            .children(grid_rows)
            .children(over)
            .child(top)
            .into_any_element()
    }

    /// The width and height of each of `cols` x `rows` panes, and that in pixels.
    fn pane_size(&self, (cols, rows): (usize, usize), window: &Window) -> (f32, f32, (u32, u32)) {
        let (vp, scale) = (window.viewport_size(), window.scale_factor());
        // Panes fill the window below rosier's own title bar (if any); the
        // toolbar floats over them.
        let w = f32::from(vp.width) / cols as f32;
        let h = (f32::from(vp.height) - self.titlebar_h) / rows as f32;
        (w, h, ((w * scale) as u32, (h * scale) as u32))
    }

    /// Tells the panes not laid out yet how large they will be. What they show first is
    /// decoded before the viewer is drawn, and picture in picture can show them without it.
    pub(crate) fn foresee_panes(&mut self, window: &Window) {
        if self.panes.iter().any(|p| !p.laid_out) {
            let (w, h, phys) = self.pane_size(pane::layout(self.split(), self.split_side), window);
            for p in self.panes.iter_mut().filter(|p| !p.laid_out) {
                (p.rect, p.px_size) = ((0.0, 0.0, w, h), phys);
            }
        }
    }

    /// Gives each pane its place in the window, and has those of another size now
    /// draw for it. Returns the columns and rows.
    fn lay_panes_out(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (usize, usize) {
        let (cols, rows) = pane::layout(self.split(), self.split_side);
        let (pane_w, pane_h, phys) = self.pane_size((cols, rows), window);
        for ix in 0..self.panes.len() {
            // A column's width goes with the pane, and where it is scrolled to with that.
            let column = self.strip_rows(ix).map(|(.., page_w)| (page_w, self.panes[ix].at_end_since()));
            let p = &mut self.panes[ix];
            let (col, row) = (ix % cols, ix / cols);
            let rect = (col as f32 * pane_w, row as f32 * pane_h, pane_w, pane_h);
            // A new pane size (layout or window change) needs a new cut-out
            // for pictures drawn from one.
            let resized = !p.laid_out || (p.rect.2, p.rect.3, p.px_size) != (rect.2, rect.3, phys);
            (p.rect, p.px_size, p.laid_out) = (rect, phys, true);
            if resized {
                // One that fits now is all in view again.
                p.keep_in_view();
                let end = column.and_then(|(was, end)| {
                    let now = self.strip_rows(ix)?.3;
                    self.panes[ix].column.scroll *= now / was.max(1.0);
                    end
                });
                cx.defer_in(window, move |this, _, cx| {
                    this.refresh_glass(ix, cx);
                    match end {
                        Some(private) => this.strip_to_end(ix, private, cx),
                        None if this.strip_at(ix).is_some() => this.keep_strip_within(ix, cx),
                        None => {}
                    }
                    this.sharpen_for_size(ix, cx);
                });
            }
            let p = &mut self.panes[ix];
            if resized && p.wants_detail() {
                cx.defer_in(window, move |this, _, cx| this.update_detail(ix, cx));
            }
            if resized && p.around.mode.is_some() {
                cx.defer_in(window, move |this, _, cx| this.apply_sphere(ix, cx));
            }
            if let Some(v) = &p.video {
                v.set_target(phys.0, phys.1);
            }
        }
        (cols, rows)
    }

    /// What floats over the chosen pane `tix`, in the order it is drawn.
    ///
    /// That is the player bar and the filmstrip along its bottom while it shows
    /// something, and in an empty pane the row of the ones opened last. Over
    /// another pane they would cover what it shows, or its "Choose from library".
    fn over_chosen(&mut self, tix: usize, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (rx, ry, rw, rh) = self.panes[tix].rect;
        let has = self.panes[tix].current().is_some();
        let strip = if has { self.filmstrip(tix, rw, rx, cx) } else { None };
        // Resting on an end of the strip slides it, a frame at a time. A strip
        // gone from under the pointer (a video shown, the pane too small)
        // never hears the pointer leave: it is let go here.
        if self.panes[tix].book.is_none() {
            self.forget_page_thumbs(cx);
        }
        // The menu of one of its pages goes with it, as with the chosen pane.
        let gone = strip.is_none();
        self.pane_menu.take_if(|(ix, menu)| *menu == PaneMenu::Page && (gone || *ix != tix));
        if strip.is_none() {
            self.page_thumbs.rest();
            self.let_go_of_strip();
        } else if self.tick_strip(tix) {
            window.request_animation_frame();
        }
        let recent = if self.panes[tix].source.is_none() {
            self.recent_row(tix, (rx, ry, rw, rh), window, cx)
        } else {
            self.close_recent(cx);
            None
        };
        let (strip_in_bar, strip_alone) = if self.panes.len() > 1 { (strip, None) } else { (None, strip) };
        let shared_bar = (self.panes.len() > 1 && has).then(|| {
            div()
                .id("shared-bar")
                .absolute()
                .left(px(rx))
                .top(px(ry))
                .w(px(rw))
                .h(px(rh))
                .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| this.pointer_moved(Some(tix), cx)))
                // Faded out, the bar is not drawn at all: an invisible seek
                // bar or button still took clicks and the wheel.
                .children(self.bar_visible(tix).then(|| self.glass_controls(tix, rw, rh, cx)))
                .children(strip_in_bar)
        });
        let shared_bar = shared_bar.map(IntoElement::into_any_element);
        [shared_bar, recent, strip_alone].into_iter().flatten().collect()
    }

    fn render_pane(&self, ix: usize, w: f32, h: f32, cx: &mut Context<Self>) -> AnyElement {
        // Idle over playing media: hide the pointer with the controls.
        if self.controls.pane == Some(ix) && !self.controls_visible(ix) && self.loupe.is_none() {
            crate::pointer::hide(cx);
        }
        let pane = &self.panes[ix];
        let focused = ix == self.focused && self.panes.len() > 1;
        let mut root = self.pane_frame(ix, w, h, cx);

        if pane.source.is_none() {
            return root
                .flex()
                .items_center()
                .justify_center()
                .child(
                    primary_button(("pane-pick", ix), t("pane.empty.pick"))
                        .on_click(cx.listener(move |this, _, _, cx| this.go_browse(Some(ix), cx))),
                )
                .children(self.hidden_note(ix, w, cx))
                .children(focused.then(focus_ring))
                .into_any_element();
        }

        // Media, fitted and centered; a column of pages for vertical scroll.
        let (layers, column) = self.pane_layers(ix, w, h);
        // A video frame that waited for this one to be drawn goes up next.
        if let Some(generation) = pane.frame_to_put_up() {
            Self::show_waiting_frame_later(cx.entity().downgrade(), generation, cx);
        }
        if column || !layers.is_empty() {
            root = root.children(layers.iter().map(|l| l.element(1.0, (0.0, 0.0))));
            if !column && pane.motion.has {
                root = root.children(self.live_chip(ix, cx));
            }
            root = root.children(self.ribbon(ix, w, &layers, column, cx));
            root = root.children(self.gray_chip(ix, cx));
        } else {
            // Can't open it: why, and which file (or, still loading, that).
            root = root.child(
                div().absolute().size_full().flex().items_center().justify_center().child(self.why_empty(ix, w)),
            );
        }

        if let Some((image, b)) = self.loupe.as_ref().filter(|l| l.pane == ix).and_then(|l| l.shown.as_ref()) {
            root = root.child(magnifier(image, *b, pane.draws_gray()));
        }

        // Where a step by hand landed, for a moment: below the top bar, so
        // it shows whether or not the bars are out.
        if let Some(note) = self.hidden_note(ix, w, cx) {
            root = root.child(note);
        } else if let Some(note) = self.note_over(ix) {
            root = root.child(note_label(note, w));
        }
        if let Some(panel) = self.info_panel(ix, w, cx) {
            root = root.child(panel);
        }
        if self.panes.len() == 1 && self.bar_visible(ix) {
            root = root.child(self.glass_controls(ix, w, h, cx));
        }
        root.children(focused.then(focus_ring)).into_any_element()
    }

    /// The frame of pane `ix`, which hears the pointer over it.
    fn pane_frame(&self, ix: usize, w: f32, h: f32, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let pane = &self.panes[ix];
        let group: SharedString = format!("pane-{ix}").into();

        div()
            .id(("pane", ix))
            .group(group)
            // A file dropped on a pane plays there.
            .on_drop(
                cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| this.dropped(paths.paths(), Some(ix), cx)),
            )
            .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.border_2().border_color(theme::accent()))
            .relative()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .overflow_hidden()
            .bg(gpui::black())
            .when(pane.can_pan(), |d| d.cursor_grab())
            .when(self.loupe.is_some(), |d| d.cursor(gpui::CursorStyle::Crosshair))
            .when(self.split() > 1, |d| d.border_1().border_color(theme::stage()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if this.focused != ix {
                        this.set_focus(ix);
                        cx.notify();
                    }
                }),
            )
            // Held, the right button magnifies what is under the pointer.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    if ix < this.panes.len() && this.focused != ix {
                        this.set_focus(ix);
                        cx.notify();
                    }
                    this.loupe_at(ev.position, crate::viewer::loupe::HeldBy::Button, cx);
                }),
            )
            .on_click(cx.listener(|_, ev: &gpui::ClickEvent, window, cx| {
                // Double-click a pane for real full screen (and back).
                if ev.click_count() == 2 {
                    window.toggle_fullscreen();
                    cx.notify();
                }
            }))
            // Wheel goes to the previous or next item; Ctrl + wheel zooms a
            // picture around the pointer. Drag pans while zoomed in. The
            // pane under the wheel becomes the focused one, as with a click,
            // so the keys pressed next act on the pane just moved.
            .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| this.wheel_over_pane(ix, false, ev, cx)))
            // Two fingers on a touchpad zoom as Ctrl + wheel does.
            .on_pinch(cx.listener(move |this, ev: &gpui::PinchEvent, _, cx| {
                if ix >= this.panes.len() {
                    return;
                }
                if this.focused != ix {
                    this.set_focus(ix);
                    cx.notify();
                }
                // What the fingers scrolled on the way into the pinch is not
                // the start of a step to the next picture.
                this.wheel_rest.1 = 0.0;
                this.zoom_under(ix, pinch_factor(ev.delta), ev.position, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                    // A pane just removed (see `set_focus`).
                    let Some(p) = this.panes.get_mut(ix) else { return };
                    if p.can_pan() {
                        p.drag = Some((f32::from(ev.position.x), f32::from(ev.position.y)));
                        log::info!(
                            "pane {ix}: drag from ({:.0}, {:.0})",
                            f32::from(ev.position.x),
                            f32::from(ev.position.y)
                        );
                    }
                }),
            )
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                // Onto the filmstrip over it is not off the pane.
                if !*hovered && this.controls.pane == Some(ix) && this.strip.x.is_none() {
                    this.controls.pane = None;
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| this.pointer_moved(Some(ix), cx)))
            // The drag follows the pointer anywhere in the window, and the
            // button let go anywhere ends it: over the filmstrip or the
            // controls, which keep the pointer from the pane, the picture
            // stopped and the drag stayed held.
            .child(self.pan_drag_follower(ix, cx))
    }

    /// Says that pane `ix` is in black and white, so that nobody takes the pictures for
    /// gray, and ends that with a press. It is clear of the button to the library.
    fn gray_chip(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = self.panes.get(ix).filter(|p| p.gray.is_some())?;
        let top = if pane.rect.0 == 0.0 && pane.rect.1 == 0.0 { 58.0 } else { 12.0 };
        Some(
            crate::ui::menu_surface()
                .id(SharedString::from(format!("gray-{ix}")))
                .floats_as(|| "gray-chip".into())
                .absolute()
                .left(px(12.0))
                .top(px(top))
                .h(px(28.0))
                .px_2()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .cursor_pointer()
                .keeps_presses()
                .text_xs()
                .text_color(theme::text())
                .child(icon(Icon::Gray, 13.0, theme::text()))
                .child(t("fit.gray-on"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_gray(ix, cx);
                }))
                .into_any_element(),
        )
    }

    /// A book's bookmark, as in Kindle: a ribbon hanging from the
    /// top edge of the pages, at the corner the book opens from (the
    /// left reading right to left). It shows with the bars only, so
    /// reading and a slideshow have the page to themselves: white
    /// with an outline, a click sets it; blue once set. Both let a
    /// little of the page through.
    fn ribbon(&self, ix: usize, w: f32, layers: &[Layer], column: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = &self.panes[ix];
        if pane.book.is_none() || !(self.bar_visible(ix) || self.controls_visible(ix)) {
            return None;
        }
        let marked = self.view_bookmarked(ix);
        let rtl = pane.layout.is_some_and(|l| l.rtl);
        // In vertical scroll, the column's top corner.
        let (left, right, top) = match self.strip_visible(ix).filter(|_| column) {
            Some((cw, _)) => (((w - cw) / 2.0).max(0.0), f32::midpoint(w, cw).min(w), 0.0),
            None => (
                layers.iter().map(|l| l.rect.0).fold(f32::MAX, f32::min).max(0.0),
                layers.iter().map(|l| l.rect.0 + l.rect.2).fold(f32::MIN, f32::max).min(w),
                layers.iter().map(|l| l.rect.1).fold(f32::MAX, f32::min).max(0.0),
            ),
        };
        let x = if rtl { left + RIBBON_INSET } else { right - RIBBON_INSET - RIBBON_W };
        let tip = if marked { "bookmarks.remove" } else { "tip.bookmark" };
        let shape = |ic: Icon, color: gpui::Rgba| {
            icon(ic, RIBBON_H, color).w(px(RIBBON_W)).h(px(RIBBON_H)).absolute().top_0().left_0()
        };
        Some(
            div()
                .id(SharedString::from(format!("ribbon-{ix}")))
                .floats_as(|| "ribbon".into())
                .absolute()
                .left(px(x))
                .top(px(top))
                .w(px(RIBBON_W))
                .h(px(RIBBON_H))
                .cursor_pointer()
                // Not occluded: that takes the hover from the
                // pane, whose bars (and this ribbon) then went
                // away before the click. The press and the click
                // stay here instead, so they turn no page.
                .keeps_presses()
                .tooltip(crate::ui::tip(t(tip)))
                .opacity(RIBBON_OPACITY)
                .when(marked, |d| d.child(shape(Icon::Ribbon, theme::accent())))
                .when(!marked, |d| {
                    d.child(shape(Icon::Ribbon, gpui::rgba(0xffffffff)))
                        .child(shape(Icon::RibbonOutline, gpui::rgba(0x8a8a94ff)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_bookmark(ix, cx);
                }))
                .into_any_element(),
        )
    }

    /// Why pane `ix` shows nothing, and which file that is, or that it is loading.
    fn why_empty(&self, ix: usize, w: f32) -> gpui::Div {
        let pane = &self.panes[ix];
        match &pane.error {
            Some(error) => div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .max_w(px((w - 32.0).max(120.0)))
                .child(div().text_color(theme::danger()).child(t("pane.error")))
                .child(div().text_sm().text_color(theme::text_dim()).child(t(error.reason)))
                .children(
                    error
                        .name
                        .clone()
                        .filter(|_| !self.settings.hide_file_names)
                        .map(|n| div().text_xs().text_color(theme::text_faint()).truncate().child(n)),
                ),
            None => div().text_color(theme::text_faint()).child(t("pane.loading")),
        }
    }
}

impl Rosier {
    /// The note about the file Delete hid from pane `ix`, over its foot.
    ///
    /// It keeps one place, above where the player bar comes up, so the button
    /// does not move away from a pointer on its way to it. The filmstrip stays
    /// away meanwhile (see `filmstrip`).
    fn hidden_note(&self, ix: usize, w: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.hidden_from() == Some(ix)).then(|| self.hidden_note_at(16.0 + crate::ui_controls::PILL_H + 10.0, w, cx))
    }

    /// The note that Delete hid a file, with the button and the key that bring
    /// it back, in the middle of a space `w` wide.
    pub(crate) fn hidden_note_at(&self, bottom: f32, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let keys = ["Ctrl", "Z"];
        div()
            .absolute()
            .left_0()
            .bottom(px(bottom))
            .w(px(w))
            .flex()
            .justify_center()
            .child(
                div()
                    .id("just-hidden")
                    .max_w(px((w - 32.0).max(80.0)))
                    .pl_3()
                    .pr(px(6.0))
                    .py(px(6.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(theme::RADIUS))
                    .bg(gpui::rgba(0x1c1c21f2))
                    .border_1()
                    .border_color(theme::glass_edge())
                    .text_sm()
                    .text_color(gpui::white())
                    .keeps_presses()
                    .child(icon(Icon::EyeOff, 16.0, gpui::rgba(0xffffffd0)))
                    .child(div().truncate().child(t("note.hidden")))
                    .child(
                        div()
                            .id("undo-hide")
                            .floats_as(|| "undo-hide".into())
                            .ml_2()
                            .flex_none()
                            .h(px(30.0))
                            .pl_3()
                            .pr(px(4.0))
                            .flex()
                            .items_center()
                            .gap_1()
                            .rounded(px(theme::R_SMALL))
                            .bg(gpui::rgba(0xffffff24))
                            .cursor_pointer()
                            .hover(|s| s.bg(gpui::rgba(0xffffff3c)))
                            .on_click(cx.listener(|this, _, _, cx| this.unhide_last(cx)))
                            .child(div().mr_1().font_weight(gpui::FontWeight::MEDIUM).child(t("note.undo")))
                            .children(keys.map(crate::ui::keycap)),
                    ),
            )
            .into_any_element()
    }
}

/// A bookmark ribbon's size, and how far in from the page's side it hangs.
const RIBBON_W: f32 = 26.0;
const RIBBON_H: f32 = 41.6;
const RIBBON_INSET: f32 = 16.0;
const RIBBON_OPACITY: f32 = 0.75;

impl Rosier {
    /// Whole wheel notches in `delta` over `over` (see `notches`). What a touchpad scrolled
    /// over something else does not count.
    pub(crate) fn notches(&mut self, over: WheelOver, delta: &gpui::ScrollDelta) -> i32 {
        if self.wheel_rest.0 != over {
            self.wheel_rest = (over, 0.0);
        }
        notches(&mut self.wheel_rest.1, delta)
    }
}

/// Narrower windows get a top bar with the layout and full screen only.
pub(crate) const NARROW_W: f32 = 720.0;

fn focus_ring() -> gpui::Div {
    div().absolute().top_0().left_0().size_full().border_2().border_color(theme::accent())
}

#[cfg(test)]
mod tests;
