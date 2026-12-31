//! Searches the user keeps under a name, with the filters for kind and orientation.

use crate::filters::{KindFilter, Orientation};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub name: String,
    /// What was typed.
    pub text: String,
    pub kind: KindFilter,
    pub orientation: Orientation,
    /// When it was used last, or made (milliseconds since 1970).
    pub used: i64,
}

impl Search {
    /// Whether it looks for the same as `other`, by whatever name.
    pub fn is_as(&self, text: &str, kind: KindFilter, orientation: Orientation) -> bool {
        self.text == text.trim() && (self.kind, self.orientation) == (kind, orientation)
    }
}

/// A change to them, as it is saved. The search it is of comes whole, as another rosier can
/// have another one under its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    New(Search),
    Rename { search: Search, to: String },
    Used(Search, i64),
    Delete(Search),
}

/// All of them, the one used last first.
#[derive(Debug, Default)]
pub struct Searches {
    all: Vec<Search>,
}

impl Searches {
    pub fn all(&self) -> &[Search] {
        &self.all
    }

    /// When one used at `now` is said to be, which is later than any other. The clock may have
    /// gone back, and two may be used within a second.
    pub fn used_at(&self, now: i64) -> i64 {
        self.all.iter().map(|s| s.used + 1).max().map_or(now, |later| later.max(now))
    }

    pub fn change(&mut self, change: &Change) {
        make(&mut self.all, change);
    }

    /// Takes what the database had.
    pub fn take_read(&mut self, mut read: Vec<Search>) {
        read.sort_by_key(|s| std::cmp::Reverse(s.used));
        self.all = read;
    }
}

/// Makes `change` in `all`. Another rosier can have kept another search under the name meanwhile.
/// Both stay then, and the later one has a number after its name (see `db::change_searches`).
pub fn make(all: &mut Vec<Search>, change: &Change) {
    match change {
        Change::New(new) => {
            if find(all, new).is_none() {
                let name = free(all, &new.name, None);
                all.insert(0, Search { name, ..new.clone() });
            }
        }
        Change::Rename { search, to } => {
            if let Some(k) = find(all, search) {
                all[k].name = free(all, to, Some(k));
            }
        }
        Change::Used(search, at) => {
            if let Some(k) = find(all, search) {
                let used = Search { used: *at, ..all.remove(k) };
                all.insert(0, used);
            }
        }
        Change::Delete(search) => {
            if let Some(k) = find(all, search) {
                all.remove(k);
            }
        }
    }
}

/// Where `search` is. It may have a number after its name by now.
fn find(all: &[Search], search: &Search) -> Option<usize> {
    let same = |s: &Search| (&s.text, s.kind, s.orientation) == (&search.text, search.kind, search.orientation);
    let numbered = |s: &Search| {
        let number = s.name.strip_prefix(search.name.as_str()).and_then(|n| n.strip_prefix(' '));
        number.is_some_and(|n| n.parse::<u32>().is_ok())
    };
    let named = all.iter().position(|s| same(s) && s.name == search.name);
    named.or_else(|| all.iter().position(|s| same(s) && numbered(s)))
}

/// `name`, with a number if another than the `but`th has it.
fn free(all: &[Search], name: &str, but: Option<usize>) -> String {
    let taken = |name: &str| all.iter().enumerate().any(|(k, s)| Some(k) != but && s.name == name);
    let mut new = name.to_string();
    for n in 2.. {
        if !taken(&new) {
            break;
        }
        new = format!("{name} {n}");
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(name: &str, used: i64) -> Search {
        let (kind, orientation) = (KindFilter::Videos, Orientation::Wide);
        Search { name: name.into(), text: "night -draft".into(), kind, orientation, used }
    }

    fn names(all: &Searches) -> Vec<&str> {
        all.all().iter().map(|s| s.name.as_str()).collect()
    }

    /// The one used last stays first after a read.
    #[test]
    fn the_one_used_last_is_first() {
        let mut all = Searches::default();
        all.take_read(vec![search("a", 1), search("b", 3), search("c", 2)]);
        assert_eq!(names(&all), ["b", "c", "a"]);
        all.change(&Change::Used(search("a", 0), 9));
        all.change(&Change::New(search("d", 8)));
        all.change(&Change::Rename { search: search("c", 0), to: "sea".into() });
        all.change(&Change::Delete(search("b", 0)));
        assert_eq!(names(&all), ["d", "a", "sea"]);
    }

    /// With the clock set back, the one used now is still the last one.
    #[test]
    fn one_used_after_the_clock_went_back_is_later() {
        let mut all = Searches::default();
        assert_eq!(all.used_at(5), 5);
        all.change(&Change::New(search("a", 100)));
        assert_eq!((all.used_at(50), all.used_at(200)), (101, 200));
    }

    /// The renamed one gets a number when another has its new name, as in the database.
    #[test]
    fn two_never_have_one_name() {
        let mut all = Searches::default();
        all.take_read(vec![search("a", 1), search("b", 2)]);
        all.change(&Change::Rename { search: search("a", 0), to: "b".into() });
        assert_eq!(names(&all), ["b", "b 2"]);
    }

    #[test]
    fn it_is_the_same_search_by_what_it_looks_for() {
        let one = search("a", 1);
        assert!(one.is_as(" night -draft ", KindFilter::Videos, Orientation::Wide));
        assert!(!one.is_as("night", KindFilter::Videos, Orientation::Wide));
        assert!(!one.is_as("night -draft", KindFilter::All, Orientation::Wide));
    }
}
