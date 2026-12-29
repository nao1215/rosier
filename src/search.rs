//! The library's search box, which narrows the grid as you type (`query`
//! has the matching).
//!
//! The box is a one-line text field after gpui's input example. It takes
//! text from the system's input method, so Japanese, Chinese and Korean
//! come in through the IME, and the text being composed is left out of the
//! search until it is committed.

use std::ops::Range;

use crate::edit_text::{self, Edit};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window, div, fill, point, prelude::*, px, relative, size,
};

use crate::theme;

/// What the box tells rosier.
pub enum SearchEvent {
    /// The text left after the part being composed changed.
    Changed,
    /// Enter, Down or Tab goes to the tiles.
    Confirm,
    /// Esc on an empty box gives the keys back.
    Leave,
    /// A click gave it the keys.
    Enter,
    /// Down (true) or Up in the list under it.
    Step(bool),
    /// Its bookmark was clicked.
    Keep,
}

pub struct SearchInput {
    focus: FocusHandle,
    /// Where the keys go back to when the box lets them go.
    back: FocusHandle,
    /// The text the IME composes is underlined in it and not searched for yet.
    edit: Edit,
    placeholder: SharedString,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    selecting: bool,
    /// How far the line is moved left so the cursor stays in the box.
    scroll: Pixels,
    /// Off while a dialog covers the library, so the box takes no clicks
    /// and no text.
    enabled: bool,
    /// It is in a dialog, not in the title bar.
    in_dialog: bool,
    /// It takes text to keep, and searches for nothing.
    writes: bool,
    /// Whether what is searched for is kept under a name, where it can be.
    kept: Option<bool>,
    /// Up and Down go through the list under it.
    lists: bool,
}

impl EventEmitter<SearchEvent> for SearchInput {}

impl Focusable for SearchInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SearchInput {
    pub fn new(placeholder: SharedString, back: FocusHandle, cx: &mut Context<Self>) -> Self {
        SearchInput {
            focus: cx.focus_handle(),
            back,
            edit: Edit::default(),
            placeholder,
            last_layout: None,
            last_bounds: None,
            selecting: false,
            scroll: px(0.0),
            enabled: true,
            in_dialog: false,
            writes: false,
            kept: None,
            lists: false,
        }
    }

    /// The box as a dialog has it, higher than in the title bar.
    pub fn in_dialog(self) -> Self {
        Self { in_dialog: true, ..self }
    }

    /// Has a bookmark in the box when `kept` says so, filled for a search that is, and the
    /// arrows go through the list under it with `lists`.
    pub fn keeps(&mut self, kept: Option<bool>, lists: bool) {
        (self.kept, self.lists) = (kept, lists);
    }

    /// Searches for `text`.
    pub fn search_for(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.unmark();
        self.edit.select_all();
        self.edit.put(None, text);
        window.notify_text_input_changed(&self.focus);
        self.changed(cx);
    }

    /// Has `text` in the box from the beginning, to be changed.
    pub fn start_with(&mut self, text: &str) {
        self.writes = true;
        self.edit = Edit::new(text);
    }

    /// All of the text, with what is still being composed. A button pressed before the
    /// IME is done keeps that too.
    pub fn written(&self) -> String {
        self.edit.text().to_owned()
    }

    /// Forgets what could be taken back.
    pub fn forget_steps(&mut self) {
        self.edit.forget_steps();
    }

    pub fn composes(&self) -> bool {
        self.edit.marked().is_some()
    }

    /// The text to search for, without the part being composed.
    pub fn text(&self) -> String {
        self.edit.done()
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// Takes the keys, with the text selected so typing replaces it.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.edit.select_all();
        cx.notify();
    }

    pub fn set_placeholder(&mut self, placeholder: SharedString) {
        self.placeholder = placeholder;
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Empties the box.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit.unmark();
        self.edit.select_all();
        self.edit.put(None, "");
        window.notify_text_input_changed(&self.focus);
        self.changed(cx);
    }

    /// Puts `text` in the box, as if typed (the UI tests).
    #[cfg(test)]
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.edit.unmark();
        self.edit.select_all();
        self.edit.put(None, text);
        self.changed(cx);
    }

    /// Composes `text` with the IME, not yet committed (the UI tests).
    #[cfg(test)]
    pub fn set_composing(&mut self, text: &str, cx: &mut Context<Self>) {
        self.edit.go_to(self.edit.text().len(), false);
        self.edit.compose(None, text, None);
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        // While the IME composes, the search stays as it was. Composing over
        // a selection would otherwise search for the rest, often nothing.
        if self.edit.noted() {
            cx.emit(SearchEvent::Changed);
        }
        cx.notify();
    }

    /// Takes the last change of the text back, or makes it again.
    fn step_back(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.edit.step_back(back) {
            return;
        }
        window.notify_text_input_changed(&self.focus);
        cx.emit(SearchEvent::Changed);
        cx.notify();
    }

    /// Handles the keys that are the box's own. The rest (letters, digits) come
    /// in as text from the system. While the IME composes, every key goes to
    /// it.
    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Under a dialog the keys are the dialog's.
        if self.composes() || !self.enabled {
            return;
        }
        let key = ev.keystroke.key.as_str();
        let mods = &ev.keystroke.modifiers;
        let shortcut = crate::keys::shortcut(mods);
        match key {
            "backspace" | "delete" => {
                self.edit.select_to_delete(key == "delete");
                self.replace_text_in_range(None, "", window, cx);
            }
            "left" | "right" => {
                self.edit.arrow(key == "right", mods.shift);
                cx.notify();
            }
            "home" | "end" => {
                self.go_to(if key == "home" { 0 } else { self.edit.text().len() }, mods.shift, cx);
            }
            "a" if shortcut => {
                self.edit.select_all();
                cx.notify();
            }
            "z" if shortcut => self.step_back(!mods.shift, window, cx),
            "c" | "x" if shortcut => {
                if let Some(text) = self.edit.picked() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                    if key == "x" {
                        self.replace_text_in_range(None, "", window, cx);
                    }
                }
            }
            "v" if shortcut => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace_text_in_range(None, &text.replace(['\r', '\n'], " "), window, cx);
                }
            }
            "down" | "up" if self.lists && !mods.modified() => cx.emit(SearchEvent::Step(key == "down")),
            "escape" if !self.edit.text().is_empty() => self.clear(window, cx),
            "escape" => {
                window.focus(&self.back, cx);
                cx.emit(SearchEvent::Leave);
            }
            "enter" | "down" | "tab" if !mods.modified() => {
                window.focus(&self.back, cx);
                cx.emit(SearchEvent::Confirm);
            }
            // Letters and digits come in as text. Other keys with Ctrl
            // (Command on macOS) do nothing here.
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Not a drag or a double-click on the title bar it sits in.
        cx.stop_propagation();
        if !self.enabled {
            return;
        }
        self.selecting = true;
        window.focus(&self.focus, cx);
        cx.emit(SearchEvent::Enter);
        let at = self.index_for(ev.position);
        self.go_to(at, ev.modifiers.shift, cx);
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.go_to(self.index_for(ev.position), true, cx);
        }
    }

    pub(crate) fn go_to(&mut self, at: usize, select: bool, cx: &mut Context<Self>) {
        self.edit.go_to(at, select);
        cx.notify();
    }

    fn index_for(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref()) else {
            return 0;
        };
        if self.edit.text().is_empty() || position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.edit.text().len();
        }
        line.closest_index_for_x(position.x - bounds.left())
    }
}

impl EntityInputHandler for SearchInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (text, is) = self.edit.part_utf16(&range_utf16);
        actual.replace(is);
        Some(text)
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.edit.selected_utf16(), reversed: self.edit.reversed() })
    }

    fn set_selected_text_range(&mut self, range_utf16: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        self.edit.select_utf16(&range_utf16);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.edit.len_utf16())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.edit.marked_utf16()
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.edit.unmark();
        self.changed(cx);
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The box holds one line, so a pasted line break is a space.
        let text = text.replace(['\r', '\n'], " ");
        self.edit.put(range_utf16, &text);
        window.notify_text_input_changed(&self.focus);
        self.changed(cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        selected_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit.compose(range_utf16, text, selected_utf16);
        window.notify_text_input_changed(&self.focus);
        self.changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.last_layout.as_ref()?;
        if line.text.as_ref() != self.edit.text() {
            return None;
        }
        let range = edit_text::range_from_utf16(self.edit.text(), &range_utf16);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let local = self.last_bounds?.localize(&p)?;
        let line = self.last_layout.as_ref()?;
        if line.text.as_ref() != self.edit.text() {
            return None;
        }
        Some(edit_text::to_utf16(self.edit.text(), line.closest_index_for_x(local.x)))
    }
}

/// The line of text, the selection and the cursor.
struct TextLine {
    input: Entity<SearchInput>,
}

struct Prepainted {
    /// The line's bounds, moved left by the scroll.
    shifted: Bounds<Pixels>,
    scroll: Pixels,
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for TextLine {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepainted {
        let input = self.input.read(cx);
        let style = window.text_style();
        let (shown, color) = if input.edit.text().is_empty() {
            (input.placeholder.clone(), theme::text_faint().into())
        } else {
            (input.edit.text().to_owned().into(), style.color)
        };
        let run = TextRun {
            len: shown.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match input.edit.marked().filter(|_| !input.edit.text().is_empty()) {
            Some(m) => [
                TextRun { len: m.start, ..run.clone() },
                TextRun {
                    len: m.end - m.start,
                    underline: Some(UnderlineStyle { color: Some(run.color), thickness: px(1.0), wavy: false }),
                    ..run.clone()
                },
                TextRun { len: shown.len() - m.end, ..run },
            ]
            .into_iter()
            .filter(|r| r.len > 0)
            .collect(),
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(shown, font_size, &runs, None);
        // Scrolled just enough to keep the cursor in view, and not at all
        // when the line fits.
        let cursor_x = if input.edit.text().is_empty() { px(0.0) } else { line.x_for_index(input.edit.cursor()) };
        let room = bounds.size.width - px(2.0);
        let scroll = if line.width <= room {
            px(0.0)
        } else if cursor_x - input.scroll > room {
            cursor_x - room
        } else if cursor_x < input.scroll {
            cursor_x
        } else {
            input.scroll.min(line.width - room)
        };
        let bounds = Bounds::new(point(bounds.left() - scroll, bounds.top()), bounds.size);
        let (selection, cursor) = if input.edit.selected().is_empty() {
            let x = if input.edit.text().is_empty() { px(0.0) } else { line.x_for_index(input.edit.cursor()) };
            (
                None,
                Some(fill(
                    Bounds::new(point(bounds.left() + x, bounds.top()), size(px(1.5), bounds.size.height)),
                    theme::accent(),
                )),
            )
        } else {
            let (a, b) = (line.x_for_index(input.edit.selected().start), line.x_for_index(input.edit.selected().end));
            (
                Some(fill(
                    Bounds::from_corners(
                        point(bounds.left() + a, bounds.top()),
                        point(bounds.left() + b, bounds.bottom()),
                    ),
                    theme::accent_soft(),
                )),
                None,
            )
        };
        Prepainted { shifted: bounds, scroll, line: Some(line), cursor, selection }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        prepainted: &mut Prepainted,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus, enabled) = {
            let input = self.input.read(cx);
            (input.focus.clone(), input.enabled)
        };
        let bounds = prepainted.shifted;
        if enabled {
            window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        }
        if let Some(selection) = prepainted.selection.take() {
            window.paint_quad(selection);
        }
        let Some(line) = prepainted.line.take() else {
            return;
        };
        let _ = line.paint(bounds.origin, window.line_height(), gpui::TextAlign::Left, None, window, cx);
        if focus.is_focused(window)
            && let Some(cursor) = prepainted.cursor.take()
        {
            window.paint_quad(cursor);
        }
        let scroll = prepainted.scroll;
        self.input.update(cx, |input, _| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
            input.scroll = scroll;
        });
    }
}

impl Render for SearchInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let empty = self.edit.text().is_empty();
        crate::ui::identified("search")
            .track_focus(&self.focus)
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(px(if self.in_dialog { 34.0 } else { 26.0 }))
            .px_2()
            .rounded(px(theme::RADIUS))
            .border_1()
            .border_color(match (focused, self.in_dialog) {
                (true, _) => theme::accent(),
                (false, true) => theme::line(),
                (false, false) => theme::glass_edge(),
            })
            .bg(theme::raised())
            .text_sm()
            .text_color(theme::text())
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            // A press anywhere else gives the keys back. The view under the
            // box did that, but does not hear of a press that a heart, a
            // slider or the scrollbar keeps.
            // A name that is written is not done with by another button than the left one.
            .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                let done = !this.writes || ev.button == MouseButton::Left;
                if done && this.focus.is_focused(window) {
                    window.focus(&this.back, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .when(!self.writes, |d| d.child(crate::ui::icon(crate::assets::Icon::Search, 14.0, theme::text_faint())))
            .child(div().flex_grow_1().min_w_0().overflow_hidden().child(TextLine { input: cx.entity() }))
            .when_some(self.kept.filter(|_| !self.writes), |d, kept| {
                let mark = if kept { crate::assets::Icon::BookmarkFill } else { crate::assets::Icon::Bookmark };
                let hint = if kept { "board.rename" } else { "keep.search" };
                d.child(
                    crate::ui::round_button("search-keep", 18.0)
                        .hover(|s| s.bg(theme::raised_hover()))
                        .tooltip(crate::ui::tip(crate::i18n::t(hint)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(SearchEvent::Keep)))
                        .child(crate::ui::icon(mark, 14.0, theme::accent())),
                )
            })
            .when(!empty, |d| {
                d.child(
                    crate::ui::round_button("search-clear", 18.0)
                        .hover(|s| s.bg(theme::raised_hover()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx)))
                        .child(crate::ui::icon(crate::assets::Icon::Close, 12.0, theme::text_dim())),
                )
            })
    }
}
