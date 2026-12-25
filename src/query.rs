//! What was typed in the search box, and whether a path matches it.
//!
//! A file stays when every word appears somewhere in its path below its library
//! folder, whichever way it is written, and no word typed after a hyphen does.

/// `s` as the search compares it.
///
/// Letters go to lower case, full-width Latin letters and digits to their ASCII
/// forms, katakana (half-width too) to hiragana, and `\` to `/`, so a Windows
/// path matches a query typed with either. Punctuation and spaces are left out,
/// except the `/` between a folder and its files. Letters written with a
/// combining mark are composed first, so a name from macOS ("が" as "か" and the
/// mark) matches the word typed.
pub fn fold(s: &str) -> String {
    use unicode_normalization::{UnicodeNormalization as _, char::decompose_compatible};
    let mut out = String::with_capacity(s.len());
    // Most names, and nothing in them to compose.
    if s.is_ascii() {
        out.extend(s.chars().map(slash).filter(|&c| !left_out(c)).map(|c| c.to_ascii_lowercase()));
        return out;
    }
    let mut wide = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            // Half-width katakana, whose marks (ﾞ) come after their letter,
            // and full-width ASCII (Ａ, ｂ, ３), which an IME left in
            // full-width mode types.
            '\u{FF01}'..='\u{FF9F}' => decompose_compatible(c, |c| wide.push(c)),
            c => wide.push(c),
        }
    }
    for c in wide.nfc().map(slash).filter(|&c| !left_out(c)) {
        match c {
            // German sharp s, which lower case leaves as it is, matches "ss"
            // as a case fold does.
            'ß' | 'ẞ' => out.push_str("ss"),
            // Greek sigma at the end of a word is the same letter.
            'ς' => out.push('σ'),
            // Each katakana is as far from its hiragana.
            // Those with no hiragana of their own (ヷ) are the letter and the
            // mark, which stay apart.
            'ヷ'..='ヺ' => out.extend([['わ', 'ゐ', 'ゑ', 'を'][c as usize - 'ヷ' as usize], '\u{3099}']),
            'ァ'..='ヶ' | 'ヽ' | 'ヾ' => out.extend(char::from_u32(c as u32 - 0x60)),
            c => out.extend(c.to_lowercase()),
        }
    }
    // Again, for the letters composed in lower case alone (ǰ has no capital).
    if out.is_ascii() { out } else { out.nfc().collect() }
}

/// What a path is searched in. It is the folded path, then its extension with
/// the dot, which `fold` leaves out.
pub fn key(path: &str) -> String {
    let mut key = fold(path);
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if let Some((_, extension)) = name.rsplit_once('.') {
        // No word has a line break, so none reaches across it.
        key.push_str("\n.");
        key.push_str(&fold(extension));
    }
    key
}

fn slash(c: char) -> char {
    if c == '\\' { '/' } else { c }
}

/// Whether `c` is punctuation file names have, or a space.
///
/// This is Latin punctuation, the general ones (‐ – … “ ”) and CJK (、・「」
/// 【】〜). The long vowel mark (ー), a letter, and signs (★ ♪) are not.
fn left_out(c: char) -> bool {
    match c {
        '/' => false,
        c if c.is_ascii() => c.is_ascii_punctuation() || c.is_ascii_whitespace(),
        '¡' | '§' | '«' | '¶' | '·' | '»' | '¿' => true,
        '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205E}' | '\u{2212}' => true,
        // Armenian, Hebrew, Arabic, Indian and Ethiopic.
        '՚'..='՟' | '־' | '׀' | '׃' | '׳' | '״' | '،' | '؍' | '؛'..='؟' | '٪'..='٭' | '۔' => true,
        '।' | '॥' | '፡'..='፨' => true,
        '、'..='〃' | '〈'..='】' | '〔'..='〟' | '〰' | '゠' | '・' => true,
        c => c.is_whitespace(),
    }
}

/// The most words a search looks for.
const MAX_WORDS: usize = 16;

/// What was typed, split into folded words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    words: Vec<String>,
    /// Those typed after a hyphen, which must not be there.
    without: Vec<String>,
}

impl Query {
    /// Reads what was typed. A word typed twice is looked for once. Past
    /// `MAX_WORDS` words the rest are left out, so a long paste does not hold
    /// up the window.
    pub fn new(text: &str) -> Self {
        let mut query = Query::default();
        for typed in text.split_whitespace() {
            if query.words.len() + query.without.len() == MAX_WORDS {
                break;
            }
            // Full-width too, and the minus sign.
            let word = typed.trim_start_matches(['-', '－', '−']);
            let list = if word.len() < typed.len() { &mut query.without } else { &mut query.words };
            // `.ts` is the extension, not the letters somewhere in a name.
            let dot = if word.starts_with(['.', '．']) { "." } else { "" };
            let word = match fold(word) {
                word if word.is_empty() => word,
                word => format!("{dot}{word}"),
            };
            if !word.is_empty() && !list.contains(&word) {
                list.push(word);
            }
        }
        query
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.without.is_empty()
    }

    /// Whether every word is in `key` (see the function `key`), and none of
    /// those to leave out.
    pub fn matches(&self, key: &str) -> bool {
        self.matches_either(key, "")
    }

    /// Whether every word is in `key` or in `prompt` (folded, empty without
    /// one), and none of those to leave out is in either.
    pub fn matches_either(&self, key: &str, prompt: &str) -> bool {
        let there = |w: &String| key.contains(w.as_str()) || prompt.contains(w.as_str());
        self.words.iter().all(there) && !self.without.iter().any(there)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name written decomposed (macOS, or a ZIP made there, with "が" as "か"
    /// and a combining mark) matches the word typed composed, and the other
    /// way.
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
        assert_eq!(fold("Summer\\Beach.JPG"), "summer/beachjpg");
        assert_eq!(fold("ÄÖ"), "äö");
        assert_eq!(fold("夏の海"), "夏の海");
    }

    #[test]
    fn hiragana_katakana_and_half_width_katakana_are_the_same() {
        let names = ["ワンピース 01.cbz", "わんぴーす 01.cbz", "ﾜﾝﾋﾟｰｽ 01.cbz", "ワンヒ\u{309A}ース 01.cbz"];
        for word in ["わんぴーす", "ワンピース", "ﾜﾝﾋﾟｰｽ"] {
            for name in names {
                assert!(Query::new(word).matches(&fold(name)), "{word} in {name}");
            }
        }
        assert_eq!(fold("ヴァガボンド"), fold("ｳﾞｧｶﾞﾎﾞﾝﾄﾞ"));
        assert_eq!(fold("ゔ"), fold("ヴ"));
        assert!(Query::new("わ\u{3099}").matches(&fold("ヷ.jpg")) && Query::new("ﾜﾞ").matches(&fold("ヷ.jpg")));
        assert!(!Query::new("はは").matches(&fold("ぱぱ")), "the marks still count");
    }

    #[test]
    fn punctuation_and_spaces_make_no_difference() {
        for (text, name) in [
            ("vol 3", "Vol.3.cbz"),
            ("vol.3", "vol 3.cbz"),
            ("vol3", "Vol_3.cbz"),
            ("abc123", "ABC-123.mp4"),
            ("abc-123", "abc123.mp4"),
            ("ＡＢＣ－１２３", "abc 123.mp4"),
            ("ドクタースランプ", "ドクター・スランプ.zip"),
            ("夏(1)", "夏【1】.jpg"),
            ("abc123", "ABC،123.jpg"),
            ("क ख", "क।ख.jpg"),
        ] {
            assert!(Query::new(text).matches(&fold(name)), "{text} in {name}");
        }
        assert!(!Query::new("day2img").matches(&fold("day2/img.jpg")), "a folder and its file stay apart");
        assert!(Query::new("day2/img").matches(&fold("day2/img.jpg")));
        // Signs that are not punctuation, and marks of other scripts, stay.
        assert!(!Query::new("★").matches(&fold("a.jpg")));
        assert_ne!(fold("กิน"), fold("กน"));
        assert!(Query::new(" - . 、").is_empty(), "nothing left to look for");
    }

    #[test]
    fn a_word_after_a_hyphen_is_left_out() {
        let q = Query::new("beach -2023");
        assert!(q.matches(&fold("trips/2024/beach.jpg")));
        assert!(!q.matches(&fold("trips/2023/beach.jpg")));
        assert!(Query::new("－ｒａｗ").matches(&fold("a.jpg")), "alone, and typed full-width");
        assert!(!Query::new("－ｒａｗ").matches(&fold("a.RAW")));
        assert!(Query::new("abc-123").matches(&fold("abc-123.jpg")), "within a word it is a hyphen");
        assert!(Query::new("beach -").matches(&fold("beach.jpg")), "on the way to the word");
        assert!(!Query::new("beach -beach").matches(&fold("beach.jpg")));
        assert!(!Query::new("-わんぴーす").matches(&fold("ワンピース.cbz")));
    }

    #[test]
    fn a_word_is_looked_for_in_the_name_and_the_prompt() {
        let (name, prompt) = (key("out/00012.png"), fold("a red fox"));
        assert!(Query::new("fox").matches_either(&name, &prompt));
        assert!(Query::new("00012 fox .png").matches_either(&name, &prompt));
        assert!(!Query::new("fox bear").matches_either(&name, &prompt));
        assert!(!Query::new("00012 -fox").matches_either(&name, &prompt));
        assert!(!Query::new("fox -00012").matches_either(&name, &prompt));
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
