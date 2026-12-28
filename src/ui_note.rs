//! The text of a sticky note of the board while it is written, over as many lines as
//! it takes. The search box and the board's name have one line (`search`).

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, GlobalElementId, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, Rgba, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle,
    Window, WrappedLine, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation as _;

/// How many changes can be taken back.
const STEPS: usize = 100;

pub enum NoteEvent {
    /// Esc or Ctrl+Enter. What was written stays.
    Done,
}

/// The note's text as it is written.
pub struct NoteInput {
    focus: FocusHandle,
    text: String,
    selected: Range<usize>,
    reversed: bool,
    /// What the IME composes.
    marked: Option<Range<usize>>,
    selecting: bool,
    /// The lines as they were drawn last, each with where it begins in the text.
    lines: Vec<(usize, WrappedLine)>,
    bounds: Bounds<Pixels>,
    line_h: Pixels,
    /// The cursor is at the end of a row that is wrapped, and not at the start of the next.
    /// Both are the same place in the text.
    row_end: bool,
    /// Where up and down keep to, across shorter lines.
    column: Option<Pixels>,
    /// How tall all lines are.
    height: Pixels,
    kept: String,
    before: Vec<String>,
    after: Vec<String>,
}

impl EventEmitter<NoteEvent> for NoteInput {}

impl NoteInput {
    pub fn new(text: &str, cx: &mut Context<Self>) -> Self {
        NoteInput {
            focus: cx.focus_handle(),
            text: text.to_owned(),
            selected: text.len()..text.len(),
            reversed: false,
            marked: None,
            selecting: false,
            lines: Vec::new(),
            bounds: Bounds::default(),
            line_h: px(20.0),
            row_end: false,
            column: None,
            height: px(0.0),
            kept: text.to_owned(),
            before: Vec::new(),
            after: Vec::new(),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    /// All of it, with what the IME still composes.
    pub fn written(&self) -> &str {
        &self.text
    }

    pub fn height(&self) -> f32 {
        f32::from(self.height)
    }

    fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn step(&self, at: usize, forward: bool) -> usize {
        let mut starts = self.text.grapheme_indices(true).map(|(i, _)| i);
        if forward {
            starts.find(|i| *i > at).unwrap_or(self.text.len())
        } else {
            starts.take_while(|i| *i < at).last().unwrap_or(0)
        }
    }

    fn go_to(&mut self, at: usize, select: bool, cx: &mut Context<Self>) {
        let from = if self.reversed { self.selected.end } else { self.selected.start };
        (self.selected, self.reversed) = match select {
            true if at < from => (at..from, true),
            true => (from..at, false),
            false => (at..at, false),
        };
        self.row_end = false;
        cx.notify();
    }

    /// Goes to the place in the text nearest to `p`, on the row that `p` is on.
    fn go_near(&mut self, p: Point<Pixels>, select: bool, cx: &mut Context<Self>) {
        let at = self.index_at(p);
        self.go_to(at, select, cx);
        self.row_end = self.place_of(at, false).y > p.y;
    }

    /// Where the cursor is drawn.
    fn cursor_place(&self) -> Point<Pixels> {
        self.place_of(self.cursor(), self.row_end)
    }

    /// Where `at` of the text is drawn, from the top left. Between two rows of a wrapped
    /// line it is the start of the second, or the end of the first with `row_end`.
    fn place_of(&self, at: usize, row_end: bool) -> Point<Pixels> {
        let mut y = px(0.0);
        for (k, (start, line)) in self.lines.iter().enumerate() {
            let ends = self.lines.get(k + 1).is_none_or(|(next, _)| at < *next);
            if ends {
                let starts = |b: &gpui::WrapBoundary| line.runs()[b.run_ix].glyphs[b.glyph_ix].index;
                let next = line.wrap_boundaries().iter().position(|b| starts(b) == at - start);
                if let Some(row) = next.filter(|_| !row_end) {
                    return point(px(0.0), y + self.line_h * (row + 1) as f32);
                }
                let p = line.position_for_index(at - start, self.line_h).unwrap_or_default();
                return point(p.x, y + p.y);
            }
            y += line.size(self.line_h).height;
        }
        Point::default()
    }

    /// The place in the text nearest to `p`, from the top left.
    fn index_at(&self, p: Point<Pixels>) -> usize {
        let mut y = px(0.0);
        for (k, (start, line)) in self.lines.iter().enumerate() {
            let h = line.size(self.line_h).height;
            if p.y < y + h || k + 1 == self.lines.len() {
                let at = point(p.x.max(px(0.0)), (p.y - y).max(px(0.0)).min(h - px(1.0)));
                let (Ok(i) | Err(i)) = line.closest_index_for_position(at, self.line_h);
                return start + i.min(line.len());
            }
            y += h;
        }
        0
    }

    fn line_step(&mut self, down: bool, select: bool, cx: &mut Context<Self>) {
        let at = self.cursor_place();
        let x = *self.column.get_or_insert(at.x);
        let y = if down { at.y + self.line_h } else { at.y - self.line_h };
        if y < px(0.0) {
            self.go_to(0, select, cx);
        } else if y >= self.height {
            self.go_to(self.text.len(), select, cx);
        } else {
            self.go_near(point(x, y + self.line_h / 2.0), select, cx);
        }
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_none() && self.text != self.kept {
            self.after.clear();
            self.before.push(std::mem::replace(&mut self.kept, self.text.clone()));
            if self.before.len() > STEPS {
                self.before.remove(0);
            }
        }
        (self.column, self.row_end) = (None, false);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn step_back(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (from, to) = if back { (&mut self.before, &mut self.after) } else { (&mut self.after, &mut self.before) };
        let Some(text) = from.pop() else { return };
        to.push(std::mem::replace(&mut self.kept, text.clone()));
        self.selected = text.len()..text.len();
        (self.text, self.reversed) = (text, false);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // While the IME composes, every key goes to it.
        if self.marked.is_some() {
            return;
        }
        let (key, m) = (ev.keystroke.key.as_str(), ev.keystroke.modifiers);
        let shortcut = crate::keys::shortcut(&m);
        if !matches!(key, "up" | "down") {
            self.column = None;
        }
        match key {
            "escape" => cx.emit(NoteEvent::Done),
            "enter" if shortcut => cx.emit(NoteEvent::Done),
            "enter" => self.replace_text_in_range(None, "\n", window, cx),
            "backspace" | "delete" => {
                if self.selected.is_empty() {
                    let to = self.step(self.cursor(), key == "delete");
                    self.go_to(to, true, cx);
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            "left" | "right" => {
                let right = key == "right";
                let to = match (self.selected.is_empty() || m.shift, right) {
                    (true, _) => self.step(self.cursor(), right),
                    (false, true) => self.selected.end,
                    (false, false) => self.selected.start,
                };
                self.go_to(to, m.shift, cx);
            }
            "up" | "down" => self.line_step(key == "down", m.shift, cx),
            "home" | "end" => {
                let at = self.cursor_place();
                let x = if key == "home" { px(0.0) } else { self.bounds.size.width * 4.0 };
                self.go_near(point(x, at.y + self.line_h / 2.0), m.shift, cx);
            }
            "a" if shortcut => (self.selected, self.reversed) = (0..self.text.len(), false),
            "z" if shortcut => self.step_back(!m.shift, window, cx),
            "c" | "x" if shortcut => {
                if !self.selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selected.clone()].to_string()));
                    if key == "x" {
                        self.replace_text_in_range(None, "", window, cx);
                    }
                }
            }
            "v" if shortcut => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace_text_in_range(None, &text.replace("\r\n", "\n").replace('\r', "\n"), window, cx);
                }
            }
            // Letters come in as text.
            _ => return,
        }
        cx.notify();
        cx.stop_propagation();
    }

    fn to_utf16(&self, at: usize) -> usize {
        self.text[..at.min(self.text.len())].encode_utf16().count()
    }

    fn index_of_utf16(&self, at: usize) -> usize {
        let mut n = 0;
        for (i, c) in self.text.char_indices() {
            if n >= at {
                return i;
            }
            n += c.len_utf16();
        }
        self.text.len()
    }

    fn range_of_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.index_of_utf16(r.start)..self.index_of_utf16(r.end)
    }

    /// Puts `text` in place of `range` or of what is composed or selected. Returns where.
    fn splice(&mut self, range: Option<Range<usize>>, text: &str) -> usize {
        let range = range.map(|r| self.range_of_utf16(&r)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.text.replace_range(range.clone(), text);
        range.start
    }
}

impl EntityInputHandler for NoteInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_of_utf16(&range);
        actual.replace(self.to_utf16(range.start)..self.to_utf16(range.end));
        Some(self.text[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let range = self.to_utf16(self.selected.start)..self.to_utf16(self.selected.end);
        Some(UTF16Selection { range, reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.to_utf16(r.start)..self.to_utf16(r.end))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.splice(range, text) + text.len();
        (self.selected, self.reversed, self.marked) = (at..at, false, None);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = self.splice(range, text);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        let start16 = self.to_utf16(start);
        self.selected = selected.map_or(start + text.len()..start + text.len(), |s| {
            self.range_of_utf16(&(start16 + s.start..start16 + s.end))
        });
        self.reversed = false;
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_of_utf16(&range);
        let (mut a, b) = (self.place_of(range.start, false), self.place_of(range.end, true));
        if range.is_empty() && range.start == self.cursor() {
            a = self.cursor_place();
        }
        let wide = if a.y == b.y { b.x - a.x } else { px(1.0) };
        Some(Bounds::new(bounds.origin + a, size(wide, self.line_h)))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let local = self.bounds.localize(&p)?;
        Some(self.to_utf16(self.index_at(local)))
    }
}

/// The lines, the selection and the cursor.
struct NoteText {
    input: Entity<NoteInput>,
    ink: Rgba,
}

impl Element for NoteText {
    type RequestLayoutState = ();
    type PrepaintState = Vec<(usize, WrappedLine)>;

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
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let style = window.text_style();
        let run = TextRun {
            len: 0,
            font: style.font(),
            color: self.ink.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let under = Some(UnderlineStyle { color: Some(run.color), thickness: px(1.0), wavy: false });
        let len = input.text.len();
        let m = input.marked.clone().unwrap_or(len..len);
        let runs: Vec<TextRun> = [(m.start, None), (m.len(), under), (len - m.end, None)]
            .into_iter()
            .filter(|(len, _)| *len > 0)
            .map(|(len, underline)| TextRun { len, underline, ..run.clone() })
            .collect();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let text: SharedString = input.text.clone().into();
        let shaped = window.text_system().shape_text(text, font_size, &runs, Some(bounds.size.width), None);
        // One for each line that Enter ends, each wrapped to the note.
        let mut start = 0;
        let mut lines = Vec::new();
        for line in shaped.unwrap_or_default() {
            let len = line.len();
            lines.push((start, line));
            start += len + 1;
        }
        lines
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        lines: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let line_h = window.line_height();
        let height: Pixels = lines.iter().map(|(_, l)| l.size(line_h).height).sum();
        let lines = std::mem::take(lines);
        let (focus, cursor, selected) = self.input.update(cx, |input, cx| {
            let grew = input.height != height;
            (input.lines, input.bounds, input.line_h, input.height) = (lines, bounds, line_h, height);
            if grew {
                // The note grows with it.
                cx.notify();
            }
            let selected: Vec<(Point<Pixels>, Point<Pixels>)> = input.selected_parts();
            (input.focus.clone(), input.cursor_place(), selected)
        });
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let shade = Rgba { a: 0.22, ..self.ink };
        for (from, to) in selected {
            window.paint_quad(fill(Bounds::from_corners(bounds.origin + from, bounds.origin + to), shade));
        }
        let mut origin = bounds.origin;
        let lines = self.input.update(cx, |input, _| std::mem::take(&mut input.lines));
        for (_, line) in &lines {
            let _ = line.paint(origin, line_h, gpui::TextAlign::Left, None, window, cx);
            origin.y += line.size(line_h).height;
        }
        self.input.update(cx, |input, _| input.lines = lines);
        if focus.is_focused(window) {
            window.paint_quad(fill(Bounds::new(bounds.origin + cursor, size(px(1.5), line_h)), self.ink));
        }
    }
}

impl NoteInput {
    /// The rectangles that the selection covers, a row each.
    fn selected_parts(&self) -> Vec<(Point<Pixels>, Point<Pixels>)> {
        if self.selected.is_empty() {
            return Vec::new();
        }
        let (a, b) = (self.place_of(self.selected.start, false), self.place_of(self.selected.end, true));
        let wide = self.bounds.size.width;
        let mut out = Vec::new();
        let mut y = a.y;
        while y <= b.y + px(0.5) {
            let from = if y == a.y { a.x } else { px(0.0) };
            let to = if (y - b.y).abs() < px(0.5) { b.x } else { wide };
            out.push((point(from, y), point(to, y + self.line_h)));
            y += self.line_h;
        }
        out
    }
}

/// `input` as it is drawn on a note, in `ink`.
pub fn note_text(input: &Entity<NoteInput>, ink: Rgba, cx: &App) -> impl IntoElement + use<> {
    let (focus, view) = (input.read(cx).focus.clone(), input.clone());
    let (down, moved, up, key) = (view.clone(), view.clone(), view.clone(), view.clone());
    crate::ui::identified("note-text")
        .track_focus(&focus)
        .size_full()
        .cursor(CursorStyle::IBeam)
        .on_key_down(move |ev: &KeyDownEvent, window, cx| key.update(cx, |i, cx| i.on_key(ev, window, cx)))
        .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            down.update(cx, |i, cx| {
                window.focus(&i.focus, cx);
                i.selecting = true;
                i.go_near(ev.position - i.bounds.origin, ev.modifiers.shift, cx);
            });
        })
        .on_mouse_move(move |ev: &MouseMoveEvent, _, cx| {
            moved.update(cx, |i, cx| {
                if i.selecting && ev.pressed_button == Some(MouseButton::Left) {
                    i.go_near(ev.position - i.bounds.origin, true, cx);
                }
            });
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| up.update(cx, |i, _| i.selecting = false))
        .child(div().size_full().child(NoteText { input: view, ink }))
}
