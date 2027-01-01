//! One cell of the split view: a folder (or the favorites) shown one item at
//! a time, as a slideshow or with video playback.

use crate::render_images::Drawable;
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui::ImageId;

use crate::entries::EntryIx;
use crate::prefs::PlayOrder;

mod ahead;
mod changes;
mod column_view;
mod fit;
mod follow;
mod item;
mod list;
mod notes;
mod pages;
mod parts;
mod play;
mod playback;
mod reading;
mod ready;
mod screen;
mod view;
mod volumes;

pub use ahead::Ahead;
use ahead::AheadState;
pub(crate) use column_view::{ColumnView, strip_base, strip_max};
pub use fit::{WHOLE_MAX, fit_rect, full_res_long, visible_part, zoomed};
pub use follow::Starting;
pub use item::Opened;
pub use list::List;
pub use notes::Notes;
pub(crate) use pages::Pages;
pub(crate) use parts::Making;
use parts::{Around, Motion, SentToEnd, Sharp};
pub use parts::{Crisp, StripPage};
pub use play::Play;
#[cfg(test)]
pub use playback::AB_MIN;
pub use playback::{START, drag_ab};
pub use reading::Reading;
pub use ready::BookKey;
pub use screen::Screen;
pub use view::View;
pub use volumes::{book_step, past_series_behind};

/// Why a pane cannot show its file. The reason is a message key, translated
/// when drawn so a change of language reaches it. The file's name is kept for
/// when the file has left the pane's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneError {
    pub reason: &'static str,
    pub name: Option<String>,
}

/// How long a picture takes to fade into the next.
pub const FADE: std::time::Duration = std::time::Duration::from_millis(350);

/// A rectangle: its left, top, width and height.
pub type Rect = (f32, f32, f32, f32);

/// Video speeds the speed keys step through.
pub const SPEEDS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

/// How many decoded pictures a pane keeps ready besides the one on screen,
/// which are the next one, the previous one, and one spare.
const READY_MAX: usize = 3;

/// A decoded picture that can be shown at once.
pub struct Ready {
    pub complete: bool,
    /// The first of the pages side by side could not be read.
    pub first_missing: bool,
    /// The file it shows. None for the pages of a book, and until the file is found in the list.
    pub entry: Option<EntryIx>,
    /// Long side it was decoded at.
    pub long: u32,
    pub image: Drawable,
    /// Its blurred strip for the glass controls.
    pub strip: rosier_media::pixels::Bgra,
    /// The picture's full upright size.
    pub full: (u32, u32),
    /// The first frame of an animation whose other frames are still to be
    /// decoded.
    pub partial: bool,
    /// How it is looked around in, if it says that it is a 360° picture.
    pub sphere: Option<rosier_media::sphere::Mode>,
}

/// Where a pane is in what it goes through. A place further on compares as greater.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub struct Cursor {
    /// The item of its list.
    pub pos: usize,
    /// The page of its book.
    pub page: usize,
    /// How far down that page its column is.
    pub scroll: f32,
}

/// A step of a pane by `delta` items or pages.
#[derive(Clone, Copy)]
pub struct Step {
    pub delta: isize,
    /// The slideshow or a video that ended took it, and not the user.
    pub auto: bool,
}

impl Step {
    pub const AUTO: Self = Self { delta: 1, auto: true };

    pub fn by_hand(delta: isize) -> Self {
        Self { delta, auto: false }
    }
}

/// Whether a step went round the end of the list. It is None where the order of the list tells
/// that. It does not tell for a step from book to book, as volumes go in the order of their names.
pub type Round = Option<bool>;

pub use crate::library::PaneSource;
pub use crate::prefs::{Fit, PanePreferences};
pub use rosier_media::video::MAX_VOLUME;

/// What `rosier_media::tones` worked out for the picture `of`, which is its histogram,
/// and its clipping overlay once asked for (`None` inside when nothing is
/// clipped). Both stay `None` while the work runs.
pub struct Tones {
    pub of: ImageId,
    pub histogram: Option<rosier_media::tones::Histogram>,
    pub mask: Option<Drawable>,
    /// Whether `mask` was worked out (an empty one is `None` too).
    pub masked: bool,
    /// Whether the work for `of` is under way.
    pub busy: bool,
}

/// What shows over a pane for a moment.
#[derive(Clone, Copy)]
pub struct Note {
    pub at: Instant,
    /// A step went round, to the first item (true) or to the last.
    pub round_to_first: Option<bool>,
    /// The item and the page it came up over.
    pub over: (Option<EntryIx>, usize),
}

/// One of the up to four panes of the viewer, with what it goes through and shows.
///
/// Everyone may read its `State`, and only the methods here change it, as they know what goes
/// with each field. There is no way to a `&mut State` from outside.
pub struct Pane {
    state: State,
}

/// What a pane goes through and shows.
pub struct State {
    #[cfg(feature = "devtools")]
    pub trace: crate::optrace::PaneTrace,
    /// It derefs to this, so what a pane goes through can be read directly.
    pub list: List,
    pub play: Play,
    pub screen: Screen,
    /// Bumped whenever the shown item changes, so late results are ignored.
    pub generation: u64,
    pub notes: Notes,
    pub view: View,
    pub ahead: Ahead,
    /// The picture last turned (Ctrl+R) here, which may be turned again while
    /// it loads turned. Kept across loads, so it matches only while that
    /// picture is the item.
    pub turning: Option<std::path::PathBuf>,
    /// What the info panel shows for the item on screen, once read.
    pub info: Option<(EntryIx, rosier_media::camera::Info)>,
    pub reading: Reading,
    /// Whether the item on screen was opened in private mode. It is kept out of
    /// the session and the history until the pane opens another outside it.
    pub opened_private: bool,
    /// Which pane of a split this is. Looked at alone it stands in the first
    /// place, and goes back to its own when there are more again.
    pub place: usize,
    /// The histogram and clipping overlay of `frame`, while the info panel
    /// or the overlay is on (see `Details::refresh_tones`).
    pub tones: Option<Tones>,
    /// The sharp pictures made for those above and the one on screen.
    pub crisps: Vec<Crisp>,
    /// Looking around in a 360° or 180° picture or video.
    pub around: Around,
    /// The full-size picture, for a zoom that needs more than `frame` has.
    pub sharp: Sharp,
    /// The moving part of a motion photo.
    pub motion: Motion,
}

/// A picture of the board that a pane was opened with.
///
/// While the pane is on that file, one page shows alone, however its book or folder
/// is read otherwise, and where it is there is not noted as where the user reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Compared {
    pub path: PathBuf,
    /// Counted from 0 in the book's own pages.
    pub page: Option<usize>,
    /// False once the user chose another layout.
    pub alone: bool,
}

impl Compared {
    /// Whether it is the file at `path`, which may have been renamed in case only.
    pub fn is_of(&self, path: &Path) -> bool {
        self.path.as_os_str().eq_ignore_ascii_case(path.as_os_str())
    }
}

/// A place in a book or a video, to open it at again.
#[derive(Clone)]
pub struct BackAt {
    pub path: PathBuf,
    /// The page, in the book's own numbers (see `OpenBook`) and a half
    /// more for the second half of a wide one, or the second in a video.
    pub at: f64,
    /// The video's A-B loop, its marks while it is off, and its audio and
    /// subtitle track if known.
    pub ab: Option<(f64, f64)>,
    pub ab_off: Option<(f64, f64)>,
    pub tracks: Option<[Option<i64>; 2]>,
    pub scroll: f32,
    pub end_seen: bool,
    /// The user went back from there before it got there.
    pub sent_back: bool,
}

impl BackAt {
    /// Whether the video, at `pos` of `length` seconds, has got there.
    ///
    /// mpv says 0 until it has read the file and gone to where it starts. When
    /// the user went back since, it says the later place until it has gone
    /// back.
    pub fn reached(&self, pos: f64, length: f64) -> bool {
        length > 0.0 && pos + 1.0 >= self.at && (!self.sent_back || pos <= self.at + 3.0)
    }
}

/// A number no pane had before. Requests from a removed pane must never match a
/// new pane in its slot.
fn next_generation() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// To read what the pane goes through.
impl std::ops::Deref for Pane {
    type Target = State;

    fn deref(&self) -> &State {
        &self.state
    }
}

impl std::ops::Deref for State {
    type Target = List;

    fn deref(&self) -> &List {
        &self.list
    }
}

impl Pane {
    pub fn invalidate(&mut self) {
        self.state.generation = next_generation();
    }

    /// The generation to put the waiting video frame up for, once the one
    /// before is drawn (see `Panes::show_waiting_frame`).
    pub fn frame_to_put_up(&self) -> Option<u64> {
        self.screen.next_frame.is_due().then_some(self.generation)
    }

    /// An empty pane, number `place` of a split.
    pub fn at_place(place: usize) -> Self {
        let mut pane = Self::empty();
        pane.state.place = place;
        pane
    }

    pub fn empty() -> Self {
        let state = State {
            #[cfg(feature = "devtools")]
            trace: crate::optrace::PaneTrace::default(),
            list: List::default(),
            play: Play::default(),
            screen: Screen::default(),
            generation: next_generation(),
            notes: Notes::default(),
            view: View::default(),
            ahead: Ahead::default(),
            info: None,
            turning: None,
            reading: Reading::default(),
            tones: None,
            opened_private: false,
            place: 0,
            crisps: Vec::new(),
            around: Around::default(),
            sharp: Sharp::default(),
            motion: Motion::default(),
        };
        Pane { state }
    }

    pub fn preferences(&self) -> PanePreferences {
        PanePreferences {
            order: self.order,
            lock_view: self.view.lock_view,
            fit: self.view.stretched.unwrap_or(self.view.fit),
            muted: self.play.muted,
            interval: self.play.interval,
            volume: self.play.volume,
            speed: self.play.speed,
        }
    }

    /// Takes `preferences` before playback starts. Whether the pane is paused
    /// is up to the session.
    pub fn restore_preferences(&mut self, preferences: PanePreferences) {
        self.state.list.s.order = preferences.order;
        self.state.view.s.lock_view = preferences.lock_view;
        self.state.view.s.fit = preferences.fit;
        self.state.view.s.stretched = None;
        self.state.play.s.muted = preferences.muted;
        self.state.play.s.interval = preferences.interval;
        self.state.play.s.volume = preferences.volume;
        self.state.play.s.speed = preferences.speed;
    }

    /// The settings panes share while they are in sync. Which panes are heard
    /// stays their own, or four videos would sound at once.
    pub fn shared_settings(&self) -> PanePreferences {
        PanePreferences { muted: false, ..self.preferences() }
    }

    /// Takes the settings of another pane, for the video on screen too.
    pub fn take_settings(&mut self, from: PanePreferences) {
        let slides = self.play.interval != from.interval;
        // The fit stays as it is when another setting changed, at actual size too.
        let fits = (self.preferences().fit == from.fit).then_some((self.view.fit, self.view.stretched));
        self.restore_preferences(PanePreferences { muted: self.play.muted, ..from });
        if let Some(fits) = fits {
            (self.state.view.s.fit, self.state.view.s.stretched) = fits;
        }
        if slides {
            self.state.play.s.shown_at = Instant::now();
        }
        if let Some(v) = &self.play.video {
            v.set_volume(self.play.volume);
            v.set_speed(self.play.speed);
            v.set_looping(self.repeats_video());
        }
    }

    /// Whether its video plays over and over. The scene that plays does not, as they are
    /// one video together.
    pub fn repeats_video(&self) -> bool {
        self.order == PlayOrder::RepeatOne && self.play.reel.is_none()
    }

    /// Where the pane is in the file at `path`, which it shows. None while that is still
    /// opening.
    pub fn place_in(&self, path: Option<PathBuf>) -> Option<BackAt> {
        let at = match (&self.reading.book, &self.play.video) {
            (Some(_), _) if self.reading.resumed => Some(self.reading.book_at()),
            (Some(_), _) => None,
            (_, Some(_)) => {
                let (at, length, _) = self.video_status()?;
                let there = length > 0.0 && self.reading.back_at.as_ref().is_none_or(|b| b.reached(at, length));
                // At its very end it would be over as it opens.
                there.then(|| at.min(length - 1.0).max(0.0))
            }
            // A picture may be in a column. A book still opening has no place.
            (None, None) => {
                let picture =
                    path.as_deref().and_then(rosier_media::media::kind_of) == Some(rosier_media::media::Kind::Image);
                (picture && self.reading.back_at.is_none()).then_some(0.0)
            }
        };
        let (path, at) = (path?, at?);
        let picked = |kind| self.play.tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| t.id);
        let tracks = [rosier_media::mpv::TrackKind::Audio, rosier_media::mpv::TrackKind::Sub].map(picked);
        // Until it is back there, those it was to come back with: mpv
        // names the tracks before it picks them.
        let tracks = match &self.reading.back_at {
            Some(back) => back.tracks,
            None => (self.play.video.is_some() && !self.play.tracks.is_empty()).then_some(tracks),
        };
        Some(BackAt {
            path,
            at,
            ab: self.play.ab,
            ab_off: self.play.ab_off,
            tracks,
            scroll: self.reading.column.scroll,
            end_seen: self.reading.end_seen,
            sent_back: false,
        })
    }

    /// Closes what the pane shows, the file at `path`, and notes where it was
    /// in it.
    ///
    /// The list, the settings and the shapes of the pages seen stay. Its images
    /// are taken first (see `take_images`).
    pub fn put_away(&mut self, path: Option<PathBuf>) {
        // Without one it is still opening, and goes where it was to go.
        if let Some(place) = self.place_in(path) {
            if let Some(playing) = &mut self.state.play.s.reel {
                playing.put_away(place.at);
            }
            self.state.reading.s.back_at = Some(place);
        }
        self.forget_item();
    }

    /// Empties the pane. How it shows and plays stays.
    pub fn clear(&mut self) {
        self.drop_every_image();
        self.forget_item();
        self.state.list.s.source = None;
        self.state.reading.s.compared = None;
        self.state.play.s.reel = None;
    }

    /// Puts page (or, in a folder, file) `top` at the top of the column,
    /// scrolled `offset` into it.
    pub fn put_at_top(&mut self, top: usize, offset: f32) {
        if self.reading.book.is_some() {
            self.state.reading.s.page = top;
        } else {
            self.state.list.go_to(top);
        }
        self.state.reading.s.column.scroll = offset;
    }

    /// Notes that End took the column where it is now.
    pub fn note_end(&mut self, private: bool) {
        let at = self.cursor();
        self.state.reading.s.column.sent_to_end = Some(SentToEnd { generation: self.generation, at, private });
    }

    /// Whether the column is still where End took it, and if so whether that was
    /// in private mode.
    pub fn at_end_since(&self) -> Option<bool> {
        let end = self.reading.column.sent_to_end.as_ref()?;
        (end.generation == self.generation && end.at == self.cursor()).then_some(end.private)
    }

    /// Where it is now.
    pub fn cursor(&self) -> Cursor {
        Cursor { pos: self.pos, page: self.reading.page, scroll: self.reading.column.scroll }
    }

    /// Where it is and out of how many. That is in the book on screen, or else
    /// in the list.
    pub fn place(&self) -> (usize, usize) {
        self.reading.book.as_ref().map_or((self.pos, self.items.len()), |b| (self.reading.page, b.len()))
    }

    /// `jump` to a file the user picked. Shuffle remembers the one before, for a step back.
    pub fn jump_by_hand(&mut self, pos: usize) {
        self.state.list.s.queue.go_by_hand(pos, self.shuffled());
        self.begin_at_first_page();
    }

    /// Shows item `pos` (a book from its first page), as a jump by the user.
    /// There is no fade, and shuffle picks the next step anew.
    pub fn jump(&mut self, pos: usize) {
        self.state.list.s.queue.jump(pos);
        self.begin_at_first_page();
    }

    fn begin_at_first_page(&mut self) {
        self.state.reading.s.page = 0;
        self.state.reading.s.resumed = false;
        self.state.list.s.went_back = false;
        self.state.reading.s.auto_step = false;
        self.state.reading.s.column.stopped = false;
    }

    /// Whether what is on screen is the current item, its picture having
    /// arrived (or it plays, or it said it cannot be shown).
    ///
    /// Until then the item before still shows, and stars, favorites and a
    /// slideshow's next step wait for it.
    pub fn on_screen(&self) -> bool {
        self.notes.error.is_some() || (self.screen.frame.is_some() && self.screen.shown_gen == self.generation)
    }

    /// `frame` is of the current item from now on.
    pub fn frame_arrived(&mut self) {
        self.state.screen.s.shown_gen = self.generation;
        (self.state.screen.s.leaving, self.state.screen.s.gray_left) = (None, None);
    }

    /// Whether the slideshow should move on now.
    pub fn slide_due(&self) -> bool {
        self.play.slideshow
            && !self.play.paused
            && self.play.video.is_none()
            && self.current().is_some()
            && self.play.shown_at.elapsed() >= self.play.interval
    }

    /// Takes `items` (entry indices) as the queue, after the library or the
    /// favorites changed. `found` is where the item shown is in it, if still
    /// there, and `unshuffled` the order from before a shuffle that goes with it.
    ///
    /// `moved` says where each file of the list before is in the library now, for
    /// the way shuffle took. An open book follows its entry, or closes when it
    /// went. Returns whether
    /// the item shown went (`had_current`) and the pane moved on to another.
    pub fn replace_items(
        &mut self,
        items: Vec<EntryIx>,
        unshuffled: Option<Vec<EntryIx>>,
        found: Option<usize>,
        had_current: bool,
        moved: impl Fn(EntryIx) -> Option<EntryIx>,
    ) -> bool {
        let pos = found.unwrap_or(self.pos).min(items.len().saturating_sub(1));
        self.state.list.s.queue.replace(items, unshuffled, moved);
        // A page may have been copied in whole since.
        self.state.reading.s.column.failed.clear();
        if let Some(book) = self.state.reading.s.book.as_mut() {
            match found {
                Some(_) => book.entry = self.state.list.s.queue.items[pos],
                None => self.state.reading.s.book = None,
            }
        }
        if found.is_some() {
            self.state.list.s.queue.pos = pos;
            self.state.list.s.queue.upcoming = None;
            false
        } else {
            // The way shuffle took goes on past the one that went.
            let queue = &mut self.state.list.s.queue;
            (queue.pos, queue.upcoming) = (pos, None);
            self.begin_at_first_page();
            had_current
        }
    }
}

/// Columns and rows of the split view for 1, 2 (stacked or side by side) or 4
/// panes.
pub fn layout(split: usize, side_by_side: bool) -> (usize, usize) {
    match (split, side_by_side) {
        (1, _) => (1, 1),
        (2, true) => (2, 1),
        (2, false) => (1, 2),
        _ => (2, 2),
    }
}

/// Whether the video pane `p` plays is still the file entry `i` lists, so where
/// it is in it can be kept for that file.
///
/// When the file was written over (a new export under its name), the old one
/// plays on and its place is not the new file's.
pub(crate) fn plays_listed(lib: &crate::library::Library, p: &Pane, i: EntryIx) -> bool {
    match (&p.play.video_of, lib.entries().get(i)) {
        (Some(was), Some(now)) => was.path == now.path && was.same_version(now),
        _ => true,
    }
}

/// Where `x` falls along a bar starting at `left` and `width` wide, from 0 at
/// its left end to 1 at its right. Outside it, the nearer end.
pub fn fraction_at(x: f32, left: f32, width: f32) -> f32 {
    ((x - left) / width.max(1.0)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
