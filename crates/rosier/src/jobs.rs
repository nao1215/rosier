//! Work off the main thread, waits, and the one way back from both.
//!
//! What was asked for may be gone by the time a result comes. A job for a pane gives its result
//! only while the pane is on the item it had, wherever the pane is now.

use std::time::Duration;

use async_channel::Receiver;
use gpui::{AsyncApp, Context, Task, WeakEntity};

use crate::app::Rosier;
use crate::entries::EntryIx;
use rosier_media::media::Entry;

/// Does `work` off the main thread, then `then` with what it gives.
pub fn run<V: 'static, T: Send + 'static>(
    cx: &Context<V>,
    work: impl Future<Output = T> + Send + 'static,
    then: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) {
    wait(cx, cx.background_executor().spawn(work), then);
}

/// `run` for what only has to be waited for, such as a file chosen in a dialog.
pub fn wait<V: 'static, T: 'static>(
    cx: &Context<V>,
    until: impl Future<Output = T> + 'static,
    then: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) {
    cx.spawn(async move |this, cx| {
        let came = until.await;
        let _ = this.update(cx, |this, cx| then(this, came, cx));
    })
    .detach();
}

/// Does `then` after `time`.
pub fn later<V: 'static>(cx: &Context<V>, time: Duration, then: impl FnOnce(&mut V, &mut Context<V>) + 'static) {
    wait(cx, cx.background_executor().timer(time), |this, (), cx| then(this, cx));
}

/// Does `again` after `first`, and then after each wait that it gives.
pub fn repeat<V: 'static>(
    cx: &Context<V>,
    first: Duration,
    again: impl FnMut(&mut V, &mut Context<V>) -> Option<Duration> + 'static,
) {
    clock(cx, first, again).detach();
}

/// `repeat` until the task is dropped.
pub fn clock<V: 'static>(
    cx: &Context<V>,
    first: Duration,
    mut again: impl FnMut(&mut V, &mut Context<V>) -> Option<Duration> + 'static,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let mut next = Some(first);
        while let Some(time) = next {
            cx.background_executor().timer(time).await;
            next = this.update(cx, |this, cx| again(this, cx)).ok().flatten();
        }
    })
}

/// Takes each message of `from`, for as long as `take` says to go on.
pub fn listen<V: 'static, T: 'static>(
    cx: &Context<V>,
    from: Receiver<T>,
    mut take: impl FnMut(&mut V, T, &mut Context<V>) -> bool + 'static,
) {
    cx.spawn(async move |this, cx| {
        while let Ok(message) = from.recv().await {
            if !this.update(cx, |this, cx| take(this, message, cx)).unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}

/// A job of many steps, which checks for itself whether it is still wanted.
pub fn steps<V: 'static>(cx: &Context<V>, steps: impl AsyncFnOnce(WeakEntity<V>, &mut AsyncApp) + 'static) {
    cx.spawn(steps).detach();
}

impl Rosier {
    /// `run` for the item in pane `ix`. `then` is told where the pane is.
    pub(crate) fn run_for_pane<T: Send + 'static>(
        &self,
        ix: usize,
        cx: &Context<Self>,
        work: impl Future<Output = T> + Send + 'static,
        then: impl FnOnce(&mut Self, usize, T, &mut Context<Self>) + 'static,
    ) {
        self.wait_for_pane(ix, cx, cx.background_executor().spawn(work), then);
    }

    /// `wait` for the item in pane `ix`, as `run_for_pane`.
    pub(crate) fn wait_for_pane<T: 'static>(
        &self,
        ix: usize,
        cx: &Context<Self>,
        until: impl Future<Output = T> + 'static,
        then: impl FnOnce(&mut Self, usize, T, &mut Context<Self>) + 'static,
    ) {
        let generation = self.viewer.panes()[ix].generation;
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
        cx: &Context<Self>,
        until: impl Future<Output = T> + 'static,
        then: impl FnOnce(&mut Self, (usize, EntryIx), Option<T>, &mut Context<Self>) + 'static,
    ) {
        self.wait_for_pane(ix, cx, until, move |this, ix, came, cx| {
            // A rescan may have moved the file in the list.
            let Some(at) = this.viewer.panes()[ix].current() else { return };
            let Some(now) = this.lib.entries().get(at).filter(|now| now.path == file.path || now.id == file.id) else {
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
        cx: &Context<Self>,
        from: Receiver<T>,
        mut take: impl FnMut(&mut Self, usize, T, &mut Context<Self>) -> bool + 'static,
    ) {
        let generation = self.viewer.panes()[ix].generation;
        listen(cx, from, move |this, message, cx| {
            this.viewer.pane_of(generation).is_some_and(|ix| take(this, ix, message, cx))
        });
    }
}
