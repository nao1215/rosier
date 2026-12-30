//! What a comic archive says about itself in its ComicInfo.xml
//! (<https://anansi-project.github.io/docs/comicinfo/documentation>).

use crate::xml::attr;

/// The name of the file, whichever way its letters are cased.
pub(crate) const NAME: &str = "ComicInfo.xml";

/// The most of a summary kept, in characters. The panel shows its start.
const SUMMARY_MAX: usize = 600;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComicInfo {
    pub series: Option<String>,
    pub number: Option<String>,
    pub volume: Option<String>,
    pub title: Option<String>,
    /// Who wrote and drew it, each once.
    pub by: Option<String>,
    pub summary: Option<String>,
    /// Whether it is read right to left. None when the file does not say.
    pub rtl: Option<bool>,
    /// The pages, from 0, that are two printed pages or the front cover. They
    /// stand alone in a spread.
    pub alone: Vec<usize>,
}

/// Reads the bytes of a ComicInfo.xml. A field it lacks, or that cannot be
/// read, is left out.
pub fn parse(data: &[u8]) -> ComicInfo {
    let xml = decode(data);
    let field = |name| text(&xml, name);
    // "Yes" is a manga that does not say which way it goes.
    let rtl = match field("Manga").as_deref() {
        Some("YesAndRightToLeft") => Some(true),
        Some("No") => Some(false),
        _ => None,
    };
    let mut by: Vec<String> = Vec::new();
    for names in [field("Writer"), field("Penciller")].into_iter().flatten() {
        for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            if !by.iter().any(|b| b == name) {
                by.push(name.to_owned());
            }
        }
    }
    let alone = crate::xml::tags(&xml, "Page").filter_map(|page| {
        let double = attr(page, "DoublePage").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let cover = attr(page, "Type").is_some_and(|v| v == "FrontCover");
        (double || cover).then(|| attr(page, "Image")?.parse().ok()).flatten()
    });
    ComicInfo {
        alone: alone.collect(),
        series: field("Series"),
        number: field("Number"),
        // -1 is how the schema writes "not given".
        volume: field("Volume").filter(|v| v != "-1"),
        title: field("Title"),
        by: (!by.is_empty()).then(|| by.join(", ")),
        summary: field("Summary").map(|s| match s.char_indices().nth(SUMMARY_MAX) {
            Some((end, _)) => format!("{}…", s[..end].trim_end()),
            None => s,
        }),
        rtl,
    }
}

/// The text of the file: UTF-8, or UTF-16 as Windows programs write it.
fn decode(data: &[u8]) -> String {
    let wide = |order: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = data[2..].as_chunks::<2>().0.iter().map(|&c| order(c)).collect();
        String::from_utf16_lossy(&units)
    };
    match data {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data)).into_owned(),
    }
}

/// The text in the first `<name>` element, its white space as single spaces.
/// None when there is none or it is empty.
fn text(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let rest = xml.match_indices(&open).find_map(|(at, _)| {
        let rest = &xml[at + open.len()..];
        // "<Series" is not the start of "<SeriesGroup".
        rest.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>').then_some(rest)
    })?;
    let (tag, rest) = rest.split_once('>')?;
    if tag.ends_with('/') {
        return None;
    }
    let inner = rest.split_once(&format!("</{name}"))?.0;
    let plain = match inner.trim().strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")) {
        Some(verbatim) => verbatim.to_owned(),
        None => unescape(inner),
    };
    let words = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    (!words.is_empty()).then_some(words)
}

/// `s` with its character references ("&amp;", "&#39;", "&#x27;") read.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let read = rest.find(';').and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                r => {
                    let n = r.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => n.parse(),
                    };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((c, end + 1))
        });
        let (c, len) = read.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[len..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_fields_of_a_book() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<ComicInfo xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <Title>The Magic Contest</Title>
  <SeriesGroup>Webcomics</SeriesGroup>
  <Series>Pepper&amp;Carrot</Series>
  <Number>21</Number>
  <Volume>-1</Volume>
  <Summary>Two lines
    of it, &quot;quoted&quot; &#8212; and &#x2026; &unknown; &</Summary>
  <Writer>David Revoy, Another</Writer>
  <Penciller>David Revoy</Penciller>
  <Manga>No</Manga>
  <Pages><Page Image="0" Type="FrontCover" /><Page Image="1" /><Page Image="2" DoublePage="false"/>
    <Page Image="3" DoublePage="True"/><Page DoublePage="true"/></Pages>
            </ComicInfo>"#;
        let some = |s: &str| Some(s.to_owned());
        let want = ComicInfo {
            alone: vec![0, 3],
            series: some("Pepper&Carrot"),
            number: some("21"),
            volume: None,
            title: some("The Magic Contest"),
            by: some("David Revoy, Another"),
            summary: some("Two lines of it, \"quoted\" — and … &unknown; &"),
            rtl: Some(false),
        };
        assert_eq!(parse(xml.as_bytes()), want);
        // With a byte order mark, and in the UTF-16 of Windows programs.
        assert_eq!(parse(&[b"\xef\xbb\xbf", xml.as_bytes()].concat()), want);
        let units = |order: fn(u16) -> [u8; 2]| xml.encode_utf16().flat_map(order).collect::<Vec<u8>>();
        assert_eq!(parse(&[&[0xff, 0xfe][..], &units(u16::to_le_bytes)].concat()), want);
        assert_eq!(parse(&[&[0xfe, 0xff][..], &units(u16::to_be_bytes)].concat()), want);
    }

    #[test]
    fn the_direction_is_known_only_when_said() {
        let rtl = |v: &str| parse(format!("<ComicInfo><Manga>{v}</Manga></ComicInfo>").as_bytes()).rtl;
        assert_eq!([rtl("YesAndRightToLeft"), rtl("No")], [Some(true), Some(false)]);
        assert_eq!([rtl("Yes"), rtl("Unknown"), rtl("")], [None; 3]);
        assert_eq!(parse(b"<ComicInfo/>"), ComicInfo::default());
    }

    #[test]
    fn broken_files_give_what_they_can() {
        for xml in ["", "<", "<Series", "<Series>", "<Series/>", "<Series></Series>", "<Series>a", "&#xffffffff;"] {
            assert_eq!(parse(xml.as_bytes()), ComicInfo::default(), "{xml}");
        }
        let verbatim = parse(b"<Title><![CDATA[a < b & c]]></Title><Series>\xff</Series>");
        assert_eq!(verbatim.title.as_deref(), Some("a < b & c"));
        assert_eq!(verbatim.series.as_deref(), Some("\u{fffd}"));
        let long = parse(format!("<Summary>{}</Summary>", "あ".repeat(5000)).as_bytes()).summary.unwrap();
        assert_eq!(long.chars().count(), SUMMARY_MAX + 1);
    }
}
