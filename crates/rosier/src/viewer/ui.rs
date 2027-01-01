//! The split view of 1, 2 or 4 panes.
//!
//! The chosen pane, when it shows something, has the player bar and the
//! filmstrip along its bottom. The top bar holds the layout and how the chosen
//! pane shows pictures.

use crate::prefs::Settings;
use crate::undo::Undo;
use crate::viewer::Viewer;
use crate::viewer::jobs_on_a_pane::Sight;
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

pub(crate) mod controls;
pub(crate) mod filmstrip;
mod info;
mod layers;
pub(crate) mod menus;
pub(crate) mod recent;
mod top;
mod wheel;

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

impl Viewer {
    /// Why pane `ix` shows nothing, and which file that is, or that it is loading.
    fn why_empty(&self, settings: &Settings, ix: usize, w: f32) -> gpui::Div {
        let pane = &self.panes[ix];
        match &pane.notes.error {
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
                        .filter(|_| !settings.hide_file_names)
                        .map(|n| div().text_xs().text_color(theme::text_faint()).truncate().child(n)),
                ),
            None => div().text_color(theme::text_faint()).child(t("pane.loading")),
        }
    }
}

impl Viewer {
    /// Says that pane `ix` is in black and white, so that nobody takes the pictures for
    /// gray, and ends that with a press. It is clear of the button to the library.
    fn gray_chip(&self, ix: usize, cx: &mut Context<Rosier>) -> Option<AnyElement> {
        let pane = self.panes.get(ix).filter(|p| p.screen.gray.is_some())?;
        let top = if pane.view.rect.0 == 0.0 && pane.view.rect.1 == 0.0 { 58.0 } else { 12.0 };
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
                    this.viewer.toggle_gray(&this.base.lib, ix, cx);
                }))
                .into_any_element(),
        )
    }
}

impl crate::window::MainWindow {
    /// The width and height of each of `cols` x `rows` panes, and that in pixels.
    fn pane_size(&self, (cols, rows): (usize, usize), window: &Window) -> (f32, f32, (u32, u32)) {
        let (vp, scale) = (window.viewport_size(), window.scale_factor());
        // Panes fill the window below rosier's own title bar (if any); the
        // toolbar floats over them.
        let w = f32::from(vp.width) / cols as f32;
        let h = (f32::from(vp.height) - self.titlebar_h()) / rows as f32;
        (w, h, ((w * scale) as u32, (h * scale) as u32))
    }
}

impl Viewer {
    /// Gives each pane its place in the window. Returns the columns and rows.
    fn lay_panes_out(
        &mut self,
        lib: &crate::library::Library,
        main: &crate::window::MainWindow,
        window: &mut Window,
        cx: &mut Context<Rosier>,
    ) -> (usize, usize) {
        let (cols, rows) = pane::layout(self.panes.len(), self.panes.split_side);
        let (pane_w, pane_h, phys) = main.pane_size((cols, rows), window);
        for ix in 0..self.panes.len() {
            let (col, row) = (ix % cols, ix / cols);
            self.place_pane(lib, ix, (col as f32 * pane_w, row as f32 * pane_h, pane_w, pane_h), phys, window, cx);
        }
        (cols, rows)
    }
}

impl crate::viewer::panes::Panes {
    /// Tells the panes not laid out yet how large they will be. What they show first is
    /// decoded before the viewer is drawn, and picture in picture can show them without it.
    pub(crate) fn foresee(&mut self, main: &crate::window::MainWindow, window: &Window) {
        if self.list.iter().any(|p| !p.view.laid_out) {
            let (w, h, phys) = main.pane_size(pane::layout(self.list.len(), self.split_side), window);
            for p in self.list.iter_mut().filter(|p| !p.view.laid_out) {
                p.view_mut().foresee((w, h), phys);
            }
        }
    }
}

impl Rosier {
    pub(crate) fn render_split(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.viewer.panes.play_frames(window);
        if self.viewer.panes.settings_differ() {
            cx.defer_in(window, |this, _, cx| {
                this.viewer.share_settings(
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
            });
        }
        let (cols, rows) = self.viewer.lay_panes_out(&self.base.lib, &self.base.window, window, cx);
        // A slideshow in vertical scroll glides a little every frame.
        self.viewer.glide_with(&self.base.lib, &self.base.tagging, window, cx);
        self.viewer.controls.shown =
            (0..self.viewer.panes.len()).any(|i| self.viewer.controls_visible(&self.base.tagging, i));
        let mut grid_rows = Vec::new();
        for r in 0..rows {
            let mut row = Vec::new();
            for c in 0..cols {
                let ix = r * cols + c;
                if ix < self.viewer.panes.len() {
                    let (_, _, w, h) = self.viewer.panes[ix].view.rect;
                    row.push(self.render_pane(ix, w, h, cx));
                }
            }
            grid_rows.push(div().flex().flex_row().children(row));
        }

        let tix = self.viewer.panes.focused.min(self.viewer.panes.len().saturating_sub(1));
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

    /// What floats over the chosen pane `tix`, in the order it is drawn.
    ///
    /// That is the player bar and the filmstrip along its bottom while it shows
    /// something, and in an empty pane the row of the ones opened last. Over
    /// another pane they would cover what it shows, or its "Choose from library".
    fn over_chosen(&mut self, tix: usize, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (rx, ry, rw, rh) = self.viewer.panes[tix].view.rect;
        let has = self.viewer.panes[tix].current().is_some();
        let strip = if has {
            self.viewer.filmstrip(
                &self.base.lib,
                &self.base.settings,
                &self.base.record,
                &self.base.tagging,
                &self.base.undo,
                &mut self.base.pictures,
                tix,
                rw,
                rx,
                cx,
            )
        } else {
            None
        };
        // Resting on an end of the strip slides it, a frame at a time. A strip
        // gone from under the pointer (a video shown, the pane too small)
        // never hears the pointer leave: it is let go here.
        if self.viewer.panes[tix].reading.book.is_none() {
            self.base.pictures.forget_page_thumbs();
        }
        // The menu of one of its pages goes with it, as with the chosen pane.
        let gone = strip.is_none();
        self.viewer.controls.close_menu_if(|ix, menu| menu == PaneMenu::Page && (gone || ix != tix));
        if strip.is_none() {
            self.base.pictures.page_thumbs_mut().rest();
            self.viewer.strip.let_go();
        } else if self.viewer.tick_strip(&self.base.lib, tix) {
            window.request_animation_frame();
        }
        let recent = if self.viewer.panes[tix].source.is_none() {
            self.recent_row(tix, (rx, ry, rw, rh), window, cx)
        } else {
            self.offers().close(cx);
            None
        };
        let (strip_in_bar, strip_alone) = if self.viewer.panes.len() > 1 { (strip, None) } else { (None, strip) };
        let shared_bar = (self.viewer.panes.len() > 1 && has).then(|| {
            div()
                .id("shared-bar")
                .absolute()
                .left(px(rx))
                .top(px(ry))
                .w(px(rw))
                .h(px(rh))
                .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                    this.viewer.pointer_moved(&this.base.tagging, Some(tix), cx);
                }))
                // Faded out, the bar is not drawn at all: an invisible seek
                // bar or button still took clicks and the wheel.
                .children(self.viewer.bar_visible(&self.base.tagging, tix).then(|| {
                    controls::glass_controls(
                        &self.viewer,
                        &self.base.lib,
                        &self.base.settings,
                        &self.base.tagging,
                        &self.base.input,
                        &self.base.pictures,
                        tix,
                        (rw, rh),
                        cx,
                    )
                }))
                .children(strip_in_bar)
        });
        let shared_bar = shared_bar.map(IntoElement::into_any_element);
        [shared_bar, recent, strip_alone].into_iter().flatten().collect()
    }

    fn render_pane(&self, ix: usize, w: f32, h: f32, cx: &mut Context<Self>) -> AnyElement {
        // Idle over playing media: hide the pointer with the controls.
        if self.viewer.controls.pane == Some(ix)
            && !self.viewer.controls_visible(&self.base.tagging, ix)
            && self.viewer.magnifier.loupe.is_none()
        {
            crate::pointer::hide(cx);
        }
        let pane = &self.viewer.panes[ix];
        let focused = ix == self.viewer.panes.focused && self.viewer.panes.len() > 1;
        let mut root = pane_frame(&self.viewer, ix, w, h, cx);

        if pane.source.is_none() {
            return root
                .flex()
                .items_center()
                .justify_center()
                .child(
                    primary_button(("pane-pick", ix), t("pane.empty.pick"))
                        .on_click(cx.listener(move |this, _, _, cx| this.screens().browse(Some(ix), cx))),
                )
                .children(hidden_note(&self.viewer, &self.base.undo, ix, w, cx))
                .children(focused.then(focus_ring))
                .into_any_element();
        }

        // Media, fitted and centered; a column of pages for vertical scroll.
        let (layers, column) = self.viewer.pane_layers(&self.base.lib, &self.base.settings, ix, w, h);
        // A video frame that waited for this one to be drawn goes up next.
        if let Some(generation) = pane.frame_to_put_up() {
            crate::viewer::show_waiting_frame_later(cx.entity().downgrade(), generation, cx);
        }
        if column || !layers.is_empty() {
            root = root.children(layers.iter().map(|l| l.element(1.0, (0.0, 0.0))));
            if !column && pane.motion.has {
                root = root.children(self.viewer.details.live_chip(&self.viewer.panes[ix], ix, cx));
            }
            root = root.children(ribbon(&self.viewer, &self.base.lib, &self.base.tagging, ix, w, &layers, column, cx));
            root = root.children(self.viewer.gray_chip(ix, cx));
        } else {
            // Can't open it: why, and which file (or, still loading, that).
            root = root.child(
                div().absolute().size_full().flex().items_center().justify_center().child(self.viewer.why_empty(
                    &self.base.settings,
                    ix,
                    w,
                )),
            );
        }

        if let Some((image, b)) =
            self.viewer.magnifier.loupe.as_ref().filter(|l| l.pane == ix).and_then(|l| l.shown.as_ref())
        {
            root = root.child(magnifier(image, *b, pane.screen.draws_gray()));
        }

        // Where a step by hand landed, for a moment: below the top bar, so
        // it shows whether or not the bars are out.
        if let Some(note) = hidden_note(&self.viewer, &self.base.undo, ix, w, cx) {
            root = root.child(note);
        } else if let Some(note) = self.viewer.note_over(ix) {
            root = root.child(note_label(note, w));
        }
        if let Some(panel) =
            self.viewer.details.info_panel(&self.viewer.panes[ix], &self.base.lib, &self.base.settings, ix, w, cx)
        {
            root = root.child(panel);
        }
        if self.viewer.panes.len() == 1 && self.viewer.bar_visible(&self.base.tagging, ix) {
            root = root.child(controls::glass_controls(
                &self.viewer,
                &self.base.lib,
                &self.base.settings,
                &self.base.tagging,
                &self.base.input,
                &self.base.pictures,
                ix,
                (w, h),
                cx,
            ));
        }
        root.children(focused.then(focus_ring)).into_any_element()
    }
}

/// A bookmark ribbon's size, and how far in from the page's side it hangs.
const RIBBON_W: f32 = 26.0;
const RIBBON_H: f32 = 41.6;
const RIBBON_INSET: f32 = 16.0;
const RIBBON_OPACITY: f32 = 0.75;

/// Narrower windows get a top bar with the layout and full screen only.
pub(crate) const NARROW_W: f32 = 720.0;

fn focus_ring() -> gpui::Div {
    div().absolute().top_0().left_0().size_full().border_2().border_color(theme::accent())
}

/// Listens to the whole window for a pan drag in pane `ix`. Element
/// listeners hear the pointer only while it is over the element, not over
/// the filmstrip or the controls on top of it.
fn pan_drag_follower(ix: usize, cx: &mut Context<Rosier>) -> impl IntoElement {
    let view = cx.entity().downgrade();
    crate::ui::on_window(move |window| {
        let moved = view.clone();
        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, app| {
            if phase != gpui::DispatchPhase::Bubble {
                return;
            }
            let size = window.viewport_size();
            let size = (f32::from(size.width), f32::from(size.height));
            let _ = moved.update(app, |this, cx| {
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
                    .pan_drag_moved(ev, size, cx);
            });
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
                    .drag_to(at, size, cx);
                if let Some(p) = this.viewer.panes.get_mut(ix) {
                    p.view_mut().end_drag();
                }
            });
        });
    })
}

/// The note that Delete hid a file, with the button and the key that bring
/// it back, in the middle of a space `w` wide.
pub(crate) fn hidden_note_at(bottom: f32, w: f32, cx: &mut Context<Rosier>) -> AnyElement {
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
                        .on_click(cx.listener(|this, _, _, cx| this.marker().unhide_last(cx)))
                        .child(div().mr_1().font_weight(gpui::FontWeight::MEDIUM).child(t("note.undo")))
                        .children(keys.map(crate::ui::keycap)),
                ),
        )
        .into_any_element()
}

/// The frame of pane `ix`, which hears the pointer over it.
fn pane_frame(viewer: &Viewer, ix: usize, w: f32, h: f32, cx: &mut Context<Rosier>) -> gpui::Stateful<gpui::Div> {
    let pane = &viewer.panes[ix];
    let group: SharedString = format!("pane-{ix}").into();

    div()
        .id(("pane", ix))
        .group(group)
        // A file dropped on a pane plays there.
        .on_drop(cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
            this.viewer.dropped(
                this.base.record.private(),
                &mut this.base.input,
                &mut this.base.ingest,
                paths.paths(),
                Some(ix),
                cx,
            );
        }))
        .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.border_2().border_color(theme::accent()))
        .relative()
        .flex_none()
        .w(px(w))
        .h(px(h))
        .overflow_hidden()
        .bg(gpui::black())
        .when(pane.can_pan(), |d| d.cursor_grab())
        .when(viewer.magnifier.loupe.is_some(), |d| d.cursor(gpui::CursorStyle::Crosshair))
        .when(viewer.panes.len() > 1, |d| d.border_1().border_color(theme::stage()))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                if this.viewer.panes.focused != ix {
                    this.viewer.set_focus(&mut this.base.tagging, &mut this.base.window, ix);
                    cx.notify();
                }
            }),
        )
        // Held, the right button magnifies what is under the pointer.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if ix < this.viewer.panes.len() && this.viewer.panes.focused != ix {
                    this.viewer.set_focus(&mut this.base.tagging, &mut this.base.window, ix);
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
        .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
            this.viewer
                .hand_of(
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
                .wheel(false, ev, cx);
        }))
        // Two fingers on a touchpad zoom as Ctrl + wheel does.
        .on_pinch(cx.listener(move |this, ev: &gpui::PinchEvent, _, cx| {
            if ix >= this.viewer.panes.len() {
                return;
            }
            if this.viewer.panes.focused != ix {
                this.viewer.set_focus(&mut this.base.tagging, &mut this.base.window, ix);
                cx.notify();
            }
            // What the fingers scrolled on the way into the pinch is not
            // the start of a step to the next picture.
            this.base.input.forget_scrolled();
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
                .zoom_under(pinch_factor(ev.delta), ev.position, cx);
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, _| {
                // A pane just removed (see `set_focus`).
                let Some(p) = this.viewer.panes.get_mut(ix) else { return };
                if p.can_pan() {
                    p.view_mut().drag_from((f32::from(ev.position.x), f32::from(ev.position.y)));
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
            if !*hovered && this.viewer.controls.pane == Some(ix) && this.viewer.strip.x.is_none() {
                this.viewer.controls.pane = None;
                cx.notify();
            }
        }))
        .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
            this.viewer.pointer_moved(&this.base.tagging, Some(ix), cx);
        }))
        // The drag follows the pointer anywhere in the window, and the
        // button let go anywhere ends it: over the filmstrip or the
        // controls, which keep the pointer from the pane, the picture
        // stopped and the drag stayed held.
        .child(pan_drag_follower(ix, cx))
}

/// The note about the file Delete hid from pane `ix`, over its foot.
///
/// It keeps one place, above where the player bar comes up, so the button
/// does not move away from a pointer on its way to it. The filmstrip stays
/// away meanwhile (see `filmstrip`).
fn hidden_note(viewer: &Viewer, undo: &Undo, ix: usize, w: f32, cx: &mut Context<Rosier>) -> Option<AnyElement> {
    (viewer.hidden_from(undo) == Some(ix)).then(|| hidden_note_at(16.0 + theme::PILL_H + 10.0, w, cx))
}

/// A book's bookmark, as in Kindle: a ribbon hanging from the
/// top edge of the pages, at the corner the book opens from (the
/// left reading right to left). It shows with the bars only, so
/// reading and a slideshow have the page to themselves: white
/// with an outline, a click sets it; blue once set. Both let a
/// little of the page through.
#[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
fn ribbon(
    viewer: &Viewer,
    lib: &crate::library::Library,
    tagging: &crate::tagging::Tagging,
    ix: usize,
    w: f32,
    layers: &[Layer],
    column: bool,
    cx: &mut Context<Rosier>,
) -> Option<AnyElement> {
    let pane = &viewer.panes[ix];
    if pane.reading.book.is_none() || !(viewer.bar_visible(tagging, ix) || viewer.controls_visible(tagging, ix)) {
        return None;
    }
    let marked = viewer.panes.pages(lib, ix).is_some_and(|p| p.view_bookmarked());
    let rtl = pane.reading.layout.is_some_and(|l| l.rtl);
    // In vertical scroll, the column's top corner.
    let (left, right, top) =
        match viewer.panes.pages(lib, ix).and_then(|p| p.column().laid_out()).filter(|_| column).map(|laid| laid.width)
        {
            Some(cw) => (((w - cw) / 2.0).max(0.0), f32::midpoint(w, cw).min(w), 0.0),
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
                this.viewer
                    .reader_of(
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
                    .toggle_bookmark(cx);
            }))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests;

impl Sight<'_> {
    /// Takes the pane's drag on to `(x, y)` in a window `window` in size. The
    /// picture, or a 360° or 180° view, follows the pointer from where the drag
    /// last was. Nothing without a drag.
    fn drag_to(&mut self, (x, y): (f32, f32), window: (f32, f32), cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        let Some((lx, ly)) = p.view.drag else { return };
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
            log::info!("pane {}: drag move at ({x:.0}, {y:.0}) outside the window left out", self.ix);
            return;
        }
        p.view_mut().drag_from((x, y));
        if p.around.mode.is_some() {
            self.turn_sphere(x - lx, y - ly, cx);
            cx.notify();
            return;
        }
        p.view_mut().pan_by(x - lx, y - ly);
        self.update_detail(cx);
        self.mirror_view(cx);
        cx.notify();
    }

    /// Makes the picture follow the pointer that moved during a pan drag in
    /// the pane. A move with the button up (let go outside the window) ends
    /// the drag.
    fn pan_drag_moved(&mut self, ev: &MouseMoveEvent, window: (f32, f32), cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        match (p.view.drag, ev.pressed_button) {
            (Some(_), Some(MouseButton::Left)) => {
                self.drag_to((f32::from(ev.position.x), f32::from(ev.position.y)), window, cx);
            }
            (Some((lx, ly)), button) => {
                // A move without the button ends the drag. Logged so a drag
                // that turned or panned less than it should shows whether a
                // move came before the press was seen (Windows CI, sphere).
                log::warn!(
                    "pane {}: drag ended by a move at ({:.0}, {:.0}) with {button:?}, last at ({lx:.0}, {ly:.0})",
                    self.ix,
                    f32::from(ev.position.x),
                    f32::from(ev.position.y)
                );
                p.view_mut().end_drag();
            }
            (None, Some(MouseButton::Left)) => {
                log::info!(
                    "pane {}: move at ({:.0}, {:.0}) with the button down and no drag",
                    self.ix,
                    f32::from(ev.position.x),
                    f32::from(ev.position.y)
                );
            }
            _ => {}
        }
    }
}
