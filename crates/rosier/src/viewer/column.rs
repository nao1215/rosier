//! Vertical scroll, with the pages one under another, scrolled as one column
//! (`strip` has the geometry).

use crate::library::Library;
use crate::prefs::Settings;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, RenderImage};

use super::cannot_open;
use crate::app::Rosier;
use crate::pane::{Pane, StripPage};
use crate::render_images::{drop_images, to_render_image};
use rosier_media::book::Rows;
use rosier_media::glass;
use rosier_media::media::{Entry, Kind};

/// A page of a column on screen, as its left, top, width and height, and its
/// picture once decoded.
pub(crate) type StripShown = (f32, f32, f32, f32, Option<Arc<RenderImage>>);

/// The place of a page of the column (x, y, width, height) and its number.
pub(super) type PlacedPage = ((f32, f32, f32, f32), usize);

/// The long side to decode a vertical-scroll page at. That is the column's
/// width in pixels times the page's height-to-width ratio.
fn strip_long(width_px: f32, aspect: f32) -> u32 {
    (width_px * aspect).ceil().clamp(256.0, 16384.0) as u32
}

/// The column's usual width in a `w`x`h` pane, and a page's width in it.
fn strip_base(layout: rosier_media::book::Layout, w: f32, h: f32) -> (f32, f32) {
    // Two pages side by side: a wider column, each page half of it.
    if layout.spread {
        let cw = w.min(h * 1.5).max(1.0);
        (cw, cw / 2.0)
    } else {
        let cw = crate::strip::column(w, h);
        (cw, cw)
    }
}

/// The most a column `cw` wide as usual can grow, which is to the pane's
/// width `w`.
fn strip_max(w: f32, cw: f32) -> f32 {
    (w / cw).max(crate::strip::MIN_SCALE)
}

/// The pages of a book one under another, or in a spread two side by side in
/// each row, the cover alone.
impl crate::viewer::Viewer {
    /// Lets go of the pages decoded for vertical scroll.
    pub(super) fn clear_strip(&mut self, ix: usize, cx: &mut Context<Rosier>) {
        let p = &mut self.panes[ix];
        let gone: Vec<_> = std::mem::take(&mut p.column_mut().pages)
            .into_iter()
            .map(|s| s.image)
            .filter(|i| !p.retains_image(i))
            .collect();
        drop_images(gone, cx);
    }
}

impl crate::viewer::Viewer {
    /// The top page of pane `ix`'s column and how many pages it has, when
    /// the pane scrolls its book vertically.
    pub(crate) fn strip_at(&self, lib: &Library, ix: usize) -> Option<(usize, usize)> {
        let p = self.panes.get(ix)?;
        if !p.layout?.vertical || (p.steps_at_random() && p.book.is_none()) {
            return None;
        }
        match &p.book {
            Some(_) => Some(p.place()),
            None => {
                let first = lib.entries().get(*p.items.get(p.pos)?)?;
                (first.kind == Kind::Image).then_some(p.place())
            }
        }
    }

    /// Page `k` of pane `ix`'s column.
    pub(super) fn strip_entry(&self, lib: &Library, ix: usize, k: usize) -> Option<Entry> {
        let p = &self.panes[ix];
        match &p.book {
            Some(b) => Some(rosier_media::book::page_entry(&lib.entries()[b.entry], b.pages().get(k)?)),
            None => lib.entries().get(*p.items.get(k)?).cloned(),
        }
    }

    /// How many times its usual width pane `ix`'s column is wide.
    pub(crate) fn strip_scale(&self, lib: &Library, ix: usize) -> f32 {
        let p = &self.panes[ix];
        match &p.column.scale {
            Some((book, s)) if book.as_deref() == p.book.as_ref().and_then(|b| lib.path(b.entry)) => *s,
            _ => 1.0,
        }
    }

    /// The last of the column's rows `among` that is no picture but a video or a book
    /// of the folder, which opens in place of the column once it is at the top.
    fn last_that_opens(&self, lib: &Library, ix: usize, rows: &Rows, among: std::ops::Range<usize>) -> Option<usize> {
        among.rev().find(|&r| self.panes[ix].book.is_none() && !self.is_picture(lib, ix, rows.start(r)))
    }

    /// Whether item `k` of pane `ix` is a picture.
    fn is_picture(&self, lib: &Library, ix: usize, k: usize) -> bool {
        let item = self.panes[ix].items.get(k).and_then(|&i| lib.entries().get(i));
        item.is_some_and(|e| e.kind == Kind::Image)
    }

    /// The height of page `k` when it is `pw` wide, as decoded, or a common
    /// page's until it is.
    pub(super) fn strip_height(&self, lib: &Library, ix: usize, k: usize, pw: f32) -> f32 {
        let aspect = self
            .strip_entry(lib, ix, k)
            .and_then(|e| self.panes[ix].column.aspects.get(&e.path).copied())
            .unwrap_or(crate::strip::GUESS);
        pw * aspect
    }

    /// The height of the row starting at page `start`, which is that of its
    /// tallest page.
    fn row_height(&self, lib: &Library, ix: usize, start: usize, pw: f32) -> f32 {
        let (layout, n) = (self.panes[ix].layout.unwrap_or_default(), self.strip_at(lib, ix).map_or(0, |s| s.1));
        layout
            .row_pages_in(start, n, &self.alone(lib, ix))
            .into_iter()
            .map(|k| self.strip_height(lib, ix, k, self.strip_width(ix, k, pw)))
            .fold(0.0, f32::max)
    }
}

impl crate::viewer::Viewer {
    /// Lets go of the pages of pane `ix`'s column that are not in `want`, and
    /// puts the first of `want` under the glass controls.
    fn trim_strip(&mut self, settings: &Settings, ix: usize, want: &[(Entry, f32)], cx: &mut Context<Rosier>) {
        let p = &mut self.panes[ix];
        let mut gone = Vec::new();
        p.column_mut().pages.retain(|s| {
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
    /// The rows of pane `ix`'s column (their first pages), the row the top page
    /// is in, the column's width and a page's width in it.
    pub(super) fn strip_rows(&self, lib: &Library, ix: usize) -> Option<(Rows, usize, f32, f32)> {
        let (top, n) = self.strip_at(lib, ix)?;
        let p = &self.panes[ix];
        let layout = p.layout?;
        let (_, _, w, h) = p.rect;
        let rows = layout.rows_in(n, &self.alone(lib, ix));
        let row = rows.holding(top);
        let (cw, pw) = strip_base(layout, w, h);
        let s = self.strip_scale(lib, ix).clamp(crate::strip::MIN_SCALE, strip_max(w, cw));
        Some((rows, row, cw * s, pw * s))
    }

    /// The column's width, and the pages pane `ix` shows in it, with where each
    /// sits, how big, and the picture once decoded.
    pub(crate) fn strip_visible(&self, lib: &Library, ix: usize) -> Option<(f32, Vec<StripShown>)> {
        let (cw, pages) = self.strip_pages(lib, ix)?;
        let strip = &self.panes[ix].column.pages;
        let image = |k| {
            let e = self.strip_entry(lib, ix, k)?;
            strip.iter().find(|s| s.path == e.path).map(|s| s.image.clone())
        };
        Some((cw, pages.into_iter().map(|((x, y, w, h), k)| (x, y, w, h, image(k))).collect()))
    }

    /// Where the pages of the column in pane `ix` are now, with their
    /// numbers, and the column's width.
    pub(super) fn strip_pages(&self, lib: &Library, ix: usize) -> Option<(f32, Vec<PlacedPage>)> {
        let (rows, row, cw, pw) = self.strip_rows(lib, ix)?;
        let (_, n) = self.strip_at(lib, ix)?;
        let p = &self.panes[ix];
        let layout = p.layout?;
        let (_, _, w, h) = p.rect;
        let pos = crate::strip::Pos { top: row, offset: p.column.scroll };
        let shown = crate::strip::visible(pos, rows.count(), h, |r| self.row_height(lib, ix, rows.start(r), pw));
        let mut pages = Vec::new();
        for (r, y, _) in shown {
            let in_row = layout.row_pages_in(rows.start(r), n, &self.alone(lib, ix));
            // A row of one (the cover, a last odd page) sits in the middle.
            let row_w: f32 = in_row.iter().map(|&k| self.strip_width(ix, k, pw)).sum();
            let mut x = (w - row_w) / 2.0;
            for k in in_row {
                let kw = self.strip_width(ix, k, pw);
                pages.push(((x, y, kw, self.strip_height(lib, ix, k, kw)), k));
                x += kw;
            }
        }
        Some((cw, pages))
    }

    /// Whether pane `ix`'s column is scrolled to its end. It can then go no
    /// further down, though its last row may sit below a row at the top.
    pub(crate) fn strip_at_end(&self, lib: &Library, ix: usize) -> bool {
        let Some((rows, row, _, pw)) = self.strip_rows(lib, ix) else { return false };
        let p = &self.panes[ix];
        let pos = crate::strip::Pos { top: row, offset: p.column.scroll };
        let (after, stopped) =
            crate::strip::scroll(pos, 1.0, rows.count(), p.rect.3, |r| self.row_height(lib, ix, rows.start(r), pw));
        stopped && after.top == pos.top && after.offset <= pos.offset
    }

    /// The pages pane `ix`'s column needs decoded, the nearest first, each with
    /// the width it is drawn at (a wide page in a column of spreads takes two
    /// places).
    pub(crate) fn strip_wanted(&self, lib: &Library, settings: &Settings, ix: usize) -> Option<Vec<(Entry, f32)>> {
        let (rows, row, _, pw) = self.strip_rows(lib, ix)?;
        let (_, n) = self.strip_at(lib, ix)?;
        let layout = self.panes[ix].layout.unwrap_or_default();
        let h = self.panes[ix].rect.3;
        let pos = crate::strip::Pos { top: row, offset: self.panes[ix].column.scroll };
        let last = crate::strip::visible(pos, rows.count(), h, |r| self.row_height(lib, ix, rows.start(r), pw))
            .last()
            .map_or(row, |v| v.0);
        // One ahead while memory comes before speed, as a row would come up
        // empty without it.
        let (behind, ahead) = if settings.save_memory { (0, 1) } else { (crate::strip::BEHIND, crate::strip::AHEAD) };
        let lo = row.saturating_sub(behind);
        let hi = (last + ahead).min(rows.count().saturating_sub(1));
        // The top row, the rest on screen, then ahead; the top row's first page
        // in reading order first of all.
        let alone = self.alone(lib, ix);
        let mut top_pages = layout.row_pages_in(rows.start(row), n, &alone);
        top_pages.sort_unstable();
        let pages = top_pages
            .into_iter()
            .chain((row + 1..=hi).chain(lo..row).flat_map(|r| layout.row_pages_in(rows.start(r), n, &alone)))
            .filter_map(|k| Some((self.strip_entry(lib, ix, k)?, self.strip_width(ix, k, pw))));
        Some(pages.collect())
    }
}

impl crate::viewer::Viewer {
    /// Keeps the pages on screen and around them decoded for pane `ix`'s
    /// column, lets go of the others, and puts the top page under the glass
    /// controls.
    pub(crate) fn fill_strip(&mut self, base: &mut crate::app::Base, ix: usize, cx: &mut Context<Rosier>) {
        let Some(want) = self.strip_wanted(&base.lib, &base.settings, ix) else { return };
        self.trim_strip(&base.settings, ix, &want, cx);
        // Pages known to be broken and nothing else around here: said again,
        // as reading a page elsewhere took the error away.
        let p = &mut self.panes[ix];
        if let Some((e, _)) = want.first()
            && p.column.pages.is_empty()
            && p.column.loading.is_empty()
            && want.iter().all(|(e, _)| p.column.failed.contains(&e.path))
        {
            p.fail(cannot_open(&e.path));
        }
        let px_scale = p.px_size.0 as f32 / p.rect.2.max(1.0);
        for (e, width) in want {
            let p = &self.panes[ix];
            // Wide enough for the column; a tall page needs a longer side.
            let aspect = p.column.aspects.get(&e.path).copied().unwrap_or(crate::strip::GUESS).max(1.0);
            let long = strip_long(width * px_scale, aspect);
            // A page decoded before its shape was known (at the guessed
            // aspect) is decoded again once it turns out taller.
            // A memory-limited decode may stay smaller than requested;
            // retry only for a larger request. Allow decoder rounding too.
            let sharp = |s: &StripPage| {
                s.long >= long || crate::render_images::image_long(&s.image) + 2 >= long.min(s.full.0.max(s.full.1))
            };
            if e.kind == Kind::Image
                && !p.column.pages.iter().any(|s| s.path == e.path && sharp(s))
                && !p.column.loading.contains(&e.path)
                && !p.column.failed.contains(&e.path)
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
        p.column_mut().loading.push(e.path.clone());
        #[cfg(test)]
        {
            base.test_strip_requests += 1;
        }
        let gate = base.gate("strip");
        let read = e.clone();
        let turn = rosier_media::turn::of(&e.path);
        self.run_for_pane(
            ix,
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
                    this.viewer.panes[ix].column_mut().loading.retain(|q| *q != read.path);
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
        let Some((rows, row, _, _)) = self.viewer.strip_rows(&self.base.lib, ix) else { return };
        let Some(layout) = self.viewer.panes[ix].layout else { return };
        let (_, _, w, h) = self.viewer.panes[ix].rect;
        let (cw, pw) = strip_base(layout, w, h);
        let max = strip_max(w, cw);
        let now = self.viewer.strip_scale(&self.base.lib, ix).clamp(crate::strip::MIN_SCALE, max);
        let to = (now * factor).clamp(crate::strip::MIN_SCALE, max);
        let key = self.viewer.panes[ix].book.as_ref().and_then(|b| self.base.lib.path(b.entry)).map(PathBuf::from);
        self.viewer.panes[ix].column_mut().set_scale(key, to);
        if (to - now).abs() < 1e-4 {
            return;
        }
        let pos = crate::strip::Pos { top: row, offset: self.viewer.panes[ix].column.scroll };
        let mut pos = crate::strip::rescale(
            pos,
            rows.count(),
            h,
            |r| self.viewer.row_height(&self.base.lib, ix, rows.start(r), pw * now),
            |r| self.viewer.row_height(&self.base.lib, ix, rows.start(r), pw * to),
        );
        // As in `scroll_strip`.
        if let Some(r) = self.viewer.last_that_opens(&self.base.lib, ix, &rows, pos.top..row) {
            pos = crate::strip::Pos { top: r + 1, offset: 0.0 };
        }
        let top = rows.start(pos.top);
        // The same place, only larger, is not reading on.
        let (item, private) = (self.viewer.panes[ix].current(), self.viewer.panes[ix].opened_private);
        self.move_strip(ix, top, pos.offset, cx);
        let p = &mut self.viewer.panes[ix];
        if p.book.is_some() && p.current() == item {
            p.seen_in(private);
        }
    }

    /// Puts page `top` of pane `ix`'s column `offset` pixels above the top of the
    /// pane.
    fn move_strip(&mut self, ix: usize, top: usize, offset: f32, cx: &mut Context<Self>) {
        let place = |p: &Pane| (p.current(), p.page, p.column.scroll);
        let (before, page, scroll) = place(&self.viewer.panes[ix]);
        let from = self.viewer.panes[ix].pos;
        self.viewer.panes[ix].put_at_top(top, offset);
        let p = &mut self.viewer.panes[ix];
        // Another picture at the top is one the user went to now: kept out
        // of the record if that was in private mode (see `load_current`).
        let another = p.current() != before;
        // So is another page of a book, or more of a tall one.
        if another || (p.book.is_some() && (p.page, p.column.scroll) != (page, scroll)) {
            p.seen_in(self.base.saver.private());
        }
        // A video or a book among a folder's pictures: shown as itself.
        if self.viewer.strip_at(&self.base.lib, ix).is_none() {
            // A book is entered from its first page, or going up from its last.
            let p = &mut self.viewer.panes[ix];
            p.turn_to(if p.pos < from { usize::MAX } else { 0 });
            self.load_current(ix, cx);
            return;
        }
        // A folder's column moved on to another picture at the top: the info
        // panel reads its camera details (a book's pages share the book's).
        if self.viewer.show_info && another {
            self.viewer.read_info(&self.base.lib, ix, cx);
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
        let Some((rows, _, _, pw)) = self.viewer.strip_rows(&self.base.lib, ix) else { return };
        let end = crate::strip::end(rows.count(), self.viewer.panes[ix].rect.3, |r| {
            self.viewer.row_height(&self.base.lib, ix, rows.start(r), pw)
        });
        let last = rows.count().saturating_sub(1);
        let opens = self.viewer.last_that_opens(&self.base.lib, ix, &rows, end.top..last);
        let (top, offset) = opens.map_or((end.top, end.offset), |r| (r + 1, 0.0));
        let place = |p: &Pane| (p.current(), p.book.is_some().then_some((p.page, p.column.scroll)));
        let (was, before) = (self.viewer.panes[ix].opened_private, place(&self.viewer.panes[ix]));
        self.move_strip(ix, rows.start(top), offset, cx);
        let p = &mut self.viewer.panes[ix];
        p.seen_in(if place(p) == before { was } else { private });
        p.note_end(private);
    }

    /// Scrolls pane `ix`'s column by `dy` pixels (down when positive).
    /// Returns whether it stopped at the top or the end.
    pub(crate) fn scroll_strip(&mut self, ix: usize, dy: f32, cx: &mut Context<Self>) -> bool {
        let Some((rows, row, _, pw)) = self.viewer.strip_rows(&self.base.lib, ix) else { return true };
        let h = self.viewer.panes[ix].rect.3;
        let pos = crate::strip::Pos { top: row, offset: self.viewer.panes[ix].column.scroll };
        let (mut pos, stopped) = crate::strip::scroll(pos, dy, rows.count(), h, |r| {
            self.viewer.row_height(&self.base.lib, ix, rows.start(r), pw)
        });
        // The end of a column whose last picture is short has the item before at
        // the top. A video or a book there would open in place of the column.
        if dy >= 0.0
            && let Some(r) = self.viewer.last_that_opens(&self.base.lib, ix, &rows, pos.top..row)
        {
            pos = crate::strip::Pos { top: r + 1, offset: 0.0 };
        }
        let top = rows.start(pos.top);
        self.move_strip(ix, top, pos.offset, cx);
        // A skipped page that was looked at goes once it is off the screen.
        if let Some(book) = self.viewer.panes[ix].book.as_ref()
            && let Some(page) = book.peeked()
            && self
                .viewer
                .strip_pages(&self.base.lib, ix)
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
        p.slideshow
            && !p.paused
            && p.video.is_none()
            && !p.column.stopped
            && !self.viewer.magnified(ix)
            // Moved on, the list of tags would close with what is written in it.
            && !self.browser.pane_tags_open(ix)
            && self.viewer.strip_at(&self.base.lib, ix).is_some()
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
                self.viewer.panes[ix].column_mut().end_glide();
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
            self.viewer.panes[ix].column_mut().end_glide();
            return false;
        }
        let now = Instant::now();
        let p = &mut self.viewer.panes[ix];
        // The first frame only starts the clock; a long gap (the window
        // hidden) moves no more than a short one.
        let Some(last) = p.column_mut().glided_at.replace(now) else {
            p.count_slide_from(now);
            return true;
        };
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        let dy = p.rect.3 * dt / p.interval.as_secs_f32().max(1.0);
        let at = |p: &Pane| (p.page, p.pos, p.column.scroll);
        let before = at(p);
        self.scroll_strip(ix, dy, cx);
        let p = &mut self.viewer.panes[ix];
        if at(p) == before {
            // At the end: the beat counts from here.
            p.column_mut().stop();
            return false;
        }
        p.count_slide_from(now);
        true
    }

    /// Puts the page `read` in the column it was read for, or says that it
    /// could not be read.
    fn take_strip_page(&mut self, ix: usize, read: &Entry, page: Option<StripPage>, cx: &mut Context<Self>) {
        self.viewer.panes[ix].column_mut().loading.retain(|q| *q != read.path);
        // Written over meanwhile: read again as it is now.
        if self.base.lib.rewritten(read) {
            drop_images(page.into_iter().map(|page| page.image).collect(), cx);
            self.viewer.fill_strip(&mut self.base, ix, cx);
            return;
        }
        let p = &mut self.viewer.panes[ix];
        let Some(page) = page else {
            p.column_mut().failed.push(read.path.clone());
            // Nothing to show around here: the pane says why
            // it is black, until a page further on is read.
            if p.column.pages.is_empty() && p.column.loading.is_empty() {
                p.fail(cannot_open(&read.path));
                cx.notify();
            }
            return;
        };
        p.clear_error();
        let end = p.at_end_since();
        p.column_mut().aspects.insert(read.path.clone(), page.full.1 as f32 / page.full.0.max(1) as f32);
        if self.viewer.strip_at(&self.base.lib, ix).is_none() {
            drop_images(vec![page.image], cx);
            return;
        }
        let p = &mut self.viewer.panes[ix];
        match p.column_mut().pages.iter_mut().find(|s| s.path == page.path) {
            // A sharper decode of a page already shown.
            Some(s) => {
                let old = std::mem::replace(s, page).image;
                if !p.retains_image(&old) {
                    drop_images(vec![old], cx);
                }
            }
            None => p.column_mut().pages.push(page),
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

impl crate::viewer::Viewer {
    /// The width of page `k` of pane `ix`'s column, a page being `pw` wide. A
    /// wide page in a column of spreads takes the row's two places.
    pub(super) fn strip_width(&self, ix: usize, k: usize, pw: f32) -> f32 {
        let p = &self.panes[ix];
        let two = p.layout.is_some_and(|l| l.spread) && p.book.as_ref().is_some_and(|b| b.is_wide(k));
        if two { pw * 2.0 } else { pw }
    }
}
