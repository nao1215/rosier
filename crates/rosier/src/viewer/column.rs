//! Vertical scroll, with the pages one under another, scrolled as one column
//! (`strip` has the geometry).

use crate::prefs::Settings;
use crate::viewer::Viewer;
use std::path::PathBuf;
use std::time::Instant;

use gpui::Context;

use super::cannot_open;
use super::work::run_for;
use crate::app::Rosier;
use crate::pane::{Pane, PaneError, StripPage, strip_base, strip_max};
use crate::render_images::to_render_image;
use crate::viewer::jobs_on_a_pane::Strip;
use rosier_media::glass;
use rosier_media::media::{Entry, Kind};

/// The long side to decode a vertical-scroll page at. That is the column's
/// width in pixels times the page's height-to-width ratio.
fn strip_long(width_px: f32, aspect: f32) -> u32 {
    (width_px * aspect).ceil().clamp(256.0, 16384.0) as u32
}

impl Viewer {
    /// Lets go of the pages of pane `ix`'s column that are not in `want`, and
    /// puts the first of `want` under the glass controls.
    fn trim_strip(&mut self, settings: &Settings, ix: usize, want: &[(Entry, f32)], cx: &mut Context<Rosier>) {
        let p = &mut self.panes[ix];
        p.reading_mut().column_mut().pages.retain(|s| want.iter().any(|(e, _)| e.path == s.path));
        // Scrolling within the top page reuses the uploaded backdrop; only a
        // different frame needs expansion.
        let glass_changed = want.first().is_some_and(|(e, _)| p.put_up_page(&e.path));
        if glass_changed {
            self.refresh_glass(settings, ix, cx);
        }
    }
}

impl Strip<'_> {
    /// Keeps the pages on screen and around them decoded for the pane's
    /// column, lets go of the others, and puts the top page under the glass
    /// controls.
    pub(crate) fn fill(&mut self, cx: &mut Context<Rosier>) {
        let Some(want) = self.viewer.panes.pages(self.lib, self.ix).and_then(|p| p.column().wanted(self.settings))
        else {
            return;
        };
        self.viewer.trim_strip(self.settings, self.ix, &want, cx);
        // Pages known to be broken and nothing else around here: said again,
        // as reading a page elsewhere took the error away.
        let p = self.pane();
        if let Some((e, _)) = want.first()
            && p.reading.column.pages.is_empty()
            && p.reading.column.loading.is_empty()
            && want.iter().all(|(e, _)| p.reading.column.failed.contains_key(&e.path))
            && let Some(why) = p.reading.column.failed.get(&e.path).cloned()
        {
            p.notes_mut().fail(why);
        }
        let px_scale = p.view.px_size.0 as f32 / p.view.rect.2.max(1.0);
        for (e, width) in want {
            let p = &self.viewer.panes[self.ix];
            // Wide enough for the column; a tall page needs a longer side.
            let aspect = p.reading.column.aspects.get(&e.path).copied().unwrap_or(crate::strip::GUESS).max(1.0);
            let long = strip_long(width * px_scale, aspect);
            // A page decoded before its shape was known (at the guessed
            // aspect) is decoded again once it turns out taller.
            // A memory-limited decode may stay smaller than requested;
            // retry only for a larger request. Allow decoder rounding too.
            let sharp = |s: &StripPage| {
                s.long >= long || crate::render_images::image_long(&s.image) + 2 >= long.min(s.full.0.max(s.full.1))
            };
            if e.kind == Kind::Image
                && !p.reading.column.pages.iter().any(|s| s.path == e.path && sharp(s))
                && !p.reading.column.loading.contains(&e.path)
                && !p.reading.column.failed.contains_key(&e.path)
            {
                self.read_page(e, long, cx);
            }
        }
    }

    /// Reads the page `e` for the pane's column in the background, `long`
    /// pixels on its longer side.
    fn read_page(&mut self, e: Entry, long: u32, cx: &mut Context<Rosier>) {
        let p = self.pane();
        p.reading_mut().column_mut().loading.push(e.path.clone());
        crate::probe::count(crate::probe::Count::StripRequests);
        let gate = crate::probe::gate("strip");
        let read = e.clone();
        let turn = rosier_media::turn::of(&e.path);
        run_for(
            &self.viewer.panes[self.ix],
            cx,
            gate.hold(async move {
                let d = rosier_media::picture::decode_image(&e, long).map_err(|_| cannot_open(&e.path))?;
                let glass = glass::strip(&d.image);
                let (full, animated) = (d.full, d.more || !d.frames.is_empty());
                let image = to_render_image(rosier_media::resize::roomy(d.image, d.full, long))
                    .ok_or_else(|| cannot_open(&e.path))?;
                Ok(StripPage { path: e.path, long, image, glass, full, animated })
            }),
            move |this, ix, page, cx| {
                // Turned while it was read, it is read again as it is now.
                if turn != rosier_media::turn::of(&read.path) {
                    this.viewer.panes[ix].reading_mut().column_mut().loading.retain(|q| *q != read.path);
                    this.viewer
                        .strip_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .fill(cx);
                    return;
                }
                this.viewer
                    .strip_of(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        ix,
                    )
                    .take_page(&read, page, cx);
            },
        );
    }

    /// Makes the column of the pane `factor` times as wide (Ctrl + wheel or
    /// Ctrl + plus and minus in vertical scroll).
    ///
    /// It goes up to the pane's width, and lasts for as long as this book is
    /// open. The page in the middle of the pane stays there.
    pub(crate) fn zoom(&mut self, factor: f32, cx: &mut Context<Rosier>) {
        let p = &self.viewer.panes[self.ix];
        let column = p.pages(self.lib).column();
        let (Some(laid), Some(layout)) = (column.laid_out(), p.reading.layout) else { return };
        let (_, _, w, h) = p.view.rect;
        let (cw, pw) = strip_base(layout, w, h);
        let max = strip_max(w, cw);
        let now = column.scale().clamp(crate::strip::MIN_SCALE, max);
        let to = (now * factor).clamp(crate::strip::MIN_SCALE, max);
        let (top, offset) = laid.resized(pw * to);
        let key = p.reading.book.as_ref().and_then(|b| self.lib.path(b.entry)).map(PathBuf::from);
        self.pane().reading_mut().column_mut().scale = Some((key, to));
        if (to - now).abs() < 1e-4 {
            return;
        }
        // The same place, only larger, is not reading on.
        let (item, private) = (self.viewer.panes[self.ix].current(), self.viewer.panes[self.ix].opened_private);
        self.move_to(top, offset, cx);
        let p = self.pane();
        if p.reading.book.is_some() && p.current() == item {
            p.seen_in(private);
        }
    }

    /// Puts page `top` of the pane's column `offset` pixels above the top of the
    /// pane.
    fn move_to(&mut self, top: usize, offset: f32, cx: &mut Context<Rosier>) {
        let place = |p: &Pane| (p.current(), p.reading.page, p.reading.column.scroll);
        let (before, page, scroll) = place(&self.viewer.panes[self.ix]);
        let from = self.viewer.panes[self.ix].pos;
        self.pane().put_at_top(top, offset);
        let p = &mut self.viewer.panes[self.ix];
        // Another picture at the top is one the user went to now: kept out
        // of the record if that was in private mode (see `Opener::load`).
        let another = p.current() != before;
        // So is another page of a book, or more of a tall one.
        if another || (p.reading.book.is_some() && (p.reading.page, p.reading.column.scroll) != (page, scroll)) {
            p.seen_in(self.record.private().on());
        }
        // A video or a book among a folder's pictures: shown as itself.
        if !self.viewer.panes.in_column(self.lib, self.ix) {
            // A book is entered from its first page, or going up from its last.
            let p = self.pane();
            let page = if p.pos < from { usize::MAX } else { 0 };
            p.reading_mut().turn_to(page);
            self.viewer
                .opener_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .load(cx);
            return;
        }
        // A folder's column moved on to another picture at the top: the info
        // panel reads its camera details (a book's pages share the book's).
        if self.viewer.details.show_info && another {
            self.viewer.details.read_info(&self.viewer.panes[self.ix], self.lib, cx);
        }
        self.fill(cx);
        cx.notify();
    }

    /// Moves the pane's column back to its end if it is scrolled past that. That is not the
    /// user reading on.
    pub(super) fn keep_within(&mut self, cx: &mut Context<Rosier>) {
        let private = self.viewer.panes[self.ix].opened_private;
        self.scroll(0.0, cx);
        self.pane().seen_in(private);
    }

    /// Scrolls the pane's column to its end, and again once a page there is
    /// read and is taller than was thought, unless it was scrolled since.
    /// `private` is the mode End was pressed in.
    ///
    /// A short last picture stays at the top below a video or a book, which would
    /// open in place of the column.
    pub(super) fn go_to_end(&mut self, private: bool, cx: &mut Context<Rosier>) {
        let laid = self.pages().column().laid_out();
        let Some((top, offset)) = laid.map(|laid| laid.end()) else { return };
        let place =
            |p: &Pane| (p.current(), p.reading.book.is_some().then_some((p.reading.page, p.reading.column.scroll)));
        let (was, before) = (self.viewer.panes[self.ix].opened_private, place(&self.viewer.panes[self.ix]));
        self.move_to(top, offset, cx);
        let p = self.pane();
        p.seen_in(if place(p) == before { was } else { private });
        p.note_end(private);
    }

    /// Scrolls the pane's column by `dy` pixels (down when positive).
    /// Returns whether it stopped at the top or the end.
    pub(crate) fn scroll(&mut self, dy: f32, cx: &mut Context<Rosier>) -> bool {
        let laid = self.pages().column().laid_out();
        let Some(((top, offset), stopped)) = laid.map(|laid| laid.scrolled(dy)) else { return true };
        self.move_to(top, offset, cx);
        // A skipped page that was looked at goes once it is off the screen.
        if let Some(book) = self.viewer.panes[self.ix].reading.book.as_ref()
            && let Some(page) = book.peeked()
            && self
                .viewer
                .panes
                .pages(self.lib, self.ix)
                .and_then(|p| p.column().pages())
                .is_some_and(|(_, shown)| shown.iter().all(|(_, k)| book.own_page(*k) != page))
        {
            self.viewer
                .reader_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .peek(None);
        }
        stopped
    }

    /// Puts the page `read` in the column it was read for, or says that it
    /// could not be read.
    fn take_page(&mut self, read: &Entry, page: Result<StripPage, PaneError>, cx: &mut Context<Rosier>) {
        self.pane().reading_mut().column_mut().loading.retain(|q| *q != read.path);
        // Written over meanwhile: read again as it is now.
        if self.lib.rewritten(read) {
            self.fill(cx);
            return;
        }
        let p = self.pane();
        let page = match page {
            Ok(page) => page,
            Err(why) => {
                p.reading_mut().column_mut().failed.insert(read.path.clone(), why.clone());
                // Nothing to show around here: the pane says why
                // it is black, until a page further on is read.
                if p.reading.column.pages.is_empty() && p.reading.column.loading.is_empty() {
                    p.notes_mut().fail(why);
                    cx.notify();
                }
                return;
            }
        };
        p.notes_mut().clear_error();
        let end = p.at_end_since();
        p.reading_mut().column_mut().aspects.insert(read.path.clone(), page.full.1 as f32 / page.full.0.max(1) as f32);
        if !self.viewer.panes.in_column(self.lib, self.ix) {
            return;
        }
        self.pane().reading_mut().column_mut().take_page(page);
        match end {
            Some(private) => self.go_to_end(private, cx),
            // Shorter than was thought, it may leave the column past its end.
            None => self.keep_within(cx),
        }
        self.fill(cx);
        cx.notify();
    }
}

impl Viewer {
    /// Whether pane `ix` runs a slideshow in vertical scroll that still
    /// glides (has not reached the end of its column).
    pub(crate) fn gliding(&self, lib: &crate::library::Library, tagging: &crate::tagging::Tagging, ix: usize) -> bool {
        let p = &self.panes[ix];
        p.play.slideshow
            && !p.play.paused
            && p.play.video.is_none()
            && !p.reading.column.stopped
            && self.magnifier.pane() != Some(ix)
            // Moved on, the list of tags would close with what is written in it.
            && !tagging.open_for_pane(ix)
            && self.panes.in_column(lib, ix)
    }

    /// Has the columns that glide move on with the next frame of `window`, which
    /// draws the panes.
    pub(crate) fn glide_with(
        &mut self,
        lib: &crate::library::Library,
        tagging: &crate::tagging::Tagging,
        window: &mut gpui::Window,
        cx: &mut Context<Rosier>,
    ) {
        for ix in 0..self.panes.len() {
            if crate::probe::holds_glides() {
                break;
            }
            if self.gliding(lib, tagging, ix) {
                window.request_animation_frame();
                cx.defer_in(window, move |this, _, cx| {
                    this.viewer
                        .strip_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .glide(cx);
                });
            } else {
                self.panes[ix].reading_mut().column_mut().glided_at = None;
            }
        }
    }
}

impl Strip<'_> {
    /// Moves the column on by one frame of a slideshow in vertical scroll.
    /// Returns whether it moved.
    ///
    /// It moves down steadily, a pane's height per interval, instead of jumping
    /// a screen each beat. At the end it stops, and the beat after that goes on
    /// to the next item, as a slideshow does.
    pub(crate) fn glide(&mut self, cx: &mut Context<Rosier>) -> bool {
        if !self.viewer.gliding(self.lib, self.tagging, self.ix) {
            self.viewer.panes[self.ix].reading_mut().column_mut().glided_at = None;
            return false;
        }
        let now = Instant::now();
        let p = &mut self.viewer.panes[self.ix];
        // The first frame only starts the clock; a long gap (the window
        // hidden) moves no more than a short one.
        let Some(last) = p.reading_mut().column_mut().glided_at.replace(now) else {
            p.play_mut().count_slide_from(now);
            return true;
        };
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        let dy = p.view.rect.3 * dt / p.play.interval.as_secs_f32().max(1.0);
        let before = p.cursor();
        self.scroll(dy, cx);
        let p = &mut self.viewer.panes[self.ix];
        if p.cursor() == before {
            // At the end: the beat counts from here.
            p.reading_mut().column_mut().stopped = true;
            return false;
        }
        p.play_mut().count_slide_from(now);
        true
    }
}
