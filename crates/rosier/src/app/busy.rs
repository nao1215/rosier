//! Telling the screenshot tests whether rosier is still at work.

use std::path::PathBuf;
use std::time::Duration;

use gpui::px;

use super::{Rosier, no_backdrop, place_in};
use crate::viewer::loupe::HeldBy;
use rosier_media::media::Kind;
use rosier_media::video::Video;

/// When the test's quit file was seen, for telling how long quitting took.
pub(crate) static QUIT_ASKED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Keeps ROSIER_BUSY_FILE saying "busy" or "idle" for the screenshot tests
/// (tests/screens), so a step can wait until rosier has settled.
pub fn report_busy(view: &gpui::Entity<Rosier>, cx: &mut gpui::App) {
    let Some(path) = std::env::var_os("ROSIER_BUSY_FILE").map(PathBuf::from) else { return };
    // A note over a pane counts too: a screenshot is taken after it has gone,
    // not as it may or may not still show. (Only here: the latency trace must
    // not wait for it.)
    let busy = |r: &Rosier| {
        let note = r.browser.grid.shows_month() || r.viewer.panes.iter().any(|p| p.notes.note.is_some());
        r.busy_reason().or(note.then_some("note"))
    };
    let last = std::rc::Rc::new(std::cell::Cell::new(None));
    // Work that starts is told at once. The timer below can come too late for
    // it on a busy runner: the support page was shot without its pictures.
    let (told, to) = (last.clone(), path.clone());
    cx.observe(view, move |view, cx| {
        if let Some(reason) = busy(view.read(cx))
            && told.get() != Some(Some(reason))
        {
            let _ = std::fs::write(&to, format!("busy: {reason}"));
            told.set(Some(Some(reason)));
        }
    })
    .detach();
    let view = view.downgrade();
    cx.spawn(async move |cx| {
        // A file next to it ending in .quit asks rosier to close as if the
        // user had: a coverage build writes its counts only when the
        // process exits normally, not when the test runner kills it.
        let quit = path.with_extension("quit");
        // And one ending in .rest has the pointer rest at once, so the
        // controls go without a test waiting out controls_idle. The test
        // writes "busy" to the busy file first, and the state is written
        // again after the rest, so a wait for "idle" waits for the rest.
        let rest = path.with_extension("rest");
        // One ending in .magnify, holding a place in the window ("640 400"),
        // puts the magnifier up there as X held does: the test runner
        // presses keys and buttons but cannot hold them.
        let magnify = path.with_extension("magnify");
        loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            if quit.exists() {
                let _ = QUIT_ASKED.set(std::time::Instant::now());
                cx.update(|cx| cx.quit());
                return;
            }
            if let Some((x, y)) = std::fs::read_to_string(&magnify).ok().and_then(|at| place_in(&at)) {
                let _ = std::fs::remove_file(&magnify);
                let _ = view.update(cx, |r, cx| r.loupe_at(gpui::point(px(x), px(y)), HeldBy::Key, cx));
                last.set(None);
            }
            if rest.exists() {
                let _ = std::fs::remove_file(&rest);
                let Ok(()) = view.update(cx, |r, cx| r.viewer.controls.rest_pointer(cx)) else { return };
                // Written on the next pass, after the frame without them.
                last.set(None);
                continue;
            }
            let Ok(reason) = view.read_with(cx, |r, _| busy(r)) else { return };
            if last.get() != Some(reason) {
                let _ = std::fs::write(&path, reason.map_or("idle".to_string(), |r| format!("busy: {r}")));
                last.set(Some(reason));
            }
        }
    })
    .detach();
}

impl Rosier {
    /// What rosier is still busy with, for the screenshot tests. None once it
    /// has settled.
    pub(crate) fn busy_reason(&self) -> Option<&'static str> {
        // A pane still showing the item before (until the new one's picture or
        // first video frame arrives) is waiting too. A column of pages scrolls
        // without a new frame of its own: it waits only while it has none.
        // Only in the player: a pane restored with the library on screen
        // loads its picture when the player opens.
        let waiting_pane = self.nav.in_player()
            && self.viewer.panes.iter().enumerate().any(|(ix, p)| {
                p.current().is_some()
                    && !p.on_screen()
                    && (p.screen.frame.is_none() || !self.viewer.panes.in_column(&self.lib, ix))
            });
        // The selected tile is on show with its thumbnail, but not yet its
        // backdrop (a selection the filters hide gets none).
        let backdrop = !no_backdrop()
            && self.browser.tiles.selected().is_some_and(|i| {
                self.nav.in_library()
                    && !self.window.has_backdrop_of(&self.lib, i)
                    && !self.pictures.grid().failed(i)
                    && self.browser.tiles.shows(i)
            });
        // A book tile under the resting pointer, before its first page
        // shows: a shot taken then would have the still cover or the page,
        // depending on the moment. It flips once the pointer has moved.
        let flip_pending = self.browser.plays.pointed_tile().is_some_and(|i| {
            (self.nav.in_library() || self.viewer.recent.flips(&self.lib, &self.nav, i)) && {
                self.lib.entries().get(i).is_some_and(|e| e.kind == Kind::Book)
                    && self.browser.plays.frame(&self.settings, &self.nav, i).is_none()
            }
        });
        let rest = [
            (self.browser.colors.busy(), "folder colors"),
            (self.window.making_backdrop() || backdrop, "backdrop"),
            (self.pictures.making(), "thumbnails"),
            (self.pictures.page_thumbs().busy(), "pages in the filmstrip"),
            (flip_pending, "book flip"),
            (waiting_pane, "pane picture"),
            (self.viewer.panes.iter().any(|p| p.sharp.making.busy || p.sharp.loading.is_some()), "full resolution"),
            // A picture decoded again at a larger size swaps in over the one
            // on screen. A shot taken before it lands has the first decode,
            // whose edges resample differently.
            (self.viewer.panes.iter().any(crate::optrace::sharpening), "sharper picture"),
            (self.viewer.panes.iter().any(|p| p.around.making.busy || p.around.making.again), "sphere view"),
            (self.viewer.is_enlarging(), "sharp enlarging"),
            // A paused video sent elsewhere still shows the frame it was at, under the glass of
            // the bar too, and a shot taken then on a slow machine has that one.
            (
                self.viewer.panes.iter().any(|p| p.play.video.as_ref().is_some_and(Video::is_seeking_paused)),
                "video seek",
            ),
            (self.viewer.magnifier.is_busy(), "magnifier"),
            (self.boards.busy(), "board"),
            (self.shell.settings_loading(), "settings"),
        ];
        self.ingest.busy_with(self.record.reads_library()).chain(rest).find_map(|(on, why)| on.then_some(why))
    }
}
