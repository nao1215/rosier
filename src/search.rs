//! The library's search box and its matching. The box narrows the grid as
//! you type. A file stays when every word appears somewhere in its path
//! below its library folder, in any case.
//!
//! The box is a one-line text field after gpui's input example. It takes
//! text from the system's input method, so Japanese, Chinese and Korean
//! come in through the IME, and the text being composed is left out of the
//! search until it is committed.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme;

/// `s` as the search compares it. Letters go to lower case, full-width
/// Latin letters and digits to their ASCII forms, and `\` to `/`, so a
/// Windows path matches a query typed with either. Letters written with a
/// combining mark are composed first, so a name from macOS ("が" as "か"
/// and the mark) matches the word typed.
pub fn fold(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    let mut out = String::with_capacity(s.len());
    for c in s.nfc() {
        let c = match c {
            // Full-width ASCII (Ａ, ｂ, ３), which an IME left in
            // full-width mode types.
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            c => c,
        };
        match c {
            // Also the full-width one, made ASCII above.
            '\\' => out.push('/'),
            // German sharp s, which lower case leaves as it is, matches "ss"
            // as a case fold does.
            'ß' | 'ẞ' => out.push_str("ss"),
            // Greek sigma at the end of a word is the same letter.
            'ς' => out.push('σ'),
            c => out.extend(c.to_lowercase()),
        }
    }
    // Again, for the letters composed in lower case alone (ǰ has no capital).
    if out.is_ascii() { out } else { out.nfc().collect() }
}

/// The most words a search looks for.
const MAX_WORDS: usize = 16;

/// What was typed, split into folded words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    words: Vec<String>,
}

impl Query {
    /// A word typed twice is looked for once. Past `MAX_WORDS` words the
    /// rest are left out, so a long paste does not hold up the window.
    pub fn new(text: &str) -> Self {
        let mut words: Vec<String> = Vec::new();
        for w in fold(text).split_whitespace() {
            if words.len() == MAX_WORDS {
                break;
            }
            if !words.iter().any(|v| v == w) {
                words.push(w.to_owned());
            }
        }
        Query { words }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Whether every word is in `key`, a path folded by `fold`.
    pub fn matches(&self, key: &str) -> bool {
        self.words.iter().all(|w| key.contains(w.as_str()))
    }
}

/// What the box tells rosier.
pub enum SearchEvent {
    /// The text left after the part being composed changed.
    Changed,
    /// Enter, Down or Tab goes to the tiles.
    Confirm,
    /// Esc on an empty box gives the keys back.
    Leave,
}

pub struct SearchInput {
    focus: FocusHandle,
    /// Where the keys go back to when the box lets them go.
    back: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected: Range<usize>,
    reversed: bool,
    /// The text the IME is composing, underlined and not yet searched for.
    marked: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    selecting: bool,
    /// What was last searched for, so a cursor move searches nothing anew.
    searched: String,
    /// How far the line is moved left so the cursor stays in the box.
    scroll: Pixels,
    /// Off while a dialog covers the library, so the box takes no clicks
    /// and no text.
    enabled: bool,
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
            content: SharedString::default(),
            placeholder,
            selected: 0..0,
            reversed: false,
            marked: None,
            last_layout: None,
            last_bounds: None,
            selecting: false,
            searched: String::new(),
            scroll: px(0.0),
            enabled: true,
        }
    }

    /// The text to search for, without the part being composed.
    pub fn text(&self) -> String {
        match &self.marked {
            Some(m) => format!("{}{}", &self.content[..m.start], &self.content[m.end..]),
            None => self.content.to_string(),
        }
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// Takes the keys, with the text selected so typing replaces it.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.selected = 0..self.content.len();
        self.reversed = false;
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
        self.content = SharedString::default();
        self.selected = 0..0;
        self.reversed = false;
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        self.changed(cx);
    }

    /// Puts `text` in the box, as if typed (the UI tests).
    #[cfg(test)]
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = text.to_owned().into();
        self.selected = text.len()..text.len();
        self.marked = None;
        self.changed(cx);
    }

    /// Composes `text` with the IME, not yet committed (the UI tests).
    #[cfg(test)]
    pub fn set_composing(&mut self, text: &str, cx: &mut Context<Self>) {
        let at = self.content.len();
        self.content = format!("{}{text}", self.content).into();
        self.marked = Some(at..at + text.len());
        self.selected = self.content.len()..self.content.len();
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        // While the IME composes, the search stays as it was. Composing over
        // a selection would otherwise search for the rest, often nothing.
        if self.marked.is_some() {
            cx.notify();
            return;
        }
        let text = self.text();
        if text != self.searched {
            self.searched = text;
            cx.emit(SearchEvent::Changed);
        }
        cx.notify();
    }

    /// The keys the box handles itself. The rest (letters, digits) come in
    /// as text from the system. While the IME composes, every key is its.
    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Under a dialog the keys are the dialog's.
        if self.marked.is_some() || !self.enabled {
            return;
        }
        let key = ev.keystroke.key.as_str();
        let mods = &ev.keystroke.modifiers;
        let shortcut = crate::keys::shortcut(mods);
        match key {
            "backspace" | "delete" => {
                if self.selected.is_empty() {
                    let to = if key == "backspace" {
                        self.previous_boundary(self.cursor())
                    } else {
                        self.next_boundary(self.cursor())
                    };
                    self.select_to(to, cx);
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            "left" | "right" => {
                let to = if key == "left" {
                    if self.selected.is_empty() || mods.shift {
                        self.previous_boundary(self.cursor())
                    } else {
                        self.selected.start
                    }
                } else if self.selected.is_empty() || mods.shift {
                    self.next_boundary(self.cursor())
                } else {
                    self.selected.end
                };
                if mods.shift { self.select_to(to, cx) } else { self.move_to(to, cx) }
            }
            "home" | "end" => {
                let to = if key == "home" { 0 } else { self.content.len() };
                if mods.shift { self.select_to(to, cx) } else { self.move_to(to, cx) }
            }
            "a" if shortcut => {
                self.move_to(0, cx);
                self.select_to(self.content.len(), cx);
            }
            "c" | "x" if shortcut => {
                if !self.selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_string()));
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
            "escape" if !self.content.is_empty() => self.clear(window, cx),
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
        let at = self.index_for(ev.position);
        if ev.modifiers.shift { self.select_to(at, cx) } else { self.move_to(at, cx) }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.select_to(self.index_for(ev.position), cx);
        }
    }

    /// `at` within the text and on a character's start. A click hit-tested
    /// against the line painted before the text changed can land past it.
    fn clamped(&self, at: usize) -> usize {
        let mut at = at.min(self.content.len());
        while !self.content.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    pub(crate) fn move_to(&mut self, at: usize, cx: &mut Context<Self>) {
        let at = self.clamped(at);
        self.selected = at..at;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, at: usize, cx: &mut Context<Self>) {
        let at = self.clamped(at);
        self.selected = self.clamped(self.selected.start)..self.clamped(self.selected.end);
        if self.reversed {
            self.selected.start = at;
        } else {
            self.selected.end = at;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        cx.notify();
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn index_for(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (self.last_bounds.as_ref(), self.last_layout.as_ref()) else {
            return 0;
        };
        if self.content.is_empty() || position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        line.closest_index_for_x(position.x - bounds.left())
    }

    fn previous_boundary(&self, at: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(i, _)| (i < at).then_some(i)).unwrap_or(0)
    }

    fn next_boundary(&self, at: usize) -> usize {
        self.content.grapheme_indices(true).find_map(|(i, _)| (i > at).then_some(i)).unwrap_or(self.content.len())
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let (mut utf8, mut utf16) = (0, 0);
        for c in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += c.len_utf16();
            utf8 += c.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let (mut utf8, mut utf16) = (0, 0);
        for c in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += c.len_utf8();
            utf16 += c.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end)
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
        let range = self.range_from_utf16(&range_utf16);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected), reversed: self.reversed })
    }

    fn set_selected_text_range(&mut self, range_utf16: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.range_from_utf16(&range_utf16);
        self.reversed = false;
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        self.changed(cx);
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        // The box holds one line, so a pasted line break is a space.
        let text = text.replace(['\r', '\n'], " ");
        self.content = format!("{}{text}{}", &self.content[..range.start], &self.content[range.end..]).into();
        let at = range.start + text.len();
        self.selected = at..at;
        self.reversed = false;
        self.marked = None;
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
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        self.content = format!("{}{text}{}", &self.content[..range.start], &self.content[range.end..]).into();
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        let start16 = self.offset_to_utf16(range.start);
        let len16 = text.encode_utf16().count();
        self.selected = selected_utf16
            .map(|s| self.range_from_utf16(&(start16 + s.start.min(len16)..start16 + s.end.min(len16))))
            .unwrap_or_else(|| range.start + text.len()..range.start + text.len());
        self.reversed = false;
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
        if line.text != self.content {
            return None;
        }
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let local = self.last_bounds?.localize(&p)?;
        let line = self.last_layout.as_ref()?;
        if line.text != self.content {
            return None;
        }
        Some(self.offset_to_utf16(line.closest_index_for_x(local.x)))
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
        let (shown, color) = if input.content.is_empty() {
            (input.placeholder.clone(), theme::text_faint().into())
        } else {
            (input.content.clone(), style.color)
        };
        let run = TextRun {
            len: shown.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match input.marked.as_ref().filter(|_| !input.content.is_empty()) {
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
        let cursor_x = if input.content.is_empty() { px(0.0) } else { line.x_for_index(input.cursor()) };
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
        let (selection, cursor) = if input.selected.is_empty() {
            let x = if input.content.is_empty() { px(0.0) } else { line.x_for_index(input.cursor()) };
            (
                None,
                Some(fill(
                    Bounds::new(point(bounds.left() + x, bounds.top()), size(px(1.5), bounds.size.height)),
                    theme::accent(),
                )),
            )
        } else {
            let (a, b) = (line.x_for_index(input.selected.start), line.x_for_index(input.selected.end));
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
        let empty = self.content.is_empty();
        div()
            .id("search")
            .track_focus(&self.focus)
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(px(26.0))
            .px_2()
            .rounded(px(theme::RADIUS))
            .border_1()
            .border_color(if focused { theme::accent() } else { theme::glass_edge() })
            .bg(theme::raised())
            .text_sm()
            .text_color(theme::text())
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(crate::ui::icon(crate::assets::Icon::Search, 14.0, theme::text_faint()))
            .child(div().flex_grow_1().min_w_0().overflow_hidden().child(TextLine { input: cx.entity() }))
            .when(!empty, |d| {
                d.child(
                    div()
                        .id("search-clear")
                        .flex_none()
                        .size(px(18.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::raised_hover()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx)))
                        .child(crate::ui::icon(crate::assets::Icon::Close, 12.0, theme::text_dim())),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    /// A name written decomposed (macOS, a ZIP made there: "が" as "か" and
    /// a combining mark) matches the word typed composed, and the other way.
    #[test]
    fn decomposed_names_match_composed_words() {
        assert_eq!(super::fold("J\u{30C}"), super::fold("j\u{30C}"), "composed in lower case alone");
        let names = ["か\u{3099}いこく", "Cafe\u{301}", "ポスター"];
        for (word, name) in [("がい", names[0]), ("café", names[1]), ("ホ\u{309A}ス", names[2])] {
            assert!(Query::new(word).matches(&fold(name)), "{word} in {name}");
        }
    }

    use super::*;

    #[test]
    fn fold_ignores_case_width_and_slashes() {
        assert_eq!(fold("Ｔｒｉｐ２０２４"), "trip2024");
        assert_eq!(fold("Summer\\Beach.JPG"), "summer/beach.jpg");
        assert_eq!(fold("ÄÖ"), "äö");
        // Kana stay as they are, since the IME already gives what was meant.
        assert_eq!(fold("夏の海"), "夏の海");
    }

    #[test]
    fn sharp_s_and_the_full_width_backslash_fold_too() {
        assert_eq!(fold("STRASSE"), fold("Straße"));
        assert!(Query::new("ｔｒｉｐ＼海").matches(&fold("Trip/海.jpg")));
    }

    #[test]
    fn final_sigma_matches_sigma() {
        assert!(Query::new("ος").matches(&fold("ΟΣ.jpg")));
    }

    #[test]
    fn a_long_paste_looks_for_each_word_once_and_at_most_sixteen() {
        assert_eq!(Query::new(&"jpg ".repeat(1000)).words, vec!["jpg"]);
        let many: String = (0..100).map(|k| format!("w{k} ")).collect();
        assert_eq!(Query::new(&many).words.len(), MAX_WORDS);
    }

    #[test]
    fn every_word_has_to_match() {
        let q = Query::new("beach  2024");
        assert!(q.matches("trips/2024/beach.jpg"));
        assert!(!q.matches("trips/2023/beach.jpg"));
        assert!(Query::new("   ").is_empty());
        assert!(Query::new("　").is_empty());
        assert!(Query::new("ＢＥＡＣＨ").matches("beach.jpg"));
    }
}
