//! Where the panes are in their videos and books, which is kept to go on from there.

use crate::app::now_secs;
use crate::entries::EntryIx;
use crate::library::Library;

impl crate::viewer::panes::Panes {
    /// Has no pane note its place in file `i` until it moved on from there, as the file is on
    /// Continue watching no more. Returns where a book was.
    pub(crate) fn leaves_continue(&mut self, lib: &Library, i: EntryIx) -> Option<f64> {
        for p in self.list.iter_mut().filter(|p| p.current() == Some(i)) {
            p.quiet_here();
        }
        let book = self.list.iter().position(|p| p.reading.book.as_ref().is_some_and(|b| b.entry == i));
        let at = book.map(|ix| self.list[ix].pages(lib).stands_at());
        for aside in self.set_aside.values_mut() {
            aside.dropped(i);
        }
        at
    }

    /// Has the panes with file `i` not mark it finished again until another part of it is seen.
    pub(crate) fn end_of_file_was_seen(&mut self, i: EntryIx) {
        for p in self.list.iter_mut().filter(|p| p.is_of(i)) {
            p.reading_mut().end_was_seen();
        }
    }
}

impl crate::viewer::panes::Panes {
    /// Takes note of where each video is now, as the next tick would. For
    /// leaving the player, quitting or the save on the timer, which cannot wait
    /// for that tick.
    pub(crate) fn note_video_places(&mut self, lib: &mut Library, record: &mut crate::record::Record) {
        if record.private().on() {
            return;
        }
        let now = now_secs();
        for ix in 0..self.list.len() {
            self.note_video_place(lib, record, ix, now);
        }
        self.note_book_pages(lib, record, now);
    }

    /// Takes note of where the video in pane `ix` is now.
    pub(crate) fn note_video_place(
        &mut self,
        lib: &mut Library,
        record: &mut crate::record::Record,
        ix: usize,
        now: i64,
    ) {
        let Some(p) = self.list.get_mut(ix).filter(|_| !record.private().on()) else { return };
        let Some((pos, dur, _)) = p.play.video.as_ref().map(|v| v.status()) else { return };
        record.note_video(lib, p, (pos, dur), now);
    }

    /// Takes note of the page each open book is at, to open it there next time.
    /// Returns whether anything changed, which the library's tiles may show.
    ///
    /// A book counts only once its remembered page was applied, so that page is
    /// not lost before it shows.
    pub(crate) fn note_book_pages(&mut self, lib: &mut Library, record: &mut crate::record::Record, now: i64) -> bool {
        if record.private().on() {
            return false;
        }
        let mut noted = false;
        for ix in 0..self.list.len() {
            let p = &self.list[ix];
            let (Some(book), Some(l)) = (&p.reading.book, p.reading.layout) else { continue };
            if !p.reading.resumed || p.opened_private || self.pages(lib, ix).and_then(|p| p.compared()).is_some() {
                continue;
            }
            let (b, n, page) = (book.entry, book.len(), p.reading.page);
            // In vertical scroll a book is read through when its column is
            // scrolled to the end: that can leave a row before the last at
            // the top, and a last page several screens tall at the top is
            // not read yet. In the book's own page numbers (see
            // OpenBook). Otherwise it is decided on the pages shown:
            // on the first half of a wide last page, the book's last page is
            // not read yet though it is the page shown.
            let read = if l.vertical {
                self.pages(lib, ix).is_some_and(|p| p.column().at_end())
            } else {
                page >= l.view_start_in(n.saturating_sub(1), &self.list[ix].pages(lib).alone())
            };
            let (at, n, stands) = (p.reading.book_at(), p.reading.orig_count(), self.list[ix].pages(lib).stands_at());
            if record.still_dropped(lib.entries().get(b).map(|e| e.id), stands, 0.5) {
                continue;
            }
            let seen = self.list[ix].reading_mut().stays_at_end(read);
            // Stepped back into from the next book, or opened there, it was not read to here.
            if read && seen {
                continue;
            }
            let finished = read && self.list[ix].pages(lib).last_page_shows();
            if self.list[ix].reading_mut().noted_mut().page.replace((at, read, finished)) == Some((at, read, finished))
            {
                continue;
            }
            if let Some(place) = lib.record_in_book(b, at, n, read, finished, now) {
                record.note(place);
                noted = true;
            }
        }
        noted
    }
}
