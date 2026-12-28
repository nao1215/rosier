//! Places in a text that is edited, for the search box and the sticky notes. The system's
//! input methods count in UTF-16, and rosier in bytes.

use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation as _;

/// The place one character, as people count them, after `at` or before it.
pub fn step(text: &str, at: usize, forward: bool) -> usize {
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

pub fn range_to_utf16(text: &str, r: &Range<usize>) -> Range<usize> {
    to_utf16(text, r.start)..to_utf16(text, r.end)
}

pub fn range_from_utf16(text: &str, r: &Range<usize>) -> Range<usize> {
    from_utf16(text, r.start)..from_utf16(text, r.end)
}

/// What is selected once an input method put `composed` at `start` of `text`. It says it
/// from there, in UTF-16, or leaves the cursor at the end.
pub fn selected_in(text: &str, start: usize, composed: &str, says: Option<Range<usize>>) -> Range<usize> {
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
