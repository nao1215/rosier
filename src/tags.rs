//! The user's own tags and the files that have them. They are kept in the database
//! alone and never written into a file.

use std::collections::{HashMap, HashSet};

/// The most letters a tag has. What is typed or pasted past it is left out.
const NAME_MAX: usize = 60;

/// A change to the tags, as it is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A new one. Made in private mode, it goes with the mode unless a file that stays
    /// has it.
    New {
        name: String,
        private: bool,
    },
    Rename {
        from: String,
        to: String,
    },
    Delete(String),
    /// File `id` has the tag, or no more.
    Put {
        id: i64,
        name: String,
        on: bool,
    },
}

/// The tags, and the item ids of the files that have each.
#[derive(Debug, Default)]
pub struct Tags {
    files: HashMap<String, HashSet<i64>>,
    /// The changes a database read under way may not have.
    since: Vec<Change>,
    /// How many of those were made before it began.
    told: usize,
}

/// `typed` as a tag's name, without the spaces around it and with one between words.
/// None when nothing is left.
pub fn named(typed: &str) -> Option<String> {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect();
    (!name.trim().is_empty()).then(|| name.trim().to_string())
}

impl Tags {
    /// All, in the order of their names.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.files.keys().cloned().collect();
        names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
        names
    }

    pub fn has(&self, name: &str) -> bool {
        self.files.contains_key(name)
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The one called `name`, in capitals or not. Two that differ in that alone would be
    /// taken for each other.
    pub fn like(&self, name: &str) -> Option<String> {
        let low = name.to_lowercase();
        self.files.keys().find(|n| n.to_lowercase() == low).cloned()
    }

    /// The files that have the tag `name`, or with None any tag.
    pub fn files(&self, name: Option<&str>) -> HashSet<i64> {
        match name {
            Some(name) => self.files.get(name).cloned().unwrap_or_default(),
            None => self.files.values().flatten().copied().collect(),
        }
    }

    pub fn is_on(&self, id: i64, name: &str) -> bool {
        self.files.get(name).is_some_and(|files| files.contains(&id))
    }

    /// Whether file `id` has one.
    pub fn any_on(&self, id: i64) -> bool {
        self.files.values().any(|files| files.contains(&id))
    }

    /// Those that file `id` has.
    pub fn of(&self, id: i64) -> Vec<String> {
        self.files.iter().filter(|(_, files)| files.contains(&id)).map(|(name, _)| name.clone()).collect()
    }

    /// Makes `change`, and takes note of it for a read that is under way. Returns whether it
    /// was any.
    pub fn change(&mut self, change: &Change) -> bool {
        let changed = make(&mut self.files, change);
        if changed {
            self.since.push(change.clone());
        }
        changed
    }

    /// The files `ids` are gone, and other files may have their numbers next.
    pub fn forget(&mut self, ids: &HashSet<i64>) {
        self.files.values_mut().for_each(|files| files.retain(|id| !ids.contains(id)));
        let gone = |c: &Change| matches!(c, Change::Put { id, .. } if ids.contains(id));
        let before = self.since.iter().take(self.told).filter(|c| gone(c)).count();
        self.told -= before;
        self.since.retain(|c| !gone(c));
    }

    /// A database read begins, with no other under way. Returns whether it has to wait for
    /// changes to be saved.
    pub fn read_began(&mut self) -> bool {
        self.told = self.since.len();
        self.told > 0
    }

    /// Takes what the database had, with the changes made here since. Of files only looked at,
    /// which `kept` says, it knows nothing. Those from before the read are let go of when it is
    /// the `last` one under way.
    pub fn take_read(&mut self, mut read: HashMap<String, HashSet<i64>>, last: bool, kept: impl Fn(i64) -> bool) {
        // Those from before it are in it, with what another rosier made of them since.
        for change in self.since.iter().skip(self.told) {
            make(&mut read, change);
        }
        for (name, files) in &self.files {
            if let Some(now) = read.get_mut(name) {
                now.extend(files.iter().filter(|id| !kept(**id)));
            }
        }
        self.files = read;
        if last {
            self.since.drain(..std::mem::take(&mut self.told));
        }
    }
}

/// Makes `change` in `files`. False when it is so already.
fn make(files: &mut HashMap<String, HashSet<i64>>, change: &Change) -> bool {
    match change {
        Change::New { name, .. } => {
            let new = !files.contains_key(name);
            files.entry(name.clone()).or_default();
            new
        }
        // To one there is, the two become one.
        Change::Rename { from, to } => match files.remove(from).filter(|_| from != to) {
            Some(own) => {
                files.entry(to.clone()).or_default().extend(own);
                true
            }
            None => false,
        },
        Change::Delete(name) => files.remove(name).is_some(),
        Change::Put { id, name, on: true } => files.entry(name.clone()).or_default().insert(*id),
        Change::Put { id, name, on: false } => files.get_mut(name).is_some_and(|files| files.remove(id)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(tags: &[(&str, &[i64])]) -> HashMap<String, HashSet<i64>> {
        tags.iter().map(|(name, ids)| (name.to_string(), ids.iter().copied().collect())).collect()
    }

    fn put(id: i64, name: &str, on: bool) -> Change {
        Change::Put { id, name: name.into(), on }
    }

    #[test]
    fn a_name_has_no_spaces_around_it_and_an_end() {
        assert_eq!(named("  to   print \n").as_deref(), Some("to print"));
        assert_eq!(named("\u{3000}夏\u{3000}").as_deref(), Some("夏"));
        assert_eq!((named(" "), named("\u{7}")), (None, None));
        assert_eq!(named(&"あ".repeat(500)).unwrap().chars().count(), NAME_MAX);
    }

    #[test]
    fn a_tag_is_made_renamed_and_deleted() {
        let mut tags = Tags::default();
        let new = |name: &str| Change::New { name: name.into(), private: false };
        assert!(tags.change(&new("owl")) && !tags.change(&new("owl")));
        assert!(tags.change(&put(1, "owl", true)) && !tags.change(&put(1, "owl", true)));
        assert!(tags.change(&put(2, "Bear", true)), "one that another rosier deleted meanwhile is there again");
        assert_eq!(tags.names(), ["Bear", "owl"]);
        assert_eq!((tags.like("OWL").as_deref(), tags.like("cat")), (Some("owl"), None));
        assert_eq!(tags.files(None), HashSet::from([1, 2]));
        // Onto another, both have the files of the two.
        assert!(tags.change(&Change::Rename { from: "Bear".into(), to: "owl".into() }));
        assert!(!tags.change(&Change::Rename { from: "Bear".into(), to: "owl".into() }));
        assert_eq!(tags.files(Some("owl")), HashSet::from([1, 2]));
        assert!(tags.change(&Change::Delete("owl".into())));
        assert!(tags.is_empty() && tags.of(1).is_empty());
    }

    /// Changes made while the database is read stay, also when a second read from before
    /// them comes in, and until one that began after them does.
    #[test]
    fn changes_made_during_a_read_stay() {
        let mut tags = Tags::default();
        assert!(!tags.read_began());
        let before = of(&[("owl", &[1, 2]), ("old", &[3])]);
        tags.take_read(before.clone(), true, |id| id > 0);
        assert!(!tags.read_began());
        tags.change(&put(1, "owl", false));
        tags.change(&put(-7, "owl", true));
        tags.change(&Change::Rename { from: "old".into(), to: "new".into() });
        let now = of(&[("owl", &[2, -7]), ("new", &[3])]);
        tags.take_read(before.clone(), false, |id| id > 0);
        assert_eq!(tags.files, now);
        tags.take_read(before, true, |id| id > 0);
        assert_eq!(tags.files, now);
        // They may not be saved yet, and the next read waits for that. It has them, and what
        // another rosier did.
        assert!(tags.read_began());
        tags.take_read(of(&[("owl", &[2, 5]), ("new", &[3])]), true, |id| id > 0);
        assert_eq!(tags.files, of(&[("owl", &[2, 5, -7]), ("new", &[3])]));
        assert!(!tags.read_began());
        tags.take_read(of(&[("owl", &[1])]), true, |id| id > 0);
        // Another took off what was put on here, once that was saved.
        tags.change(&put(8, "owl", true));
        assert!(tags.read_began());
        tags.take_read(of(&[("owl", &[1])]), true, |id| id > 0);
        assert_eq!(tags.files, of(&[("owl", &[1, -7])]));
    }

    #[test]
    fn a_file_that_is_gone_leaves_no_tag_to_the_next_with_its_number() {
        let mut tags = Tags::default();
        tags.change(&put(1, "owl", true));
        assert!(tags.read_began());
        tags.change(&put(1, "owl", true));
        tags.change(&put(2, "owl", true));
        tags.forget(&HashSet::from([1]));
        tags.take_read(of(&[("owl", &[])]), true, |_| true);
        assert_eq!(tags.files, of(&[("owl", &[2])]));
        assert_eq!((tags.since.len(), tags.told), (1, 0));
    }
}
