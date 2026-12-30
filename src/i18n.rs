//! Translations, in Project Fluent, with one `locales/<code>.ftl` per language,
//! compiled in. Fluent picks plural forms by each language's CLDR rules.
//!
//! The language is the one chosen in the settings, or else the system's (see
//! `init`), and can be switched while running. A message missing from a catalog
//! falls back to English, then to its key.

use std::borrow::Cow;
use std::collections::HashMap;
#[cfg(not(test))]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};

/// Every language with its code, its own name and its catalog. English is
/// first.
pub const LANGS: &[(&str, &str, &str)] = &[
    ("en", "English", include_str!("../locales/en.ftl")),
    ("ja", "日本語", include_str!("../locales/ja.ftl")),
    ("zh-CN", "简体中文", include_str!("../locales/zh-CN.ftl")),
    ("zh-TW", "繁體中文", include_str!("../locales/zh-TW.ftl")),
    ("ko", "한국어", include_str!("../locales/ko.ftl")),
    ("es", "Español", include_str!("../locales/es.ftl")),
    ("pt-BR", "Português (Brasil)", include_str!("../locales/pt-BR.ftl")),
    ("fr", "Français", include_str!("../locales/fr.ftl")),
    ("de", "Deutsch", include_str!("../locales/de.ftl")),
    ("it", "Italiano", include_str!("../locales/it.ftl")),
    ("ru", "Русский", include_str!("../locales/ru.ftl")),
];

type Bundle = FluentBundle<FluentResource>;

fn bundle(code: &str, src: &str) -> Bundle {
    let lang = code.parse().unwrap_or_default();
    let mut b = FluentBundle::new_concurrent(vec![lang]);
    // Unicode isolation marks around values would show up as stray glyphs.
    b.set_use_isolating(false);
    // A broken catalog is caught by the tests; at run time keep what parsed.
    let res = FluentResource::try_new(src.to_string()).unwrap_or_else(|(res, _)| res);
    let _ = b.add_resource(res);
    b
}

fn bundles() -> &'static [Bundle] {
    static B: OnceLock<Vec<Bundle>> = OnceLock::new();
    B.get_or_init(|| LANGS.iter().map(|(code, _, src)| bundle(code, src)).collect())
}

/// The Fluent id of `key`. Message ids use dashes (Fluent's style), while
/// callers write keys with dots or underscores.
fn id(key: &str) -> String {
    key.replace(['.', '_'], "-")
}

/// Formats `key` in `lang`, falling back to English. None when neither catalog
/// has it, and callers then show the key.
fn format(lang: usize, key: &str, args: Option<&FluentArgs>) -> Option<Cow<'static, str>> {
    let id = id(key);
    let b = bundles();
    [lang, 0].into_iter().find_map(|l| {
        let bundle = b.get(l)?;
        let pattern = bundle.get_message(&id)?.value()?;
        let mut errors = Vec::new();
        Some(bundle.format_pattern(pattern, args, &mut errors))
    })
}

/// Index into `LANGS` for a code like "ja", "ja_JP.UTF-8", "zh_TW" or "pt-BR".
fn from_code(v: &str) -> Option<usize> {
    let v = v.trim();
    if v.is_empty() || v == "C" || v == "POSIX" {
        return None;
    }
    let norm = v.split(['.', '@']).next().unwrap_or(v).replace('_', "-").to_ascii_lowercase();
    if let Some(i) = LANGS.iter().position(|(c, _, _)| c.to_ascii_lowercase() == norm) {
        return Some(i);
    }
    let mut tags = norm.split('-');
    let base = tags.next().unwrap_or("");
    // A script tag (zh-Hant-TW) decides over the region, and Hans is Simplified.
    let traditional = |t: &str| matches!(t, "hant" | "tw" | "hk" | "mo");
    let code = match base {
        "zh" if tags.find(|t| traditional(t) || *t == "hans").is_some_and(traditional) => "zh-TW",
        "zh" => "zh-CN",
        "pt" => "pt-BR",
        b => b,
    };
    Some(LANGS.iter().position(|(c, _, _)| *c == code).unwrap_or(0))
}

#[cfg(not(test))]
static CURRENT: AtomicUsize = AtomicUsize::new(0);
// Each test thread has its own: a test that picks Japanese changed the
// notes another test, running beside it, compared in English.
#[cfg(test)]
thread_local! {
    static CURRENT_HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Picks the starting language, which is the choice saved from the settings,
/// then the system's, else English.
///
/// The system's comes from LANGUAGE (a `:` list, as gettext reads it), LC_ALL,
/// LC_MESSAGES and LANG on Linux and BSD, and from the user's language setting
/// on Windows and macOS.
pub fn init(saved: Option<&str>) {
    set(saved.and_then(from_code).or_else(system).unwrap_or(0));
}

/// The language the system asks for (English when it names none rosier
/// has).
pub fn system_language() -> usize {
    system().unwrap_or(0)
}

fn system() -> Option<usize> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let found = from_env(var);
    // A locale that is set decides, even one with no catalog (C): English.
    if found.is_some() || ["LC_ALL", "LC_MESSAGES", "LANG"].iter().any(|k| var(k).is_some()) {
        return found;
    }
    // Windows and macOS keep the language in system settings, not variables.
    sys_locale::get_locales().find_map(|l| from_code(&l))
}

/// The language the environment variables ask for, as gettext reads them. `var`
/// looks one up. None when they name none.
fn from_env(var: impl Fn(&str) -> Option<String>) -> Option<usize> {
    let var = |k: &str| var(k).filter(|v| !v.trim().is_empty());
    // gettext ignores LANGUAGE when the locale is plain C.
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| var(k));
    let c_locale = locale.as_deref().is_some_and(|l| l == "C" || l == "POSIX");
    if !c_locale && let Some(list) = var("LANGUAGE") {
        // First entry we have a catalog for; English only when asked for.
        if let Some(i) = list
            .split(':')
            .filter_map(|v| from_code(v).map(|i| (i, v)))
            .find_map(|(i, v)| (i != 0 || v.to_ascii_lowercase().starts_with("en")).then_some(i))
        {
            return Some(i);
        }
    }
    from_code(&locale?)
}

/// Index into `LANGS` of the language in use.
pub fn current() -> usize {
    #[cfg(test)]
    return CURRENT_HERE.get();
    #[cfg(not(test))]
    CURRENT.load(Ordering::Relaxed)
}

pub fn set(lang: usize) {
    let lang = lang.min(LANGS.len() - 1);
    #[cfg(test)]
    CURRENT_HERE.set(lang);
    #[cfg(not(test))]
    CURRENT.store(lang, Ordering::Relaxed);
}

/// Looks up `key` in language `lang` (an index into `LANGS`), falling back to
/// English, then to the key.
pub fn t_in(lang: usize, key: &'static str) -> &'static str {
    match format(lang, key, None) {
        Some(Cow::Borrowed(s)) => s,
        Some(Cow::Owned(s)) => intern(s),
        None => key,
    }
}

/// Keeps a formatted string alive for the rest of the run. Only messages
/// that Fluent had to build (rare without arguments) end up here.
fn intern(s: String) -> &'static str {
    static SEEN: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut seen = SEEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = seen.get(&s) {
        return v;
    }
    let leaked: &'static str = Box::leak(s.clone().into_boxed_str());
    seen.insert(s, leaked);
    leaked
}

/// Looks up `key` in the language in use (see `t_in`).
pub fn t(key: &'static str) -> &'static str {
    t_in(current(), key)
}

/// Digit grouping and decimal mark for language `lang`.
fn number_seps(lang: usize) -> (char, char) {
    match LANGS[lang].0 {
        "de" | "es" | "it" | "pt-BR" => ('.', ','),
        // Narrow no-break space, as French and Russian typography use.
        "fr" | "ru" => ('\u{202f}', ','),
        _ => (',', '.'),
    }
}

/// How many times as fast or large, with the reader's decimal mark: 1.5× / 1,5×.
pub fn times(n: f64) -> String {
    format!("{}×", decimal_in(current(), &n.to_string()))
}

/// `share` in percent with one digit after the reader's decimal mark.
pub fn percent(share: f32) -> String {
    decimal_in(current(), &if share > 0.0 && share < 0.001 { "<0.1%".into() } else { format!("{:.1}%", share * 100.0) })
}

fn decimal_in(lang: usize, n: &str) -> String {
    n.replace('.', &number_seps(lang).1.to_string())
}

/// `n` with the reader's digit grouping: 1,234 / 1.234 / 1 234.
pub fn thousands(n: usize) -> String {
    thousands_in(current(), n)
}

fn thousands_in(lang: usize, n: usize) -> String {
    let sep = number_seps(lang).0;
    let s = n.to_string();
    let mut out = String::new();
    for (k, ch) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(ch);
    }
    out
}

/// A play position or length as m:ss, or h:mm:ss from an hour on.
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The year and month of `at`, in seconds since 1970 on the clock to show.
pub fn month(at: i64) -> String {
    let (year, month) = rosier_media::camera::year_and_month(at);
    let name = t("grid.months").split(' ').nth(month as usize - 1).unwrap_or_default();
    tf("grid.month", &[("month", name.to_string()), ("year", year.to_string())])
}

/// File size with the reader's decimal mark: 1.5 MB / 1,5 MB.
pub fn human_size(bytes: u64) -> String {
    human_size_in(current(), bytes)
}

fn human_size_in(lang: usize, bytes: u64) -> String {
    let b = bytes as f64;
    let (v, unit) = if b >= 1e9 {
        (format!("{:.1}", b / 1e9), "GB")
    } else if b >= 1e6 {
        (format!("{:.1}", b / 1e6), "MB")
    } else {
        (format!("{:.0}", b / 1e3), "KB")
    };
    format!("{}\u{a0}{unit}", v.replace('.', &number_seps(lang).1.to_string()))
}

fn args_of<'a>(args: &'a [(&'a str, String)]) -> FluentArgs<'a> {
    let mut fa = FluentArgs::new();
    for (k, v) in args {
        fa.set(*k, FluentValue::from(v.as_str()));
    }
    fa
}

/// Formats `key` with `args` already built, falling back to the key.
fn format_args(key: &'static str, args: &FluentArgs<'_>) -> String {
    format(current(), key, Some(args)).map_or_else(|| key.to_string(), Cow::into_owned)
}

/// Looks up `key` and fills its `{ $name }` placeholders.
pub fn tf(key: &'static str, args: &[(&str, String)]) -> String {
    let fa = args_of(args);
    format_args(key, &fa)
}

/// Like `tf` for a message about `count` things. The catalog picks the plural
/// form from `$count` (one, few, many, other, as the language has).
pub fn tn(key: &'static str, count: usize, args: &[(&str, String)]) -> String {
    let mut fa = args_of(args);
    fa.set("count", FluentValue::from(count));
    format_args(key, &fa)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_and_shares_have_the_readers_decimal_mark() {
        let lang = |code: &str| LANGS.iter().position(|l| l.0 == code).unwrap();
        for (code, said) in [("en", "1.25"), ("ja", "1.25"), ("fr", "1,25"), ("de", "1,25"), ("ru", "1,25")] {
            assert_eq!(decimal_in(lang(code), "1.25"), said, "{code}");
        }
    }

    #[test]
    fn clock_formats() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(-3.0), "0:00");
    }

    #[test]
    fn the_environment_picks_the_language_as_gettext_does() {
        let code = |c: &str| LANGS.iter().position(|(l, _, _)| *l == c);
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
        };
        // LANGUAGE first: its first entry with a catalog.
        assert_eq!(from_env(env(&[("LANGUAGE", "xx:ja:de"), ("LANG", "fr_FR.UTF-8")])), code("ja"));
        // An unknown language in the list is skipped, not English.
        assert_eq!(from_env(env(&[("LANGUAGE", "xx"), ("LANG", "de_DE.UTF-8")])), code("de"));
        // English when the list asks for it.
        assert_eq!(from_env(env(&[("LANGUAGE", "en_US:ja"), ("LANG", "ja_JP.UTF-8")])), Some(0));
        // A plain C locale turns LANGUAGE off.
        assert_eq!(from_env(env(&[("LANGUAGE", "ja"), ("LC_ALL", "C")])), None);
        // LC_ALL over LC_MESSAGES over LANG; blank ones do not count.
        assert_eq!(from_env(env(&[("LC_ALL", " "), ("LC_MESSAGES", "zh_TW.UTF-8"), ("LANG", "ko_KR")])), code("zh-TW"));
        assert_eq!(from_env(env(&[("LANG", "pt_PT.UTF-8")])), code("pt-BR"));
        assert_eq!(from_env(env(&[])), None);
    }

    /// Message ids and the variables each one uses, read from the source.
    fn messages(src: &str) -> HashMap<String, Vec<String>> {
        let res = FluentResource::try_new(src.to_string()).expect("catalog parses");
        let mut out = HashMap::new();
        let mut current = None;
        for line in src.lines() {
            if let Some((name, _)) = line.split_once(" = ").filter(|_| !line.starts_with([' ', '#'])) {
                current = Some(name.trim().to_string());
                out.insert(name.trim().to_string(), Vec::new());
            }
            if let Some(name) = &current {
                let vars = out.get_mut(name).unwrap();
                for part in line.split('$').skip(1) {
                    let v: String = part.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    if v != "count" && !vars.contains(&v) {
                        vars.push(v);
                    }
                }
                vars.sort();
            }
        }
        assert_eq!(res.entries().count(), out.len(), "every message is one `id = ...` line");
        out
    }

    #[test]
    fn every_catalog_has_the_english_messages_and_variables() {
        let en = messages(LANGS[0].2);
        for (code, _, src) in &LANGS[1..] {
            let other = messages(src);
            let mut missing: Vec<_> = en.keys().filter(|k| !other.contains_key(*k)).collect();
            missing.sort();
            assert!(missing.is_empty(), "missing in {code}.ftl: {missing:?}");
            let mut extra: Vec<_> = other.keys().filter(|k| !en.contains_key(*k)).collect();
            extra.sort();
            assert!(extra.is_empty(), "only in {code}.ftl: {extra:?}");
            for (k, vars) in &en {
                assert_eq!(vars, &other[k], "variables differ for {k} in {code}");
            }
        }
    }

    /// Every `.rs` file under src, with its text. The UI tests are left out,
    /// because they name buttons by the key of their text and a number.
    fn sources() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        for sources in ["src", "crates/rosier-media/src"] {
            walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(sources), &mut files);
        }
        files.retain(|f| !f.components().any(|c| c.as_os_str() == "ui_tests"));
        files.into_iter().map(|f| (f.display().to_string(), std::fs::read_to_string(&f).unwrap())).collect()
    }

    fn is_key(s: &str) -> bool {
        s.contains('.')
            && !s.starts_with('.')
            && !s.ends_with('.')
            && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
    }

    /// The keys the code passes as string literals to `t`, `tf`, `tn` and
    /// `t_in`, with the file each is in.
    fn keys_in_calls() -> Vec<(String, String)> {
        let mut keys = Vec::new();
        for (file, text) in sources() {
            for call in ["t(", "tf(", "tn(", "t_in("] {
                for (at, _) in text.match_indices(call) {
                    // Only the function itself, not a name or a method that
                    // ends in it, nor the text of a string ("t(").
                    if text[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || "_.\"".contains(c)) {
                        continue;
                    }
                    let rest = &text[at + call.len()..];
                    // t_in takes the language first, up to its comma.
                    let rest = if call == "t_in(" {
                        match rest.find([',', ')']) {
                            Some(c) if rest.as_bytes()[c] == b',' => &rest[c + 1..],
                            _ => continue,
                        }
                    } else {
                        rest
                    };
                    // Checked whatever its shape. A key with a capital or a space
                    // is missing from the catalog too, and must fail.
                    if let Some(lit) = rest.trim_start().strip_prefix('"')
                        && let Some((key, _)) = lit.split_once('"')
                    {
                        keys.push((key.to_string(), file.clone()));
                    }
                }
            }
        }
        keys
    }

    /// Every string literal in src shaped like a key whose first part is
    /// one the catalog uses ("side" in "side.all"), wherever it is. Keys
    /// that reach `t` from a table or a match are only found this way.
    fn key_literals(prefixes: &std::collections::HashSet<String>) -> Vec<(String, String)> {
        let mut keys = Vec::new();
        for (file, text) in sources() {
            // A quote written as a character opens no string.
            let text = text.replace("'\"'", "");
            for lit in text.split('"').skip(1).step_by(2) {
                // A file name in a test ("book.cbz") looks like a key.
                let path = std::path::Path::new(lit);
                let file_name = rosier_media::media::kind_of(path).is_some() || lit.ends_with(".txt");
                if !file_name && is_key(lit) && lit.split('.').next().is_some_and(|p| prefixes.contains(p)) {
                    keys.push((lit.to_string(), file.clone()));
                }
            }
        }
        keys
    }

    #[test]
    fn every_key_the_code_uses_is_in_the_english_catalog() {
        let en = messages(LANGS[0].2);
        let calls = keys_in_calls();
        assert!(calls.len() > 100, "the scan finds the calls ({} found)", calls.len());
        let prefixes = calls.iter().filter_map(|(k, _)| k.split('.').next()).map(str::to_string).collect();
        let mut missing: Vec<_> =
            calls.into_iter().chain(key_literals(&prefixes)).filter(|(k, _)| !en.contains_key(&id(k))).collect();
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "not in en.ftl: {missing:?}");
    }

    #[test]
    fn the_code_uses_every_message() {
        let en = messages(LANGS[0].2);
        let prefixes = en.keys().filter_map(|k| k.split('-').next()).map(str::to_string).collect();
        let used: std::collections::HashSet<String> = key_literals(&prefixes).iter().map(|(k, _)| id(k)).collect();
        let mut unused: Vec<_> = en.keys().filter(|k| !used.contains(*k)).collect();
        unused.sort();
        assert!(unused.is_empty(), "nothing uses {unused:?}");
    }

    #[test]
    fn every_message_formats_without_errors() {
        for (i, (code, _, src)) in LANGS.iter().enumerate() {
            let b = &bundles()[i];
            for (id, vars) in messages(src) {
                let mut args = FluentArgs::new();
                for v in &vars {
                    args.set(v.as_str(), "x");
                }
                args.set("count", 2);
                let pattern = b.get_message(&id).and_then(|m| m.value()).expect("message has a value");
                let mut errors = Vec::new();
                let text = b.format_pattern(pattern, Some(&args), &mut errors);
                assert!(errors.is_empty(), "{code} {id}: {errors:?}");
                assert!(!text.contains('{'), "{code} {id}: unfilled placeholder in {text:?}");
            }
        }
    }

    #[test]
    fn russian_counts_take_three_forms() {
        let b = &bundles()[LANGS.iter().position(|l| l.0 == "ru").unwrap()];
        let say = |n: usize| {
            let mut args = FluentArgs::new();
            args.set("count", n);
            args.set("n", n.to_string());
            let p = b.get_message("grid-items").unwrap().value().unwrap();
            b.format_pattern(p, Some(&args), &mut Vec::new()).into_owned()
        };
        assert_eq!(say(1), "1 файл");
        assert_eq!(say(3), "3 файла");
        assert_eq!(say(5), "5 файлов");
        assert_eq!(say(21), "21 файл");
    }

    #[test]
    fn locale_codes_map_to_languages() {
        let code = |v: &str| from_code(v).map(|i| LANGS[i].0);
        assert_eq!(code("ja_JP.UTF-8"), Some("ja"));
        assert_eq!(code("zh_TW.UTF-8"), Some("zh-TW"));
        assert_eq!(code("zh_HK"), Some("zh-TW"));
        // With a script and a region together, the script decides.
        assert_eq!(code("zh_Hant_TW.UTF-8"), Some("zh-TW"));
        assert_eq!(code("zh-Hant-HK"), Some("zh-TW"));
        assert_eq!(code("zh-Hans-CN"), Some("zh-CN"));
        assert_eq!(code("zh_CN.UTF-8"), Some("zh-CN"));
        assert_eq!(code("pt_PT"), Some("pt-BR"));
        assert_eq!(code("de_AT.UTF-8"), Some("de"));
        assert_eq!(code("sv_SE.UTF-8"), Some("en"));
        assert_eq!(code("C"), None);
        assert_eq!(code(""), None);
    }

    #[test]
    fn numbers_use_the_languages_separators() {
        let lang = |code: &str| LANGS.iter().position(|l| l.0 == code).unwrap();
        assert_eq!(thousands_in(lang("en"), 1234567), "1,234,567");
        assert_eq!(thousands_in(lang("de"), 1234), "1.234");
        assert_eq!(thousands_in(lang("fr"), 1234), "1\u{202f}234");
        assert_eq!(thousands_in(lang("en"), 999), "999");
        assert_eq!(human_size_in(lang("en"), 1_500_000), "1.5\u{a0}MB");
        assert_eq!(human_size_in(lang("de"), 2_260_000_000), "2,3\u{a0}GB");
        assert_eq!(human_size_in(lang("ja"), 2_400), "2\u{a0}KB");
    }
}
