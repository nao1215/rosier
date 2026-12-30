//! The privacy policy, as published on the project's site, for reading in the
//! settings without a network.

/// The page of the site. It has the policy in English and in Japanese.
const PAGE: &str = include_str!("../assets/privacy.html");

/// A piece of the policy, one under another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Heading(String),
    Text(String),
    /// A step of a numbered list, with its number.
    Step(usize, String),
}

/// The policy in the language `code` if the page has it, else in English.
/// Its title is left out, as the settings have one.
pub fn policy(code: &str) -> Vec<Piece> {
    let article = |code: &str| {
        let (_, rest) = PAGE.split_once(&format!("<article id=\"{code}\""))?;
        rest.split_once("</article>").map(|(article, _)| article)
    };
    let article = article(code).or_else(|| article("en")).unwrap_or_default();
    let mut pieces = Vec::new();
    let mut titled = false;
    let mut step = 0;
    // Each of these is on a line of its own.
    for line in article.lines() {
        let line = line.trim();
        if line.starts_with("<h") {
            if std::mem::replace(&mut titled, true) {
                pieces.push(Piece::Heading(plain(line)));
            }
        } else if line.starts_with("<p>") {
            pieces.push(Piece::Text(plain(line)));
        } else if line.starts_with("<ol>") {
            step = 0;
        } else if line.starts_with("<li>") {
            step += 1;
            pieces.push(Piece::Step(step, plain(line)));
        }
    }
    pieces
}

/// The text of `html`, without its tags.
fn plain(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => text.push(c),
            _ => {}
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_is_read_whole_in_both_languages() {
        let count = |code: &str| {
            let pieces = policy(code);
            let of = |kind: fn(&Piece) -> bool| pieces.iter().filter(|p| kind(p)).count();
            [
                of(|p| matches!(p, Piece::Heading(_))),
                of(|p| matches!(p, Piece::Text(_))),
                of(|p| matches!(p, Piece::Step(..))),
            ]
        };
        // As many as the page has: a line written another way would be lost.
        let tags = |tag: &str| PAGE.matches(tag).count();
        let [headings, texts, steps] = count("en");
        assert_eq!([headings, texts, steps], count("ja"));
        assert_eq!(2 * (headings + 1), tags("<h1") + tags("<h2") + tags("<h3"));
        assert_eq!((2 * texts, 2 * steps), (tags("<p>"), tags("<li>")));
        assert_eq!(policy("fr"), policy("en"));
        assert_ne!(policy("ja"), policy("en"));
    }

    /// The crate carries a copy, as a package holds nothing from outside its folder.
    #[test]
    fn the_site_has_the_same_page() {
        assert_eq!(PAGE, include_str!("../../../docs/privacy/index.html"));
    }

    #[test]
    fn the_policy_shows_no_html() {
        for code in ["en", "ja"] {
            for piece in policy(code) {
                let (Piece::Heading(text) | Piece::Text(text) | Piece::Step(_, text)) = piece;
                assert!(!text.is_empty() && !text.contains(['<', '>', '&']), "{text}");
            }
        }
    }
}
