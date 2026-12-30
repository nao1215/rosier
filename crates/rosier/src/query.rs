//! What was typed in the search box, and whether a path matches it.
//!
//! A file stays when every word appears somewhere in its path below its library
//! folder, whichever way it is written, and no word typed after a hyphen does. Of a word
//! such as `a|b` either will do, and `*` within one is any letters. A generated picture is found by its prompt too, and by one setting of it with a word
//! such as `model:xl` or `steps:20-30`.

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

/// What a word such as `model:xl` looks in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Model,
    Lora,
    Seed,
    Steps,
    Cfg,
    Sampler,
    Size,
}

impl Setting {
    /// Each with the name typed for it.
    const ALL: [(&str, Setting); 7] = [
        ("model", Setting::Model),
        ("lora", Setting::Lora),
        ("seed", Setting::Seed),
        ("steps", Setting::Steps),
        ("cfg", Setting::Cfg),
        ("sampler", Setting::Sampler),
        ("size", Setting::Size),
    ];

    /// What a line with this setting starts with. It is no letter that is typed.
    fn mark(self) -> char {
        char::from(self as u8 + 1)
    }

    /// Whether a word without a name finds it too. The others are short numbers, which
    /// any search for a number would find.
    fn in_any_word(self) -> bool {
        matches!(self, Setting::Model | Setting::Lora | Setting::Seed)
    }
}

/// How a picture was made, as the search compares it. It is one text, since it is
/// kept for every picture of the library. A line each for the prompt and for the
/// settings any word finds, and after `NAMED` those looked for by their name.
pub struct Made {
    any: String,
    named: String,
}

const NAMED: char = '\u{1F}';

impl Made {
    /// `prompt` is folded.
    pub fn new(mut prompt: String) -> Self {
        // One in the text would part it.
        prompt.retain(|c| !c.is_control());
        Self { any: prompt, named: String::new() }
    }

    pub fn add(&mut self, setting: Setting, value: &str) {
        let value = match setting {
            Setting::Model | Setting::Lora | Setting::Sampler => fold(value),
            Setting::Seed | Setting::Steps | Setting::Cfg | Setting::Size => plain_digits(value),
        };
        // Of a real one all of it. A file made to be large does not fill the memory.
        let value: String = value.chars().filter(|c| !c.is_control()).collect();
        let value = value.char_indices().nth(1000).map_or(&*value, |(at, _)| &value[..at]);
        let text = if setting.in_any_word() { &mut self.any } else { &mut self.named };
        text.extend(['\n', setting.mark()]);
        text.push_str(value);
    }

    pub fn text(mut self) -> String {
        if !self.named.is_empty() {
            self.any.push(NAMED);
            self.any.push_str(&self.named);
        }
        self.any
    }
}

/// `s` in lower case, with full-width letters and digits as ASCII ones and without
/// spaces. Its signs stay, which `fold` leaves out.
fn plain_digits(s: &str) -> String {
    use unicode_normalization::char::decompose_compatible;
    let mut out = String::with_capacity(s.len());
    s.chars().for_each(|c| decompose_compatible(c, |c| out.push(c)));
    out.retain(|c| !c.is_whitespace());
    out.make_ascii_lowercase();
    out
}

/// The letters of a word, folded.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Letters {
    All(String),
    /// Those a `*` parts.
    Parted(Parted),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Parted {
    /// Two at least, of which none is empty.
    pieces: Vec<String>,
    /// The end of a name and its extension, of a last piece with a dot such as the
    /// `12.jpg` of `beach*12.jpg`.
    end: Option<(String, String)>,
}

impl Letters {
    /// None without a letter. `written` is how the text that is searched is.
    fn new(typed: &str, written: impl Fn(&str) -> String) -> Option<Self> {
        // As many as words, for the same reason.
        let read = typed.split(STARS).map(|typed| (typed, written(typed))).filter(|(_, p)| !p.is_empty());
        let (typed, mut pieces): (Vec<&str>, Vec<String>) = read.take(MAX_WORDS).unzip();
        if pieces.len() < 2 {
            return pieces.pop().map(Letters::All);
        }
        let last = typed.last().and_then(|last| last.rsplit_once(['.', '．']));
        let end = last.map(|(name, extension)| (written(name), format!(".{}", written(extension))));
        Some(Letters::Parted(Parted { pieces, end: end.filter(|(name, _)| !name.is_empty()) }))
    }

    /// Whether `text` has them.
    fn in_text(&self, text: &str) -> bool {
        match self {
            Letters::All(all) => text.contains(all.as_str()),
            Letters::Parted(parted) => after(&parted.pieces, text).is_some(),
        }
    }

    /// Whether one line of `text` has them. A line is a prompt or one setting.
    fn in_a_line(&self, text: &str) -> bool {
        match self {
            Letters::All(all) => text.contains(all.as_str()),
            Letters::Parted(parted) => text.split('\n').any(|line| after(&parted.pieces, line).is_some()),
        }
    }

    /// Whether `key` (see the function `key`) has them.
    fn in_key(&self, key: &str) -> bool {
        match self {
            Letters::All(all) => key.contains(all.as_str()),
            Letters::Parted(parted) => parted.in_key(key),
        }
    }
}

impl Parted {
    /// Whether `key` has them. What a `*` stands for ends with the name, or `a*ts` would
    /// find all with an "a" and `.ts`. A piece that begins with a dot is looked for in the
    /// extension.
    fn in_key(&self, key: &str) -> bool {
        let (path, extension) = key.split_once('\n').unwrap_or((key, ""));
        // The path has the letters of its extension too.
        let name = path.strip_suffix(extension.get(1..).unwrap_or("")).unwrap_or(path);
        let last = self.pieces.len() - 1;
        if let Some((end, dotted)) = &self.end
            && extension.starts_with(dotted.as_str())
            && after(&self.pieces[..last], name).is_some_and(|rest| rest.ends_with(end.as_str()))
        {
            return true;
        }
        let dot = self.pieces.iter().position(|p| p.starts_with('.')).unwrap_or(last + 1);
        after(&self.pieces[..dot], name).is_some() && after(&self.pieces[dot..], extension).is_some()
    }
}

/// What follows `pieces` in `text`, which are there one after the other.
fn after<'a>(pieces: &[String], text: &'a str) -> Option<&'a str> {
    pieces.iter().try_fold(text, |rest, piece| Some(rest.split_once(piece.as_str())?.1))
}

/// The star and the bar, full-width too.
const STARS: [char; 2] = ['*', '＊'];
const BARS: [char; 2] = ['|', '｜'];

/// `typed` folded, with the dot it begins with. `.ts` is the extension, not the letters
/// somewhere in a name.
fn with_dot(typed: &str) -> String {
    let word = fold(typed);
    if typed.starts_with(['.', '．']) && !word.is_empty() { format!(".{word}") } else { word }
}

/// What a word looks for.
#[derive(Clone, Debug, PartialEq)]
enum Word {
    /// These letters anywhere.
    Any(Letters),
    /// These in one setting.
    In(Setting, Letters),
    /// A setting with a number from one to the other.
    From(Setting, f64, f64),
    /// A width and height, or a side of that length.
    Size(String, Option<String>),
}

// No number in it is NaN (see `number`).
impl Eq for Word {}

/// The setting whose name `typed` begins with, and what follows it.
fn named(typed: &str) -> Option<(Setting, &str)> {
    let (name, value) = typed.split_once([':', '：'])?;
    let name = plain_digits(name);
    Setting::ALL.iter().find(|(n, _)| *n == name).map(|(_, setting)| (*setting, value))
}

/// Reads `typed`, a word without its hyphen, as what it looks for. That is one thing, or
/// several with a `|` between them, of which the name of a setting goes for those after it
/// too. A setting's name is one only where `settings`. None when there is nothing to look
/// for yet.
fn either(typed: &str, settings: bool) -> Option<Either> {
    let mut setting = None;
    let mut words = Vec::new();
    for typed in typed.split(BARS) {
        let (of, value) = match named(typed).filter(|_| settings) {
            Some((of, value)) => (Some(of), value),
            None => (setting, typed),
        };
        setting = of;
        let word = match of {
            Some(of) => Word::in_setting(of, value),
            None => Letters::new(value, with_dot).map(Word::Any),
        };
        words.extend(word.filter(|w| !words.contains(w)));
        // As many as words, for the same reason.
        if words.len() == MAX_WORDS {
            break;
        }
    }
    (!words.is_empty()).then(|| Either { word: words.remove(0), or: words })
}

/// A word, or one of others in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Either {
    word: Word,
    or: Vec<Word>,
}

impl Either {
    fn there(&self, key: &str, made: &str) -> bool {
        self.word.there(key, made) || self.or.iter().any(|w| w.there(key, made))
    }
}

impl Word {
    /// Reads `value`, typed for `setting`. None when there is nothing to look for yet.
    fn in_setting(setting: Setting, value: &str) -> Option<Self> {
        let digits = plain_digits(value);
        if digits.is_empty() {
            return None;
        }
        Some(match setting {
            Setting::Model | Setting::Lora | Setting::Sampler => Word::In(setting, Letters::new(value, fold)?),
            Setting::Seed => Word::In(setting, Letters::new(value, plain_digits)?),
            Setting::Steps | Setting::Cfg => {
                let (from, to) = digits.split_once(['-', '–', '−', '~', '〜']).unwrap_or((&digits, &digits));
                // One end can be left open, as it is while the range is typed.
                let (from, to) = match (from.is_empty(), to.is_empty()) {
                    (true, true) => return None,
                    (_, true) => (number(from), Some(f64::INFINITY)),
                    (true, _) => (Some(0.0), number(to)),
                    _ => (number(from), number(to)),
                };
                match from.zip(to) {
                    Some((from, to)) => Word::From(setting, from.min(to), from.max(to)),
                    // Not a number, which no picture has.
                    None => Word::From(setting, f64::INFINITY, f64::NEG_INFINITY),
                }
            }
            Setting::Size => {
                let (w, h) = digits.split_once(['x', '×', '*']).map_or((&*digits, None), |(w, h)| (w, Some(h)));
                Word::Size(w.into(), h.filter(|h| !h.is_empty()).map(Into::into))
            }
        })
    }

    /// Whether it is in `key`, or in `made`, a text of `Made`.
    fn there(&self, key: &str, made: &str) -> bool {
        let of = |setting: Setting| made.split(['\n', NAMED]).filter_map(move |line| line.strip_prefix(setting.mark()));
        match self {
            Word::Any(word) => word.in_key(key) || made.split(NAMED).next().is_some_and(|any| word.in_a_line(any)),
            Word::In(setting, word) => of(*setting).any(|value| word.in_text(value)),
            Word::From(setting, from, to) => {
                of(*setting).filter_map(|v| v.parse().ok()).any(|v: f64| (*from..=*to).contains(&v))
            }
            Word::Size(w, h) => of(Setting::Size).filter_map(|v| v.split_once('x')).any(|(width, height)| match h {
                Some(h) => w == width && h == height,
                None => w == width || w == height,
            }),
        }
    }
}

fn number(s: &str) -> Option<f64> {
    s.parse().ok().filter(|n: &f64| n.is_finite())
}

/// The most words a search looks for.
const MAX_WORDS: usize = 16;

/// What was typed, split into words, of each of which one alternative has to be there.
#[derive(Clone, Debug, Default)]
pub struct Query {
    words: Vec<Either>,
    /// Those typed after a hyphen, of which none may be there.
    without: Vec<Either>,
    /// The text it was read from, with one space between words.
    typed: String,
}

/// Two are the same when they find the same, however they were typed.
impl PartialEq for Query {
    fn eq(&self, other: &Self) -> bool {
        self.words == other.words && self.without == other.without
    }
}

impl Eq for Query {}

impl Query {
    /// Reads what was typed. A word typed twice is looked for once. Past
    /// `MAX_WORDS` words the rest are left out, so a long paste does not hold
    /// up the window. A word such as `model:xl` names a setting where `settings`, which
    /// are known only while prompts are searched. Elsewhere it is a word as any other.
    pub fn new(text: &str, settings: bool) -> Self {
        let mut query = Query::default();
        for typed in text.split_whitespace() {
            if query.words.len() + query.without.len() == MAX_WORDS {
                break;
            }
            // Full-width too, and the minus sign.
            let word = typed.trim_start_matches(['-', '－', '−']);
            let list = if word.len() < typed.len() { &mut query.without } else { &mut query.words };
            if let Some(word) = either(word, settings).filter(|word| !list.contains(word)) {
                list.push(word);
            }
        }
        query.typed = text.split_whitespace().collect::<Vec<_>>().join(" ");
        query
    }

    /// The text it was read from, on one line.
    pub fn typed(&self) -> &str {
        &self.typed
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.without.is_empty()
    }

    /// Whether every word is in `key` (see the function `key`), and none of
    /// those to leave out.
    pub fn matches(&self, key: &str) -> bool {
        self.matches_either(key, "")
    }

    /// Whether every word is in `key` or in `made` (a text of `Made`, empty without
    /// one), and none of those to leave out is in either.
    pub fn matches_either(&self, key: &str, made: &str) -> bool {
        let there = |word: &Either| word.there(key, made);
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
            assert!(Query::new(word, false).matches(&fold(name)), "{word} in {name}");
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
                assert!(Query::new(word, false).matches(&fold(name)), "{word} in {name}");
            }
        }
        assert_eq!(fold("ヴァガボンド"), fold("ｳﾞｧｶﾞﾎﾞﾝﾄﾞ"));
        assert_eq!(fold("ゔ"), fold("ヴ"));
        assert!(
            Query::new("わ\u{3099}", false).matches(&fold("ヷ.jpg")) && Query::new("ﾜﾞ", false).matches(&fold("ヷ.jpg"))
        );
        assert!(!Query::new("はは", false).matches(&fold("ぱぱ")), "the marks still count");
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
            assert!(Query::new(text, false).matches(&fold(name)), "{text} in {name}");
        }
        assert!(!Query::new("day2img", false).matches(&fold("day2/img.jpg")), "a folder and its file stay apart");
        assert!(Query::new("day2/img", false).matches(&fold("day2/img.jpg")));
        // Signs that are not punctuation, and marks of other scripts, stay.
        assert!(!Query::new("★", false).matches(&fold("a.jpg")));
        assert_ne!(fold("กิน"), fold("กน"));
        assert!(Query::new(" - . 、", false).is_empty(), "nothing left to look for");
    }

    #[test]
    fn a_word_after_a_hyphen_is_left_out() {
        let q = Query::new("beach -2023", false);
        assert!(q.matches(&fold("trips/2024/beach.jpg")));
        assert!(!q.matches(&fold("trips/2023/beach.jpg")));
        assert!(Query::new("－ｒａｗ", false).matches(&fold("a.jpg")), "alone, and typed full-width");
        assert!(!Query::new("－ｒａｗ", false).matches(&fold("a.RAW")));
        assert!(Query::new("abc-123", false).matches(&fold("abc-123.jpg")), "within a word it is a hyphen");
        assert!(Query::new("beach -", false).matches(&fold("beach.jpg")), "on the way to the word");
        assert!(!Query::new("beach -beach", false).matches(&fold("beach.jpg")));
        assert!(!Query::new("-わんぴーす", false).matches(&fold("ワンピース.cbz")));
    }

    #[test]
    fn a_word_is_looked_for_in_the_name_and_the_prompt() {
        let (name, prompt) = (key("out/00012.png"), fold("a red fox"));
        assert!(Query::new("fox", false).matches_either(&name, &prompt));
        assert!(Query::new("00012 fox .png", false).matches_either(&name, &prompt));
        assert!(!Query::new("fox bear", false).matches_either(&name, &prompt));
        assert!(!Query::new("00012 -fox", false).matches_either(&name, &prompt));
        assert!(!Query::new("fox -00012", false).matches_either(&name, &prompt));
    }

    #[test]
    fn sharp_s_and_the_full_width_backslash_fold_too() {
        assert_eq!(fold("STRASSE"), fold("Straße"));
        assert!(Query::new("ｔｒｉｐ＼海", false).matches(&fold("Trip/海.jpg")));
    }

    #[test]
    fn final_sigma_matches_sigma() {
        assert!(Query::new("ος", false).matches(&fold("ΟΣ.jpg")));
    }

    #[test]
    fn a_long_paste_looks_for_each_word_once_and_at_most_sixteen() {
        assert_eq!(Query::new(&"jpg ".repeat(1000), false).words.len(), 1);
        let many: String = (0..100).map(|k| format!("w{k} ")).collect();
        assert_eq!(Query::new(&many, false).words.len(), MAX_WORDS);
        let either = Query::new(&many.replace(' ', "|"), false).words;
        assert_eq!((either.len(), either[0].or.len()), (1, MAX_WORDS - 1));
        let Word::Any(Letters::Parted(parted)) = &Query::new(&many.replace(' ', "*"), false).words[0].word else {
            panic!("in pieces");
        };
        assert_eq!(parted.pieces.len(), MAX_WORDS);
    }

    #[test]
    fn every_word_has_to_match() {
        let q = Query::new("beach  2024", false);
        assert!(q.matches("trips/2024/beach.jpg"));
        assert!(!q.matches("trips/2023/beach.jpg"));
        assert!(Query::new("   ", false).is_empty());
        assert!(Query::new("　", false).is_empty());
        assert!(Query::new("ＢＥＡＣＨ", false).matches("beach.jpg"));
    }

    /// A picture made with these.
    fn made() -> String {
        let mut made = Made::new(fold("a red fox, 20 birds"));
        made.add(Setting::Model, "SDXL/Dream Shaper-XL v2.safetensors");
        made.add(Setting::Lora, "Feathers");
        made.add(Setting::Lora, "ink");
        made.add(Setting::Seed, "774411");
        made.add(Setting::Steps, "24");
        made.add(Setting::Cfg, "6.5");
        made.add(Setting::Sampler, "DPM++ 2M Karras");
        made.add(Setting::Size, "832x1216");
        made.text()
    }

    #[test]
    fn a_word_with_a_name_looks_in_that_setting_alone() {
        let (name, made) = (key("out/xl.png"), made());
        let finds = |text: &str| Query::new(text, true).matches_either(&name, &made);
        for text in [
            "model:xl",
            "Model:dreamshaperxl",
            "ｍｏｄｅｌ：ＸＬ",
            "model:sdxl/dream",
            "lora:ink",
            "lora:feath lora:ink",
            "seed:774411",
            "seed:7744",
            "steps:24",
            "steps:20-30",
            "steps:30-20",
            "steps:24-",
            "steps:-24",
            "steps:２０〜３０",
            "cfg:6.5",
            "cfg:6-7",
            "cfg:6.50",
            "sampler:dpm++",
            "sampler:karras",
            "size:832x1216",
            "size:832×1216",
            "size:1216",
            "size:832x",
            "fox model:xl -model:pony",
            "-steps:30",
        ] {
            assert!(finds(text), "{text}");
        }
        for text in [
            "model:fox",
            "model:ink",
            "lora:dream",
            "seed:24",
            "steps:2",
            "steps:25-30",
            "steps:abc",
            "steps:abc-30",
            "steps:20-abc",
            "steps:-10",
            "cfg:6",
            "cfg:65",
            "sampler:euler",
            "size:1216x832",
            "size:32",
            "size:83",
            "-model:xl",
            "fox -lora:ink",
            "model:xl bear",
        ] {
            assert!(!finds(text), "{text}");
        }
        // Another picture has none of it.
        for text in ["model:xl", "steps:-30", "size:1"] {
            assert!(!Query::new(text, true).matches_either(&name, ""), "{text}");
        }
        assert!(Query::new("-model:xl", true).matches_either(&name, ""));
    }

    #[test]
    fn either_word_of_a_bar_will_do() {
        let finds = |text: &str, name: &str| Query::new(text, false).matches(&key(name));
        for text in
            ["owl|fox", "fox|owl", "owl｜fox", "owl|", "|owl", "owl||bear", "owl|.png", "bear|.jpg", "-bear|fox"]
        {
            assert!(finds(text, "birds/owl 1.jpg"), "{text}");
        }
        for text in ["bear|fox", "-owl|fox", "-fox|owl", "owl|fox 2", "owlfox", ".png|.gif"] {
            assert!(!finds(text, "birds/owl 1.jpg"), "{text}");
        }
        assert!(Query::new("| ｜ -| *|*", false).is_empty());
        // In a setting, whose name goes for all of them.
        let made = made();
        let finds = |text: &str| Query::new(text, true).matches_either("", &made);
        for text in
            ["model:pony|xl", "model:xl|pony", "model:|xl", "steps:10|20-30", "steps:24|50", "size:512*768|832*1216"]
        {
            assert!(finds(text), "{text}");
        }
        for text in ["model:fox|pony", "-model:pony|xl", "steps:10|50-60", "size:512|768"] {
            assert!(!finds(text), "{text}");
        }
        assert!(finds("bear|model:xl") && finds("model:pony|lora:ink") && !finds("model:pony|lora:xl"));
    }

    #[test]
    fn a_star_is_any_letters_up_to_the_end_of_the_name() {
        let finds = |text: &str, name: &str| Query::new(text, false).matches(&key(name));
        for (text, name) in [
            ("sd*xl", "sdxl.png"),
            ("sd*xl", "sd_base_xl.png"),
            ("sd＊xl", "SD Turbo XL.png"),
            ("*owl*", "an owl.jpg"),
            ("o**l", "owl.jpg"),
            ("trip*beach", "Trip 2024/a beach.jpg"),
            ("しゃしん*2", "シャシン/海 2.jpg"),
            ("beach*.jpg", "beach 12.JPG"),
            ("*.jpg", "a.jpg"),
            ("beach*12.jpg", "beach-12.jpg"),
            ("beach*12.j", "beach-12.jpg"),
            ("beach*12.jpg*.", "beach-12.jpg"),
            ("vol*1.5", "vol 1.5.cbz"),
            ("a*b*c", "a1b2c3.png"),
            ("-b*a", "ab.png"),
            ("o*l|bear", "owl.png"),
            ("README*me", "readme/me"),
        ] {
            assert!(finds(text, name), "{text} in {name}");
        }
        for (text, name) in [
            ("a*ts", "a film.ts"),
            ("xl*sd", "sdxl.png"),
            ("ab*b", "ab.png"),
            ("beach*.jpg", "beach.png"),
            ("beach*12.jpg", "beach-12-b.jpg"),
            ("beach*12.jpg", "beach-12.png"),
            // The seventeenth is not looked for, nor what it says of the extension.
            ("a*b*c*d*e*f*g*h*i*j*k*l*m*n*o*p*q.jpg", "abcdefghijklmnoq.jpg"),
            ("beach*jpg", "beach.jpg"),
            ("-a*b", "a1b.png"),
        ] {
            assert!(!finds(text, name), "{text} in {name}");
        }
        assert!(finds("a*ts", "a cats.ts"));
        // Within one line of how a picture was made.
        let made = made();
        let finds = |text: &str| Query::new(text, true).matches_either("", &made);
        for text in ["red*birds", "dream*xl", "model:sdxl*v2", "seed:77*11", "sampler:dpm*karras", "size:832*1216"] {
            assert!(finds(text), "{text}");
        }
        for text in ["fox*feathers", "model:xl*sdxl", "seed:11*77", "lora:feathers*ink", "steps:2*"] {
            assert!(!finds(text), "{text}");
        }
    }

    /// Over many names and words, `a|b` finds what either does, `-a|b` the rest, and a star
    /// at either end changes nothing.
    #[test]
    fn a_bar_joins_two_searches_and_a_hyphen_turns_it_over() {
        let mut seed = 7_u64;
        let mut pick = |n: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % n
        };
        let some = ["a", "ab", "b", "ts", "が", "ガ", "/", ".", "-", " ", "1", "É", "ｱ", ".ts", "x"];
        for _ in 0..20_000 {
            let mut text = |n: usize| (0..n).map(|_| some[pick(some.len())]).collect::<String>();
            let (name, a, b) = (key(&text(6)), text(2).replace(' ', ""), text(3).replace(' ', ""));
            // A hyphen at the start is another word.
            let (a, b) = (a.trim_start_matches('-'), b.trim_start_matches('-'));
            if fold(a).is_empty() || fold(b).is_empty() {
                continue;
            }
            let finds = |text: &str| Query::new(text, false).matches(&name);
            let either = finds(a) || finds(b);
            assert_eq!(finds(&format!("{a}|{b}")), either, "{a}|{b} in {name}");
            assert_eq!(finds(&format!("-{a}|{b}")), !either, "-{a}|{b} in {name}");
            assert_eq!(finds(&format!("{a}*")), finds(a), "{a}* in {name}");
            assert_eq!(finds(&format!("*{a}")), finds(a), "*{a} in {name}");
            // The letters next to each other are there with others between them too, but for
            // those of the extension.
            if let Some((stem, _)) = name.split_once('\n')
                && !b.starts_with('.')
                && !a.starts_with('.')
                && Query::new(&format!("{a}{b}"), false).matches(stem.strip_suffix(&name[stem.len() + 2..]).unwrap())
            {
                assert!(finds(&format!("{a}*{b}")), "{a}*{b} in {name}");
            }
        }
    }

    /// A sign that parts the settings is none within a prompt or a model's name.
    #[test]
    fn control_characters_in_a_prompt_part_nothing() {
        let mut made = Made::new(fold("owl\u{1F}\u{1}pony snow"));
        made.add(Setting::Lora, "ink\u{1F}\n\u{1}xl");
        let made = made.text();
        let finds = |text: &str| Query::new(text, true).matches_either("", &made);
        assert!(finds("snow owl lora:ink") && !finds("model:pony") && !finds("model:xl"));
        assert!(finds("-steps:abc-30"));
    }

    #[test]
    fn a_word_without_a_name_finds_the_model_lora_and_seed_too() {
        let (name, made) = (key("out/00012.png"), made());
        let finds = |text: &str| Query::new(text, true).matches_either(&name, &made);
        assert!(finds("dreamshaper feathers 774411 fox"));
        // Not the short numbers, and nothing from one into the next.
        for text in ["24", "65", "karras", "832", "birdssdxl", "feathersink"] {
            assert!(!finds(text), "{text}");
        }
    }

    #[test]
    fn a_name_without_a_value_yet_looks_for_nothing_and_an_unknown_one_is_a_word() {
        for text in ["model:", "steps:", "steps:-", "-lora:", "model:-"] {
            assert!(Query::new(text, true).is_empty(), "{text}");
        }
        assert!(Query::new("vol:3", true).matches(&fold("vol 3.cbz")));
        assert!(Query::new("model:xl", false).matches(&fold("model xl.png")), "prompts are not searched");
    }
}
