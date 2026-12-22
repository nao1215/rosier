//! What was typed in the search box, and whether a path matches it. A file
//! stays when every word appears somewhere in its path below its library
//! folder, in any case.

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

#[cfg(test)]
mod tests {
    use super::*;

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
