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
    /// Changes a database read under way may not have.
    since: Vec<Change>,
    /// How many of those were made before it began.
    told: usize,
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

    pub fn change(&mut self, change: Change) {
        make(&mut self.all, &change);
        self.since.push(change);
    }

    /// A database read begins, with no other under way. Returns whether it has to wait for
    /// changes to be saved.
    pub fn read_began(&mut self) -> bool {
        self.told = self.since.len();
        self.told > 0
    }

    /// Takes what the database had, with the changes made here since (see `Tags::take_read`).
    pub fn take_read(&mut self, mut read: Vec<Search>, last: bool) {
        // Those from before it are in it, with what another rosier made of them since.
        self.since.iter().skip(self.told).for_each(|change| make(&mut read, change));
        read.sort_by_key(|s| std::cmp::Reverse(s.used));
        self.all = read;
        if last {
            self.since.drain(..std::mem::take(&mut self.told));
        }
    }
}

fn make(all: &mut Vec<Search>, change: &Change) {
    match change {
        Change::New(new) => {
            all.retain(|s| s.name != new.name);
            all.insert(0, new.clone());
        }
        Change::Rename { search: Search { name, .. }, to } if name != to && all.iter().any(|s| s.name == *name) => {
            all.retain(|s| s.name != *to);
            if let Some(s) = all.iter_mut().find(|s| s.name == *name) {
                s.name.clone_from(to);
            }
        }
        Change::Rename { .. } => {}
        Change::Used(Search { name, .. }, at) => {
            if let Some(k) = all.iter().position(|s| s.name == *name) {
                let used = Search { used: *at, ..all.remove(k) };
                all.insert(0, used);
            }
        }
        Change::Delete(Search { name, .. }) => all.retain(|s| s.name != *name),
    }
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

    /// The one used last is first, and changes made while the database is read stay.
    #[test]
    fn the_one_used_last_is_first_also_after_a_read() {
        let mut all = Searches::default();
        assert!(!all.read_began());
        all.take_read(vec![search("a", 1), search("b", 3), search("c", 2)], true);
        assert_eq!(names(&all), ["b", "c", "a"]);
        assert!(!all.read_began());
        all.change(Change::Used(search("a", 0), 9));
        all.change(Change::New(search("d", 8)));
        all.change(Change::Rename { search: search("c", 0), to: "sea".into() });
        all.change(Change::Delete(search("b", 0)));
        assert_eq!(names(&all), ["d", "a", "sea"]);
        all.take_read(vec![search("a", 1), search("b", 3), search("c", 2)], true);
        assert_eq!(names(&all), ["a", "d", "sea"]);
        assert!(all.read_began());
        all.take_read(vec![search("a", 9)], true);
        assert_eq!(names(&all), ["a"]);
        assert!(!all.read_began());
    }

    /// With the clock set back, the one used now is still the last one.
    #[test]
    fn one_used_after_the_clock_went_back_is_later() {
        let mut all = Searches::default();
        assert_eq!(all.used_at(5), 5);
        all.change(Change::New(search("a", 100)));
        assert_eq!((all.used_at(50), all.used_at(200)), (101, 200));
    }

    /// Another rosier made one of the new name meanwhile. The renamed one takes its place, as in
    /// the database.
    #[test]
    fn two_never_have_one_name() {
        let mut all = Searches::default();
        all.change(Change::New(search("a", 1)));
        all.read_began();
        all.change(Change::Rename { search: search("a", 0), to: "b".into() });
        all.take_read(vec![search("a", 1), search("b", 2)], true);
        assert_eq!((names(&all), all.all()[0].used), (vec!["b"], 1));
    }

    #[test]
    fn it_is_the_same_search_by_what_it_looks_for() {
        let one = search("a", 1);
        assert!(one.is_as(" night -draft ", KindFilter::Videos, Orientation::Wide));
        assert!(!one.is_as("night", KindFilter::Videos, Orientation::Wide));
        assert!(!one.is_as("night -draft", KindFilter::All, Orientation::Wide));
    }
}
