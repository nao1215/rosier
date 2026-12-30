//! The thin scrollbar of the library and of the long texts in the settings. It
//! shows how far down one is, and can be dragged or clicked to jump.

use gpui::{Context, Div, MouseButton, canvas, div, point, prelude::*, px, size};

use crate::app::Rosier;
use crate::grid::Scrollbar;
use crate::theme;
use crate::ui::DrawnAs as _;

/// Which scrollbar, as the library's is still there behind the settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Bar {
    Library,
    Settings,
}

impl Rosier {
    /// A scrollbar as tall as where it is put. `measure` gives the heights of
    /// what is seen and of the whole, and how far down it is. It is asked once
    /// both are laid out. `scroll_to` goes to another place.
    pub(crate) fn scrollbar_for(
        &self,
        bar: Bar,
        measure: impl Fn() -> (f32, f32, f32) + 'static,
        cx: &mut Context<Self>,
        scroll_to: impl Fn(f32) + Clone + 'static,
    ) -> Div {
        let dragging = self.shell.scroll_drag.is_some_and(|(b, _)| b == bar);
        let view = cx.entity().downgrade();
        let name = match bar {
            Bar::Library => "library-scrollbar",
            Bar::Settings => "settings-scrollbar",
        };
        div().drawn_as(move || name.to_string()).absolute().w(px(10.0)).child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
                move |bounds, hitbox: gpui::Hitbox, window, _| {
                    let (seen, content, top) = measure();
                    let Some(laid) = Scrollbar::new(f32::from(bounds.size.height), seen, content, top) else {
                        return;
                    };
                    let thumb = gpui::Bounds::new(
                        point(bounds.origin.x + px(3.0), bounds.origin.y + px(laid.thumb_y)),
                        size(px(4.0), px(laid.thumb)),
                    );
                    let color = if dragging { theme::scrollbar_drag() } else { theme::scrollbar() };
                    window.paint_quad(gpui::fill(thumb, color).corner_radii(px(2.0)));

                    // Scroll so the thumb's top sits at `y` minus `grab`.
                    let drag_to = move |y: f32, grab: f32| {
                        scroll_to(laid.scroll_for(y - f32::from(bounds.origin.y), grab));
                    };
                    {
                        let view = view.clone();
                        let drag_to = drag_to.clone();
                        window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, window, app| {
                            if phase != gpui::DispatchPhase::Bubble
                                || ev.button != MouseButton::Left
                                || !hitbox.is_hovered_at(ev.position, window)
                            {
                                return;
                            }
                            let y = f32::from(ev.position.y);
                            // On the thumb by height across the whole 10 px strip,
                            // not only its 4 px drawn line: a press a little beside
                            // it grabs it rather than jumping the list.
                            let (top, bottom) = (thumb.origin.y, thumb.origin.y + thumb.size.height);
                            let on_thumb = ev.position.y >= top && ev.position.y < bottom;
                            // Grabbing the thumb keeps the grab point; clicking
                            // the track centres the thumb there.
                            let grab = if on_thumb { y - f32::from(thumb.origin.y) } else { laid.thumb / 2.0 };
                            if !on_thumb {
                                drag_to(y, grab);
                            }
                            let _ = view.update(app, |this, cx| {
                                this.shell.scroll_drag = Some((bar, grab));
                                cx.notify();
                            });
                            app.stop_propagation();
                        });
                    }
                    {
                        let view = view.clone();
                        window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, _, app| {
                            if phase != gpui::DispatchPhase::Bubble {
                                return;
                            }
                            let held = view.read_with(app, |this, _| this.shell.scroll_drag).ok().flatten();
                            let Some((_, grab)) = held.filter(|(b, _)| *b == bar) else { return };
                            if ev.pressed_button == Some(MouseButton::Left) {
                                drag_to(f32::from(ev.position.y), grab);
                            }
                            let _ = view.update(app, |this, cx| {
                                if ev.pressed_button != Some(MouseButton::Left) {
                                    this.shell.scroll_drag = None;
                                }
                                cx.notify();
                            });
                        });
                    }
                    window.on_mouse_event(move |ev: &gpui::MouseUpEvent, _, _, app| {
                        if ev.button == MouseButton::Left {
                            let _ = view.update(app, |this, cx| {
                                if this.shell.scroll_drag.take().is_some() {
                                    cx.notify();
                                }
                            });
                        }
                    });
                },
            )
            .size_full(),
        )
    }

    /// The scrollbar beside a list in the settings.
    pub(crate) fn list_scrollbar(&self, list: &gpui::ListState, cx: &mut Context<Self>) -> Div {
        let (list, to) = (list.clone(), list.clone());
        let measure = move || {
            let seen = f32::from(list.viewport_bounds().size.height);
            let most = f32::from(list.max_offset_for_scrollbar().y);
            (seen, seen + most, -f32::from(list.scroll_px_offset_for_scrollbar().y))
        };
        self.scrollbar_for(Bar::Settings, measure, cx, move |top| {
            to.set_offset_from_scrollbar(point(px(0.0), px(-top)));
        })
    }
}
