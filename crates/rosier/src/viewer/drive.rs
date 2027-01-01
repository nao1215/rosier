//! Where the jobs on a pane are put to work. A job borrows the owners its own work needs and
//! builds no other job, so what takes more than one of them is done here: an operation that
//! steps, scrolls or opens and then shows, and a result that comes back from the background.
//!
//! Each function names the owners it lends. None of them keeps the app or all of its owners
//! together in a type of its own.

use gpui::Context;

use crate::app::Rosier;
use crate::pane::{PaneError, StripPage};
use crate::viewer::column::fill_column;
use crate::viewer::jobs_on_a_pane::{Film, Follower, Hand, Opener, Reader, Sight, Stepper, Strip};
use crate::viewer::load::{Failure, Recovery};

/// The `Strip` of pane `ix`.
pub(crate) fn strip(ix: usize, app: &mut Rosier) -> Strip<'_> {
    let b = &mut app.base;
    app.viewer.strip_of(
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
pub(crate) fn reader(ix: usize, app: &mut Rosier) -> Reader<'_> {
    let b = &mut app.base;
    app.viewer.reader_of(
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
pub(crate) fn sight(ix: usize, app: &mut Rosier) -> Sight<'_> {
    app.viewer.sight_of(&app.base.lib, &app.base.settings, ix)
}

/// The `Stepper` of pane `ix`.
pub(crate) fn stepper(ix: usize, app: &mut Rosier) -> Stepper<'_> {
    let b = &mut app.base;
    app.viewer.stepper_of(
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
pub(crate) fn opener(ix: usize, app: &mut Rosier) -> Opener<'_> {
    let b = &mut app.base;
    app.viewer.opener_of(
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
pub(crate) fn film(ix: usize, app: &mut Rosier) -> Film<'_> {
    let b = &mut app.base;
    app.viewer.film_of(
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
pub(crate) fn hand(ix: usize, app: &mut Rosier) -> Hand<'_> {
    let b = &mut app.base;
    app.viewer.hand_of(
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

/// The `Follower` of pane `ix`.
pub(crate) fn follower(ix: usize, app: &mut Rosier) -> Follower<'_> {
    let b = &mut app.base;
    app.viewer.follower_of(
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

/// Puts the page `read` in the column of pane `ix` it was read for. One turned while it was read is
/// read again as it is now.
pub(super) fn column_page_read(
    ix: usize,
    app: &mut Rosier,
    read: &rosier_media::media::Entry,
    turn: u8,
    page: Result<StripPage, PaneError>,
    cx: &mut Context<Rosier>,
) {
    if turn != rosier_media::turn::of(&read.path) {
        app.viewer.panes[ix].reading_mut().column_mut().loading.retain(|q| *q != read.path);
        fill_column(&mut app.viewer, &app.base.lib, &app.base.settings, ix, cx);
        return;
    }
    strip(ix, app).take_page(read, page, cx);
}

/// Makes what pane `ix` shows `factor` times as large around `at` in the window, for Ctrl + wheel
/// or a pinch: its picture, or the column of its pages.
pub(crate) fn zoom_under(
    ix: usize,
    app: &mut Rosier,
    factor: f32,
    at: gpui::Point<gpui::Pixels>,
    cx: &mut Context<Rosier>,
) {
    let titlebar_h = app.base.window.titlebar_h();
    if !sight(ix, app).zoom_under(factor, at, titlebar_h, cx) {
        strip(ix, app).zoom(factor, cx);
    }
}

/// Handles pane `ix` not being able to show `path`, as its file was read. Returns whether the pane
/// moved on (or the library opened).
pub(super) fn open_failed(
    ix: usize,
    app: &mut Rosier,
    path: &std::path::Path,
    failure: Failure,
    cx: &mut Context<Rosier>,
) -> bool {
    let recovery = app.viewer.recovery_from(&app.base.lib, ix, path, failure);
    if matches!(recovery, Recovery::Reported) {
        return false;
    }
    // The library catches up in the background.
    let b = &mut app.base;
    b.ingest.rescan(&b.lib, &mut b.record, &b.home, cx);
    match recovery {
        Recovery::Reported | Recovery::Rescan => false,
        Recovery::RescanAndBrowseIfEmpty(error) => {
            app.viewer.panes[ix].notes_mut().fail(error);
            // After the caller is done, which may still set up what it opened.
            crate::jobs::next(cx, |this, cx| {
                if this.viewer.panes.iter().all(|p| p.items.is_empty()) {
                    this.screens().browse(None, cx);
                }
            });
            true
        }
        Recovery::RescanAndLoad { pos } => {
            let pane = &mut app.viewer.panes[ix];
            pane.jump(pos);
            pane.screen_mut().forget_shown();
            opener(ix, app).load(cx);
            true
        }
    }
}
