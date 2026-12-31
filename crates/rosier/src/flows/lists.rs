//! Marks that change what the lists have, and with them what the panes go through.

use crate::entries::EntryIx;
use crate::library::{Library, Marked};
use crate::viewer::{Check, Panes};

/// What became of the favorites.
pub(crate) struct Favorites {
    /// The marks to save.
    pub(crate) marked: Vec<Marked>,
    /// The files that the lists of favorites have now, in the order they were made so.
    pub(crate) joined: Vec<EntryIx>,
    /// Which file stands for a photo now, by the one that did. A JPEG takes over from its RAW file
    /// as it becomes a favorite, and gives way to it.
    pub(crate) stands: Vec<(EntryIx, EntryIx)>,
}

/// Makes `files` favorites, or takes them out, each with the RAW files that go with it.
pub(crate) fn favorites(lib: &mut Library, files: &[(EntryIx, Vec<EntryIx>)], on: bool) -> Favorites {
    let mut all = Favorites { marked: Vec::new(), joined: Vec::new(), stands: Vec::new() };
    for (file, raws) in files {
        // Saved in the order they were added, which is the list's own. The photo may be one already
        // while its RAW file, marked alone before, is not.
        for &i in std::iter::once(file).chain(raws) {
            let Some(marked) = lib.set_favorite(i, on) else { continue };
            // Not a file only looked at, nor a hidden one, which the favorites leave out.
            if on && marked.lasts() && !lib.is_hidden(i) {
                all.joined.push(i);
            }
            all.marked.push(marked);
        }
    }
    for &(file, _) in files.iter().filter(|(file, _)| lib.is_favorite(*file) == on) {
        let raws = lib.raws_beside(file).into_iter().filter(|&raw| lib.is_favorite(raw));
        if !on {
            all.stands.extend(raws.filter(|&raw| !lib.is_hidden(raw)).map(|raw| (file, raw)));
        } else if !lib.is_hidden(file) {
            all.stands.extend(raws.map(|raw| (raw, file)));
        }
    }
    all
}

/// The files hidden just now leave the lists, and the panes go past them. The one on screen stays.
pub(crate) fn settle_hidden(lib: &mut Library, panes: &mut Panes) -> Vec<Check> {
    lib.settle_hidden();
    panes.drop_hidden(lib)
}
