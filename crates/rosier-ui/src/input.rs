use std::ops::Range;

use gpui::{
    Bounds, ElementInputHandler, EntityInputHandler, KeyDownEvent, Pixels, Point, ScrollStrategy, UTF16Selection,
    Window, canvas, div, point, prelude::*, px, rgb,
};

use super::Fixture;

impl Fixture {
    pub(super) fn field(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let focus = self.search.clone();
        let focused = focus.is_focused(window);
        let query = &self.library.query;
        let label = if query.is_empty() { "写真を検索".to_owned() } else { query.clone() };
        Self::control("search", cx, |this, window, cx| {
            window.focus(&this.search, cx);
            window.request_virtual_keyboard();
            cx.notify();
        })
        .role(gpui::Role::SearchInput)
        .aria_label("写真を検索")
        .aria_value(query.clone())
        .track_focus(&focus)
        .flex_1()
        .h(px(46.))
        .px_3()
        .py_2()
        .bg(rgb(0x252c3b))
        .rounded_lg()
        .border_1()
        .border_color(rgb(if focused { 0xfcb286 } else { 0x53617b }))
        .text_size(px(16.))
        .line_height(px(28.))
        .whitespace_nowrap()
        .overflow_hidden()
        .when(query.is_empty(), |field| field.text_color(rgb(0xaab5c8)))
        .when(self.library.marked.is_some(), |field| field.underline())
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            match event.keystroke.key.as_str() {
                "backspace" => {
                    this.library.backspace();
                    this.changed(window, cx);
                }
                "escape" | "enter" => {
                    window.dismiss_virtual_keyboard();
                    window.blur(cx);
                    cx.notify();
                }
                _ => return,
            }
            cx.stop_propagation();
        }))
        .child(
            div().relative().size_full().child(label).child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        if focus.is_focused(window) {
                            let this = view.read(cx);
                            let end = this.library.selection.end;
                            let mut caret = this.text_bounds(end..end, bounds, window);
                            caret.size.width = px(1.);
                            window.paint_quad(gpui::fill(caret, rgb(0xfcb286)));
                        }
                        window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                    },
                )
                .absolute()
                .inset_0(),
            ),
        )
    }

    fn changed(&self, window: &Window, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        window.notify_text_input_changed(&self.search);
        cx.notify();
    }

    fn text_bounds(&self, range: Range<usize>, bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
        let bytes = self.library.bytes(range);
        let query = &self.library.query;
        let run = window.text_style().to_run(query.len());
        let line = window.text_system().shape_line(query.clone().into(), px(16.), &[run], None);
        Bounds::from_corners(
            point(bounds.left() + line.x_for_index(bytes.start), bounds.top()),
            point(bounds.left() + line.x_for_index(bytes.end), bounds.bottom()),
        )
    }
}

impl EntityInputHandler for Fixture {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.library.bytes(range);
        *actual = Some(self.library.utf16(bytes.clone()));
        Some(self.library.query[bytes].to_owned())
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.library.query.encode_utf16().count())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.library.selection.clone(), reversed: false })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.library.selection = self.library.utf16(self.library.bytes(range));
        window.notify_text_selection_changed(&self.search);
        cx.notify();
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.library.marked.clone()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library.marked = None;
        window.notify_text_input_changed(&self.search);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library.replace(range, text, false, None);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        caret: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.library.replace(range, text, true, caret);
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.text_bounds(range, bounds, window))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}
