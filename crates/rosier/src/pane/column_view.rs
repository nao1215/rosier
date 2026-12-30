//! The pages of a pane in vertical scroll, one under another, and where each
//! of them is (`strip` has the geometry).

use std::sync::Arc;

use gpui::RenderImage;

use super::Pages;
use crate::prefs::Settings;
use crate::strip::Pos;
use rosier_media::book::{Layout, Rows};
use rosier_media::media::Entry;

/// A page of a column on screen, as its left, top, width and height, and its
/// picture once decoded.
pub(crate) type StripShown = (f32, f32, f32, f32, Option<Arc<RenderImage>>);

/// The place of a page of the column (x, y, width, height) and its number.
pub(crate) type PlacedPage = ((f32, f32, f32, f32), usize);

/// The column's usual width in a `w`x`h` pane, and a page's width in it.
pub(crate) fn strip_base(layout: Layout, w: f32, h: f32) -> (f32, f32) {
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
pub(crate) fn strip_max(w: f32, cw: f32) -> f32 {
    (w / cw).max(crate::strip::MIN_SCALE)
}

/// The pages of a book one under another, or in a spread two side by side in
/// each row, the cover alone.
#[derive(Clone, Copy)]
pub(crate) struct ColumnView<'a>(pub(super) Pages<'a>);

impl<'a> ColumnView<'a> {
    /// The top page of the column and how many pages it has, when the pane scrolls its
    /// book vertically.
    pub(crate) fn at(self) -> Option<(usize, usize)> {
        let p = self.0.pane;
        if !p.reading.layout?.vertical || (p.steps_at_random() && p.reading.book.is_none()) {
            return None;
        }
        match &p.reading.book {
            Some(_) => Some(p.place()),
            None => self.0.is_picture(p.pos).then(|| p.place()),
        }
    }

    /// Page `k` of the column.
    pub(crate) fn entry(self, k: usize) -> Option<Entry> {
        let Pages { pane: p, lib } = self.0;
        match &p.reading.book {
            Some(b) => Some(rosier_media::book::page_entry(&lib.entries()[b.entry], b.pages().get(k)?)),
            None => lib.entries().get(*p.items.get(k)?).cloned(),
        }
    }

    /// How many times its usual width the column is wide.
    pub(crate) fn scale(self) -> f32 {
        let Pages { pane: p, lib } = self.0;
        match &p.reading.column.scale {
            Some((book, s)) if book.as_deref() == p.reading.book.as_ref().and_then(|b| lib.path(b.entry)) => *s,
            _ => 1.0,
        }
    }

    /// The height of page `k` when it is `pw` wide, as decoded, or a common page's until
    /// it is.
    pub(crate) fn height(self, k: usize, pw: f32) -> f32 {
        let aspect = self
            .entry(k)
            .and_then(|e| self.0.pane.reading.column.aspects.get(&e.path).copied())
            .unwrap_or(crate::strip::GUESS);
        pw * aspect
    }

    /// The width of page `k`, a page being `pw` wide. A wide page in a column of spreads
    /// takes the row's two places.
    pub(crate) fn width(self, k: usize, pw: f32) -> f32 {
        let p = self.0.pane;
        let two = p.reading.layout.is_some_and(|l| l.spread) && p.reading.book.as_ref().is_some_and(|b| b.is_wide(k));
        if two { pw * 2.0 } else { pw }
    }

    /// The height of the row starting at page `start`, which is that of its tallest page.
    fn row_height(self, start: usize, pw: f32) -> f32 {
        let (layout, n) = (self.0.pane.reading.layout.unwrap_or_default(), self.at().map_or(0, |s| s.1));
        layout
            .row_pages_in(start, n, &self.0.alone())
            .into_iter()
            .map(|k| self.height(k, self.width(k, pw)))
            .fold(0.0, f32::max)
    }

    /// The rows of the column as they lie now.
    pub(crate) fn laid_out(self) -> Option<LaidOut<'a>> {
        let (top, n) = self.at()?;
        let p = self.0.pane;
        let layout = p.reading.layout?;
        let (_, _, w, h) = p.view.rect;
        let rows = layout.rows_in(n, &self.0.alone());
        let row = rows.holding(top);
        let (cw, pw) = strip_base(layout, w, h);
        let s = self.scale().clamp(crate::strip::MIN_SCALE, strip_max(w, cw));
        Some(LaidOut { column: self, rows, row, width: cw * s, page_w: pw * s })
    }

    /// The column's width, and the pages shown in it, with where each sits, how big, and
    /// the picture once decoded.
    pub(crate) fn visible(self) -> Option<(f32, Vec<StripShown>)> {
        let (cw, pages) = self.pages()?;
        let strip = &self.0.pane.reading.column.pages;
        let image = |k| {
            let e = self.entry(k)?;
            strip.iter().find(|s| s.path == e.path).map(|s| s.image.clone())
        };
        Some((cw, pages.into_iter().map(|((x, y, w, h), k)| (x, y, w, h, image(k))).collect()))
    }

    /// Where the pages of the column are now, with their numbers, and the column's width.
    pub(crate) fn pages(self) -> Option<(f32, Vec<PlacedPage>)> {
        let laid = self.laid_out()?;
        let (_, n) = self.at()?;
        let layout = self.0.pane.reading.layout?;
        let (w, pw) = (self.0.pane.view.rect.2, laid.page_w);
        let mut pages = Vec::new();
        for (r, y, _) in laid.on_screen() {
            let in_row = layout.row_pages_in(laid.rows.start(r), n, &self.0.alone());
            // A row of one (the cover, a last odd page) sits in the middle.
            let row_w: f32 = in_row.iter().map(|&k| self.width(k, pw)).sum();
            let mut x = (w - row_w) / 2.0;
            for k in in_row {
                let kw = self.width(k, pw);
                pages.push(((x, y, kw, self.height(k, kw)), k));
                x += kw;
            }
        }
        Some((laid.width, pages))
    }

    /// Whether the column is scrolled to its end. It can then go no further down, though
    /// its last row may sit below a row at the top.
    pub(crate) fn at_end(self) -> bool {
        let Some(laid) = self.laid_out() else { return false };
        let (after, stopped) = laid.scroll(1.0);
        stopped && after.top == laid.row && after.offset <= laid.pos().offset
    }

    /// The pages the column needs decoded, the nearest first, each with the width it is
    /// drawn at (a wide page in a column of spreads takes two places).
    pub(crate) fn wanted(self, settings: &Settings) -> Option<Vec<(Entry, f32)>> {
        let laid = self.laid_out()?;
        let (rows, row, pw) = (&laid.rows, laid.row, laid.page_w);
        let (_, n) = self.at()?;
        let layout = self.0.pane.reading.layout.unwrap_or_default();
        let last = laid.on_screen().last().map_or(row, |v| v.0);
        // One ahead while memory comes before speed, as a row would come up
        // empty without it.
        let (behind, ahead) = if settings.save_memory { (0, 1) } else { (crate::strip::BEHIND, crate::strip::AHEAD) };
        let lo = row.saturating_sub(behind);
        let hi = (last + ahead).min(rows.count().saturating_sub(1));
        // The top row, the rest on screen, then ahead; the top row's first page
        // in reading order first of all.
        let alone = self.0.alone();
        let top_pages = layout.row_pages_in(rows.start(row), n, &alone).in_reading_order();
        let pages = top_pages
            .into_iter()
            .chain((row + 1..=hi).chain(lo..row).flat_map(|r| layout.row_pages_in(rows.start(r), n, &alone)))
            .filter_map(|k| Some((self.entry(k)?, self.width(k, pw))));
        Some(pages.collect())
    }
}

/// The rows of a column as they lie in the pane.
pub(crate) struct LaidOut<'a> {
    column: ColumnView<'a>,
    pub(crate) rows: Rows,
    /// The one the top page is in.
    pub(crate) row: usize,
    /// How wide the column is.
    pub(crate) width: f32,
    /// How wide a page is in it.
    pub(crate) page_w: f32,
}

/// Where the column goes, as its top page and how far that is above the top of the pane.
impl LaidOut<'_> {
    fn height(&self, row: usize) -> f32 {
        self.column.row_height(self.rows.start(row), self.page_w)
    }

    fn pane_h(&self) -> f32 {
        self.column.0.pane.view.rect.3
    }

    fn pos(&self) -> Pos {
        Pos { top: self.row, offset: self.column.0.pane.reading.column.scroll }
    }

    fn scroll(&self, dy: f32) -> (Pos, bool) {
        crate::strip::scroll(self.pos(), dy, self.rows.count(), self.pane_h(), |r| self.height(r))
    }

    /// The rows on screen, each with its top and height.
    fn on_screen(&self) -> Vec<(usize, f32, f32)> {
        crate::strip::visible(self.pos(), self.rows.count(), self.pane_h(), |r| self.height(r))
    }

    /// `pos`, but below the last video or book of a folder from there to the row `until`. One of
    /// those at the top would open in place of the column.
    fn below_what_opens(&self, pos: Pos, until: usize) -> (usize, f32) {
        let pages = self.column.0;
        let opens = |&r: &usize| pages.pane.reading.book.is_none() && !pages.is_picture(self.rows.start(r));
        match (pos.top..until).rev().find(opens) {
            Some(r) => (self.rows.start(r + 1), 0.0),
            None => (self.rows.start(pos.top), pos.offset),
        }
    }

    /// Where it is after `dy` more pixels down, and whether it stopped at the top or the end. Its
    /// end may have the item before a short last picture at the top.
    pub(crate) fn scrolled(&self, dy: f32) -> ((usize, f32), bool) {
        let (pos, stopped) = self.scroll(dy);
        (self.below_what_opens(pos, if dy >= 0.0 { self.row } else { 0 }), stopped)
    }

    /// Where its end is.
    pub(crate) fn end(&self) -> (usize, f32) {
        let end = crate::strip::end(self.rows.count(), self.pane_h(), |r| self.height(r));
        self.below_what_opens(end, self.rows.count().saturating_sub(1))
    }

    /// Where it is with pages `page_w` wide, for the page in the middle of the pane to stay there.
    pub(crate) fn resized(&self, page_w: f32) -> (usize, f32) {
        let after = |r| self.column.row_height(self.rows.start(r), page_w);
        let pos = crate::strip::rescale(self.pos(), self.rows.count(), self.pane_h(), |r| self.height(r), after);
        self.below_what_opens(pos, self.row)
    }
}
