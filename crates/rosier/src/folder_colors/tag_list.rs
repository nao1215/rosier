//! Finder's tags as a folder holds them.
//!
//! They are a list of strings such as "Red\n6", the tag's name and, after the
//! line break, its color number. The color of the last one is also the folder's
//! label, three bits of its Finder info.

use super::{Change, Color};

/// The color of one tag. None for a tag without a color.
fn color_of(tag: &str) -> Option<Color> {
    let (_, number) = tag.rsplit_once('\n')?;
    Color::numbered(number.parse().ok()?)
}

/// The colors of `tags`, each once, in the tags' order.
pub fn colors(tags: &[String]) -> Vec<Color> {
    let mut colors = Vec::new();
    for color in tags.iter().filter_map(|t| color_of(t)) {
        if !colors.contains(&color) {
            colors.push(color);
        }
    }
    colors
}

/// `tags` after `change`. A color put on is the tag `standard_name` gives
/// it, unless a tag already has that color. A color taken off takes every
/// tag of that color, whatever its name. The other tags stay as they are.
pub fn changed(mut tags: Vec<String>, change: Change, standard_name: impl FnOnce(Color) -> String) -> Vec<String> {
    match change {
        Change::Put(color) if tags.iter().any(|t| color_of(t) == Some(color)) => {}
        Change::Put(color) => tags.push(format!("{}\n{}", standard_name(color), color as u8)),
        Change::Take(color) => tags.retain(|t| color_of(t) != Some(color)),
        Change::Toggle(color) if tags.iter().any(|t| color_of(t) == Some(color)) => {
            return changed(tags, Change::Take(color), standard_name);
        }
        Change::Toggle(color) => return changed(tags, Change::Put(color), standard_name),
        Change::TakeAll => tags.retain(|t| color_of(t).is_none()),
    }
    tags
}

/// The label number Finder keeps for `tags`: the color of the last tag
/// that has one, 0 for none.
pub fn label_of(tags: &[String]) -> u8 {
    tags.iter().rev().find_map(|t| color_of(t)).map_or(0, |c| c as u8)
}

/// The label of the Finder info `info`: a color number, 0 for none.
pub fn label_in(info: &[u8]) -> u8 {
    info.get(9).map_or(0, |flags| (flags & 0x0e) >> 1)
}

/// The Finder info `info` with its label, bits 1 to 3 of byte 9, set to
/// `label`.
pub fn with_label(mut info: Vec<u8>, label: u8) -> Vec<u8> {
    info.resize(32, 0);
    info[9] = (info[9] & !0x0e) | (label << 1);
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(list: &[&str]) -> Vec<String> {
        list.iter().map(|t| t.to_string()).collect()
    }

    fn grey(_: Color) -> String {
        "Grey".to_string()
    }

    #[test]
    fn a_tag_s_color_is_the_number_after_its_name() {
        assert_eq!(color_of("Red\n6"), Some(Color::Red));
        assert_eq!(color_of("Urgent\n6"), Some(Color::Red), "whatever its name");
        assert_eq!(color_of("Work\n0"), None, "a tag without a color");
        assert_eq!(color_of("Work"), None);
        assert_eq!(color_of("Work\n8"), None);
        let all = tags(&["Red\n6", "Work\n0", "Blue\n4", "Urgent\n6"]);
        assert_eq!(colors(&all), [Color::Red, Color::Blue], "each color once, in the folder's order");
    }

    #[test]
    fn a_color_put_on_is_its_standard_tag() {
        let all = tags(&["Red\n6", "Work"]);
        assert_eq!(changed(all, Change::Put(Color::Gray), grey), ["Red\n6", "Work", "Grey\n1"]);
        assert_eq!(changed(Vec::new(), Change::Put(Color::Gray), grey), ["Grey\n1"]);
        let named_otherwise = tags(&["Urgent\n1"]);
        assert_eq!(changed(named_otherwise.clone(), Change::Put(Color::Gray), grey), named_otherwise, "already gray");
        let same_name = tags(&["Grey\n0", "Grey\n4"]);
        let put = changed(same_name, Change::Put(Color::Gray), grey);
        assert_eq!(put, ["Grey\n0", "Grey\n4", "Grey\n1"], "tags of that name stay as they are");
    }

    #[test]
    fn a_color_taken_off_takes_every_tag_of_that_color() {
        let all = tags(&["Red\n6", "Work", "Urgent\n6", "Blue\n4", "Later\n0"]);
        assert_eq!(changed(all.clone(), Change::Take(Color::Red), grey), ["Work", "Blue\n4", "Later\n0"]);
        assert_eq!(changed(all.clone(), Change::Take(Color::Gray), grey), all, "already off");
        assert_eq!(changed(all, Change::TakeAll, grey), ["Work", "Later\n0"], "tags without a color stay");
    }

    #[test]
    fn a_toggle_takes_a_color_the_tags_have_and_puts_one_they_lack() {
        let all = tags(&["Urgent\n6", "Work"]);
        assert_eq!(changed(all.clone(), Change::Toggle(Color::Red), grey), ["Work"]);
        assert_eq!(changed(all, Change::Toggle(Color::Gray), grey), ["Urgent\n6", "Work", "Grey\n1"]);
    }

    #[test]
    fn the_label_is_the_color_of_the_last_colored_tag() {
        assert_eq!(label_of(&tags(&["Red\n6", "Blue\n4", "Work"])), Color::Blue as u8);
        assert_eq!(label_of(&tags(&["Red\n6", "Work\n0"])), Color::Red as u8);
        assert_eq!(label_of(&tags(&["Work"])), 0);
        assert_eq!(label_of(&[]), 0);
    }

    #[test]
    fn the_label_is_three_bits_of_the_finder_info() {
        let mut info = vec![0u8; 32];
        info[9] = 0x0c;
        assert_eq!(with_label(Vec::new(), Color::Red as u8), info, "no Finder info yet");
        info[8] = 0x40;
        info[9] = 0x11;
        let mut blue = info.clone();
        blue[9] = 0x19;
        assert_eq!(with_label(info.clone(), Color::Blue as u8), blue, "the other bits stay");
        assert_eq!(label_in(&blue), Color::Blue as u8);
        assert_eq!(with_label(blue, 0)[9], 0x11);
        assert_eq!((label_in(&info), label_in(&[])), (0, 0));
    }
}
