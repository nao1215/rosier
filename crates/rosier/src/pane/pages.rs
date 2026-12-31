//! What a pane has on screen of the files, the pages of a book or the pictures
//! of a folder it goes through, as the library knows them.

use rosier_media::book::Together;
use std::collections::BTreeSet;
use std::path::PathBuf;

use super::{BackAt, ColumnView, Compared, Pane};
use crate::entries::EntryIx;
use crate::library::{BookShift, Library};
use rosier_media::media::{Entry, Kind};

/// A pane read together with the library its files are in.
#[derive(Clone, Copy)]
pub(crate) struct Pages<'a> {
    pub(super) pane: &'a Pane,
    pub(super) lib: &'a Library,
}

impl Pane {
    pub(crate) fn pages<'a>(&'a self, lib: &'a Library) -> Pages<'a> {
        Pages { pane: self, lib }
    }
}

/// The pages on screen.
impl<'a> Pages<'a> {
    /// The same pages, scrolled as one column.
    pub(crate) fn column(self) -> ColumnView<'a> {
        ColumnView(self)
    }

    /// Which pages stand alone in book view. In a folder that is anything but a picture
    /// (a video plays, a book opens), in a book the wide pages, those it says stand alone
    /// and those the user set alone.
    pub(crate) fn alone(self) -> impl Fn(usize) -> bool + 'a {
        let p = self.pane;
        let shift = self.shift();
        move |k| match &p.reading.book {
            // One looked at though it is skipped has no page to pair with.
            Some(book) => book.stands_alone(k, shift),
            None => !self.is_picture(k),
        }
    }

    /// Whether item `k` of the list is a picture.
    pub(super) fn is_picture(self, k: usize) -> bool {
        let Self { pane: p, lib } = self;
        p.items.get(k).and_then(|&i| lib.entries().get(i)).is_some_and(|e| e.kind == Kind::Image)
    }

    /// The pages of the book on screen, or the places in the list, in the order they are drawn.
    pub(crate) fn shown(self) -> Together {
        let (at, n) = self.pane.place();
        self.pane.reading.layout.map_or(Together::one(at), |l| l.shown_pages(at, n, &self.alone()))
    }

    /// The pictures shown side by side in book view, and whether right to left. None
    /// outside book view (and for a video).
    pub(crate) fn view(self) -> Option<(Vec<Entry>, bool)> {
        self.view_at(self.pane.place().0)
    }

    /// The pictures of the book view starting at `start` (a page of the book, or a
    /// position in the folder).
    pub(crate) fn view_at(self, start: usize) -> Option<(Vec<Entry>, bool)> {
        let Self { pane: p, lib } = self;
        let entry = |k: usize| match &p.reading.book {
            Some(book) => rosier_media::book::page_entry(&lib.entries()[book.entry], &book.pages()[k]),
            None => lib.entries()[p.items[k]].clone(),
        };
        Some((self.side_by_side(start)?.into_iter().map(entry).collect(), p.reading.layout?.rtl))
    }

    /// Which pages, or positions in the folder, those are.
    pub(crate) fn side_by_side(self, start: usize) -> Option<Together> {
        let p = self.pane;
        let layout = p.reading.layout?;
        // A shuffled folder still stepping at random (not yet put in a
        // random order, see Pane::unshuffled) shows one picture at a time.
        if p.reading.book.is_none() && (p.steps_at_random() || !self.is_picture(start)) {
            return None;
        }
        Some(layout.view_in(start, p.place().1, &self.alone()))
    }

    /// The pictures of a folder read as pages on screen, two side by side or one. None
    /// when it shows something else.
    pub(crate) fn pair_shown(self) -> Option<Vec<PathBuf>> {
        Some(self.pair_versions()?.into_iter().map(|e| e.path).collect())
    }

    /// The same, as the files are now.
    pub(crate) fn pair_versions(self) -> Option<Vec<Entry>> {
        let p = self.pane;
        let pairs = p.reading.book.is_none() && p.reading.layout.is_some_and(|l| !l.vertical);
        (pairs && self.is_picture(p.pos)).then(|| self.view())?.map(|(pages, _)| pages)
    }

    /// Whether the pane is on the first picture of those it shows side by side. A file
    /// new before it moves the pairs along.
    pub(crate) fn starts_a_view(self) -> bool {
        let p = self.pane;
        let pairs =
            p.reading.layout.filter(|l| l.spread && !l.vertical && p.reading.book.is_none() && !p.steps_at_random());
        pairs.is_none_or(|l| l.view_start_in(p.pos, &self.alone()) == p.pos)
    }

    /// Whether the picture shown by itself is in a folder that was set to be read as
    /// pages.
    pub(crate) fn reads_as_pages_after_all(self) -> bool {
        let Self { pane: p, lib } = self;
        let now = p.current().and_then(|i| lib.entries().get(i));
        now.filter(|e| e.kind == Kind::Image && crate::library::kept(e.id))
            .and_then(|e| lib.kept.layout_of(e.path.parent()?))
            .is_some()
            && p.reading.layout.is_none()
            && p.reading.folder_layout.is_none()
            && !self.compared().is_some_and(|c| c.alone)
    }

    /// Whether the pane reads right to left, which is a book view of pictures laid out
    /// right to left, not scrolled vertically.
    ///
    /// Left then goes on to the next page and right back, and the bar's buttons follow.
    pub(crate) fn reads_rtl(self) -> bool {
        let p = self.pane;
        p.reading.layout.is_some_and(|l| l.rtl && !l.vertical)
            && p.play.video.is_none()
            && (p.reading.book.is_some() || self.is_picture(p.pos))
    }

    /// The step that Left (-1) or Right (1) takes.
    pub(crate) fn screen_step(self, toward_right: bool) -> isize {
        match (toward_right, self.reads_rtl()) {
            (true, false) | (false, true) => 1,
            _ => -1,
        }
    }
}

/// What the library keeps of the pane's book.
impl<'a> Pages<'a> {
    /// The pages set alone in the book, if set for this very file.
    pub(crate) fn shift(self) -> Option<&'a BookShift> {
        self.lib.shift_of(self.pane.reading.book.as_ref()?.entry)
    }

    /// Whether the book has a page set alone.
    pub(crate) fn shifted(self) -> bool {
        self.shift().is_some_and(|s| !s.pages.is_empty() || !s.paired.is_empty())
    }

    /// Whether the pages the pane goes through leave out those skipped in its book now.
    pub(crate) fn is_cut_as_set(self) -> bool {
        let skipped = self.shift().map(|s| &s.skipped);
        self.pane.reading.book.as_ref().is_none_or(|b| b.leaves_out(skipped))
    }

    /// Whether the book skips its own page `page`.
    pub(crate) fn skips(self, page: usize) -> bool {
        self.shift().is_some_and(|s| s.skipped.contains(&page))
    }

    /// The bookmarked pages of the book.
    pub(crate) fn bookmarks(self) -> Option<&'a BTreeSet<usize>> {
        self.lib.bookmarks_of(self.pane.reading.book.as_ref()?.entry)
    }

    /// Whether a page on screen is bookmarked.
    pub(crate) fn view_bookmarked(self) -> bool {
        let p = self.pane;
        let Some(marks) = self.bookmarks() else { return false };
        let (Some(book), Some(_)) = (&p.reading.book, p.reading.layout) else { return false };
        self.shown().iter().any(|&k| marks.contains(&book.own_page(k)))
    }

    /// The book's own page numbers (see `OpenBook`) on screen, halves of a wide page each
    /// counted with their side.
    pub(crate) fn own_pages_shown(self) -> Vec<(usize, Option<bool>)> {
        let p = self.pane;
        let Some(book) = &p.reading.book else { return Vec::new() };
        let shown = match p.reading.layout {
            Some(l) => l.shown_pages(p.reading.page.min(book.len().saturating_sub(1)), book.len(), &self.alone()),
            None => Together::one(p.reading.page),
        };
        shown.into_iter().map(|k| (book.own_page(k), book.half(k))).collect()
    }

    /// The line of its table of contents that the book is at, by the last page on screen.
    pub(crate) fn chapter_shown(self) -> Option<usize> {
        let p = self.pane;
        let (book, _) = (p.reading.book.as_ref()?, p.reading.layout?);
        book.chapter_at(book.own_page(self.shown().into_iter().max()?))
    }
}

/// Where the pane is, and the file that what is asked for there goes to.
impl<'a> Pages<'a> {
    /// Where the pane is in its folder ("5 / 15"), or in book view which pages are shown
    /// ("12-13 / 120"). In vertical scroll they are the top row's.
    pub(crate) fn counter(self) -> String {
        let pane = self.pane;
        if let Some(playing) = &pane.play.reel {
            return format!("{} / {}", playing.reel.at() + 1, playing.reel.len());
        }
        let (start, n) = pane.place();
        // Skipped pages keep their numbers.
        let number = |k: usize| pane.reading.book.as_ref().map_or(k, |b| b.place_of(k)) + 1;
        let n = pane.reading.book.as_ref().map_or(n, |b| b.all_pages().len());
        match *self.shown().in_reading_order() {
            [a, b] => format!("{}-{} / {n}", number(a), number(b)),
            _ => format!("{} / {n}", number(start)),
        }
    }

    /// Where the book or the column is, to open it there again.
    pub(crate) fn place_shown(self) -> Option<BackAt> {
        let p = self.pane;
        let path = p.current().and_then(|i| self.lib.path(i))?.to_path_buf();
        let at = if p.reading.book.is_some() { p.reading.book_at() } else { 0.0 };
        let (scroll, end_seen) = (p.reading.column.scroll, p.reading.end_seen);
        Some(BackAt { path, at, ab: None, ab_off: None, tracks: None, scroll, end_seen, sent_back: false })
    }

    /// Where the pane is in its book, to tell whether it moved on. The end of a column is
    /// further than the top of a last page that reaches below the pane.
    pub(crate) fn stands_at(self) -> f64 {
        let p = self.pane;
        let end = p.reading.layout.is_some_and(|l| l.vertical) && self.column().at_end();
        p.reading.book_at() + if end { 0.5 } else { 0.0 }
    }

    /// Whether the last pages of the book, which the pane is at, are on screen, all of
    /// them. One that cannot be read is not.
    pub(crate) fn last_page_shows(self) -> bool {
        let p = self.pane;
        if p.reading.layout.is_some_and(|l| l.vertical) {
            let last = p.reading.book.as_ref().and_then(|b| {
                let page = b.own_pages().get(b.own_page(b.len().checked_sub(1)?))?;
                Some(self.lib.path(b.entry)?.join(page))
            });
            return last.is_some_and(|last| p.reading.column.pages.iter().any(|s| s.path == last));
        }
        p.on_screen() && p.notes.error.is_none() && !p.screen.page_missing
    }

    /// Whether the pane shows its current item, so stars and favorites given there go to
    /// what is seen.
    ///
    /// A column in vertical scroll draws its pages as they come. Otherwise the item's own
    /// picture must have arrived.
    pub(crate) fn mark_ready(self) -> bool {
        let p = self.pane;
        if self.column().at().is_none() {
            return p.on_screen();
        }
        if p.reading.book.is_some() {
            return true;
        }
        // In a column of pictures it is the topmost, which may still be read.
        let path = p.current().and_then(|i| self.lib.path(i));
        self.top_drawn() || path.is_some_and(|path| p.reading.column.failed.contains_key(path))
    }

    /// Whether the page at the top is on screen. In a column it may be read still, or not be
    /// readable.
    pub(crate) fn top_drawn(self) -> bool {
        let column = self.column();
        let Some((top, _)) = column.at() else { return self.mark_ready() };
        let page = column.entry(top);
        page.is_some_and(|page| self.pane.reading.column.pages.iter().any(|s| s.path == page.path))
    }

    /// Those of the pages `shown` that are on screen by now. The rest is read still, or cannot be.
    pub(crate) fn drawn(self) -> Vec<usize> {
        let (p, column) = (self.pane, self.column());
        let mut shown: Vec<usize> = self.shown().into_iter().collect();
        if column.at().is_some() {
            let there = |page: &Entry| p.reading.column.pages.iter().any(|s| s.path == page.path);
            shown.retain(|k| column.entry(*k).is_some_and(|page| there(&page)));
        } else if !p.on_screen() || p.notes.error.is_some() {
            shown.clear();
        } else if p.screen.page_missing {
            // One of two cannot be read.
            shown = if p.screen.first_missing { shown.split_off(1) } else { shown.into_iter().take(1).collect() };
        }
        shown
    }

    /// The file that stars and favorites given in the pane go to, which is the one on
    /// screen.
    ///
    /// None while the item stepped to has not shown yet. A key pressed then would mark a
    /// file not seen.
    pub(crate) fn mark_target(self) -> Option<EntryIx> {
        let p = self.pane;
        // Of a pair whose first picture cannot be read, only the other shows.
        let beside = self.column().at().is_some() && p.reading.layout.is_some_and(|l| l.spread) && !self.top_drawn();
        let seen = p.reading.book.is_some() || !(p.screen.first_missing || beside);
        if self.mark_ready() && seen { p.current() } else { None }
    }

    /// The file that a tag given in the pane goes to. One only looked at takes none.
    pub(crate) fn tag_target(self) -> Option<EntryIx> {
        self.mark_target().filter(|&i| self.lib.entries().get(i).is_some_and(|e| crate::library::kept(e.id)))
    }

    /// The picture that a turn goes to. One being turned is on screen though it loads again, so a
    /// quick second press turns it on.
    pub(crate) fn turn_target(self) -> Option<EntryIx> {
        let p = self.pane;
        let i = p.current().filter(|_| self.turns_here())?;
        (p.on_screen() || p.turning.as_deref() == self.lib.path(i)).then_some(i)
    }

    /// What the pane was opened with from the board, while it is on that file.
    pub(crate) fn compared(self) -> Option<&'a Compared> {
        let p = self.pane;
        let path = self.lib.path(p.current()?)?;
        p.reading.compared.as_ref().filter(|c| c.is_of(path))
    }

    /// Whether the picture can be turned. A video and the pages of a book are not.
    pub(crate) fn turns_here(self) -> bool {
        let p = self.pane;
        p.reading.layout.is_none() && p.play.video.is_none() && self.is_picture(p.pos)
    }
}
