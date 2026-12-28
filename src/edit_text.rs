//! A text that is edited, for the search box and the sticky notes. The system's input
//! methods count in UTF-16, and rosier in bytes.

use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation as _;

/// The place one character, as people count them, after `at` or before it.
fn step(text: &str, at: usize, forward: bool) -> usize {
    // From `at` on, as a pasted text can be long.
    if forward {
        at + text[at..].graphemes(true).next().map_or(0, str::len)
    } else {
        text[..at].grapheme_indices(true).next_back().map_or(0, |(i, _)| i)
    }
}

/// Byte `at` counted in UTF-16.
pub fn to_utf16(text: &str, at: usize) -> usize {
    text.char_indices().take_while(|(i, _)| *i < at).map(|(_, c)| c.len_utf16()).sum()
}

/// The byte at `at` counted in UTF-16. Within a character it is the end of that.
pub fn from_utf16(text: &str, at: usize) -> usize {
    let mut n = 0;
    let start = |(i, c): (usize, char)| {
        let there = n >= at;
        n += c.len_utf16();
        there.then_some(i)
    };
    text.char_indices().find_map(start).unwrap_or(text.len())
}

fn range_to_utf16(text: &str, r: &Range<usize>) -> Range<usize> {
    to_utf16(text, r.start)..to_utf16(text, r.end)
}

pub fn range_from_utf16(text: &str, r: &Range<usize>) -> Range<usize> {
    from_utf16(text, r.start)..from_utf16(text, r.end)
}

/// How many changes of a text can be taken back, and how many bytes they may take.
const STEPS: usize = 100;
const STEPS_BYTES: usize = 1 << 20;

/// A text with what is selected in it, what the IME composes and what can be taken back.
#[derive(Default)]
pub struct Edit {
    text: String,
    selected: Range<usize>,
    /// The cursor is at the start of what is selected.
    reversed: bool,
    marked: Option<Range<usize>>,
    /// The text as it was noted last (see `noted`).
    kept: String,
    before: Vec<String>,
    after: Vec<String>,
    /// The text that is there now is not to be taken back to.
    forgotten: bool,
}

impl Edit {
    /// Has `text` from the beginning, with the cursor at its end.
    pub fn new(text: &str) -> Self {
        Edit { text: text.to_owned(), selected: text.len()..text.len(), kept: text.to_owned(), ..Edit::default() }
    }

    /// All of it, with what is still composed.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text without what is still composed.
    pub fn done(&self) -> String {
        match &self.marked {
            Some(m) => format!("{}{}", &self.text[..m.start], &self.text[m.end..]),
            None => self.text.clone(),
        }
    }

    pub fn selected(&self) -> &Range<usize> {
        &self.selected
    }

    pub fn reversed(&self) -> bool {
        self.reversed
    }

    pub fn marked(&self) -> Option<&Range<usize>> {
        self.marked.as_ref()
    }

    pub fn cursor(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    /// Moves the cursor to `at`, or selects from where it was. A click on a line drawn
    /// before the text changed can say a place past its end or within a character.
    pub fn go_to(&mut self, at: usize, select: bool) {
        let at = self.text.floor_char_boundary(at);
        let from = if self.reversed { self.selected.end } else { self.selected.start };
        (self.selected, self.reversed) = match select {
            true if at < from => (at..from, true),
            true => (from..at, false),
            false => (at..at, false),
        };
    }

    pub fn select_all(&mut self) {
        (self.selected, self.reversed) = (0..self.text.len(), false);
    }

    /// Left or right. Without Shift it leaves what is selected at that end.
    pub fn arrow(&mut self, right: bool, select: bool) {
        let to = match (self.selected.is_empty() || select, right) {
            (true, _) => step(&self.text, self.cursor(), right),
            (false, true) => self.selected.end,
            (false, false) => self.selected.start,
        };
        self.go_to(to, select);
    }

    /// Selects what Backspace takes, or Delete with `forward`, unless something is.
    pub fn select_to_delete(&mut self, forward: bool) {
        if self.selected.is_empty() {
            self.go_to(step(&self.text, self.cursor(), forward), true);
        }
    }

    /// What is selected, to be copied.
    pub fn picked(&self) -> Option<&str> {
        (!self.selected.is_empty()).then(|| &self.text[self.selected.clone()])
    }

    /// Puts `text` in place of `range` or of what is composed or selected. Returns where.
    fn splice(&mut self, range: Option<Range<usize>>, text: &str) -> usize {
        let given = range.map(|r| range_from_utf16(&self.text, &r));
        let range = given.or(self.marked.take()).unwrap_or(self.selected.clone());
        self.text.replace_range(range.clone(), text);
        self.reversed = false;
        range.start
    }

    /// Has `text` where `range` says in UTF-16, and the cursor after it.
    pub fn put(&mut self, range: Option<Range<usize>>, text: &str) {
        let at = self.splice(range, text) + text.len();
        (self.selected, self.marked) = (at..at, None);
    }

    /// The same for what the IME composes, which says what is `selected` in it.
    pub fn compose(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>) {
        let start = self.splice(range, text);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        self.selected = selected_in(&self.text, start, text, selected);
    }

    /// What is composed is part of the text now.
    pub fn unmark(&mut self) {
        self.marked = None;
    }

    /// Notes that the text changed, for it to be taken back. Returns whether it did. What
    /// is still composed is no change yet.
    pub fn noted(&mut self) -> bool {
        if self.marked.is_some() || self.text == self.kept {
            return false;
        }
        self.after.clear();
        let was = std::mem::replace(&mut self.kept, self.text.clone());
        if !std::mem::take(&mut self.forgotten) {
            self.before.push(was);
        }
        let mut room = STEPS_BYTES;
        let keep = self.before.iter().rev().take(STEPS).take_while(|t| {
            room = room.saturating_sub(t.len() + 1);
            room > 0
        });
        let drop = self.before.len() - keep.count();
        self.before.drain(..drop);
        true
    }

    /// Takes the last change back, or makes it again. Returns whether there was one.
    pub fn step_back(&mut self, back: bool) -> bool {
        let (from, to) = if back { (&mut self.before, &mut self.after) } else { (&mut self.after, &mut self.before) };
        let Some(text) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.kept, text.clone()));
        (self.selected, self.reversed) = (text.len()..text.len(), false);
        self.text = text;
        true
    }

    /// Forgets what could be taken back.
    pub fn forget_steps(&mut self) {
        (self.before, self.after, self.forgotten) = (Vec::new(), Vec::new(), true);
    }

    pub fn len_utf16(&self) -> usize {
        self.text.encode_utf16().count()
    }

    pub fn selected_utf16(&self) -> Range<usize> {
        range_to_utf16(&self.text, &self.selected)
    }

    pub fn select_utf16(&mut self, range: &Range<usize>) {
        (self.selected, self.reversed) = (range_from_utf16(&self.text, range), false);
    }

    pub fn marked_utf16(&self) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| range_to_utf16(&self.text, r))
    }

    /// The text at `range` of UTF-16, with the range it is, which has whole characters.
    pub fn part_utf16(&self, range: &Range<usize>) -> (String, Range<usize>) {
        let range = range_from_utf16(&self.text, range);
        (self.text[range.clone()].to_string(), range_to_utf16(&self.text, &range))
    }
}

/// What is selected once an input method put `composed` at `start` of `text`. It says it
/// from there, in UTF-16, or leaves the cursor at the end.
fn selected_in(text: &str, start: usize, composed: &str, says: Option<Range<usize>>) -> Range<usize> {
    let end = start + composed.len();
    let within = |s: Range<usize>| {
        let r = range_from_utf16(composed, &s);
        start + r.start..start + r.end
    };
    debug_assert_eq!(text.get(start..end), Some(composed));
    says.map_or(end..end, within)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Characters of one to four bytes, one of several code points, and places within them.
    #[test]
    fn places_are_the_same_in_both_counts() {
        let text = "aé猫🦉👩‍🌾z";
        for (i, _) in text.char_indices().chain([(text.len(), ' ')]) {
            assert_eq!(to_utf16(text, i), text[..i].encode_utf16().count());
            assert_eq!(from_utf16(text, to_utf16(text, i)), i);
        }
        let owl = text.find('🦉').unwrap();
        assert_eq!(from_utf16(text, to_utf16(text, owl) + 1), owl + 4);
        assert_eq!((from_utf16(text, 999), to_utf16(text, 999)), (text.len(), text.encode_utf16().count()));
        let farmer = text.find('👩').unwrap();
        assert_eq!((step(text, farmer, true), step(text, text.len() - 1, false)), (text.len() - 1, farmer));
        assert_eq!((step(text, 0, false), step(text, text.len(), true)), (0, text.len()));
        assert_eq!(step("", 0, true), 0);
    }

    #[test]
    fn what_is_composed_is_selected_within_it() {
        let text = "x🦉猫y";
        assert_eq!(selected_in(text, 1, "🦉猫", None), 8..8);
        assert_eq!(selected_in(text, 1, "🦉猫", Some(2..3)), 5..8);
        assert_eq!(selected_in(text, 1, "🦉猫", Some(0..99)), 1..8, "no further than it goes");
    }

    #[test]
    fn what_is_selected_goes_with_the_cursor() {
        let mut e = Edit::new("ab🦉cd");
        e.arrow(false, true);
        e.arrow(false, true);
        e.arrow(false, true);
        assert_eq!((e.picked(), e.cursor(), e.reversed()), (Some("🦉cd"), 2, true));
        // Past where it began, it turns round.
        e.go_to(0, false);
        e.go_to(2, true);
        assert_eq!((e.picked(), e.reversed()), (Some("ab"), false));
        e.arrow(false, false);
        assert_eq!((e.cursor(), e.picked()), (0, None));
        e.go_to(4, false);
        assert_eq!(e.cursor(), 2, "not within a character");
        e.go_to(99, false);
        e.select_to_delete(false);
        e.put(None, "");
        assert_eq!(e.text(), "ab🦉c");
    }

    #[test]
    fn what_is_composed_is_one_step() {
        let mut e = Edit::new("a");
        e.compose(None, "ね", None);
        assert!(!e.noted());
        e.compose(None, "猫", Some(0..1));
        assert_eq!((e.done(), e.text(), e.picked()), ("a".into(), "a猫", Some("猫")));
        e.unmark();
        assert!(e.noted() && !e.noted());
        assert!(e.step_back(true) && !e.step_back(true));
        assert_eq!(e.text(), "a");
        assert!(e.step_back(false));
        assert_eq!((e.text(), e.cursor()), ("a猫", 4));
        e.forget_steps();
        e.put(None, "b");
        assert!(e.noted() && !e.step_back(true), "nothing before it is kept");
    }

    #[test]
    fn long_texts_are_not_all_kept() {
        let mut e = Edit::default();
        let long = "x".repeat(STEPS_BYTES / 4);
        for _ in 0..8 {
            e.select_all();
            e.put(None, &format!("{long}{}", e.before.len()));
            e.noted();
        }
        assert!(e.before.iter().map(String::len).sum::<usize>() <= STEPS_BYTES);
        assert!(e.before.len() >= 3);
        let mut e = Edit::default();
        (0..STEPS + 9).for_each(|_| {
            e.put(None, "a");
            e.noted();
        });
        assert_eq!(e.before.len(), STEPS);
    }

    #[test]
    fn a_step_in_a_long_text_is_quick() {
        let text = "a".repeat(1 << 20);
        let began = std::time::Instant::now();
        let mut at = text.len();
        for _ in 0..1000 {
            at = step(&text, at, false);
        }
        assert_eq!(at, text.len() - 1000);
        assert_eq!(step(&text, at, true), at + 1);
        assert!(began.elapsed() < std::time::Duration::from_millis(500));
    }
}
