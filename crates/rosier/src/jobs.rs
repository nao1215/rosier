//! Work off the main thread, waits, and the one way back from both.
//!
//! What was asked for may be gone by the time a result comes. A job for a pane goes through
//! `viewer::work`, which gives the result only while the pane is on the item it had.

use std::time::Duration;

use async_channel::Receiver;
use gpui::{AsyncApp, Context, Task, WeakEntity};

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

/// Asks the user for files or folders, as `of` says, and does `then` with what was picked. When
/// nothing was, it does nothing.
pub fn pick<V: 'static>(
    cx: &Context<V>,
    of: gpui::PathPromptOptions,
    then: impl FnOnce(&mut V, Vec<std::path::PathBuf>, &mut Context<V>) + 'static,
) {
    wait(cx, cx.prompt_for_paths(of), |this, picked, cx| {
        if let Ok(Ok(Some(paths))) = picked
            && !paths.is_empty()
        {
            then(this, paths, cx);
        }
    });
}

/// Does `then` once the event handled now is done.
pub fn next<V: 'static>(cx: &mut Context<V>, then: impl FnOnce(&mut V, &mut Context<V>) + 'static) {
    let this = cx.entity().downgrade();
    cx.defer(move |cx| _ = this.update(cx, then));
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
