//! The little of XML that a book's files need, their start tags and attributes.

/// The start tags `<name ...>` in `xml`, each as its text up to '>'.
pub fn tags<'a>(xml: &'a str, name: &str) -> impl Iterator<Item = &'a str> + 'a {
    let open = format!("<{name}");
    let found: Vec<&'a str> = xml
        .match_indices(open.as_str())
        .filter_map(|(i, _)| {
            let rest = &xml[i + open.len()..];
            // "<item" must not match "<itemref".
            if !rest.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
                return None;
            }
            rest.find('>').map(|end| &rest[..end])
        })
        .collect();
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
