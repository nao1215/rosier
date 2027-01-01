//! How the tests put the jobs on a pane to work: the same functions as the app (`drive`), and a way
//! in for what comes back from the background.

use crate::app::Rosier;
use crate::pane::Ready;
pub(crate) use crate::viewer::drive::{film, hand, opener, reader, sight, stepper, strip};
use rosier_media::video::Msg;

/// Hands `msg` to the video of the pane that plays `generation`'s item, as a message from mpv comes
/// back. Returns whether to keep listening.
pub(crate) fn on_video(generation: u64, msg: Msg, r: &mut Rosier, cx: &mut gpui::Context<Rosier>) -> bool {
    let b = &mut r.base;
    r.viewer.on_video(
        &mut b.lib,
        &b.settings,
        &mut b.record,
        &b.nav,
        &mut b.ingest,
        &b.home,
        &mut b.window,
        &mut b.tagging,
        &mut b.input,
        generation,
        msg,
        cx,
    )
}

/// Puts the decoded picture `ready` on screen in pane `ix`, as a file opened or a view of a book
/// does.
pub(crate) fn show_ready(ix: usize, r: &mut Rosier, ready: Ready, cx: &mut gpui::Context<Rosier>) {
    let b = &mut r.base;
    crate::viewer::present::show_ready(
        &mut r.viewer,
        &mut b.lib,
        &b.settings,
        &mut b.record,
        &b.nav,
        &mut b.ingest,
        &b.home,
        &mut b.window,
        &mut b.tagging,
        ix,
        ready,
        cx,
    );
}

/// Fills in the column of pane `ix`, as a change of its size or its pages does.
pub(crate) fn fill(ix: usize, r: &mut Rosier, cx: &mut gpui::Context<Rosier>) {
    crate::viewer::fill_column(&mut r.viewer, &r.base.lib, &r.base.settings, ix, cx);
}
