//! Hides the file on screen in a pane, and brings it back.

use crate::entries::EntryIx;
use crate::library::{Library, Marked, kept};
use crate::pane::plays_listed;
use crate::undo::{JustHidden, Regroup};
use crate::viewer::Panes;

/// The file on screen in pane `ix` that can be hidden.
#[derive(Clone, Copy)]
pub(crate) struct Target {
    pub(crate) ix: usize,
    pub(crate) file: EntryIx,
}

/// What is left to do after hiding.
pub(crate) struct Hidden {
    /// The marks to save.
    pub(crate) marked: Vec<Marked>,
    /// The other panes that may show two pages side by side.
    pub(crate) regroup: Vec<Regroup>,
    /// What brings it back.
    pub(crate) undo: JustHidden,
}

/// The files that are hidden no more.
pub(crate) struct Back {
    pub(crate) marked: Vec<Marked>,
    /// Those of `JustHidden::files`. The first was on screen. None stands for one left as it is.
    pub(crate) files: Vec<Option<EntryIx>>,
}

/// What Delete hides in pane `ix`. A page of a book is left alone, and so are a file only looked
/// at, which the library does not hold, and one that is hidden already.
pub(crate) fn target(lib: &Library, panes: &Panes, ix: usize) -> Option<Target> {
    // A book is left alone before its page is looked for, which the bar does at every frame.
    if panes.get(ix)?.reading.book.is_some() {
        return None;
    }
    let file = panes.pages(lib, ix)?.mark_target()?;
    let held = lib.entries().get(file).is_some_and(|e| kept(e.id));
    (held && !lib.is_hidden(file)).then_some(Target { ix, file })
}

/// Hides `target` and the RAW files that go `with` it. Its pane goes on to the next file, and the
/// others go past it too, unless they have it on screen. In `private` mode only the undo knows the
/// place in a video.
pub(crate) fn hide(lib: &mut Library, panes: &mut Panes, target: Target, with: &[EntryIx], private: bool) -> Hidden {
    let Target { ix, file } = target;
    let entry = lib.entries()[file].clone();
    // An old video that plays on after its file was written over has its own place.
    let of_it = plays_listed(lib, &panes[ix], file);
    let place = panes[ix].place_in(Some(entry.path.clone())).filter(|_| of_it).map(|place| (entry, place));
    let mut files: Vec<EntryIx> = lib.raws_beside(file).into_iter().filter(|&raw| !lib.is_hidden(raw)).collect();
    let marked = toggle(lib, panes, file, with);
    files.retain(|&raw| lib.is_hidden(raw));
    files.insert(0, file);
    // They leave the library's lists at once. A tile hidden there stays
    // until another list is chosen, but this one is not on show.
    for &k in &files {
        lib.leaves_now(k);
    }
    let (queues, regroup) = panes.leave_out(lib, ix, &files);
    let hidden = files.into_iter().map(|k| &lib.entries()[k]).collect();
    Hidden { marked, regroup, undo: JustHidden::of(hidden, queues, place, private) }
}

/// Has the library show what was hidden `last` again. `Panes::put_back` brings it into the lists.
pub(crate) fn undo(lib: &mut Library, last: &JustHidden) -> Back {
    // One shown again by other means meanwhile is left as it is.
    let files: Vec<Option<EntryIx>> = last.found(lib).into_iter().map(|i| i.filter(|&i| lib.is_hidden(i))).collect();
    let mut marked = Vec::new();
    for &i in files.iter().flatten() {
        // Two of them may be the same file by now, which would be hidden again.
        if lib.is_hidden(i) {
            marked.extend(lib.toggle_hidden(i));
        }
    }
    Back { marked, files }
}

/// Hides `file` and the RAW files that go `with` it, or shows them again.
pub(crate) fn toggle(lib: &mut Library, panes: &mut Panes, file: EntryIx, with: &[EntryIx]) -> Vec<Marked> {
    let Some(marked) = lib.toggle_hidden(file) else { return Vec::new() };
    // A pane it was asked for in while hidden has it as any other now.
    let path = lib.path(file).filter(|_| marked.lasts());
    for p in panes.all_mut().filter(|p| path.is_some() && p.asked.as_deref() == path) {
        p.list_mut().no_longer_asked();
    }
    let on = lib.is_hidden(file);
    let mut all = vec![marked];
    for &raw in with {
        if lib.is_hidden(raw) != on {
            all.extend(lib.toggle_hidden(raw));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::{nr, nrs};
    use crate::library::PaneSource;
    use crate::pane::{Opened, Pane};
    use crate::undo::Again;

    fn library() -> Library {
        crate::library::tests::photos(&["/a.jpg", "/b.jpg", "/c.jpg", "/d.jpg", "/e.jpg"].map(|path| (path, 0)))
    }

    /// Panes that go through all of it, each on the file of its number in `at`.
    fn panes(at: &[usize]) -> Panes {
        Panes::of(at.iter().enumerate().map(|(place, &pos)| {
            let mut p = Pane::at_place(place);
            p.open(Opened {
                source: PaneSource::Folder("/".into()),
                items: nrs(0..5).collect(),
                pos,
                listed: false,
                given: false,
                opened_from: None,
                private_list: false,
                asked: None,
                compared: None,
                reel: None,
            });
            p
        }))
    }

    /// Where each pane is, and how many files it goes through.
    fn at(panes: &Panes) -> Vec<(Option<EntryIx>, usize)> {
        panes.all().map(|p| (p.current(), p.items.len())).collect()
    }

    fn put_back(
        lib: &Library,
        panes: &mut Panes,
        last: &JustHidden,
        back: &Back,
        viewing: bool,
    ) -> Vec<(usize, Again)> {
        (0..last.lists()).filter_map(|k| panes.put_back(lib, last, k, &back.files, viewing)).collect()
    }

    /// The pane goes on. One on another file stays there, and another on the same file keeps it.
    #[test]
    fn each_pane_goes_past_the_hidden_file_as_it_should() {
        let (mut lib, mut panes) = (library(), panes(&[2, 4, 2]));
        let hidden = hide(&mut lib, &mut panes, Target { ix: 0, file: nr(2) }, &[], false);
        assert_eq!(at(&panes), [(Some(nr(3)), 4), (Some(nr(4)), 4), (Some(nr(2)), 5)]);
        assert!(lib.is_hidden(nr(2)) && hidden.marked.len() == 1);
        let back = undo(&mut lib, &hidden.undo);
        assert!(!lib.is_hidden(nr(2)) && back.marked.len() == 1 && back.files == [Some(nr(2))]);
        let again = put_back(&lib, &mut panes, &hidden.undo, &back, true);
        assert_eq!(at(&panes), [(Some(nr(2)), 5), (Some(nr(4)), 5), (Some(nr(2)), 5)]);
        assert!(matches!(again[..], [(0, Again::Load { .. }), (1, Again::Regroup(_))]));
    }

    /// Behind the library the pane has it in its list again, and stays on the file it went to.
    #[test]
    fn a_pane_behind_the_library_stays_where_it_went() {
        let (mut lib, mut panes) = (library(), panes(&[4]));
        let hidden = hide(&mut lib, &mut panes, Target { ix: 0, file: nr(4) }, &[], false);
        assert_eq!(at(&panes), [(Some(nr(3)), 4)], "the last one gives way to the one before");
        let back = undo(&mut lib, &hidden.undo);
        put_back(&lib, &mut panes, &hidden.undo, &back, false);
        assert_eq!(at(&panes), [(Some(nr(3)), 5)]);
    }

    /// One shown again by other means is not hidden by the undo.
    #[test]
    fn a_file_shown_again_meanwhile_stays_shown() {
        let (mut lib, mut panes) = (library(), panes(&[0]));
        let hidden = hide(&mut lib, &mut panes, Target { ix: 0, file: nr(0) }, &[], false);
        assert_eq!(toggle(&mut lib, &mut panes, nr(0), &[]).len(), 1);
        let back = undo(&mut lib, &hidden.undo);
        assert!(back.marked.is_empty() && !lib.is_hidden(nr(0)));
    }
}
