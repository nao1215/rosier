//! What another rosier on the same library found on the disk before this one did.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::kept;
use crate::db::{self, Marked, SyncStats};
use crate::media::Entry;

/// Adds to `total`, which this rosier's scan found, the files another one found written
/// over, made anew or renamed. They differ between `entries`, the library as it is on
/// screen, and `items`, as the database has it now. `marked` reads which have marks there.
pub fn add_found_by_another(
    total: &mut SyncStats,
    entries: &[Entry],
    items: &[Entry],
    marked: impl FnOnce() -> anyhow::Result<Marked>,
) -> anyhow::Result<()> {
    // Those the other rosier found written over: what is
    // known here of the file before goes too.
    let own: HashSet<i64> = total.changed_ids.iter().copied().collect();
    let was: HashMap<i64, &Entry> = entries.iter().map(|e| (e.id, e)).collect();
    let edited = |w: &Entry, e: &Entry| !(w.same_version(e) || w.path != e.path && db::same_set(w.version(), e));
    let written_over = |e: &&Entry| {
        !own.contains(&e.id) && was.get(&e.id).is_some_and(|w| db::same_but_case(&w.path, &e.path) && edited(w, e))
    };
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
