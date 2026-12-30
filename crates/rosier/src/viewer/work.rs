//! Background work for the item in a pane, whose result comes back only while that is there.

use async_channel::Receiver;
use gpui::Context;

use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::jobs::{listen, wait};
use rosier_media::media::Entry;

impl super::Viewer {
    /// `run` for the item in pane `ix`. `then` is told where the pane is.
    pub(crate) fn run_for_pane<T: Send + 'static>(
        &self,
        ix: usize,
        cx: &Context<Rosier>,
        work: impl Future<Output = T> + Send + 'static,
        then: impl FnOnce(&mut Rosier, usize, T, &mut Context<Rosier>) + 'static,
    ) {
        self.wait_for_pane(ix, cx, cx.background_executor().spawn(work), then);
    }

    /// `wait` for the item in pane `ix`, as `run_for_pane`.
    pub(crate) fn wait_for_pane<T: 'static>(
        &self,
        ix: usize,
        cx: &Context<Rosier>,
        until: impl Future<Output = T> + 'static,
        then: impl FnOnce(&mut Rosier, usize, T, &mut Context<Rosier>) + 'static,
    ) {
        let generation = self.panes[ix].generation;
        wait(cx, until, move |this, came, cx| {
            if let Some(ix) = this.viewer.pane_of(generation) {
                then(this, ix, came, cx);
            }
        });
    }

    /// `wait_for_pane` for a read of `file`, the item of pane `ix`. `then` is told where both are
    /// now. It gets None when the file was written over or renamed meanwhile, to read it again.
    pub(crate) fn wait_for_file<T: 'static>(
        &self,
        ix: usize,
        file: Entry,
        cx: &Context<Rosier>,
        until: impl Future<Output = T> + 'static,
        then: impl FnOnce(&mut Rosier, (usize, EntryIx), Option<T>, &mut Context<Rosier>) + 'static,
    ) {
        self.wait_for_pane(ix, cx, until, move |this, ix, came, cx| {
            // A rescan may have moved the file in the list.
            let Some(at) = this.viewer.panes[ix].current() else { return };
            let Some(now) = this.base.lib.entries().get(at).filter(|now| now.path == file.path || now.id == file.id)
            else {
                return;
            };
            let as_read = now.same_version(&file) && now.path == file.path;
            then(this, (ix, at), as_read.then_some(came), cx);
        });
    }

    /// `listen` for as long as pane `ix` is on its item.
    pub(crate) fn listen_for_pane<T: 'static>(
        &self,
        ix: usize,
        cx: &Context<Rosier>,
        from: Receiver<T>,
        mut take: impl FnMut(&mut Rosier, usize, T, &mut Context<Rosier>) -> bool + 'static,
    ) {
        let generation = self.panes[ix].generation;
        listen(cx, from, move |this, message, cx| {
            this.viewer.pane_of(generation).is_some_and(|ix| take(this, ix, message, cx))
        });
    }
}
