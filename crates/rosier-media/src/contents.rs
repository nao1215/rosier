//! A book's table of contents, as an EPUB or a PDF has it.

use std::collections::{HashMap, HashSet};

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, String as PdfString};

use crate::xml::{Part, attr, parts};

/// One line of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chapter {
    pub title: String,
    /// The page it starts at, from 0, in the book's own numbers.
    pub page: usize,
    /// How far in it is, from 0. A chapter of a part is 1.
    pub depth: usize,
}

/// More lines than this are left out, as are those further in than `DEEPEST`.
const MOST: usize = 5000;
const DEEPEST: usize = 8;

/// A title on one line. None when there is nothing to read.
fn title_of(text: &str) -> Option<String> {
    let title = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty());
    let title = title.collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then_some(title)
}

/// The table of an EPUB, from its navigation document (`<nav epub:type="toc">`).
/// `page_of` says which page a link goes to.
pub(crate) fn of_nav(xml: &str, page_of: impl Fn(&str) -> Option<usize>) -> Vec<Chapter> {
    let (mut found, mut lists) = (Vec::new(), 0usize);
    let (mut inside, mut link) = (false, None::<(Option<String>, String)>);
    for part in parts(xml) {
        match part {
            Part::Open("nav", tag) => {
                inside = attr(tag, "epub:type").is_some_and(|t| t.split_whitespace().any(|t| t == "toc"));
                lists = 0;
            }
            Part::Close("nav") => inside = false,
            _ if !inside => {}
            Part::Open("ol", _) => lists += 1,
            Part::Close("ol") => lists = lists.saturating_sub(1),
            Part::Open("a", tag) => link = Some((attr(tag, "href"), String::new())),
            Part::Text(text) => {
                if let Some((_, title)) = &mut link {
                    title.push_str(text.as_ref());
                }
            }
            Part::Close("a") => {
                if let Some((href, title)) = link.take() {
                    add(&mut found, &title, href.and_then(|h| page_of(&h)), lists.saturating_sub(1));
                }
            }
            _ => {}
        }
    }
    found
}

/// The table of an older EPUB, from its NCX file.
pub(crate) fn of_ncx(xml: &str, page_of: impl Fn(&str) -> Option<usize>) -> Vec<Chapter> {
    let (mut found, mut depth) = (Vec::new(), 0usize);
    // The label comes before the place, and points within before their end.
    let (mut inside, mut label, mut reads) = (false, String::new(), false);
    for part in parts(xml) {
        match part {
            Part::Open("navMap", _) => inside = true,
            Part::Close("navMap") => inside = false,
            _ if !inside => {}
            Part::Open("navPoint", _) => {
                depth += 1;
                label.clear();
            }
            Part::Close("navPoint") => depth = depth.saturating_sub(1),
            Part::Open("navLabel", _) => reads = true,
            Part::Close("navLabel") => reads = false,
            Part::Text(text) if reads => label.push_str(text.as_ref()),
            Part::Open("content", tag) => {
                let page = attr(tag, "src").and_then(|src| page_of(&src));
                add(&mut found, &std::mem::take(&mut label), page, depth.saturating_sub(1));
            }
            _ => {}
        }
    }
    found
}

fn add(found: &mut Vec<Chapter>, title: &str, page: Option<usize>, depth: usize) {
    if let (Some(title), Some(page)) = (title_of(title), page)
        && found.len() < MOST
        && depth < DEEPEST
    {
        found.push(Chapter { title, page, depth });
    }
}

/// The outline of a PDF.
pub(crate) fn of_pdf(pdf: &Pdf) -> Vec<Chapter> {
    let Some(catalog) = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()) else { return Vec::new() };
    let Some(first) = catalog.get::<Dict<'_>>("Outlines").and_then(|o| o.get::<Dict<'_>>("First")) else {
        return Vec::new();
    };
    let pages = pdf.pages().iter().enumerate();
    let pages: HashMap<ObjectIdentifier, usize> = pages.filter_map(|(k, p)| Some((p.raw().obj_id()?, k))).collect();
    let places = Places { count: pdf.pages().len(), pages, named: named_places(&catalog) };
    let mut found = Vec::new();
    // The items still to come, the next last. A damaged file can have them go
    // round in a ring.
    let (mut left, mut seen) = (vec![(first, 0)], HashSet::new());
    while let Some((item, depth)) = left.pop() {
        if item.obj_id().is_some_and(|id| !seen.insert(id)) || seen.len() > MOST {
            continue;
        }
        let title = item.get::<PdfString<'_>>("Title").map_or_default(|t| text_of(t.as_bytes()));
        add(&mut found, &title, places.of_item(&item), depth);
        if let Some(next) = item.get::<Dict<'_>>("Next") {
            left.push((next, depth));
        }
        if let Some(inner) = item.get::<Dict<'_>>("First") {
            left.push((inner, depth + 1));
        }
    }
    found
}

/// The text of a PDF's string.
fn text_of(bytes: &[u8]) -> String {
    match bytes {
        [0xfe, 0xff, rest @ ..] => encoding_rs::UTF_16BE.decode_without_bom_handling(rest).0.into_owned(),
        [0xff, 0xfe, rest @ ..] => encoding_rs::UTF_16LE.decode_without_bom_handling(rest).0.into_owned(),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        // PDF's own set, which is Latin 1 in all that titles use but quotes
        // and dashes.
        _ => bytes.iter().map(|&b| latin(b)).collect(),
    }
}

fn latin(byte: u8) -> char {
    match byte {
        0x84 => '\u{2014}',
        0x85 => '\u{2013}',
        0x83 => '\u{2026}',
        0x8d => '\u{201c}',
        0x8e => '\u{201d}',
        0x8f => '\u{2018}',
        0x90 => '\u{2019}',
        0x92 => '\u{2122}',
        0xa0 => '\u{20ac}',
        b => b.into(),
    }
}

/// Where a PDF's links go.
struct Places<'a> {
    count: usize,
    pages: HashMap<ObjectIdentifier, usize>,
    named: HashMap<Vec<u8>, Object<'a>>,
}

impl Places<'_> {
    fn of_item(&self, item: &Dict<'_>) -> Option<usize> {
        if let Some(place) = item.get::<Object<'_>>("Dest") {
            return self.of(place, 0);
        }
        let action = item.get::<Dict<'_>>("A")?;
        // Not one that opens a site or another file.
        (action.get::<Name<'_>>("S")?.as_ref() == b"GoTo").then(|| self.of(action.get::<Object<'_>>("D")?, 0))?
    }

    /// The page of `place`, an array that starts with it, or the name of one.
    /// `steps` led to it. A name goes to a place, maybe in a dictionary, and no
    /// further. A damaged file can have them go round.
    fn of(&self, place: Object<'_>, steps: u8) -> Option<usize> {
        match place {
            Object::Array(place) => match place.raw_iter().next()? {
                MaybeRef::Ref(page) => self.pages.get(&page.into()).copied(),
                MaybeRef::NotRef(page) => usize::try_from(page.into_i32()?).ok().filter(|&k| k < self.count),
            },
            Object::Dict(place) if steps < 3 => self.of(place.get::<Object<'_>>("D")?, steps + 1),
            Object::Name(name) if steps == 0 => self.of(self.named.get(name.as_ref())?.clone(), 1),
            Object::String(name) if steps == 0 => self.of(self.named.get(name.as_bytes())?.clone(), 1),
            _ => None,
        }
    }
}

/// The places a PDF has names for.
fn named_places<'a>(catalog: &Dict<'a>) -> HashMap<Vec<u8>, Object<'a>> {
    let mut named = HashMap::new();
    // As old files have them, then as newer ones do.
    if let Some(dests) = catalog.get::<Dict<'_>>("Dests") {
        for name in dests.keys() {
            if let Some(place) = dests.get::<Object<'_>>(name.as_ref()) {
                named.insert(name.as_ref().to_vec(), place);
            }
        }
    }
    let mut left: Vec<_> =
        catalog.get::<Dict<'_>>("Names").and_then(|n| n.get::<Dict<'_>>("Dests")).into_iter().collect();
    let mut seen = HashSet::new();
    while let Some(node) = left.pop() {
        if node.obj_id().is_some_and(|id| !seen.insert(id)) || seen.len() > MOST {
            continue;
        }
        left.extend(node.get::<Array<'_>>("Kids").iter().flat_map(|kids| kids.iter::<Dict<'_>>()));
        let pairs: Vec<Object<'_>> =
            node.get::<Array<'_>>("Names").iter().flat_map(|names| names.iter::<Object<'_>>()).collect();
        for [name, place] in pairs.as_chunks::<2>().0 {
            if let Object::String(name) = name {
                named.insert(name.as_bytes().to_vec(), place.clone());
            }
        }
    }
    named
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(found: &[Chapter]) -> Vec<(&str, usize, usize)> {
        found.iter().map(|c| (c.title.as_str(), c.page, c.depth)).collect()
    }

    fn page_of(link: &str) -> Option<usize> {
        link.strip_prefix('p')?.split('#').next()?.parse().ok()
    }

    #[test]
    fn an_epub_table_keeps_its_levels() {
        let nav = r#"<html><head><title>x</title></head><body>
            <nav epub:type="landmarks"><ol><li><a href="p9">Start</a></li></ol></nav>
            <nav epub:type="toc" id="toc"><h1>Contents</h1><ol>
              <li><a href="p0">Cover</a></li>
              <li><a href="p1#a">Part <em>one</em>
                &amp; more</a><ol><li><a href="p2">&#31532;1&#x8A71;</a></li><li><a href="gone">Lost</a></li></ol></li>
              <li><span>No link</span></li><li><a href="p7"><!-- <a href="p8"> --> End</a></li>
            </ol></nav></body></html>"#;
        let want = [("Cover", 0, 0), ("Part one & more", 1, 0), ("第1話", 2, 1), ("End", 7, 0)];
        assert_eq!(lines(&of_nav(nav, page_of)), want);
        assert!(of_nav("<nav><ol><li><a href='p1'>x</a></li></ol></nav>", page_of).is_empty(), "not a table");
    }

    #[test]
    fn an_older_epub_table_keeps_its_levels() {
        let ncx = r#"<ncx><docTitle><text>Book</text></docTitle><navMap>
            <navPoint id="a"><navLabel><text>One</text></navLabel><content src="p0"/>
              <navPoint id="b"><navLabel><text>One and a half</text></navLabel><content src="p3#x"/></navPoint>
            </navPoint>
            <navPoint id="c"><navLabel><text>Two</text></navLabel><content src="p5"/></navPoint>
          </navMap><pageList><pageTarget><navLabel><text>1</text></navLabel><content src="p1"/></pageTarget></pageList></ncx>"#;
        assert_eq!(lines(&of_ncx(ncx, page_of)), [("One", 0, 0), ("One and a half", 3, 1), ("Two", 5, 0)]);
    }

    #[test]
    fn a_pdf_title_is_read_in_its_encoding() {
        assert_eq!(text_of(b"\xfe\xff\x7b\x2c\x00\x31\x8a\x71"), "第1話");
        assert_eq!(text_of("\u{feff}第1話".as_bytes()), "第1話");
        assert_eq!(text_of(b"Caf\xe9 \x84 1"), "Café \u{2014} 1");
    }
}
