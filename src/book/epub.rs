//! The page order of a picture EPUB, as its package file gives it.

use super::{Says, is_page, read_text};
use crate::archive::Archive;
use crate::xml::attr;
use crate::xml::tags;

/// The package document's path in the archive, as container.xml names it.
pub(super) fn package_path(full_path: &str) -> String {
    percent_decode(full_path)
}

/// For an EPUB, its pictures in spine order. None for archives that are not
/// EPUBs.
pub(super) fn epub_order(z: &mut Archive, names: &[String]) -> Option<Vec<String>> {
    epub_spine(z, names).map(|spine| spine.pages)
}

pub(super) const CONTAINER: &str = "META-INF/container.xml";

/// Where a page of a fixed-layout EPUB goes in a spread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
    Center,
}

/// An EPUB's pictures in spine order, with the places of its spreads and the
/// direction it goes. A document without a picture has a place if it says its
/// side.
pub(super) struct Spine {
    pub(super) pages: Vec<String>,
    pub(super) places: Vec<(Option<usize>, Option<Side>)>,
    pub(super) rtl: Option<bool>,
    /// Each document with the page it shows, or the next one for one without a
    /// picture.
    pub(super) docs: Vec<(String, usize)>,
    /// The table of contents, and whether it is an NCX file. Otherwise it is the
    /// navigation document.
    pub(super) table: Option<(String, bool)>,
}

/// Reads an EPUB's spine. Each document in it is its pictures one after another, or the
/// spine lists the pictures themselves.
///
/// With a fixed layout a document is one page, whose picture comes first and may have
/// others laid over it.
pub(super) fn epub_spine(z: &mut Archive, names: &[String]) -> Option<Spine> {
    let container = read_text(z, CONTAINER)?;
    let opf_path = package_path(&tags(&container, "rootfile").find_map(|t| attr(t, "full-path"))?);
    let opf = read_text(z, &opf_path)?;
    let base = opf_path.rsplit_once('/').map_or("", |(d, _)| d);
    // id -> href from the manifest.
    let mut manifest = Vec::new();
    for item in tags(&opf, "item") {
        if let (Some(id), Some(href)) = (attr(item, "id"), attr(item, "href")) {
            manifest.push((id, join(base, &href)));
        }
    }
    let fixed = opf.contains("pre-paginated")
        || tags(&opf, "meta").any(|t| {
            attr(t, "name").is_some_and(|n| n == "fixed-layout") && attr(t, "content").is_some_and(|c| c == "true")
        });
    let direction = tags(&opf, "spine").find_map(|t| attr(t, "page-progression-direction"));
    let rtl = match direction.as_deref() {
        Some("rtl") => Some(true),
        Some("ltr") => Some(false),
        _ => None,
    };
    let side = |itemref: &str| {
        let properties = attr(itemref, "properties")?;
        properties.split_whitespace().find_map(|p| match p.strip_prefix("rendition:").unwrap_or(p) {
            "page-spread-left" => Some(Side::Left),
            "page-spread-right" => Some(Side::Right),
            "page-spread-center" => Some(Side::Center),
            _ => None,
        })
    };
    // The navigation document, before the NCX file kept for old readers.
    let table = |kind: fn(&str) -> bool| {
        let href = tags(&opf, "item").find(|item| kind(item)).and_then(|item| attr(item, "href"));
        href.map(|href| join(base, &href))
    };
    let table = table(|item| attr(item, "properties").is_some_and(|p| p.split_whitespace().any(|p| p == "nav")))
        .map(|nav| (nav, false))
        .or_else(|| {
            let ncx = table(|item| attr(item, "media-type").is_some_and(|m| m == "application/x-dtbncx+xml"));
            ncx.map(|ncx| (ncx, true))
        });
    let (mut out, mut places, mut docs) = (Vec::new(), Vec::new(), Vec::new());
    for itemref in tags(&opf, "itemref") {
        let Some(idref) = attr(itemref, "idref") else { continue };
        let Some((_, href)) = manifest.iter().find(|(id, _)| *id == idref) else { continue };
        docs.push((href.clone(), out.len()));
        if is_page(href) {
            places.push((Some(out.len()), side(itemref)));
            out.push(href.clone());
            continue;
        }
        let Some(doc) = read_text(z, href) else { continue };
        let dir = href.rsplit_once('/').map_or("", |(d, _)| d);
        // A picture page holds an <img src> or SVG <image xlink:href>.
        let mut all: Vec<String> = tags(&doc, "img").filter_map(|t| attr(t, "src")).collect();
        if all.is_empty() {
            all.extend(tags(&doc, "image").filter_map(|t| attr(t, "xlink:href").or_else(|| attr(t, "href"))));
        }
        let mut all = all.into_iter().map(|src| join(dir, &src)).take(if fixed { 1 } else { usize::MAX });
        let side = side(itemref);
        let src = all.next().filter(|p| names.contains(p));
        // A cover and a title page with one picture show it once. A blank page used
        // again further on has its place there.
        let again = out.len() == 1 && src.as_ref() == out.last();
        if again && let Some((_, page)) = docs.last_mut() {
            *page = out.len() - 1;
        }
        match src.filter(|_| !again) {
            Some(p) => {
                places.push((Some(out.len()), side));
                out.push(p);
            }
            None if side.is_some() => places.push((None, side)),
            None => {}
        }
        // One shown again in its own document (a panel of a page enlarged, a line between
        // paragraphs) is no page more.
        let from = docs.last().map_or(out.len(), |(_, page)| *page);
        for p in all.filter(|p| names.contains(p)) {
            if !out[from..].contains(&p) {
                places.push((Some(out.len()), None));
                out.push(p);
            }
        }
    }
    Some(Spine { pages: out, places, rtl, docs, table })
}

/// A URL path with its percent-escapes ("%20", "caf%C3%A9") decoded. A "%"
/// not followed by two hex digits stays as it is.
pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// `href` relative to the folder `dir` inside the archive, with "./" and
/// "../" resolved.
pub(super) fn join(dir: &str, href: &str) -> String {
    let href = percent_decode(href.split('#').next().unwrap_or(href));
    let mut parts: Vec<&str> = if dir.is_empty() { Vec::new() } else { dir.split('/').collect() };
    for p in href.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

impl Spine {
    pub(super) fn says(self) -> Says {
        if self.places.iter().all(|(_, side)| side.is_none()) {
            return Says { rtl: self.rtl, ..Default::default() };
        }
        // With no direction said, an EPUB goes left to right.
        let rtl = Some(self.rtl.unwrap_or(false));
        let mut says = Says { rtl, places: std::sync::Arc::new(self.places), ..Default::default() };
        says.settle(&[]);
        says
    }
}
