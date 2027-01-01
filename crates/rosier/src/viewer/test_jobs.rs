//! How the tests build the jobs on a pane, one function for each type, so that a test names the pane
//! and the owners are lent in one place. It changes here as each job borrows less.

use crate::app::Rosier;
use crate::pane::Ready;
use crate::viewer::jobs_on_a_pane::{Film, Hand, Opener, Reader, Sight, Stepper, Strip};
use rosier_media::video::Msg;

/// The `Strip` of pane `ix`.
pub(crate) fn strip(ix: usize, r: &mut Rosier) -> Strip<'_> {
    let b = &mut r.base;
    r.viewer.strip_of(
        &mut b.lib,
        &b.settings,
        &mut b.record,
        &b.nav,
        &mut b.ingest,
        &b.home,
        &mut b.window,
        &mut b.tagging,
        ix,
    )
}

/// The `Reader` of pane `ix`.
pub(crate) fn reader(ix: usize, r: &mut Rosier) -> Reader<'_> {
    let b = &mut r.base;
    r.viewer.reader_of(
        &mut b.lib,
        &b.settings,
        &mut b.record,
        &b.nav,
        &mut b.ingest,
        &b.home,
        &mut b.window,
        &mut b.tagging,
        ix,
    )
}

/// The `Sight` of pane `ix`.
pub(crate) fn sight(ix: usize, r: &mut Rosier) -> Sight<'_> {
    let b = &mut r.base;
    r.viewer.sight_of(
        &mut b.lib,
        &b.settings,
        &mut b.record,
        &b.nav,
        &mut b.ingest,
        &b.home,
        &mut b.window,
        &mut b.tagging,
        ix,
    )
}

/// The `Stepper` of pane `ix`.
pub(crate) fn stepper(ix: usize, r: &mut Rosier) -> Stepper<'_> {
    let b = &mut r.base;
    r.viewer.stepper_of(
        &mut b.lib,
        &b.settings,
        &mut b.record,
        &b.nav,
        &mut b.ingest,
        &b.home,
        &mut b.window,
        &mut b.tagging,
        ix,
    )
}

/// The `Opener` of pane `ix`.
pub(crate) fn opener(ix: usize, r: &mut Rosier) -> Opener<'_> {
    let b = &mut r.base;
    r.viewer.opener_of(
        &mut b.lib,
        &b.settings,
        &mut b.record,
        &b.nav,
        &mut b.ingest,
        &b.home,
        &mut b.window,
        &mut b.tagging,
        ix,
    )
}

/// The `Film` of pane `ix`.
pub(crate) fn film(ix: usize, r: &mut Rosier) -> Film<'_> {
    let b = &mut r.base;
    r.viewer.film_of(
        &mut b.lib,
        &b.settings,
        &mut b.record,
        &b.nav,
        &mut b.ingest,
        &b.home,
        &mut b.window,
        &mut b.tagging,
        &mut b.input,
        ix,
    )
}

/// The `Hand` of pane `ix`.
pub(crate) fn hand(ix: usize, r: &mut Rosier) -> Hand<'_> {
    let b = &mut r.base;
    r.viewer.hand_of(
        &mut b.lib,
        &b.settings,
        &mut b.record,
        &b.nav,
        &mut b.ingest,
        &b.home,
        &mut b.window,
        &mut b.tagging,
        &mut b.input,
        ix,
    )
}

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
