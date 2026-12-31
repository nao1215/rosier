//! Lays out the pages of a book, one or two at a time.

use super::Says;

/// How a book opens that was never set to another view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirstBook {
    /// Read right to left. What the book itself says comes first.
    pub rtl: bool,
    pub view: FirstView,
}

impl Default for FirstBook {
    fn default() -> Self {
        Self { rtl: true, view: FirstView::Spread }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstView {
    /// One page at a time.
    Single,
    /// Two pages side by side, the cover alone.
    Spread,
    /// The pages one under another.
    Vertical,
}

impl FirstView {
    const ALL: [FirstView; 3] = [FirstView::Single, FirstView::Spread, FirstView::Vertical];

    /// The word in the session file.
    pub fn key(self) -> &'static str {
        match self {
            FirstView::Single => "single",
            FirstView::Spread => "spread",
            FirstView::Vertical => "vertical",
        }
    }

    pub fn from_key(k: &str) -> Option<FirstView> {
        FirstView::ALL.into_iter().find(|v| v.key() == k)
    }
}

/// The rows of a vertical column.
#[derive(Debug, PartialEq, Eq)]
pub enum Rows {
    /// This many, a page in each. A folder's column has as many as it has files, and every
    /// step of a scroll asks for them.
    Each(usize),
    /// Those that start at these pages.
    From(Vec<usize>),
}

/// The pages shown together, which are none, one or two, in the order they are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Together {
    pages: [usize; 2],
    len: usize,
}

impl Together {
    pub const NONE: Self = Self { pages: [0; 2], len: 0 };

    pub fn one(page: usize) -> Self {
        Self { pages: [page, 0], len: 1 }
    }

    pub fn two(first: usize, second: usize) -> Self {
        Self { pages: [first, second], len: 2 }
    }

    /// The same, the earlier page first.
    pub fn in_reading_order(self) -> Self {
        match *self {
            [a, b] => Self::two(a.min(b), a.max(b)),
            _ => self,
        }
    }
}

impl std::ops::Deref for Together {
    type Target = [usize];

    fn deref(&self) -> &[usize] {
        &self.pages[..self.len]
    }
}

impl IntoIterator for Together {
    type Item = usize;
    type IntoIter = std::iter::Take<std::array::IntoIter<usize, 2>>;

    fn into_iter(self) -> Self::IntoIter {
        self.pages.into_iter().take(self.len)
    }
}

/// How a book is laid out in a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Two pages side by side (a spread); the cover stays alone.
    pub spread: bool,
    /// Read right to left, as Japanese manga. In a spread the later page is
    /// then on the left.
    pub rtl: bool,
    /// The pages one under another, scrolled (see `strip`). With `spread` the
    /// rows hold two pages side by side.
    pub vertical: bool,
    /// With `spread`, the first page alone, as a comic's cover ("comic"),
    /// or paired from the first page on ("two pages").
    pub cover: bool,
}

impl Rows {
    pub fn count(&self) -> usize {
        match self {
            Rows::Each(n) => *n,
            Rows::From(starts) => starts.len(),
        }
    }

    /// The first page of row `r`, or 0 past the last row.
    pub fn start(&self, r: usize) -> usize {
        match self {
            Rows::Each(n) => Some(r).filter(|r| r < n),
            Rows::From(starts) => starts.get(r).copied(),
        }
        .unwrap_or(0)
    }

    /// The row that page `page` is in, the last one for a page past the end.
    pub fn holding(&self, page: usize) -> usize {
        match self {
            Rows::Each(n) => page.min(n.saturating_sub(1)),
            Rows::From(starts) => starts.partition_point(|&s| s <= page).saturating_sub(1),
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn to_vec(&self) -> Vec<usize> {
        (0..self.count()).map(|r| self.start(r)).collect()
    }
}

impl Default for Layout {
    fn default() -> Self {
        Layout { spread: true, rtl: true, vertical: false, cover: true }
    }
}

impl Layout {
    /// How a book opens that was never set to another layout, which is as the
    /// settings say (`first`). What the book `says` of its direction and its
    /// cover comes before them.
    pub fn of_book(says: &Says, first: FirstBook) -> Self {
        Layout {
            spread: first.view == FirstView::Spread,
            rtl: says.rtl.unwrap_or(first.rtl),
            vertical: first.view == FirstView::Vertical,
            cover: says.cover.unwrap_or(true),
        }
    }

    /// The layout as the number the database keeps. Bit 3 set means no cover,
    /// because layouts saved before that bit existed kept the cover alone, and
    /// still do.
    pub fn to_bits(self) -> i64 {
        i64::from(self.spread) | i64::from(self.rtl) << 1 | i64::from(self.vertical) << 2 | i64::from(!self.cover) << 3
    }

    pub fn from_bits(v: i64) -> Self {
        Layout { spread: v & 1 != 0, rtl: v & 2 != 0, vertical: v & 4 != 0, cover: v & 8 == 0 }
    }

    /// The first page that starts a pair, which is 1 with the cover alone, else
    /// 0.
    fn first_pair(self) -> usize {
        usize::from(self.cover)
    }

    /// The first page of the view holding page `p`. With the cover alone the
    /// views after it are pages 1-2, 3-4 and so on. Without the cover they are
    /// 0-1, 2-3.
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn view_start(self, p: usize) -> usize {
        self.view_start_in(p, &|_| false)
    }

    /// As `view_start`, with the pages `alone` says stand alone (a video or
    /// a book among a folder's pictures) never paired.
    pub fn view_start_in(self, p: usize, alone: &dyn Fn(usize) -> bool) -> usize {
        self.start_of(self.two(), p, alone)
    }

    /// Whether page `s`, the first of a view or row, has the next beside it
    /// (`two` pages a view or row) among `n`.
    fn pairs(self, two: bool, s: usize, n: usize, alone: &dyn Fn(usize) -> bool) -> bool {
        two && s >= self.first_pair() && s + 1 < n && !alone(s) && !alone(s + 1)
    }

    /// The first page of the view or row holding page `p`.
    ///
    /// Pages pair from the first pair on, each pair after the last, and pairing
    /// starts again after a page that stands alone. A wide page (a spread
    /// scanned as one) thus leaves the pages after it paired as the book prints
    /// them.
    fn start_of(self, two: bool, p: usize, alone: &dyn Fn(usize) -> bool) -> usize {
        let mut s = 0;
        loop {
            let len = if self.pairs(two, s, p + 1, alone) { 2 } else { 1 };
            if s + len > p {
                return s;
            }
            s += len;
        }
    }

    /// The pages of the view starting at `start`, one, or two in a spread (the
    /// cover and a last odd page stay alone).
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn view(self, start: usize, n: usize) -> Vec<usize> {
        self.view_in(start, n, &|_| false).to_vec()
    }

    /// As `view`, with the pages `alone` says stand alone never paired.
    pub fn view_in(self, start: usize, n: usize, alone: &dyn Fn(usize) -> bool) -> Together {
        if start >= n {
            return Together::NONE;
        }
        if self.pairs(self.two(), start, n, alone) { Together::two(start, start + 1) } else { Together::one(start) }
    }

    /// Whether it shows two pages side by side, one spread at a time.
    fn two(self) -> bool {
        self.spread && !self.vertical
    }

    /// The first page of each row of a vertical column of `n` pages. That is
    /// every page, or with `spread` every second one (after the cover, alone).
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn rows(self, n: usize) -> Vec<usize> {
        self.rows_in(n, &|_| false).to_vec()
    }

    /// As `rows`, with the pages `alone` says stand alone in rows of their own.
    pub fn rows_in(self, n: usize, alone: &dyn Fn(usize) -> bool) -> Rows {
        if !self.spread {
            return Rows::Each(n);
        }
        let mut rows = Vec::new();
        let mut s = 0;
        while s < n {
            rows.push(s);
            s += if self.pairs(true, s, n, alone) { 2 } else { 1 };
        }
        Rows::From(rows)
    }

    /// The pages of the column's row starting at `start`, left to right on
    /// screen (the later page on the left when right to left).
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn row_pages(self, start: usize, n: usize) -> Vec<usize> {
        self.row_pages_in(start, n, &|_| false).to_vec()
    }

    /// The pages shown from `start` (the first page of a view), in the order
    /// they are drawn. They are a row of the column in vertical scroll,
    /// otherwise a spread or one page.
    pub fn shown_pages(self, start: usize, n: usize, alone: &dyn Fn(usize) -> bool) -> Together {
        if self.vertical { self.row_pages_in(start, n, alone) } else { self.view_in(start, n, alone) }
    }

    /// As `row_pages`, with the pages `alone` says stand alone never paired.
    pub fn row_pages_in(self, start: usize, n: usize, alone: &dyn Fn(usize) -> bool) -> Together {
        if self.pairs(self.spread, start, n, alone) {
            if self.rtl { Together::two(start + 1, start) } else { Together::two(start, start + 1) }
        } else {
            Together::one(start)
        }
    }

    /// Where the view `delta` views away from the one starting at `start`
    /// starts, or None past either end.
    #[cfg(any(test, feature = "testing"))]
    pub(super) fn step(self, start: usize, delta: isize, n: usize) -> Option<usize> {
        self.step_in(start, delta, n, &|_| false)
    }

    /// As `step`, with the pages `alone` says stand alone never paired.
    pub fn step_in(self, start: usize, delta: isize, n: usize, alone: &dyn Fn(usize) -> bool) -> Option<usize> {
        let mut s = self.view_start_in(start, alone);
        for _ in 0..delta.unsigned_abs() {
            s = if delta > 0 {
                let next = s + self.view_in(s, n, alone).len();
                (next < n).then_some(next)?
            } else {
                (s > 0).then(|| self.view_start_in(s - 1, alone))?
            };
        }
        Some(s)
    }
}
