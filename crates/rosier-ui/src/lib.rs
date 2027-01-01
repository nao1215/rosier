//! A host experiment for the browser and emulator tests. No desktop screens.
mod input;
mod model;

use std::sync::Arc;

use gpui::{
    App, Context, FocusHandle, KeyDownEvent, RenderImage, Role, UniformListScrollHandle, Window, div, img, prelude::*,
    px, rgb, uniform_list,
};
use image::{Frame, Rgba, RgbaImage};
use model::{Library, title};

pub fn open(cx: &mut App, ready: impl FnOnce() + 'static) {
    cx.open_window(Default::default(), move |window, cx| {
        window.on_next_frame(move |_, _| ready());
        cx.new(|cx| Fixture {
            library: Library::default(),
            search: cx.focus_handle(),
            dialog: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            picture: landscape(),
        })
    })
    .detach_and_log_err(cx);
}

// One full resolution BGRA texture, reused by all thumbnails and the preview.
fn landscape() -> Arc<RenderImage> {
    let pixels = RgbaImage::from_fn(1024, 768, |x, y| {
        Rgba(if y > 610 {
            [127, 91, 49, 255]
        } else if y > 360 + x.abs_diff(700) / 2 {
            [89, 55, 44, 255]
        } else if y > 310 + x.abs_diff(250) / 2 {
            [140, 107, 100, 255]
        } else if x.abs_diff(630).pow(2) + y.abs_diff(260).pow(2) < 110 * 110 {
            [207, 240, 255, 255]
        } else {
            [165, 140 + (y / 8) as u8, 252, 255]
        })
    });
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

struct Fixture {
    library: Library,
    search: FocusHandle,
    dialog: FocusHandle,
    scroll: UniformListScrollHandle,
    picture: Arc<RenderImage>,
}

impl Fixture {
    // AccessKit advertises an action only when the view registers it explicitly.
    fn control(
        id: impl Into<gpui::ElementId>,
        cx: &Context<Self>,
        activate: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Copy + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let view = cx.weak_entity();
        div().id(id).on_click(cx.listener(move |this, _, window, cx| activate(this, window, cx))).on_a11y_action(
            gpui::AccessibleAction::Click,
            move |_, window, cx| {
                let _ = view.update(cx, |this, cx| activate(this, window, cx));
            },
        )
    }

    fn grid(&self, columns: usize, cx: &mut Context<Self>) -> impl IntoElement {
        uniform_list(
            "photos",
            self.library.results.len().div_ceil(columns),
            cx.processor(move |this, rows: std::ops::Range<usize>, _, cx| {
                rows.map(|row| {
                    let mut line = div().flex().w_full().h(px(140.)).gap_2().pb_2();
                    let start = row * columns;
                    for &id in this.library.results.iter().skip(start).take(columns) {
                        let label = title(id);
                        line = line.child(
                            Self::control(id, cx, move |this, window, cx| {
                                this.library.preview = Some(id);
                                window.dismiss_virtual_keyboard();
                                window.focus(&this.dialog, cx);
                                cx.notify();
                            })
                            .role(Role::Button)
                            .aria_label(label.clone())
                            .flex_1()
                            .flex()
                            .flex_col()
                            .items_center()
                            .rounded_lg()
                            .bg(rgb(0x252c3b))
                            .hover(|s| s.bg(rgb(0x3a465c)))
                            .cursor_pointer()
                            .child(img(this.picture.clone()).w_full().h(px(100.)))
                            .child(label),
                        );
                    }
                    line
                })
                .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library.preview = None;
        window.blur(cx);
        cx.notify();
    }

    fn overlay(&self, id: usize, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let safe = window.insets().safe_area;
        div()
            .id("preview")
            .role(Role::Dialog)
            .aria_label(title(id))
            .track_focus(&self.dialog)
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_col()
            .bg(rgb(0x10141e))
            .pt(safe.top + px(12.))
            .pb(safe.bottom + px(12.))
            .px_4()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(window, cx);
                }
            }))
            .child(
                div().flex().items_center().justify_between().child(title(id)).child(
                    Self::control("close", cx, Self::close)
                        .role(Role::Button)
                        .aria_label("閉じる")
                        .cursor_pointer()
                        .bg(rgb(0x344260))
                        .rounded_lg()
                        .px_4()
                        .py_3()
                        .child("閉じる"),
                ),
            )
            .child(img(self.picture.clone()).w_full().flex_1().min_h_0())
    }
}

impl Render for Fixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let safe = window.insets().effective();
        let columns = ((f32::from(window.viewport_size().width) / 150.) as usize).max(1);
        let root = div().relative().size_full().text_color(rgb(0xf4f6fa));
        // Keep the covered controls out of the accessibility tree.
        if let Some(id) = self.library.preview {
            return root.child(self.overlay(id, window, cx));
        }
        root.flex()
            .flex_col()
            .gap_3()
            .bg(rgb(0x151a26))
            .pt(safe.top + px(16.))
            .pb(safe.bottom)
            .pl(safe.left + px(16.))
            .pr(safe.right + px(16.))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .child(self.field(window, cx))
                    .child(format!("{} 件", self.library.results.len())),
            )
            .child(div().flex_1().min_h_0().overflow_hidden().child(self.grid(columns, cx)))
    }
}
