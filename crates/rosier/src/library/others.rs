//! Works out what another rosier on the same library already took in from the disk.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::kept;
use crate::db::{self, Marked, SyncStats};
use crate::entries::Entries;
use rosier_media::media::Entry;

/// Adds the files another rosier found written over, made anew or renamed to `total`, the result of
/// this one's scan. It compares `entries`, the library on screen, with `items`, the database as it
/// is now. `marked` reads which files have marks there.
pub fn add_found_by_another(
    total: &mut SyncStats,
    entries: &Entries,
    items: &[Entry],
    marked: impl FnOnce() -> anyhow::Result<Marked>,
) -> anyhow::Result<()> {
    // Those the other rosier found written over: what is
    // known here of the file before goes too.
    let own: HashSet<i64> = total.changed_ids.iter().copied().collect();
    let was: HashMap<i64, &Entry> = entries.iter().map(|e| (e.id, e)).collect();
    let edited = |w: &Entry, e: &Entry| !(w.same_version(e) || w.path != e.path && db::same_set(w.version(), e));
    let written_over = |e: &&Entry| !own.contains(&e.id) && was.get(&e.id).is_some_and(|w| edited(w, e));
    let over: Vec<&Entry> = items.iter().filter(written_over).collect();
    // One with no marks at all in the database may be a
    // new file under a deleted one's name and id, whose
    // marks went with it.
    if !over.is_empty() {
        let marked = marked()?;
        for e in over.iter().filter(|e| !marked.has(e)) {
            total.replaced_ids.push(e.id);
            total.replaced.push(e.path.clone());
        }
    }
    total.changed_ids.extend(over.iter().map(|e| e.id));
    // One it found deleted and made anew has a new number. What is
    // kept here by path was the old one's.
    let known: HashSet<PathBuf> = total.replaced.iter().cloned().collect();
    let new: HashMap<&std::path::Path, &Entry> =
        items.iter().filter(|e| !was.contains_key(&e.id)).map(|e| (e.path.as_path(), e)).collect();
    // One with its own number still has another name, not another file.
    let ids: HashSet<i64> = items.iter().map(|e| e.id).collect();
    let went = |w: &&Entry| kept(w.id) && !known.contains(&w.path) && !ids.contains(&w.id);
    for w in entries.iter().filter(went) {
        if new.get(w.path.as_path()).is_some_and(|e| !w.same_version(e)) {
            total.replaced_ids.push(w.id);
            total.replaced.push(w.path.clone());
        }
    }
    // Those the other rosier found renamed take along what is kept here by
    // path. Saved under the old name, it was lost.
    let known: HashSet<PathBuf> = total.renamed.iter().map(|(_, to)| to.clone()).collect();
    let renamed = items.iter().filter(|e| kept(e.id) && !known.contains(&e.path));
    let renamed = renamed.filter_map(|e| {
        let same =
            |w: &&&Entry| w.same_version(e) || db::same_but_case(&w.path, &e.path) || db::same_set(w.version(), e);
        let was = was.get(&e.id).filter(|w| w.path != e.path).filter(same)?;
        Some((was.path.clone(), e.path.clone()))
    });
    let (in_case, moved): (Vec<_>, Vec<_>) = renamed.partition(|(from, to)| db::same_but_case(from, to));
    for folder in in_case.iter().flat_map(|(from, to)| db::folders_in_case(from, to)) {
        let folder = (folder.0.to_path_buf(), folder.1.to_path_buf());
        if !total.renamed_folders.contains(&folder) {
            total.renamed_folders.push(folder);
        }
    }
    total.renamed_folders.extend(db::folders_moved(&moved, entries.iter().map(|e| e.path.as_path())));
    total.renamed.extend(in_case.into_iter().chain(moved));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::tests::entry;
    use rosier_media::media::Kind;

    /// What the other one found when the files `marked` still have marks.
    fn found(entries: &[Entry], items: &[Entry], marked: &[i64]) -> SyncStats {
        let mut total = SyncStats::default();
        add_found_by_another(&mut total, &Entries::new(entries.to_vec()), items, || Ok(Marked::of(marked))).unwrap();
        total
    }

    fn picture(id: i64, path: &str, mtime: u64) -> Entry {
        entry(id, path, Kind::Image, 10, mtime)
    }

    #[test]
    fn a_library_as_it_was_gives_nothing() {
        let all = [picture(1, "/p/a.jpg", 1), picture(2, "/p/b.jpg", 1)];
        assert!(found(&all, &all, &[]).is_empty());
        assert!(found(&all[..1], &all, &[]).is_empty(), "a new file");
        assert!(found(&all, &all[..1], &[]).is_empty(), "one that went");
    }

    /// A file that kept its marks was edited. One without marks may be another file.
    #[test]
    fn a_file_written_over_is_replaced_once_its_marks_went() {
        let (was, now) = ([picture(1, "/p/a.jpg", 1)], [picture(1, "/p/a.jpg", 2)]);
        let edited = found(&was, &now, &[1]);
        assert_eq!((edited.changed_ids, edited.replaced_ids), (vec![1], vec![]));
        let replaced = found(&was, &now, &[]);
        assert_eq!((replaced.changed_ids, replaced.replaced_ids), (vec![1], vec![1]));
        assert_eq!(replaced.replaced, [PathBuf::from("/p/a.jpg")]);
    }

    #[test]
    fn a_file_made_anew_under_the_name_has_another_number() {
        let total = found(&[picture(1, "/p/a.jpg", 1)], &[picture(5, "/p/a.jpg", 2)], &[]);
        assert_eq!((total.replaced_ids, total.changed_ids), (vec![1], vec![]));
        let same = found(&[picture(1, "/p/a.jpg", 1)], &[picture(5, "/p/a.jpg", 1)], &[]);
        assert!(same.is_empty(), "the same file with another number is that file still");
    }

    #[test]
    fn files_renamed_take_their_folder_along() {
        let was = [picture(1, "/p/old/a.jpg", 1), picture(2, "/p/old/b.jpg", 1)];
        let now = [picture(1, "/p/new/a.jpg", 1), picture(2, "/p/new/b.jpg", 1)];
        let total = found(&was, &now, &[]);
        assert_eq!(total.renamed.len(), 2);
        assert_eq!(total.renamed_folders, [(PathBuf::from("/p/old"), PathBuf::from("/p/new"))]);
        let edited = found(&was[..1], &[picture(1, "/p/new/a.jpg", 9)], &[]);
        assert!(edited.renamed.is_empty(), "one edited meanwhile may be another file");
        assert_eq!(edited.changed_ids, [1], "and nothing seen in the old one is of it");
    }
}
