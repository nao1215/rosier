//! Finds the panes that hidden files leave and come back to. What each pane does is in `undo`.

use std::path::Path;

use super::panes::Panes;
use crate::entries::EntryIx;
use crate::library::Library;
use crate::undo::{Again, JustHidden, Queue, Regroup, take_out};

impl Panes {
    /// The pane that still has the list `queue` is about.
    fn with_list(&self, queue: &Queue) -> Option<usize> {
        self.list.iter().position(|p| queue.is_of(p))
    }

    /// The pane the file hidden last was on screen in.
    pub(crate) fn hidden_from(&self, last: &JustHidden) -> Option<usize> {
        self.with_list(last.queue(0)?)
    }

    /// Takes `files` out of the lists of all panes, from that of pane `ix` first. Another pane that
    /// has one of them on screen keeps them. Gives the lists as they were, and the panes whose
    /// pages may go together otherwise now.
    pub(crate) fn leave_out(&mut self, lib: &Library, ix: usize, files: &[EntryIx]) -> (Vec<Queue>, Vec<Regroup>) {
        let (mut queues, mut regroup) = (Vec::new(), Vec::new());
        let others = (0..self.list.len()).filter(|&k| k != ix);
        for k in std::iter::once(ix).chain(others) {
            let p = &mut self.list[k];
            let here = p.current();
            if k != ix && here.is_some_and(|i| files.contains(&i)) {
                continue;
            }
            let before = p.pages(lib).pair_shown();
            let Some(queue) = take_out(p, files) else { continue };
            if k != ix {
                let showed = here.and_then(|i| lib.path(i)).map(Path::to_path_buf);
                regroup.push(Regroup::new(k, before, showed, queues.len()));
            }
            queues.push(queue);
        }
        for (key, aside) in &mut self.set_aside {
            let was = aside.pane.current();
            let Some(mut queue) = take_out(&mut aside.pane, files) else { continue };
            queue.set_aside(*key != aside.pane.place);
            if aside.pane.current() != was {
                aside.pane.reading_mut().forget_place();
                aside.moved_on = true;
            }
            queues.push(queue);
        }
        (queues, regroup)
    }

    /// Puts what was hidden `last` back in the `k`th list it was in, as `files` are its files now.
    /// With `viewing` the pane it was on screen in goes back to it. Gives what a pane does then.
    ///
    /// Do that before the next list. Two of them can be of one pane by now, and what it does moves
    /// that pane.
    pub(crate) fn put_back(
        &mut self,
        lib: &Library,
        last: &JustHidden,
        k: usize,
        files: &[Option<EntryIx>],
        viewing: bool,
    ) -> Option<(usize, Again)> {
        let queue = last.queue(k)?;
        let (place, lent) = queue.place();
        // Another pane of the same list may have its place while it is lent.
        let away = lent && self.lent_from(place).is_some_and(|p| queue.is_of(p));
        let Some(ix) = self.with_list(queue).filter(|_| !away) else {
            // Set aside since, it has the list it comes back with.
            if let Some(aside) = self.aside_from(place, lent, |p| queue.is_of(p)) {
                last.put_back_aside(lib, k, &mut aside.pane, files);
            }
            return None;
        };
        last.put_back(lib, k, &mut self.list[ix], files, viewing).map(|again| (ix, again))
    }
}
