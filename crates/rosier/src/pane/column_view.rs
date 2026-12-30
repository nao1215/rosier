//! The pages of a pane in vertical scroll, one under another, and where each
//! of them is (`strip` has the geometry).

use std::sync::Arc;

use gpui::RenderImage;

use super::Pages;
use crate::prefs::Settings;
use rosier_media::book::{Layout, Rows};
use rosier_media::media::{Entry, Kind};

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

impl ColumnView<'_> {
    /// The top page of the column and how many pages it has, when the pane scrolls its
    /// book vertically.
    pub(crate) fn at(self) -> Option<(usize, usize)> {
        let Pages { pane: p, lib } = self.0;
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

    /// Page `k` of the column.
    pub(crate) fn entry(self, k: usize) -> Option<Entry> {
        let Pages { pane: p, lib } = self.0;
        match &p.book {
            Some(b) => Some(rosier_media::book::page_entry(&lib.entries()[b.entry], b.pages().get(k)?)),
            None => lib.entries().get(*p.items.get(k)?).cloned(),
        }
    }

    /// How many times its usual width the column is wide.
    pub(crate) fn scale(self) -> f32 {
        let Pages { pane: p, lib } = self.0;
        match &p.column.scale {
            Some((book, s)) if book.as_deref() == p.book.as_ref().and_then(|b| lib.path(b.entry)) => *s,
            _ => 1.0,
        }
    }

    /// The last of the column's rows `among` that is no picture but a video or a book of
    /// the folder, which opens in place of the column once it is at the top.
    pub(crate) fn last_that_opens(self, rows: &Rows, among: std::ops::Range<usize>) -> Option<usize> {
        among.rev().find(|&r| self.0.pane.book.is_none() && !self.is_picture(rows.start(r)))
    }

    /// Whether item `k` of the pane is a picture.
    fn is_picture(self, k: usize) -> bool {
        let Pages { pane: p, lib } = self.0;
        let item = p.items.get(k).and_then(|&i| lib.entries().get(i));
        item.is_some_and(|e| e.kind == Kind::Image)
    }

    /// The height of page `k` when it is `pw` wide, as decoded, or a common page's until
    /// it is.
    pub(crate) fn height(self, k: usize, pw: f32) -> f32 {
        let aspect =
            self.entry(k).and_then(|e| self.0.pane.column.aspects.get(&e.path).copied()).unwrap_or(crate::strip::GUESS);
        pw * aspect
    }

    /// The width of page `k`, a page being `pw` wide. A wide page in a column of spreads
    /// takes the row's two places.
    pub(crate) fn width(self, k: usize, pw: f32) -> f32 {
        let p = self.0.pane;
        let two = p.layout.is_some_and(|l| l.spread) && p.book.as_ref().is_some_and(|b| b.is_wide(k));
        if two { pw * 2.0 } else { pw }
    }

    /// The height of the row starting at page `start`, which is that of its tallest page.
    pub(crate) fn row_height(self, start: usize, pw: f32) -> f32 {
        let (layout, n) = (self.0.pane.layout.unwrap_or_default(), self.at().map_or(0, |s| s.1));
        layout
            .row_pages_in(start, n, &self.0.alone())
            .into_iter()
            .map(|k| self.height(k, self.width(k, pw)))
            .fold(0.0, f32::max)
    }

    /// The rows of the column (their first pages), the row the top page is in, the
    /// column's width and a page's width in it.
    pub(crate) fn rows(self) -> Option<(Rows, usize, f32, f32)> {
        let (top, n) = self.at()?;
        let p = self.0.pane;
        let layout = p.layout?;
        let (_, _, w, h) = p.rect;
        let rows = layout.rows_in(n, &self.0.alone());
        let row = rows.holding(top);
        let (cw, pw) = strip_base(layout, w, h);
        let s = self.scale().clamp(crate::strip::MIN_SCALE, strip_max(w, cw));
        Some((rows, row, cw * s, pw * s))
    }

    /// The column's width, and the pages shown in it, with where each sits, how big, and
    /// the picture once decoded.
    pub(crate) fn visible(self) -> Option<(f32, Vec<StripShown>)> {
        let (cw, pages) = self.pages()?;
        let strip = &self.0.pane.column.pages;
        let image = |k| {
            let e = self.entry(k)?;
            strip.iter().find(|s| s.path == e.path).map(|s| s.image.clone())
        };
        Some((cw, pages.into_iter().map(|((x, y, w, h), k)| (x, y, w, h, image(k))).collect()))
    }

    /// Where the pages of the column are now, with their numbers, and the column's width.
    pub(crate) fn pages(self) -> Option<(f32, Vec<PlacedPage>)> {
        let (rows, row, cw, pw) = self.rows()?;
        let (_, n) = self.at()?;
        let p = self.0.pane;
        let layout = p.layout?;
        let (_, _, w, h) = p.rect;
        let pos = crate::strip::Pos { top: row, offset: p.column.scroll };
        let shown = crate::strip::visible(pos, rows.count(), h, |r| self.row_height(rows.start(r), pw));
        let mut pages = Vec::new();
        for (r, y, _) in shown {
            let in_row = layout.row_pages_in(rows.start(r), n, &self.0.alone());
            // A row of one (the cover, a last odd page) sits in the middle.
            let row_w: f32 = in_row.iter().map(|&k| self.width(k, pw)).sum();
            let mut x = (w - row_w) / 2.0;
            for k in in_row {
                let kw = self.width(k, pw);
                pages.push(((x, y, kw, self.height(k, kw)), k));
                x += kw;
            }
        }
        Some((cw, pages))
    }

    /// Whether the column is scrolled to its end. It can then go no further down, though
    /// its last row may sit below a row at the top.
    pub(crate) fn at_end(self) -> bool {
        let Some((rows, row, _, pw)) = self.rows() else { return false };
        let p = self.0.pane;
        let pos = crate::strip::Pos { top: row, offset: p.column.scroll };
        let (after, stopped) =
            crate::strip::scroll(pos, 1.0, rows.count(), p.rect.3, |r| self.row_height(rows.start(r), pw));
        stopped && after.top == pos.top && after.offset <= pos.offset
    }

    /// The pages the column needs decoded, the nearest first, each with the width it is
    /// drawn at (a wide page in a column of spreads takes two places).
    pub(crate) fn wanted(self, settings: &Settings) -> Option<Vec<(Entry, f32)>> {
        let (rows, row, _, pw) = self.rows()?;
        let (_, n) = self.at()?;
        let p = self.0.pane;
        let layout = p.layout.unwrap_or_default();
        let h = p.rect.3;
        let pos = crate::strip::Pos { top: row, offset: p.column.scroll };
        let last = crate::strip::visible(pos, rows.count(), h, |r| self.row_height(rows.start(r), pw))
            .last()
            .map_or(row, |v| v.0);
        // One ahead while memory comes before speed, as a row would come up
        // empty without it.
        let (behind, ahead) = if settings.save_memory { (0, 1) } else { (crate::strip::BEHIND, crate::strip::AHEAD) };
        let lo = row.saturating_sub(behind);
        let hi = (last + ahead).min(rows.count().saturating_sub(1));
        // The top row, the rest on screen, then ahead; the top row's first page
        // in reading order first of all.
        let alone = self.0.alone();
        let mut top_pages = layout.row_pages_in(rows.start(row), n, &alone);
        top_pages.sort_unstable();
        let pages = top_pages
            .into_iter()
            .chain((row + 1..=hi).chain(lo..row).flat_map(|r| layout.row_pages_in(rows.start(r), n, &alone)))
            .filter_map(|k| Some((self.entry(k)?, self.width(k, pw))));
        Some(pages.collect())
    }
}
