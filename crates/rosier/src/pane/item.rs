//! What a pane is opened with, where it stands in that, and what it shows of it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use gpui::RenderImage;

use super::{BackAt, Compared, Note, Pane, PaneError, PaneSource, Ready};
use crate::entries::EntryIx;
use crate::library::ListOf;
use crate::open_book::OpenBook;
use rosier_media::book::Layout;
use rosier_media::camera::Info;
use rosier_media::media::{Kind, kind_of};
use rosier_media::pixels::Bgra;

/// The list a pane is opened with. The fields are those of `Pane`.
pub struct Opened {
    pub source: PaneSource,
    pub items: Vec<EntryIx>,
    pub pos: usize,
    pub listed: bool,
    pub given: bool,
    pub opened_from: Option<ListOf>,
    pub private_list: bool,
    pub asked: Option<PathBuf>,
    pub compared: Option<Compared>,
    pub reel: Option<crate::reel::Playing>,
}

impl Pane {
    pub fn open(&mut self, opened: Opened) {
        let Opened { source, items, pos, listed, given, opened_from, private_list, asked, compared, reel } = opened;
        self.state.queue.open(items, pos);
        (self.state.source, self.state.listed, self.state.given) = (Some(source), listed, given);
        (self.state.opened_from, self.state.private_list) = (opened_from, private_list);
        (self.state.asked, self.state.compared, self.state.reel) = (asked, compared, reel);
        self.forget_begun();
        self.jump(pos);
    }

    /// Goes through `items` of `source` again, as in the last session, or of the library's list
    /// `opened_from`.
    pub fn open_again(&mut self, source: PaneSource, items: Vec<EntryIx>, pos: usize, opened_from: Option<ListOf>) {
        self.state.queue.open(items, pos);
        self.state.source = Some(source);
        self.state.listed = opened_from.is_some();
        (self.state.opened_from, self.state.private_list) = (opened_from, false);
    }

    /// Says where its list is from, for `replace_items`.
    pub fn list_is_from(&mut self, source: Option<PaneSource>, listed: bool) {
        (self.state.source, self.state.listed) = (source, listed);
    }

    /// The file it was opened with is in the lists as any other now.
    pub fn no_longer_asked(&mut self) {
        self.state.asked = None;
    }

    /// Plays `scenes` as one video, or the videos of its list one by one.
    pub fn play_scenes(&mut self, scenes: Option<crate::reel::Playing>) {
        self.state.reel = scenes;
    }

    /// Takes over what depends on the file it goes to, at `now`, which is opened in private
    /// mode or not.
    pub fn come_to(&mut self, now: Option<&Path>, private: bool) {
        self.state.gray_left = Some(self.draws_gray());
        // Pictures that are read as pages, several at once, are gray together.
        let picture = |p: &Path| kind_of(p) == Some(Kind::Image);
        let same = |now: &&Path| {
            let together = |of: &Path| self.layout.is_some() && picture(now) && picture(of);
            self.gray.as_deref().is_some_and(|of| *now == of || together(of))
        };
        self.state.gray = now.filter(same).map(Into::into);
        self.state.opened_private = private;
        // The picture turned last is no longer the one to turn again while it loads
        // (see `Rosier::turn_picture`).
        if self.turning.as_deref() != now {
            self.state.turning = None;
        }
    }

    /// Notes whether the item on screen was opened in private mode.
    pub fn seen_in(&mut self, private: bool) {
        self.state.opened_private = private;
    }

    /// `seen_in` for an item that was on screen before.
    pub fn also_seen_in(&mut self, private: bool) {
        self.state.opened_private |= private;
    }

    /// Shows the file at `of` in black and white, or in color again.
    pub fn toggle_gray(&mut self, of: Option<PathBuf>) {
        self.state.gray = if self.gray.is_some() { None } else { of };
    }

    /// Notes that the picture at `path` was turned, which loads again.
    pub fn turned(&mut self, path: PathBuf) {
        self.state.turning = Some(path);
    }

    /// Has the item count as another than the one on screen, though it may be the same file.
    pub fn forget_shown(&mut self) {
        self.state.shown = None;
    }

    pub fn fail(&mut self, error: PaneError) {
        self.state.error = Some(error);
    }

    pub fn clear_error(&mut self) {
        self.state.error = None;
    }

    /// Shows its item for its whole time from now on.
    pub fn count_slide_anew(&mut self) {
        self.count_slide_from(Instant::now());
    }

    pub fn count_slide_from(&mut self, now: Instant) {
        self.state.shown_at = now;
    }

    /// Puts the decoded picture `r` on screen. Returns the one before.
    pub fn put_up(&mut self, r: Ready) -> Option<Arc<RenderImage>> {
        self.state.shown = r.entry;
        self.state.around.told = r.sphere.or(self.around.told);
        (self.state.decoded_long, self.state.frame_long) = (r.long, r.long);
        (self.state.full, self.state.partial) = (r.full, r.partial);
        (self.state.first_missing, self.state.page_missing) = (r.first_missing, !r.complete);
        self.state.glass_src = Some(r.strip);
        self.count_slide_anew();
        self.state.fades_gray = self.draws_gray();
        self.frame_arrived();
        self.state.frame.replace(r.image)
    }

    /// Puts the page of the column at `path` under the glass controls, and the picture before
    /// it in `gone`. Returns whether they differ.
    pub fn put_up_page(&mut self, path: &Path, gone: &mut Vec<Arc<RenderImage>>) -> bool {
        let Some(page) = self.state.column.pages.iter().find(|s| s.path == path) else { return false };
        self.state.gray_left = None;
        if self.state.frame.as_ref().is_some_and(|f| Arc::ptr_eq(f, &page.image)) {
            return false;
        }
        self.state.glass_src = Some(page.glass.clone());
        self.state.full = page.full;
        gone.extend(self.state.frame.replace(page.image.clone()));
        true
    }

    /// Takes the blurred strip of a new frame.
    pub fn take_strip(&mut self, strip: Bgra) {
        self.state.glass_src = Some(strip);
    }

    pub fn tell(&mut self, of: EntryIx, info: Info) {
        self.state.info = Some((of, info));
    }

    /// Has the info panel's details read again.
    pub fn forget_info(&mut self) {
        self.state.info = None;
    }

    /// Puts a note up over what is on screen.
    pub fn put_note(&mut self, at: Instant, round_to_first: Option<bool>) {
        self.state.note = Some(Note { at, round_to_first, over: (self.current(), self.page) });
    }

    pub fn end_note(&mut self) {
        self.state.note = None;
    }

    /// Has the note that is up say `text`.
    pub fn say(&mut self, text: String) {
        self.state.key_note = self.note.map(|note| (note.at, text));
    }

    pub fn read_as(&mut self, layout: Option<Layout>) {
        self.state.layout = layout;
    }

    /// Sets how it reads folders, across folders too.
    pub fn read_folders_as(&mut self, layout: Option<Layout>) {
        self.state.folder_layout = layout;
    }

    pub fn show_pages_of(&mut self, book: OpenBook) {
        self.state.book = Some(book);
    }

    /// See `OpenBook::cut`. It stays on the book's own page `at`, unless it is to open at
    /// its end.
    pub fn cut_book(&mut self, halves: bool, rtl: bool, skipped: &BTreeSet<usize>, at: usize) {
        let Some(book) = &mut self.state.book else { return };
        book.cut(halves, rtl, skipped);
        if self.state.page != usize::MAX {
            self.state.page = book.shown_page(at);
        }
    }

    /// Goes to where the book just entered is to open, once.
    ///
    /// That is the page `asked` for, or where the pane was in it, or for one entered at its
    /// start the place `left` says that reading stopped at.
    pub fn enter_book(&mut self, asked: Option<usize>, left: impl FnOnce() -> Option<f64>) {
        if self.resumed {
            return;
        }
        if let Some(page) = asked {
            self.stand_at(self.shown_page(page), 0.0);
            self.state.end_seen = true;
            // Opened again, it is where the user went from there.
            self.state.compared.iter_mut().for_each(|c| c.page = None);
        } else if let Some(back) = self.state.back_at.take() {
            self.stand_at(self.page_back_at(back.at), back.scroll);
            self.state.end_seen = back.end_seen;
        } else if self.page == 0
            && let Some(at) = left().filter(|&at| at < self.orig_count() as f64)
        {
            self.stand_at(self.page_back_at(at), 0.0);
            self.state.end_seen = false;
        } else {
            self.state.end_seen = self.page != 0;
        }
        self.state.resumed = true;
    }

    /// Closes the book, to have it opened again at `place` if there is one.
    pub fn open_book_again(&mut self, place: Option<BackAt>) {
        self.close_book();
        if place.is_some() {
            self.state.back_at = place;
            self.state.page = 0;
        }
    }

    /// Sets where it goes once its file is open.
    pub fn come_back_to(&mut self, place: Option<BackAt>) {
        self.state.back_at = place;
    }

    pub fn turn_to(&mut self, page: usize) {
        self.state.page = page;
    }

    /// `turn_to` for a place noted in the book (see `BackAt`).
    pub fn turn_back_to(&mut self, at: f64) {
        self.state.page = self.page_back_at(at);
    }

    /// `turn_to`, `scroll` into the page in a column.
    pub fn stand_at(&mut self, page: usize, scroll: f32) {
        (self.state.page, self.state.column.scroll) = (page, scroll);
    }

    /// Goes to `to`, a place as `place` gives it.
    pub fn go_to_place(&mut self, to: usize) {
        if self.book.is_some() {
            self.state.page = to;
        } else {
            self.state.queue.go_by_hand(to, self.shuffled());
            self.state.page = 0;
        }
    }

    /// Goes to `pos`, and notes whether that was round the end of the list.
    pub fn go_round_to(&mut self, pos: usize, round: bool) {
        self.go_to(pos);
        self.state.went_round = Some(round);
    }

    /// Begins a step, by the slideshow if that was said just before.
    pub fn begin_step(&mut self) {
        self.state.auto_step = std::mem::take(&mut self.state.auto_step_next);
        self.state.column.go_on();
    }

    /// `begin_step` for one of `delta` items.
    pub fn begin_step_by(&mut self, delta: isize) {
        self.begin_step();
        self.state.went_back = delta < 0;
    }

    /// Says whether the step to come is the slideshow's.
    pub fn next_step_is_auto(&mut self, auto: bool) {
        self.state.auto_step_next = auto;
    }

    /// Stops after the last item, at `pos`, instead of going round. In a book it goes `back`.
    pub fn stop_at_end(&mut self, pos: usize, (page, scroll): (usize, f32), back: Option<BackAt>) {
        self.go_to(pos);
        self.stand_at(page, scroll);
        self.state.paused = true;
        if back.is_some() {
            self.state.back_at = back;
            self.state.resumed = false;
        }
    }

    /// Has the same item, loaded again, be seen in the mode and the colors it was.
    pub fn look_as_before(&mut self, private: bool, gray: Option<PathBuf>) {
        (self.state.opened_private, self.state.gray) = (private, gray);
    }

    /// Standing at the end of the book does not make it a finished one.
    pub fn end_was_seen(&mut self) {
        self.state.end_seen = true;
    }

    /// Notes whether it is still at the end. Returns whether that end was seen before.
    pub fn stays_at_end(&mut self, at_end: bool) -> bool {
        self.state.end_seen &= at_end;
        self.end_seen
    }
}
