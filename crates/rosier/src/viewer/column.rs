//! Vertical scroll, with the pages one under another, scrolled as one column
//! (`strip` has the geometry).

use crate::prefs::Settings;
use std::path::PathBuf;
use std::time::Instant;

use gpui::Context;

use super::cannot_open;
use super::work::run_for;
use crate::app::Rosier;
use crate::pane::{Pane, StripPage, strip_base, strip_max};
use crate::render_images::{drop_images, to_render_image};
use rosier_media::glass;
use rosier_media::media::{Entry, Kind};

/// The long side to decode a vertical-scroll page at. That is the column's
/// width in pixels times the page's height-to-width ratio.
fn strip_long(width_px: f32, aspect: f32) -> u32 {
    (width_px * aspect).ceil().clamp(256.0, 16384.0) as u32
}

impl crate::viewer::Viewer {
    /// Lets go of the pages decoded for vertical scroll.
    pub(super) fn clear_strip(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        let p = &mut self.panes[ix];
        let gone: Vec<_> = std::mem::take(&mut p.reading_mut().column_mut().pages)
            .into_iter()
            .map(|s| s.image)
            .filter(|i| !p.retains_image(i))
            .collect();
        drop_images(gone, cx);
    }
}

impl crate::viewer::Viewer {
    /// Lets go of the pages of pane `ix`'s column that are not in `want`, and
    /// puts the first of `want` under the glass controls.
    fn trim_strip(&mut self, settings: &Settings, ix: usize, want: &[(Entry, f32)], cx: &mut Context<Rosier>) {
        let p = &mut self.panes[ix];
        let mut gone = Vec::new();
        p.reading_mut().column_mut().pages.retain(|s| {
            let keep = want.iter().any(|(e, _)| e.path == s.path);
            if !keep {
                gone.push(s.image.clone());
            }
            keep
        });
        // Scrolling within the top page reuses the uploaded backdrop; only a
        // different frame needs expansion.
        let glass_changed = want.first().is_some_and(|(e, _)| p.put_up_page(&e.path, &mut gone));
        gone.retain(|g| !p.retains_image(g));
        drop_images(gone, cx);
        if glass_changed {
            self.refresh_glass(settings, ix, cx);
        }
    }
}

impl crate::viewer::Viewer {
    /// Keeps the pages on screen and around them decoded for pane `ix`'s
    /// column, lets go of the others, and puts the top page under the glass
    /// controls.
    pub(crate) fn fill_strip(&mut self, base: &mut crate::app::Base, ix: usize, cx: &mut Context<Rosier>) {
        let Some(want) = self.panes.pages(&base.lib, ix).and_then(|p| p.column().wanted(&base.settings)) else {
            return;
        };
        self.trim_strip(&base.settings, ix, &want, cx);
        // Pages known to be broken and nothing else around here: said again,
        // as reading a page elsewhere took the error away.
        let p = &mut self.panes[ix];
        if let Some((e, _)) = want.first()
            && p.reading.column.pages.is_empty()
            && p.reading.column.loading.is_empty()
            && want.iter().all(|(e, _)| p.reading.column.failed.contains(&e.path))
        {
            p.notes_mut().fail(cannot_open(&e.path));
        }
        let px_scale = p.view.px_size.0 as f32 / p.view.rect.2.max(1.0);
        for (e, width) in want {
            let p = &self.panes[ix];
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
                && !p.reading.column.failed.contains(&e.path)
            {
                self.read_strip_page(base, ix, e, long, cx);
            }
        }
    }

    /// Reads the page `e` for pane `ix`'s column in the background, `long`
    /// pixels on its longer side.
    fn read_strip_page(
        &mut self,
        base: &mut crate::app::Base,
        ix: usize,
        e: Entry,
        long: u32,
        cx: &mut Context<Rosier>,
    ) {
        let p = &mut self.panes[ix];
        p.reading_mut().column_mut().loading.push(e.path.clone());
        #[cfg(test)]
        {
            base.test_strip_requests += 1;
        }
        let gate = base.gate("strip");
        let read = e.clone();
        let turn = rosier_media::turn::of(&e.path);
        run_for(
            &self.panes[ix],
            cx,
            gate.hold(async move {
                let d = rosier_media::picture::decode_image(&e, long)?;
                let glass = glass::strip(&d.image);
                let (full, animated) = (d.full, d.more || !d.frames.is_empty());
                let image = to_render_image(rosier_media::resize::roomy(d.image, d.full, long))
                    .ok_or_else(|| anyhow::anyhow!("cannot draw the page"))?;
                anyhow::Ok(StripPage { path: e.path, long, image, glass, full, animated })
            }),
            move |this, ix, page, cx| {
                // Turned while it was read, it is read again as it is now.
                if turn != rosier_media::turn::of(&read.path) {
                    drop_images(page.into_iter().map(|page| page.image).collect(), cx);
                    this.viewer.panes[ix].reading_mut().column_mut().loading.retain(|q| *q != read.path);
                    this.viewer.fill_strip(&mut this.base, ix, cx);
                    return;
                }
                this.take_strip_page(ix, &read, page.ok(), cx);
            },
        );
    }
}

impl Rosier {
    /// Makes the column of pane `ix` `factor` times as wide (Ctrl + wheel or
    /// Ctrl + plus and minus in vertical scroll).
    ///
    /// It goes up to the pane's width, and lasts for as long as this book is
    /// open. The page in the middle of the pane stays there.
    pub(crate) fn zoom_strip(&mut self, ix: usize, factor: f32, cx: &mut Context<Self>) {
        let Some((rows, row, _, _)) = self.viewer.panes.pages(&self.base.lib, ix).and_then(|p| p.column().rows())
        else {
            return;
        };
        let Some(layout) = self.viewer.panes[ix].reading.layout else { return };
        let (_, _, w, h) = self.viewer.panes[ix].view.rect;
        let (cw, pw) = strip_base(layout, w, h);
        let max = strip_max(w, cw);
        let now = self.viewer.panes[ix].pages(&self.base.lib).column().scale().clamp(crate::strip::MIN_SCALE, max);
        let to = (now * factor).clamp(crate::strip::MIN_SCALE, max);
        let key =
            self.viewer.panes[ix].reading.book.as_ref().and_then(|b| self.base.lib.path(b.entry)).map(PathBuf::from);
        self.viewer.panes[ix].reading_mut().column_mut().scale = Some((key, to));
        if (to - now).abs() < 1e-4 {
            return;
        }
        let pos = crate::strip::Pos { top: row, offset: self.viewer.panes[ix].reading.column.scroll };
        let column = self.viewer.panes[ix].pages(&self.base.lib).column();
        let mut pos = crate::strip::rescale(
            pos,
            rows.count(),
            h,
            |r| column.row_height(rows.start(r), pw * now),
            |r| column.row_height(rows.start(r), pw * to),
        );
        // As in `scroll_strip`.
        if let Some(r) = column.last_that_opens(&rows, pos.top..row) {
            pos = crate::strip::Pos { top: r + 1, offset: 0.0 };
        }
        let top = rows.start(pos.top);
        // The same place, only larger, is not reading on.
        let (item, private) = (self.viewer.panes[ix].current(), self.viewer.panes[ix].opened_private);
        self.move_strip(ix, top, pos.offset, cx);
        let p = &mut self.viewer.panes[ix];
        if p.reading.book.is_some() && p.current() == item {
            p.seen_in(private);
        }
    }

    /// Puts page `top` of pane `ix`'s column `offset` pixels above the top of the
    /// pane.
    fn move_strip(&mut self, ix: usize, top: usize, offset: f32, cx: &mut Context<Self>) {
        let place = |p: &Pane| (p.current(), p.reading.page, p.reading.column.scroll);
        let (before, page, scroll) = place(&self.viewer.panes[ix]);
        let from = self.viewer.panes[ix].pos;
        self.viewer.panes[ix].put_at_top(top, offset);
        let p = &mut self.viewer.panes[ix];
        // Another picture at the top is one the user went to now: kept out
        // of the record if that was in private mode (see `load_current`).
        let another = p.current() != before;
        // So is another page of a book, or more of a tall one.
        if another || (p.reading.book.is_some() && (p.reading.page, p.reading.column.scroll) != (page, scroll)) {
            p.seen_in(self.base.saver.private());
        }
        // A video or a book among a folder's pictures: shown as itself.
        if !self.viewer.panes.in_column(&self.base.lib, ix) {
            // A book is entered from its first page, or going up from its last.
            let p = &mut self.viewer.panes[ix];
            let page = if p.pos < from { usize::MAX } else { 0 };
            p.reading_mut().turn_to(page);
            self.load_current(ix, cx);
            return;
        }
        // A folder's column moved on to another picture at the top: the info
        // panel reads its camera details (a book's pages share the book's).
        if self.viewer.details.show_info && another {
            self.viewer.details.read_info(&self.viewer.panes[ix], &self.base.lib, cx);
        }
        self.viewer.fill_strip(&mut self.base, ix, cx);
        cx.notify();
    }

    /// Moves pane `ix`'s column back to its end if it is scrolled past that. That is not the
    /// user reading on.
    pub(super) fn keep_strip_within(&mut self, ix: usize, cx: &mut Context<Self>) {
        let private = self.viewer.panes[ix].opened_private;
        self.scroll_strip(ix, 0.0, cx);
        self.viewer.panes[ix].seen_in(private);
    }

    /// Scrolls pane `ix`'s column to its end, and again once a page there is
    /// read and is taller than was thought, unless it was scrolled since.
    /// `private` is the mode End was pressed in.
    ///
    /// A short last picture stays at the top below a video or a book, which would
    /// open in place of the column.
    pub(super) fn strip_to_end(&mut self, ix: usize, private: bool, cx: &mut Context<Self>) {
        let Some((rows, _, _, pw)) = self.viewer.panes.pages(&self.base.lib, ix).and_then(|p| p.column().rows()) else {
            return;
        };
        let column = self.viewer.panes[ix].pages(&self.base.lib).column();
        let end = crate::strip::end(rows.count(), self.viewer.panes[ix].view.rect.3, |r| {
            column.row_height(rows.start(r), pw)
        });
        let last = rows.count().saturating_sub(1);
        let opens = column.last_that_opens(&rows, end.top..last);
        let (top, offset) = opens.map_or((end.top, end.offset), |r| (r + 1, 0.0));
        let place =
            |p: &Pane| (p.current(), p.reading.book.is_some().then_some((p.reading.page, p.reading.column.scroll)));
        let (was, before) = (self.viewer.panes[ix].opened_private, place(&self.viewer.panes[ix]));
        self.move_strip(ix, rows.start(top), offset, cx);
        let p = &mut self.viewer.panes[ix];
        p.seen_in(if place(p) == before { was } else { private });
        p.note_end(private);
    }

    /// Scrolls pane `ix`'s column by `dy` pixels (down when positive).
    /// Returns whether it stopped at the top or the end.
    pub(crate) fn scroll_strip(&mut self, ix: usize, dy: f32, cx: &mut Context<Self>) -> bool {
        let Some((rows, row, _, pw)) = self.viewer.panes.pages(&self.base.lib, ix).and_then(|p| p.column().rows())
        else {
            return true;
        };
        let h = self.viewer.panes[ix].view.rect.3;
        let pos = crate::strip::Pos { top: row, offset: self.viewer.panes[ix].reading.column.scroll };
        let column = self.viewer.panes[ix].pages(&self.base.lib).column();
        let (mut pos, stopped) =
            crate::strip::scroll(pos, dy, rows.count(), h, |r| column.row_height(rows.start(r), pw));
        // The end of a column whose last picture is short has the item before at
        // the top. A video or a book there would open in place of the column.
        if dy >= 0.0
            && let Some(r) = column.last_that_opens(&rows, pos.top..row)
        {
            pos = crate::strip::Pos { top: r + 1, offset: 0.0 };
        }
        let top = rows.start(pos.top);
        self.move_strip(ix, top, pos.offset, cx);
        // A skipped page that was looked at goes once it is off the screen.
        if let Some(book) = self.viewer.panes[ix].reading.book.as_ref()
            && let Some(page) = book.peeked()
            && self
                .viewer
                .panes
                .pages(&self.base.lib, ix)
                .and_then(|p| p.column().pages())
                .is_some_and(|(_, shown)| shown.iter().all(|(_, k)| book.own_page(*k) != page))
        {
            self.viewer.peek_at(&mut self.base, ix, None);
        }
        stopped
    }

    /// Whether pane `ix` runs a slideshow in vertical scroll that still
    /// glides (has not reached the end of its column).
    pub(crate) fn gliding(&self, ix: usize) -> bool {
        let p = &self.viewer.panes[ix];
        p.play.slideshow
            && !p.play.paused
            && p.play.video.is_none()
            && !p.reading.column.stopped
            && self.viewer.magnifier.pane() != Some(ix)
            // Moved on, the list of tags would close with what is written in it.
            && !self.browser.tagging.open_for_pane(ix)
            && self.viewer.panes.in_column(&self.base.lib, ix)
    }

    /// Has the columns that glide move on with the next frame of `window`, which
    /// draws the panes.
    pub(crate) fn glide_with(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        for ix in 0..self.viewer.panes.len() {
            #[cfg(test)]
            if self.base.hold_glides {
                break;
            }
            if self.gliding(ix) {
                window.request_animation_frame();
                cx.defer_in(window, move |this, _, cx| {
                    this.glide_strip(ix, cx);
                });
            } else {
                self.viewer.panes[ix].reading_mut().column_mut().glided_at = None;
            }
        }
    }

    /// Moves the column on by one frame of a slideshow in vertical scroll.
    /// Returns whether it moved.
    ///
    /// It moves down steadily, a pane's height per interval, instead of jumping
    /// a screen each beat. At the end it stops, and the beat after that goes on
    /// to the next item, as a slideshow does.
    pub(crate) fn glide_strip(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        if !self.gliding(ix) {
            self.viewer.panes[ix].reading_mut().column_mut().glided_at = None;
            return false;
        }
        let now = Instant::now();
        let p = &mut self.viewer.panes[ix];
        // The first frame only starts the clock; a long gap (the window
        // hidden) moves no more than a short one.
        let Some(last) = p.reading_mut().column_mut().glided_at.replace(now) else {
            p.play_mut().count_slide_from(now);
            return true;
        };
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        let dy = p.view.rect.3 * dt / p.play.interval.as_secs_f32().max(1.0);
        let at = |p: &Pane| (p.reading.page, p.pos, p.reading.column.scroll);
        let before = at(p);
        self.scroll_strip(ix, dy, cx);
        let p = &mut self.viewer.panes[ix];
        if at(p) == before {
            // At the end: the beat counts from here.
            p.reading_mut().column_mut().stopped = true;
            return false;
        }
        p.play_mut().count_slide_from(now);
        true
    }

    /// Puts the page `read` in the column it was read for, or says that it
    /// could not be read.
    fn take_strip_page(&mut self, ix: usize, read: &Entry, page: Option<StripPage>, cx: &mut Context<Self>) {
        self.viewer.panes[ix].reading_mut().column_mut().loading.retain(|q| *q != read.path);
        // Written over meanwhile: read again as it is now.
        if self.base.lib.rewritten(read) {
            drop_images(page.into_iter().map(|page| page.image).collect(), cx);
            self.viewer.fill_strip(&mut self.base, ix, cx);
            return;
        }
        let p = &mut self.viewer.panes[ix];
        let Some(page) = page else {
            p.reading_mut().column_mut().failed.push(read.path.clone());
            // Nothing to show around here: the pane says why
            // it is black, until a page further on is read.
            if p.reading.column.pages.is_empty() && p.reading.column.loading.is_empty() {
                p.notes_mut().fail(cannot_open(&read.path));
                cx.notify();
            }
            return;
        };
        p.notes_mut().clear_error();
        let end = p.at_end_since();
        p.reading_mut().column_mut().aspects.insert(read.path.clone(), page.full.1 as f32 / page.full.0.max(1) as f32);
        if !self.viewer.panes.in_column(&self.base.lib, ix) {
            drop_images(vec![page.image], cx);
            return;
        }
        let p = &mut self.viewer.panes[ix];
        match p.reading_mut().column_mut().pages.iter_mut().find(|s| s.path == page.path) {
            // A sharper decode of a page already shown.
            Some(s) => {
                let old = std::mem::replace(s, page).image;
                if !p.retains_image(&old) {
                    drop_images(vec![old], cx);
                }
            }
            None => p.reading_mut().column_mut().pages.push(page),
        }
        match end {
            Some(private) => self.strip_to_end(ix, private, cx),
            // Shorter than was thought, it may leave the column past its end.
            None => self.keep_strip_within(ix, cx),
        }
        self.viewer.fill_strip(&mut self.base, ix, cx);
        cx.notify();
    }
}
