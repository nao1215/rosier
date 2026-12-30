//! A tile of the library that is dragged to the board.

use std::sync::Arc;

use gpui::{Context, Div, Window, div, prelude::*, px};

use crate::app::Rosier;
use crate::theme;

/// A tile of the library on its way to the board.
pub struct TileDrag {
    /// The one held. Those picked with it are in `Boards::dragged`.
    pub own: std::path::PathBuf,
}

/// The picture of the tile under the pointer as it is dragged.
pub struct TileGhost {
    pub image: Option<Arc<gpui::RenderImage>>,
    /// How many are dragged with it.
    pub many: usize,
    /// The window it is dragged in. gpui draws it in every one.
    pub of: gpui::WindowId,
    pub rosier: gpui::WeakEntity<Rosier>,
}

/// `image`, as large as it is under the pointer, with how `many` it stands for.
pub(super) fn ghost(image: Option<&Arc<gpui::RenderImage>>, many: usize) -> Div {
    const LONG: f32 = 132.0;
    let (w, h) = image.map_or((LONG, LONG), |i| crate::render_images::size_of(i));
    let by = LONG / w.max(h).max(1.0);
    let (w, h) = (w * by, h * by);
    div()
        .w(px(w))
        .h(px(h))
        .opacity(0.85)
        .shadow_lg()
        .bg(theme::raised())
        .children(image.map(|image| crate::ui::media(image, w, h, true, Some(0), false)))
        .when(many > 1, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(-8.0))
                    .right(px(-8.0))
                    .px_2()
                    .rounded_full()
                    .bg(theme::media_accent())
                    .text_sm()
                    .text_color(gpui::white())
                    .child(many.to_string()),
            )
        })
}

impl Render for TileGhost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // gpui goes on drawing it over all else until the button is let go of, also over the
        // lock (see `drop_dragged_tiles`).
        let dragged = self.rosier.read_with(cx, |r, _| r.boards.carried.dragged.is_some()).unwrap_or(false);
        if dragged && window.window_handle().window_id() == self.of {
            ghost(self.image.as_ref(), self.many)
        } else {
            div()
        }
    }
}

impl Rosier {
    /// Follows a dragged tile past the window's edge and over the board's window, which
    /// hears nothing of it.
    pub(crate) fn tile_let_go(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity().downgrade();
        crate::ui::on_window(move |window| {
            let moves = view.clone();
            // As on the desktop, where the board's window can have another scale.
            let main = |window: &Window| {
                let main = gpui::Bounds { origin: window.bounds().origin, size: window.viewport_size() };
                crate::ui::on_desk(main, crate::ui::desk_scale(window))
            };
            window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, window, app| {
                if phase == gpui::DispatchPhase::Capture && app.has_active_drag() {
                    let _ = moves.update(app, |this, cx| {
                        if this.boards.carried.dragged.is_some() {
                            this.boards.tile_dragged(
                                &mut this.base,
                                ev.position * crate::ui::desk_scale(window),
                                main(window),
                                cx,
                            );
                        }
                    });
                }
            });
            window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, window, app| {
                if phase != gpui::DispatchPhase::Capture || !app.has_active_drag() {
                    return;
                }
                let went = view.update(app, |this, cx| {
                    this.tile_let_go_of(ev.position * crate::ui::desk_scale(window), main(window), cx)
                });
                // What lies under the board's window here does not take it as well.
                if went.unwrap_or(false) {
                    app.stop_active_drag(window);
                    app.stop_propagation();
                }
                // Over with it, once whoever it was let go of over has heard.
                let view = view.clone();
                app.defer(move |app| {
                    let _ = view.update(app, |this, cx| {
                        if this.boards.carried.let_go() {
                            cx.notify();
                        }
                    });
                });
            });
        })
    }
}
