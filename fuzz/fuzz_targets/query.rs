// Folding a name twice changes nothing, and a name matches itself.
#![no_main]
use rosier_fuzz::query::{Query, fold};

libfuzzer_sys::fuzz_target!(|text: &str| {
    let folded = fold(text);
    assert_eq!(fold(&folded), folded);
    assert!(Query::new(text).matches(&folded));
});
