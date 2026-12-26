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
            && let Some(close) = rest.find('>')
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
        let at = from + k;
        from = at + name.len();
        // A whole attribute name, not the end of a longer one.
        if at > 0 && !tag[..at].ends_with(char::is_whitespace) {
            continue;
        }
        let rest = tag[from..].trim_start().strip_prefix('=')?.trim_start();
        let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let value = &rest[1..];
        return value.find(q).map(|end| unescape(&value[..end]));
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_start_tags_by_their_name() {
        let xml = "<?xml version=\"1.0\"?><a x='1'><!-- <a x='2'/> --><b:a\n x=\"3\"/><ab x='4'/></a><a>";
        let x: Vec<_> = tags(xml, "a").map(|t| attr(t, "x")).collect();
        assert_eq!(x, [Some("1".into()), Some("3".into()), None]);
        assert_eq!(tags("<a x='1'/><!-- <a", "a").count(), 1);
        assert_eq!(tags("<", "a").count() + tags("<a", "a").count(), 0);
    }
}
