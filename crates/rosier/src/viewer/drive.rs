//! Where the jobs on a pane are put to work. A job borrows the owners its own work needs and
//! builds no other job, so what takes more than one of them is done here: an operation that
//! steps, scrolls or opens and then shows, and a result that comes back from the background.
//!
//! Each function names the owners it lends. None of them keeps the app or all of its owners
//! together in a type of its own.

use gpui::Context;

use crate::app::Rosier;
use crate::pane::{PaneError, StripPage};
use crate::viewer::column::{AfterLeft, fill_column};
use crate::viewer::jobs_on_a_pane::{Film, Follower, Opener, Reader, Sight, Stepper, Strip};
use crate::viewer::load::{Failure, Recovery};
use rosier_media::video::Msg;

/// The `Strip` of pane `ix`.
pub(crate) fn strip(ix: usize, app: &mut Rosier) -> Strip<'_> {
    app.viewer.strip_of(&app.lib, &app.settings, &app.record, ix)
}

/// Opens what the column of pane `ix` went on to, a video or a book, then does what was `left` of
/// the move. The column does not open it itself.
pub(crate) fn open_left(ix: usize, app: &mut Rosier, left: Option<AfterLeft>, cx: &mut Context<Rosier>) {
    if let Some(left) = left {
        // Moved on to it through the folder, not picked: a video starts from its beginning.
        app.viewer.panes[ix].reading_mut().note_stepped();
        opener(ix, app).load(cx);
        left.finish(&mut app.viewer.panes[ix]);
    }
}

/// Scrolls the column of pane `ix` by `dy` pixels (down when positive), and opens what it went on to.
/// Returns whether it stopped at the top or the end.
pub(crate) fn scroll(ix: usize, app: &mut Rosier, dy: f32, cx: &mut Context<Rosier>) -> bool {
    let scrolled = strip(ix, app).scroll(dy, cx);
    open_left(ix, app, scrolled.left, cx);
    scrolled.stopped
}

/// Makes the column of pane `ix` `factor` times as wide, and opens what it went on to.
pub(crate) fn zoom_column(ix: usize, app: &mut Rosier, factor: f32, cx: &mut Context<Rosier>) {
    let left = strip(ix, app).zoom(factor, cx);
    open_left(ix, app, left, cx);
}

/// The `Reader` of pane `ix`.
pub(crate) fn reader(ix: usize, app: &mut Rosier) -> Reader<'_> {
    app.viewer.reader_of(&mut app.lib, &app.settings, &mut app.record, &app.nav, ix)
}

/// The `Sight` of pane `ix`.
pub(crate) fn sight(ix: usize, app: &mut Rosier) -> Sight<'_> {
    app.viewer.sight_of(&app.lib, &app.settings, ix)
}

/// The `Stepper` of pane `ix`.
pub(crate) fn stepper(ix: usize, app: &mut Rosier) -> Stepper<'_> {
    app.viewer.stepper_of(&mut app.lib, &app.settings, &mut app.record, &app.nav, ix)
}

/// The `Opener` of pane `ix`.
pub(crate) fn opener(ix: usize, app: &mut Rosier) -> Opener<'_> {
    app.viewer.opener_of(&app.lib, &app.settings, &app.record, &app.nav, ix)
}

/// The `Film` of pane `ix`.
pub(crate) fn film(ix: usize, app: &mut Rosier) -> Film<'_> {
    app.viewer.film_of(&mut app.lib, &app.settings, &mut app.record, &mut app.tagging, ix)
}

/// The `Follower` of pane `ix`.
pub(crate) fn follower(ix: usize, app: &mut Rosier) -> Follower<'_> {
    app.viewer.follower_of(&app.lib, &app.settings, &app.record, &app.nav, ix)
}

/// Has each pane follow its files, as the library changed from `old` and the pane had `before`.
pub(crate) fn follow_library(
    app: &mut Rosier,
    old: &crate::library::Before,
    before: Vec<crate::viewer::PaneBefore>,
    cx: &mut Context<Rosier>,
) {
    for (ix, was) in before.into_iter().enumerate() {
        follower(ix, app).follow(old, was, cx);
    }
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
        fill_column(&mut app.viewer, &app.lib, &app.settings, ix, cx);
        return;
    }
    let left = strip(ix, app).take_page(read, page, cx);
    open_left(ix, app, left, cx);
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
    let titlebar_h = app.window.titlebar_h();
    if !sight(ix, app).zoom_under(factor, at, titlebar_h, cx) {
        zoom_column(ix, app, factor, cx);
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
    let recovery = app.viewer.recovery_from(&app.lib, ix, path, failure);
    if matches!(recovery, Recovery::Reported) {
        return false;
    }
    // The library catches up in the background.
    app.ingest.rescan(&app.lib, &mut app.record, &app.home, cx);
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

/// Moves the column of pane `ix` on by one frame of a slideshow in vertical scroll. Returns whether
/// it moved.
pub(crate) fn glide(ix: usize, app: &mut Rosier, cx: &mut Context<Rosier>) -> bool {
    let (moved, left) = app.viewer.strip_of(&app.lib, &app.settings, &app.record, ix).glide(&app.tagging, cx);
    open_left(ix, app, left, cx);
    moved
}

/// Hands `msg` to the video of the pane that plays `generation`'s item, as a message from mpv comes
/// back. A frame goes up with the pane's sight, and an end or a failure goes to its film. Returns
/// whether to keep listening.
pub(crate) fn on_video(generation: u64, app: &mut Rosier, msg: Msg, cx: &mut Context<Rosier>) -> bool {
    let Some(ix) = app.viewer.panes.pane_of(generation) else { return false };
    match msg {
        Msg::Frame {
            image,
            strip,
            #[cfg(feature = "devtools")]
            epoch,
        } => {
            app.tagging.plays_on(app.viewer.panes[ix].generation);
            sight(ix, app).show_frame(
                image,
                strip,
                #[cfg(feature = "devtools")]
                epoch,
                cx,
            );
            true
        }
        msg => {
            let nothing_shown = film(ix, app).nothing_shown();
            match msg {
                Msg::Ended if !nothing_shown => {
                    if film(ix, app).ended() {
                        return true;
                    }
                    go_on_after_end(ix, app, cx);
                    false
                }
                _ => {
                    film(ix, app).failed(nothing_shown, cx);
                    false
                }
            }
        }
    }
}

/// Has the video that ended under its tags go on, now that they are closed.
pub(crate) fn go_on_after_tags(app: &mut Rosier, cx: &mut Context<Rosier>) {
    let ended = app.tagging.take_ended().and_then(|generation| app.viewer.panes.pane_of(generation));
    if let Some(ix) = ended {
        // They may have been opened since.
        film(ix, app).close_its_controls();
        go_on_after_end(ix, app, cx);
    }
}

/// Moves the column of pane `ix` a little, for the arrow keys.
pub(crate) fn scroll_a_little(ix: usize, app: &mut Rosier, down: bool, cx: &mut Context<Rosier>) {
    let step = app.viewer.panes[ix].view.rect.3 * super::keys::ARROW_SCROLL;
    let before = app.viewer.panes[ix].cursor();
    scroll(ix, app, if down { step } else { -step }, cx);
    // Scrolled back from the end, a slideshow glides on, as with
    // the wheel. Still at the end, its wait goes on.
    if app.viewer.panes[ix].cursor() != before {
        app.viewer.panes[ix].reading_mut().column_mut().stopped = false;
    }
}

/// Has the video in pane `ix`, at its end, go on to the next item. A video that was paused, by the
/// lock or as the library came up too, stays at its end.
fn go_on_after_end(ix: usize, app: &mut Rosier, cx: &mut Context<Rosier>) {
    let away = !app.viewer.panes_show(&app.nav);
    let paused = away || app.viewer.panes[ix].play.paused;
    let mut stepper = stepper(ix, app);
    if paused {
        stepper.stay_at_end(cx);
    } else {
        // Not a step by hand: in order, the last one stays at its end.
        stepper.advance(crate::pane::Step::AUTO, cx);
    }
}

/// Leaves out the video of pane `ix` that could not play, once the disk said why (`why`), or says
/// why it does not. `nothing_shown` is a scene that is over before anything of it showed.
pub(super) fn video_failed(
    ix: usize,
    app: &mut Rosier,
    path: &std::path::Path,
    why: Option<Failure>,
    nothing_shown: bool,
    cx: &mut Context<Rosier>,
) {
    // Copied to the end meanwhile, it may play now.
    let Some(why) = why else {
        return opener(ix, app).reload(cx);
    };
    if open_failed(ix, app, path, why, cx) || nothing_shown && stepper(ix, app).leave_scene_out(cx) {
        return;
    }
    app.viewer.panes[ix].play_mut().end_video();
    cx.notify();
}

/// Goes `delta` chapters on in the video of pane `ix`, or to the next or previous file where it has
/// none (see `Film::step_chapter`).
pub(crate) fn step_chapter(ix: usize, app: &mut Rosier, delta: isize, cx: &mut Context<Rosier>) {
    if film(ix, app).step_chapter(delta, cx) {
        stepper(ix, app).by_hand(delta, cx);
    }
}
