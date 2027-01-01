//! What a pane is opened with, where it stands in that, and what it shows of it.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::{BackAt, Compared, Cursor, Note, Pane, PaneSource, Ready, Step};
use crate::entries::EntryIx;
use crate::library::ListOf;
use rosier_media::camera::Info;
use rosier_media::media::{Kind, kind_of};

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
        self.state.list.s.queue.open(items, pos);
        (self.state.list.s.source, self.state.list.s.listed, self.state.list.s.given) = (Some(source), listed, given);
        (self.state.list.s.opened_from, self.state.list.s.private_list) = (opened_from, private_list);
        (self.state.list.s.asked, self.state.reading.s.compared, self.state.play.s.reel) = (asked, compared, reel);
        self.state.reading.forget_begun();
        // Opened, not stepped to: a step that loaded nothing (Home on the first) is over.
        self.state.reading.take_step();
        self.jump(pos);
    }

    /// Lets go of what it showed when it was left, as it goes to another file unseen: that could
    /// be a picture not to be seen again, and a video would show it until its first frame.
    pub fn let_go_of_what_it_showed(&mut self, next: Option<EntryIx>) {
        if self.screen.shown != next {
            self.state.screen.let_go_of_pictures();
        }
    }

    /// Takes over what depends on the file it goes to, at `now`, which is opened in private
    /// mode or not.
    pub(super) fn come_to(&mut self, now: Option<&Path>, private: bool) {
        self.state.screen.s.gray_left = Some(self.screen.draws_gray());
        // Pictures that are read as pages, several at once, are gray together.
        let picture = |p: &Path| kind_of(p) == Some(Kind::Image);
        let same = |now: &&Path| {
            let together = |of: &Path| self.reading.layout.is_some() && picture(now) && picture(of);
            self.screen.gray.as_deref().is_some_and(|of| *now == of || together(of))
        };
        self.state.screen.s.gray = now.filter(same).map(Into::into);
        self.state.opened_private = private;
        // The picture turned last is no longer the one to turn again while it loads
        // (see `Marker::turn`).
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

    /// Notes that the picture at `path` was turned, which loads again.
    pub fn turned(&mut self, path: PathBuf) {
        self.state.turning = Some(path);
    }

    /// Puts the decoded picture `r` on screen. The one before fades out over it with `fades`, and
    /// one that was still fading is let go.
    pub fn put_up(&mut self, r: Ready, fades: bool) {
        self.state.screen.s.shown = r.entry;
        self.state.around.told = r.sphere.or(self.around.told);
        (self.state.screen.s.decoded_long, self.state.screen.s.frame_long) = (r.long, r.long);
        (self.state.view.s.full, self.state.screen.s.partial) = (r.full, r.partial);
        (self.state.screen.s.first_missing, self.state.screen.s.page_missing) = (r.first_missing, !r.complete);
        self.state.screen.s.glass_src = Some(r.strip);
        self.state.play.count_slide_anew();
        self.state.screen.s.fades_gray = self.screen.draws_gray();
        self.frame_arrived();
        let old = self.state.screen.s.frame.replace(r.image);
        self.state.screen.s.fade_from = old.filter(|_| fades).map(|old| (old, Instant::now()));
    }

    /// Puts the page of the column at `path` under the glass controls. Returns whether another
    /// picture was there.
    pub fn put_up_page(&mut self, path: &Path) -> bool {
        let Some(page) = self.state.reading.s.column.pages.iter().find(|s| s.path == path) else { return false };
        self.state.screen.s.gray_left = None;
        if self.state.screen.s.frame.as_ref().is_some_and(|f| f.id == page.image.id) {
            return false;
        }
        self.state.screen.s.glass_src = Some(page.glass.clone());
        self.state.view.s.full = page.full;
        self.state.screen.s.frame = Some(page.image.clone());
        true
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
        self.state.notes.s.note = Some(Note { at, round_to_first, over: (self.current(), self.reading.page) });
    }

    /// Goes to `to`, a place as `place` gives it.
    pub fn go_to_place(&mut self, to: usize) {
        if self.reading.book.is_some() {
            self.state.reading.s.page = to;
        } else {
            self.state.list.s.queue.go_by_hand(to, self.shuffled());
            self.state.reading.s.page = 0;
        }
    }

    pub fn begin_step(&mut self, step: Step) {
        self.state.reading.begin_step(step.auto);
        self.state.list.s.went_back = step.delta < 0;
    }

    /// Stops after the last item, where it was `at`, instead of going round. In a book it goes
    /// `back`.
    pub fn stop_at_end(&mut self, at: Cursor, back: Option<BackAt>) {
        self.state.list.go_to(at.pos);
        self.state.reading.stand_at(at.page, at.scroll);
        self.state.play.s.paused = true;
        if back.is_some() {
            self.state.reading.s.back_at = back;
            self.state.reading.s.resumed = false;
        }
    }

    /// Has the same item, loaded again, be seen in the mode and the colors it was.
    pub fn look_as_before(&mut self, private: bool, gray: Option<PathBuf>) {
        (self.state.opened_private, self.state.screen.s.gray) = (private, gray);
    }
}
