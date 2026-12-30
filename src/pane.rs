//! One cell of the split view: a folder (or the favorites) shown one item at
//! a time, as a slideshow or with video playback.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::RenderImage;

use crate::prefs::PlayOrder;
use crate::queue::{Queue, Rng};
use crate::video::Video;

mod fit;
mod parts;
mod playback;
mod ready;
mod volumes;

pub use fit::{WHOLE_MAX, fit_rect, full_res_long, visible_part, zoomed};
pub use parts::StripPage;
use parts::{Around, Column, Motion, NextFrame, Noted, SeekPreview, SentToEnd, Sharp};
#[cfg(test)]
pub use playback::AB_MIN;
pub use playback::drag_ab;
pub use ready::BookKey;
pub use volumes::{book_step, past_series_behind};

/// Why a pane cannot show its file. The reason is a message key, translated
/// when drawn so a change of language reaches it. The file's name is kept for
/// when the file has left the pane's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneError {
    pub reason: &'static str,
    pub name: Option<String>,
}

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
    /// Entry index.
    pub entry: usize,
    /// Long side it was decoded at.
    pub long: u32,
    pub image: Arc<RenderImage>,
    /// Its blurred strip for the glass controls.
    pub strip: crate::pixels::Bgra,
    /// The picture's full upright size.
    pub full: (u32, u32),
    /// The first frame of an animation whose other frames are still to be
    /// decoded.
    pub partial: bool,
    /// How it is looked around in, if it says that it is a 360° picture.
    pub sphere: Option<crate::sphere::Mode>,
}

pub use crate::library::PaneSource;
pub use crate::prefs::{Fit, MAX_VOLUME, PanePreferences};

/// What `crate::tones` worked out for the picture `of`, which is its histogram,
/// and its clipping overlay once asked for (`None` inside when nothing is
/// clipped). Both stay `None` while the work runs.
pub struct Tones {
    pub of: std::sync::Weak<RenderImage>,
    pub histogram: Option<crate::tones::Histogram>,
    pub mask: Option<Arc<RenderImage>>,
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
    pub over: (Option<usize>, usize),
}

/// One of the up to four panes of the viewer, with what it goes through and shows.
pub struct Pane {
    #[cfg(feature = "devtools")]
    pub trace: crate::optrace::PaneTrace,
    pub source: Option<PaneSource>,
    /// What it goes through and where it is, for the methods here to change.
    /// Others read it through the pane (`items`, `pos` and so on).
    queue: Queue,
    /// Whether `items` is the library's list it was opened from (across
    /// folders) rather than that of `source`. It takes in what is new to that
    /// list for as long as the library lists the same.
    pub listed: bool,
    /// The list is of files given together from outside, which no other joins.
    pub given: bool,
    /// Which files the list it was opened from shows.
    pub only: crate::library::Only,
    /// The item loaded last, as it was then.
    begun: Option<crate::media::Entry>,
    /// The hidden file it was opened with, which the list of its folder leaves out.
    pub asked: Option<PathBuf>,
    pub slideshow: bool,
    pub order: PlayOrder,
    /// Zoom and pan carry over to the next picture (Z), to compare the
    /// same spot across a series.
    pub lock_view: bool,
    /// What shows in black and white, which ends when another takes its place.
    pub gray: Option<std::path::PathBuf>,
    /// While `frame` is still of the item before, whether that was in black and white.
    pub gray_left: Option<bool>,
    /// Whether the picture that fades out is.
    pub fades_gray: bool,
    /// How the picture fills the pane before zoom (the fit menu).
    pub fit: Fit,
    /// The fit chosen (`Fit::Stretch`) while the picture shows at actual size
    /// instead. A zoom keeps the shape the fit gives it.
    pub stretched: Option<Fit>,
    /// The current item is the one of a pair that could not be read, so it is not
    /// what is seen.
    pub first_missing: bool,
    /// One of the pages of the book side by side could not be read.
    pub page_missing: bool,
    /// The user muted this pane's sound (every pane plays its own).
    pub muted: bool,
    pub interval: Duration,
    /// Paused by the user (slideshow timer, video and animation all stop).
    pub paused: bool,
    /// What is on screen, a decoded image or the latest video frame.
    pub frame: Option<Arc<RenderImage>>,
    /// The part of the blurred strip under the glass controls, ready to draw.
    pub glass: Option<Arc<RenderImage>>,
    /// Latest blurred bottom strip of `frame` (small, CPU side).
    pub glass_src: Option<crate::pixels::Bgra>,
    pub video: Option<Video>,
    /// The file `video` plays, as it was when opened. When the file is written
    /// over (a new export under its name), the old one plays on, but where it
    /// is in it is not the new file's.
    pub video_of: Option<crate::media::Entry>,
    /// How much of that file there was then and a hash of its end, for one still
    /// being written.
    pub video_tail: Option<crate::media::Tail>,
    /// Playback position and duration in seconds, polled from mpv.
    pub time: (f64, f64),
    /// 0..=100.
    pub volume: f64,
    /// Video playback speed (1 = normal), kept for the next video too.
    pub speed: f64,
    /// The A-B loop playing, as its start and end in seconds.
    pub ab: Option<(f64, f64)>,
    /// Its marks while the loop is off, for A-B to start it between them again.
    pub ab_off: Option<(f64, f64)>,
    /// Bumped whenever the shown item changes, so late results are ignored.
    pub generation: u64,
    /// The generation whose picture is on screen. Until it equals `generation`,
    /// the last item's picture still shows (see `on_screen`).
    pub shown_gen: u64,
    pub shown_at: Instant,
    /// The note up now, if one is.
    pub note: Option<Note>,
    /// What a key just did (a video's speed, volume, track or chapter),
    /// shown in the note's place while the note from the same moment is.
    pub key_note: Option<(Instant, String)>,
    pub error: Option<PaneError>,
    /// Size of the media area in physical pixels at the last layout.
    pub px_size: (u32, u32),
    /// Zoom over the fitted size (1 = fit). `pan` is how far the picture is
    /// moved, in logical pixels.
    pub zoom: f32,
    pub pan: (f32, f32),
    /// Last pointer position while dragging to pan.
    pub drag: Option<(f32, f32)>,
    /// Pane rectangle in window coordinates at the last layout.
    pub rect: (f32, f32, f32, f32),
    /// Whether the viewer was drawn with it. Until then `rect` and `px_size` are as foreseen.
    pub laid_out: bool,
    /// Long side the current image was decoded at, or is being decoded at
    /// again, to know when zooming in needs a sharper decode.
    pub decoded_long: u32,
    /// Long side `frame` was decoded at.
    pub frame_long: u32,
    /// Whether `frame` is only the first frame of an animation, whose rest is
    /// being decoded (see `Rosier::show_ready`).
    pub partial: bool,
    /// Entry of the picture in `frame` (None for video frames).
    pub shown: Option<usize>,
    /// Full upright size of the picture on screen, for actual size.
    pub full: (u32, u32),
    /// Pictures decoded ahead (and the last one shown), oldest first.
    pub ready: Vec<Ready>,
    /// The last step went back, so the next one likely does too.
    pub went_back: bool,
    /// Audio and subtitle tracks of the playing video.
    pub tracks: Vec<crate::mpv::Track>,
    /// Chapter start times of the playing video, in seconds.
    pub chapters: Vec<f64>,
    /// The picture shown before, and since when it fades out.
    pub fade_from: Option<(Arc<RenderImage>, Instant)>,
    /// Which frame of `frame` shows, when it is an animation.
    pub frames: crate::frames::Frames,
    /// The picture last turned (Ctrl+R) here, which may be turned again while
    /// it loads turned. Kept across loads, so it matches only while that
    /// picture is the item.
    pub turning: Option<std::path::PathBuf>,
    /// What the info panel shows for the item on screen, once read.
    pub info: Option<(usize, crate::camera::Info)>,
    /// The book view, with pages one or two at a time. None shows one item
    /// at a time, as usual. It is always on for a book, and the user turns
    /// it on for a folder.
    pub layout: Option<crate::book::Layout>,
    /// The book view this pane reads folders of pictures in, kept while it
    /// steps on across folders (None: the folder's own, if it has one).
    pub folder_layout: Option<crate::book::Layout>,
    /// The book on screen.
    pub book: Option<crate::open_book::OpenBook>,
    /// First page of the view on screen, in `book`. `usize::MAX` asks for the
    /// last view (stepping back into a book).
    pub page: usize,
    /// Where the pane was in its book or video before it was set aside (see
    /// `app::split`), for when that opens again.
    ///
    /// The place the library notes will not do, as it is none near an end, and
    /// none in private mode.
    pub back_at: Option<BackAt>,
    /// What was opened here from the board, to compare it with others.
    pub compared: Option<Compared>,
    /// The scenes it plays as if they were one video, of the videos in its list.
    pub reel: Option<crate::reel::Playing>,
    /// Whether the open book's remembered page has been applied since it was
    /// entered, so that turning pages in it (Home too) is not taken back there.
    /// A flag, not the book's entry index, which a rescan can move.
    pub resumed: bool,
    /// Set while standing at the end of the book does not make it a finished
    /// one.
    ///
    /// That is so when it was stepped back into from the next book, or its mark
    /// was taken off here. It lasts until another page is seen or the book is
    /// opened again.
    pub end_seen: bool,
    /// Whether the item on screen came from the slideshow, and so fades in. One
    /// the user stepped to shows at once. `auto_step_next` marks the coming
    /// step.
    pub auto_step: bool,
    pub auto_step_next: bool,
    /// Whether a step from one book to another (see `book_step`) went round the
    /// list. The step's caller takes it.
    pub went_round: Option<bool>,
    /// Whether the item on screen was opened in private mode. It is kept out of
    /// the session and the history until the pane opens another outside it.
    pub opened_private: bool,
    /// Which pane of a split this is. Looked at alone it stands in the first
    /// place, and goes back to its own when there are more again.
    pub place: usize,
    /// The histogram and clipping overlay of `frame`, while the info panel
    /// or the overlay is on (see `Rosier::refresh_tones`).
    pub tones: Option<Tones>,
    /// Book views decoded ahead, at most two.
    pub book_ready: Vec<(BookKey, Ready)>,
    /// The sharp pictures made for those above and the one on screen.
    pub crisps: Vec<crate::viewer::crisp::Crisp>,
    /// Looking around in what is on screen, when it is a 360° or 180° picture or video.
    pub around: Around,
    /// The pages in vertical scroll.
    pub column: Column,
    /// The full-size picture, for a zoom that needs more than `frame` has.
    pub sharp: Sharp,
    /// The moving part of a motion photo.
    pub motion: Motion,
    pub seek_preview: SeekPreview,
    /// Where the item on screen was last noted to be.
    pub noted: Noted,
    pub next_frame: NextFrame,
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
    type Target = Queue;

    fn deref(&self) -> &Queue {
        &self.queue
    }
}

impl Pane {
    pub fn invalidate(&mut self) {
        self.generation = next_generation();
    }

    /// Lets go of the book and all that is known of its pages.
    pub fn close_book(&mut self) {
        self.book = None;
        self.resumed = false;
    }

    /// The generation to put the waiting video frame up for, once the one
    /// before is drawn (see `Rosier::show_waiting_frame`).
    pub fn frame_to_put_up(&self) -> Option<u64> {
        (self.next_frame.waiting.is_some() && self.next_frame.drawn.get()).then_some(self.generation)
    }

    /// An empty pane, number `place` of a split.
    pub fn at_place(place: usize) -> Self {
        Pane { place, ..Self::empty() }
    }

    pub fn empty() -> Self {
        let preferences = PanePreferences::default();
        Pane {
            #[cfg(feature = "devtools")]
            trace: crate::optrace::PaneTrace::default(),
            source: None,
            listed: false,
            given: false,
            only: crate::library::Only::default(),
            begun: None,
            asked: None,
            queue: Queue::default(),
            slideshow: false,
            order: preferences.order,
            lock_view: preferences.lock_view,
            fit: preferences.fit,
            gray: None,
            gray_left: None,
            fades_gray: false,
            stretched: None,
            page_missing: false,
            first_missing: false,
            muted: preferences.muted,
            interval: preferences.interval,
            paused: false,
            frame: None,
            glass: None,
            glass_src: None,
            video: None,
            video_of: None,
            video_tail: None,
            time: (0.0, 0.0),
            volume: preferences.volume,
            speed: preferences.speed,
            ab: None,
            ab_off: None,
            generation: next_generation(),
            shown_at: Instant::now(),
            shown_gen: 0,
            note: None,
            key_note: None,
            error: None,
            px_size: (1280, 720),
            zoom: 1.0,
            pan: (0.0, 0.0),
            drag: None,
            laid_out: false,
            rect: (0.0, 0.0, 1.0, 1.0),
            decoded_long: 0,
            frame_long: 0,
            partial: false,
            shown: None,
            full: (0, 0),
            ready: Vec::new(),
            went_back: false,
            tracks: Vec::new(),
            chapters: Vec::new(),
            fade_from: None,
            frames: crate::frames::Frames::default(),
            info: None,
            turning: None,
            layout: None,
            folder_layout: None,
            book: None,
            page: 0,
            back_at: None,
            compared: None,
            reel: None,
            resumed: false,
            end_seen: false,
            tones: None,
            auto_step: false,
            auto_step_next: false,
            went_round: None,
            opened_private: false,
            place: 0,
            book_ready: Vec::new(),
            crisps: Vec::new(),
            around: Around::default(),
            column: Column::default(),
            sharp: Sharp::default(),
            motion: Motion::default(),
            seek_preview: SeekPreview::default(),
            noted: Noted::default(),
            next_frame: NextFrame::default(),
        }
    }

    pub fn preferences(&self) -> PanePreferences {
        PanePreferences {
            order: self.order,
            lock_view: self.lock_view,
            fit: self.stretched.unwrap_or(self.fit),
            muted: self.muted,
            interval: self.interval,
            volume: self.volume,
            speed: self.speed,
        }
    }

    /// Takes `preferences` before playback starts. Whether the pane is paused
    /// is up to the session.
    pub fn restore_preferences(&mut self, preferences: PanePreferences) {
        self.order = preferences.order;
        self.lock_view = preferences.lock_view;
        self.fit = preferences.fit;
        self.stretched = None;
        self.muted = preferences.muted;
        self.interval = preferences.interval;
        self.volume = preferences.volume;
        self.speed = preferences.speed;
    }

    /// The settings panes share while they are in sync. Which panes are heard
    /// stays their own, or four videos would sound at once.
    pub fn shared_settings(&self) -> PanePreferences {
        PanePreferences { muted: false, ..self.preferences() }
    }

    /// Takes the settings of another pane, for the video on screen too.
    pub fn take_settings(&mut self, from: PanePreferences) {
        let slides = self.interval != from.interval;
        // The fit stays as it is when another setting changed, at actual size too.
        let fits = (self.preferences().fit == from.fit).then_some((self.fit, self.stretched));
        self.restore_preferences(PanePreferences { muted: self.muted, ..from });
        if let Some(fits) = fits {
            (self.fit, self.stretched) = fits;
        }
        if slides {
            self.shown_at = Instant::now();
        }
        if let Some(v) = &self.video {
            v.set_volume(self.volume);
            v.set_speed(self.speed);
            v.set_looping(self.repeats_video());
        }
    }

    /// Whether its video plays over and over. The scene that plays does not, as they are
    /// one video together.
    pub fn repeats_video(&self) -> bool {
        self.order == PlayOrder::RepeatOne && self.reel.is_none()
    }

    /// Where the pane is in the file at `path`, which it shows. None while that is still
    /// opening.
    pub fn place_in(&self, path: Option<PathBuf>) -> Option<BackAt> {
        let at = match (&self.book, &self.video) {
            (Some(_), _) if self.resumed => Some(self.book_at()),
            (Some(_), _) => None,
            (_, Some(v)) => {
                let (at, length, _) = v.status();
                let there = length > 0.0 && self.back_at.as_ref().is_none_or(|b| b.reached(at, length));
                // At its very end it would be over as it opens.
                there.then(|| at.min(length - 1.0).max(0.0))
            }
            // A picture may be in a column. A book still opening has no place.
            (None, None) => {
                let picture = path.as_deref().and_then(crate::media::kind_of) == Some(crate::media::Kind::Image);
                (picture && self.back_at.is_none()).then_some(0.0)
            }
        };
        let (path, at) = (path?, at?);
        let picked = |kind| self.tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| t.id);
        let tracks = [crate::mpv::TrackKind::Audio, crate::mpv::TrackKind::Sub].map(picked);
        // Until it is back there, those it was to come back with: mpv
        // names the tracks before it picks them.
        let tracks = match &self.back_at {
            Some(back) => back.tracks,
            None => (self.video.is_some() && !self.tracks.is_empty()).then_some(tracks),
        };
        Some(BackAt {
            path,
            at,
            ab: self.ab,
            ab_off: self.ab_off,
            tracks,
            scroll: self.column.scroll,
            end_seen: self.end_seen,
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
            if let Some(playing) = &mut self.reel {
                playing.put_away(place.at);
            }
            self.back_at = Some(place);
        }
        self.forget_item();
    }

    /// Empties the pane, and returns its images to let go of. How it shows and
    /// plays stays.
    pub fn clear(&mut self) -> Vec<Arc<RenderImage>> {
        let images = self.take_images();
        self.forget_item();
        self.source = None;
        self.compared = None;
        self.reel = None;
        images
    }

    /// Lets go of all that belongs to the file on screen but its images, and of
    /// what is still being read for it.
    fn forget_item(&mut self) {
        self.video = None;
        (self.video_of, self.video_tail) = (None, None);
        self.motion.video = None;
        self.book = None;
        self.shown = None;
        self.shown_gen = 0;
        self.glass_src = None;
        // What is still under way ends without saying so to this pane.
        self.sharp = Sharp::default();
        (self.around.busy, self.around.again) = (false, false);
        self.seek_preview.busy = false;
        #[cfg(feature = "devtools")]
        crate::optrace::reset(self);
        self.info = None;
        self.error = None;
        self.note = None;
        self.key_note = None;
        self.seek_preview.at = None;
        self.drag = None;
        self.turning = None;
        self.invalidate();
    }

    /// Forgets the place noted, as another file took the place of the one put
    /// away.
    pub fn forget_place(&mut self) {
        self.back_at = None;
        (self.page, self.column.scroll, self.resumed, self.end_seen) = (0, 0.0, false, false);
    }

    /// To set up a list no user's steps lead to.
    #[cfg(test)]
    pub fn queue_for_test(&mut self) -> &mut Queue {
        &mut self.queue
    }

    /// See `Queue::keep_order`.
    pub fn keep_order(&mut self, order: &[usize]) {
        self.queue.keep_order(order);
    }

    /// See `Queue::list_again`.
    pub fn list_again(&mut self, items: Vec<usize>) {
        self.queue.list_again(items);
    }

    /// See `Queue::set_unshuffled`.
    pub fn set_unshuffled(&mut self, order: Vec<usize>) {
        self.queue.set_unshuffled(order);
    }

    /// See `Queue::retain`.
    pub fn retain_items(&mut self, keep: impl Fn(usize) -> bool) -> usize {
        self.queue.retain(keep)
    }

    /// Whether it goes through `list`, which it was opened from.
    pub fn goes_through(&self, list: &[usize]) -> bool {
        self.listed && !self.given && self.source.is_some() && self.queue.is_of(list)
    }

    /// See `Queue::swap`.
    pub fn swap_items(&mut self, to: impl Fn(usize) -> Option<usize>) {
        self.queue.swap(to);
    }

    /// See `Queue::take_in`.
    pub fn take_in(&mut self, list: &[usize]) {
        self.queue.take_in(list);
    }

    /// See `Queue::add`.
    pub fn add_item(&mut self, item: usize) {
        self.queue.add(item);
    }

    /// See `Queue::follow`.
    pub fn follow_items(&mut self, moved: impl Fn(usize) -> Option<usize>) {
        self.queue.follow(moved);
    }

    /// Takes another list, at `pos`. What the pane shows stays until it is
    /// loaded.
    pub fn open_list(&mut self, items: Vec<usize>, pos: usize) {
        self.queue.open(items, pos);
    }

    /// Goes to `pos`, a place in the list that follows from the one before (a
    /// spread, a row of a column, an end of the folder).
    pub fn go_to(&mut self, pos: usize) {
        self.queue.pos = pos;
    }

    /// Takes note that `item` loads now. Where the one before stood is no longer
    /// known then, but is as the same one loads again (cropped, back from being set
    /// aside).
    pub fn begin_with(&mut self, item: Option<&crate::media::Entry>) {
        let same = self.begun.as_ref().zip(item).is_some_and(|(a, b)| {
            // Renamed in case only it is the same file.
            (a.path == b.path || (a.id == b.id && crate::library::kept(a.id))) && a.same_version(b)
        });
        if !same {
            self.forget_begun();
            self.begun = item.cloned();
        }
    }

    /// Has the next item loaded be one opened anew.
    pub fn forget_begun(&mut self) {
        self.begun = None;
        self.noted = Noted::default();
    }

    /// Begins loading the selected item without changing the queue or book page.
    /// Returns uploaded images that the caller must release.
    pub fn begin_item(&mut self, video_next: bool) -> Vec<Arc<RenderImage>> {
        let mut gone = Vec::new();
        // Keep the picture leaving the screen, for stepping back to it.
        if let (Some(entry), Some(image), Some(strip)) = (self.shown.take(), &self.frame, &self.glass_src)
            && !self.is_ready(entry)
        {
            let r = Ready {
                sphere: self.around.told,
                complete: true,
                first_missing: false,
                entry,
                // Not what is asked for: a sharper one on the way is
                // dropped with the step.
                long: self.frame_long,
                image: image.clone(),
                strip: strip.clone(),
                full: self.full,
                partial: self.partial,
            };
            let evicted = self.keep(r);
            gone.extend(evicted);
        }
        // The full-size picture and its cut-outs belong to the one leaving.
        gone.extend(std::mem::take(&mut self.sharp).cut.map(|v| v.0));
        // Each item says for itself whether it is a sphere.
        gone.extend(std::mem::take(&mut self.around).image);
        self.video = None;
        gone.extend(std::mem::take(&mut self.motion).frame);
        gone.extend(self.tones.take().and_then(|t| t.mask));
        self.error = None;
        self.time = (0.0, 0.0);
        (self.first_missing, self.page_missing) = (false, false);
        self.ab = None;
        self.ab_off = None;
        // A locked view keeps zoom and pan for the next picture; videos
        // always start fitted.
        if !self.lock_view || video_next {
            self.reset_view();
            self.fit = self.stretched.take().unwrap_or(self.fit);
        }
        self.drag = None;
        self.column.begin();
        self.invalidate();
        self.seek_preview.busy = false;
        #[cfg(feature = "devtools")]
        crate::optrace::reset(self);
        self.shown_at = Instant::now();
        gone
    }

    /// Puts page (or, in a folder, file) `top` at the top of the column,
    /// scrolled `offset` into it.
    pub fn put_at_top(&mut self, top: usize, offset: f32) {
        if self.book.is_some() {
            self.page = top;
        } else {
            self.go_to(top);
        }
        self.column.scroll = offset;
    }

    /// Notes that End took the column where it is now.
    pub fn note_end(&mut self, private: bool) {
        let place = (self.pos, self.page, self.column.scroll);
        self.column.sent_to_end = Some(SentToEnd { generation: self.generation, place, private });
    }

    /// Whether the column is still where End took it, and if so whether that was
    /// in private mode.
    pub fn at_end_since(&self) -> Option<bool> {
        let end = self.column.sent_to_end.as_ref()?;
        let here = end.generation == self.generation && end.place == (self.pos, self.page, self.column.scroll);
        here.then_some(end.private)
    }

    /// Which play order the pane is in, for a video on screen (`video`) or a
    /// picture. For a picture, one again and again counts as round and round.
    pub fn mode(&self, video: bool) -> PlayOrder {
        match self.order {
            PlayOrder::RepeatOne if !video => PlayOrder::Loop,
            order => order,
        }
    }

    pub fn shuffled(&self) -> bool {
        self.order == PlayOrder::Shuffle
    }

    /// Page `k` of the book on screen, among the book's own pages.
    pub fn orig_page(&self, k: usize) -> usize {
        self.book.as_ref().map_or(k, |b| b.own_page(k))
    }

    /// The first page of the book on screen that is (or is part of) the
    /// book's own page `orig`.
    pub fn shown_page(&self, orig: usize) -> usize {
        self.book.as_ref().map_or(orig, |b| b.shown_page(orig))
    }

    /// The page on screen as a place in the book (see `BackAt`).
    pub fn book_at(&self) -> f64 {
        let orig = self.orig_page(self.page);
        let second = self.page > 0 && self.orig_page(self.page - 1) == orig;
        orig as f64 + if second { 0.5 } else { 0.0 }
    }

    /// The number the counter gives the book's own `page`, where the halves of a wide one count
    /// as two and skipped ones count too.
    pub fn number_of(&self, page: usize) -> usize {
        self.book.as_ref().and_then(|b| b.place_of_own(page)).unwrap_or(page) + 1
    }

    /// The page on screen for `at`, a place noted in a book (see `BackAt`).
    pub fn page_back_at(&self, at: f64) -> usize {
        let page = self.shown_page(at as usize);
        let halves = self.book.as_ref().is_some_and(|b| b.half(page).is_some());
        let second = at.fract() > 0.0 && halves && self.orig_page(page + 1) == at as usize;
        page + usize::from(second)
    }

    /// How many pages the book itself has.
    pub fn orig_count(&self) -> usize {
        self.book.as_ref().map_or(0, |b| b.own_pages().len())
    }

    /// Where it is and out of how many. That is in the book on screen, or else
    /// in the list.
    pub fn place(&self) -> (usize, usize) {
        self.book.as_ref().map_or((self.pos, self.items.len()), |b| (self.page, b.len()))
    }

    /// Whether a step picks the next item at random. It does when shuffle is on
    /// and the items are not already in a random order (see `unshuffled`).
    pub fn steps_at_random(&self) -> bool {
        self.queue.at_random(self.shuffled())
    }

    /// See `Queue::arrange`.
    pub fn arrange(&mut self, random: bool, rng: &mut Rng) {
        self.queue.arrange(random, rng);
    }

    /// See `Queue::step`.
    pub fn step(&mut self, delta: isize, rng: &mut Rng) {
        self.queue.step(delta, self.shuffled(), rng);
    }

    /// Forgets where shuffle went, as the list it went through changed.
    pub fn forget_shuffle_history(&mut self) {
        self.queue.forget_history();
    }

    /// Shows item `pos` (a book from its first page), as a jump by the user.
    /// There is no fade, and shuffle picks the next step anew.
    pub fn jump(&mut self, pos: usize) {
        self.queue.jump(pos);
        self.page = 0;
        self.resumed = false;
        self.went_back = false;
        self.auto_step = false;
        self.auto_step_next = false;
        self.column.stopped = false;
    }

    /// The position the next step will most likely go to, which is on in the
    /// way of the last one. Going back, the one just left is still kept.
    pub fn peek(&mut self, rng: &mut Rng) -> Option<usize> {
        if !self.went_back {
            return self.peek_next(rng);
        }
        self.queue.previous(self.shuffled())
    }

    /// Whether the video, `pos` seconds into its `dur`, is watched to its end
    /// here. It is not while it stands at an end whose mark was taken off.
    pub fn video_finished(&mut self, pos: f64, dur: f64) -> bool {
        let end = crate::library::at_video_end(pos, dur);
        // A video opening again where it was says 0 until it is there: it
        // has not left the end.
        self.end_seen &= end || pos <= 0.5 || dur <= 0.0;
        end && !self.end_seen
    }

    /// The position one step forward will go to.
    pub fn peek_next(&mut self, rng: &mut Rng) -> Option<usize> {
        self.queue.next(self.shuffled(), rng)
    }

    /// Whether what is on screen is the current item, its picture having
    /// arrived (or it plays, or it said it cannot be shown).
    ///
    /// Until then the item before still shows, and stars, favorites and a
    /// slideshow's next step wait for it.
    pub fn on_screen(&self) -> bool {
        self.error.is_some() || (self.frame.is_some() && self.shown_gen == self.generation)
    }

    /// Whether `frame` is drawn in black and white. While the next item loads, or could
    /// not be opened, that is still the one before.
    pub fn draws_gray(&self) -> bool {
        self.gray_left.unwrap_or(self.gray.is_some())
    }

    /// `frame` is of the current item from now on.
    pub fn frame_arrived(&mut self) {
        self.shown_gen = self.generation;
        self.gray_left = None;
    }

    /// Whether the slideshow should move on now.
    pub fn slide_due(&self) -> bool {
        self.slideshow
            && !self.paused
            && self.video.is_none()
            && self.current().is_some()
            && self.shown_at.elapsed() >= self.interval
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
        items: Vec<usize>,
        unshuffled: Option<Vec<usize>>,
        found: Option<usize>,
        had_current: bool,
        moved: impl Fn(usize) -> Option<usize>,
    ) -> bool {
        let pos = found.unwrap_or(self.pos).min(items.len().saturating_sub(1));
        self.queue.replace(items, unshuffled, moved);
        // A page may have been copied in whole since.
        self.column.failed.clear();
        if let Some(book) = self.book.as_mut() {
            match found {
                Some(_) => book.entry = self.queue.items[pos],
                None => self.book = None,
            }
        }
        if found.is_some() {
            self.queue.pos = pos;
            self.queue.upcoming = None;
            false
        } else {
            self.jump(pos);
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

/// Where `x` falls along a bar starting at `left` and `width` wide, from 0 at
/// its left end to 1 at its right. Outside it, the nearer end.
pub fn fraction_at(x: f32, left: f32, width: f32) -> f32 {
    ((x - left) / width.max(1.0)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
