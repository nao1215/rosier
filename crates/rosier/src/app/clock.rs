//! The clock that moves slideshows on and follows what plays.

use std::time::{Duration, Instant};

use gpui::Context;

use super::{Rosier, now_secs};
use crate::jobs;

impl crate::ingest::Ingest {
    /// A source that is not watched (a drive not plugged in at start, or
    /// taken out since) and is there now is watched from now on, and
    /// read. In the library too, where the user waits for its files.
    /// This looks at each source off this thread, so a network drive
    /// that does not answer does not hold up the window.
    fn look_for_missed_source(&self, cx: &mut Context<Rosier>) {
        if let Some(check) = self.missed_source() {
            jobs::run(cx, async move { check() }, move |this, back, cx| {
                if back && this.base.ingest.watches() {
                    this.base.ingest.watch_again(&this.base.lib, cx);
                    this.base.ingest.rescan(&this.base.lib, &mut this.base.record, &this.base.home, cx);
                }
            });
        }
    }
}

impl Rosier {
    pub(crate) fn tick(&mut self, cx: &mut Context<Self>) {
        self.base.window.tick();
        self.lock_when_left(cx);
        self.viewer.let_go_of_early();
        self.board_place().let_go();
        // A page turned or scrolled under the magnifier.
        self.viewer.magnifier.update(
            &self.viewer.panes,
            &self.viewer.books,
            &self.base.lib,
            &self.base.settings,
            &self.base.nav,
            cx,
        );
        if self.base.window.ticks().is_multiple_of(5) {
            self.save_session();
            // A book left open keeps its drive from being ejected.
            let shown = self.viewer.panes.books_on_screen(&self.base.lib, &self.base.nav);
            cx.background_executor()
                .spawn(async move { rosier_media::book::close_unused(Instant::now(), &shown) })
                .detach();
        }
        if self.base.window.ticks().is_multiple_of(150) {
            self.base.ingest.look_for_missed_source(cx);
        }
        self.browser
            .tile_player(&self.base.lib, &self.base.settings, &self.base.nav, &self.base.window, &self.base.pictures)
            .note_scroll();
        let on = self.shell.tiles_move(&self.base.settings, &self.base.nav, &self.base.window);
        self.browser
            .tile_player(&self.base.lib, &self.base.settings, &self.base.nav, &self.base.window, &self.base.pictures)
            .turn(on, cx);
        let away = !self.viewer.panes_show(&self.base.nav);
        self.viewer.panes.keep_videos_paused(away);
        if self.boards.plays.any() {
            self.used(cx);
        }
        self.viewer.panes.let_go_of_full_size(away);
        self.viewer.keep_ready_while_seen(
            &mut self.base.lib,
            &self.base.settings,
            &mut self.base.record,
            &self.base.nav,
            &mut self.base.ingest,
            &self.base.home,
            &mut self.base.window,
            &mut self.base.tagging,
            away,
            cx,
        );
        self.viewer.keep_scenes(
            &mut self.base.lib,
            &self.base.settings,
            &mut self.base.record,
            &self.base.nav,
            &mut self.base.ingest,
            &self.base.home,
            &mut self.base.window,
            &mut self.base.tagging,
            &mut self.base.input,
            cx,
        );
        self.viewer.settle_scenes(
            &mut self.base.lib,
            &self.base.settings,
            &mut self.base.record,
            &self.base.nav,
            &mut self.base.ingest,
            &self.base.home,
            &mut self.base.window,
            &mut self.base.tagging,
            cx,
        );
        self.viewer.open_scenes_ahead(&self.base.lib);
        if away {
            return;
        }
        self.viewer.end_fades(cx);
        self.viewer.want_glass(&self.base.tagging);
        // A tile preview stops once the library is left.
        let on_row = self.viewer.recent.flipping();
        if !self.base.nav.in_library() && self.browser.plays.pointed_plays() && !on_row {
            self.browser
                .tile_player(
                    &self.base.lib,
                    &self.base.settings,
                    &self.base.nav,
                    &self.base.window,
                    &self.base.pictures,
                )
                .hover(None, (0, 0), cx);
        }
        let now = now_secs();
        let (runs, mut changed) = self.viewer.panes.follow_videos(&mut self.base.lib, &mut self.base.record, now);
        if runs {
            self.used(cx);
        }
        changed |= self.viewer.panes.note_book_pages(&mut self.base.lib, &mut self.base.record, now);
        if self.base.window.ticks().is_multiple_of(25) {
            changed |= self.browser.save_watch(&mut self.base);
        }
        // What is looked at through the magnifier stays, and has its whole time again once the
        // magnifier is gone. So does the one whose tags are open, which would close with it.
        for ix in self.viewer.magnifier.pane().into_iter().chain(self.base.tagging.pane()) {
            if let Some(p) = self.viewer.panes.get_mut(ix) {
                p.play_mut().count_slide_anew();
            }
        }
        self.viewer.go_on_after_tags(
            &mut self.base.lib,
            &self.base.settings,
            &mut self.base.record,
            &self.base.nav,
            &mut self.base.ingest,
            &self.base.home,
            &mut self.base.window,
            &mut self.base.tagging,
            &mut self.base.input,
            cx,
        );
        self.viewer.move_slides_on(
            &mut self.base.lib,
            &self.base.settings,
            &mut self.base.record,
            &self.base.nav,
            &mut self.base.ingest,
            &self.base.home,
            &mut self.base.window,
            &mut self.base.tagging,
            cx,
        );
        if self.viewer.controls.are_over() {
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }
}

/// Calls `tick` five times a second, to advance image slideshows and
/// refresh video position and volume for the controls.
pub(crate) fn spawn_clock(cx: &mut Context<crate::app::Rosier>) {
    const EVERY: Duration = Duration::from_millis(200);
    jobs::repeat(cx, EVERY, |this: &mut crate::app::Rosier, cx| {
        this.tick(cx);
        Some(EVERY)
    });
}
