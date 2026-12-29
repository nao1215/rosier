// Folding a name twice changes nothing. A name matches each of its words, and
// not that word after a hyphen. A setting's name with any value is read.
#![no_main]
use rosier_fuzz::query::{Query, fold, key};

libfuzzer_sys::fuzz_target!(|text: &str| {
    let folded = fold(text);
    assert_eq!(fold(&folded), folded);
    for setting in ["model", "steps", "cfg", "size"] {
        let _ = Query::new(&format!("{setting}:{text}"), true).matches_either(text, text);
    }
    // One at a time and folded: a mark after a space could join the letter
    // before it, and a hyphen or a dot at a word's start means something.
    for name in text.split_whitespace() {
        let word = fold(name);
        if !word.is_empty() {
            assert!(Query::new(&word, true).matches(&key(name)));
            assert!(!Query::new(&format!("-{word}"), true).matches(&key(name)));
        }
    }
});
