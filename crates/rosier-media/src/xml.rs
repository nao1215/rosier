//! The little of XML that a book's files need, their start tags and attributes.

/// The start tags `<name ...>` in `xml`, each as its text up to '>'. The name may
/// have a namespace before it ("opf:item"). Comments are left out.
pub fn tags<'a>(xml: &'a str, name: &str) -> impl Iterator<Item = &'a str> + 'a {
    let mut found: Vec<&'a str> = Vec::new();
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            let Some(end) = comment.find("-->") else { break };
            rest = &comment[end + 3..];
            continue;
        }
        let Some(end) = rest.find(|c: char| c.is_whitespace() || c == '/' || c == '>') else { break };
        // "</item>" has no name here, and "<item" is not "<itemref".
        let full = &rest[..end];
        if full.split_once(':').map_or(full, |(_, local)| local) == name
            // A quote that never ends is no reason to lose the tag.
            && let Some(close) = tag_end(rest).or_else(|| rest.find('>'))
        {
            found.push(&rest[end..close]);
        }
    }
    found.into_iter()
}

/// The value of attribute `name` in a start tag's text.
pub fn attr(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(k) = tag[from..].find(name) {
        // What stands in another attribute's value is not an attribute. A quote left open counts as
        // a letter.
        let quoted = tag[from..from + k].find(['"', '\'']).and_then(|open| {
            let (q, value) = tag[from + open..].split_at(1);
            Some(from + open + value.find(q)? + 2)
        });
        if let Some(end) = quoted {
            from = end;
            continue;
        }
        let at = from + k;
        from = at + name.len();
        // A whole attribute name, not the end of a longer one.
        if at > 0 && !tag[..at].ends_with(char::is_whitespace) {
            continue;
        }
        let Some(rest) = tag[from..].trim_start().strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let value = &rest[1..];
        return value.find(q).map(|end| unescape(&value[..end]));
    }
    None
}

/// A piece of XML, in its order. Names are without the namespace before them.
#[derive(Debug, PartialEq, Eq)]
pub enum Part<'a> {
    /// `<name ...>`, with the tag's text past the name. `<name/>` has a `Close`
    /// after it too.
    Open(&'a str, &'a str),
    Close(&'a str),
    Text(std::borrow::Cow<'a, str>),
}

/// The tags of `xml` and the text between them. Comments and declarations are
/// left out.
pub fn parts(xml: &str) -> Vec<Part<'_>> {
    let local = |name: &'_ str| -> usize { name.find(':').map_or(0, |at| at + 1) };
    let (mut found, mut rest) = (Vec::new(), xml);
    while !rest.is_empty() {
        let Some(text) = rest.find('<') else {
            found.push(Part::Text(unescaped(rest)));
            break;
        };
        if text > 0 {
            found.push(Part::Text(unescaped(&rest[..text])));
        }
        rest = &rest[text..];
        // Text as it is, references and all.
        if let Some(raw) = rest.strip_prefix("<![CDATA[") {
            let Some(at) = raw.find("]]>") else { break };
            found.push(Part::Text(raw[..at].into()));
            rest = &raw[at + 3..];
            continue;
        }
        let end = if rest.starts_with("<!--") { "-->" } else { ">" };
        let at = if rest[1..].starts_with(['!', '?']) { rest.find(end) } else { tag_end(rest) };
        let Some(at) = at else { break };
        let tag = &rest[1..at];
        rest = &rest[at + end.len()..];
        if tag.starts_with(['!', '?']) {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim_end();
            found.push(Part::Close(&name[local(name)..]));
            continue;
        }
        let name = &tag[..tag.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(tag.len())];
        found.push(Part::Open(&name[local(name)..], &tag[name.len()..]));
        if tag.ends_with('/') {
            found.push(Part::Close(&name[local(name)..]));
        }
    }
    found
}

/// Where the tag that `xml` starts with ends. A ">" in the value of an attribute
/// does not end it.
fn tag_end(xml: &str) -> Option<usize> {
    let mut quote = None;
    xml.bytes().position(|b| match quote {
        Some(q) => {
            if b == q {
                quote = None;
            }
            false
        }
        None if b == b'"' || b == b'\'' => {
            quote = Some(b);
            false
        }
        None => b == b'>',
    })
}

fn unescape(s: &str) -> String {
    unescaped(s).into_owned()
}

/// `s` with its character references read. One that is not known stays.
fn unescaped(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains('&') {
        return s.into();
    }
    let (mut out, mut rest) = (String::with_capacity(s.len()), s);
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // None is longer. Looked for to the end, a long text of "&" took
        // minutes.
        let read =
            rest.bytes().take(12).position(|b| b == b';').and_then(|end| Some((character(&rest[1..end])?, end + 1)));
        let (c, len) = read.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[len..];
    }
    out.push_str(rest);
    out.into()
}

fn character(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_tags_and_text_in_order() {
        let xml = "<?xml?><a:b x='1'>1 &lt; 2 &#x41;&#66; &no; &<!-- <c> --><d/></a:b >";
        let want = [
            Part::Open("b", " x='1'"),
            Part::Text("1 < 2 AB &no; &".into()),
            Part::Open("d", "/"),
            Part::Close("d"),
            Part::Close("b"),
        ];
        assert_eq!(parts(xml), want);
        let xml = "<a t=\"1 > 0\" h='x>\"'>x</a><![CDATA[One &amp; <Two>]]><!DOCTYPE q><b t='>'/>";
        let want = [
            Part::Open("a", " t=\"1 > 0\" h='x>\"'"),
            Part::Text("x".into()),
            Part::Close("a"),
            Part::Text("One &amp; <Two>".into()),
            Part::Open("b", " t='>'/"),
            Part::Close("b"),
        ];
        assert_eq!(parts(xml), want);
        for torn in ["<", "<a", "</", "<!--", "a&", "&#;", "<:>", "<a b='", "<a b='>", "<![CDATA[", "<![CDATA[a>"] {
            let _ = parts(torn);
        }
    }

    /// References that never end take no longer than other text. Each looked for
    /// its end through all that is left.
    #[test]
    fn unending_references_are_read_at_once() {
        let text = "&".repeat(1 << 20);
        let from = std::time::Instant::now();
        assert_eq!(parts(&text), [Part::Text(text.as_str().into())]);
        assert!(from.elapsed().as_secs() < 5, "{:?}", from.elapsed());
    }

    #[test]
    fn finds_start_tags_by_their_name() {
        let xml = "<?xml version=\"1.0\"?><a x='1'><!-- <a x='2'/> --><b:a\n x=\"3\"/><ab x='4'/></a><a>";
        let x: Vec<_> = tags(xml, "a").map(|t| attr(t, "x")).collect();
        assert_eq!(x, [Some("1".into()), Some("3".into()), None]);
        assert_eq!(tags("<a x='1'/><!-- <a", "a").count(), 1);
        assert_eq!(tags("<", "a").count() + tags("<a", "a").count(), 0);
        // A ">" in a value does not end the tag, and a quote left open takes no tag away.
        let x: Vec<_> = tags("<a alt=\"1 > 0\" x='5'/><a x=6' y='7'>", "a").map(|t| attr(t, "x")).collect();
        assert_eq!(x, [Some("5".into()), None]);
        assert_eq!(attr(" xx x x='8'", "x"), Some("8".into()));
        assert_eq!(attr(r#" title="See href and href='a'""#, "href"), None);
        assert_eq!(attr(r#" title="href='a' é" href="b""#, "href"), Some("b".into()));
        assert_eq!(attr(r#" title="open href='a'"#, "href"), Some("a".into()));
    }
}
