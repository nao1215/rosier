//! One cell of the split view: a folder (or the favorites) shown one item at
//! a time, as a slideshow or with video playback.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::RenderImage;

use crate::prefs::PlayOrder;
use crate::queue::{Queue, Rng};
use crate::video::Video;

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
    /// Where private mode left the video, which is not noted while it stands there.
    pub quiet_at: Option<f64>,
    /// Where the video was last noted to be, and whether it was finished by then.
    /// Only a change is noted.
    pub noted_place: Option<(f64, bool)>,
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
    /// Where the pointer is over the seek bar (0 to 1), while it is.
    pub seek_hover: Option<f32>,
    /// The frame under the pointer on the seek bar, and for which second it is.
    pub preview: Option<(PreviewOf, Arc<RenderImage>)>,
    /// A preview frame is being grabbed.
    pub preview_busy: bool,
    /// The picture shown before, and since when it fades out.
    pub fade_from: Option<(Arc<RenderImage>, Instant)>,
    /// Which frame of `frame` shows, when it is an animation.
    pub frames: crate::frames::Frames,
    /// The picture at full size as (entry, pixels), once zooming needs more
    /// than the whole view was decoded at.
    pub full_res: Option<(usize, Arc<crate::pixels::Bgra>)>,
    /// When that was last of use. It takes 4 bytes a pixel, and goes a while after.
    pub full_wanted: std::time::Instant,
    /// The entry whose full-size picture is being decoded.
    pub full_res_loading: Option<usize>,
    /// The visible part cut from `full_res` at screen resolution, and which
    /// part ([x0, y0, x1, y1] fractions of the picture).
    pub detail: Option<(Arc<RenderImage>, [f32; 4])>,
    /// Whether a cut is being made. `detail_again` asks for another once it is
    /// done.
    pub detail_busy: bool,
    pub detail_again: bool,
    /// The kind of 360° or 180° picture or video the item on screen is looked
    /// around in as (V), None when it is flat. `sphere_view` is where the
    /// camera looks.
    pub sphere: Option<crate::sphere::Mode>,
    /// What the picture on screen says it is of these, whatever V made of it.
    pub sphere_told: Option<crate::sphere::Mode>,
    pub sphere_view: crate::sphere::View,
    /// The mode the video's name gives only weakly, with the degrees it says.
    /// It is taken at the first frame, if the video has the shape for it.
    pub sphere_named: Option<(crate::sphere::Mode, u32)>,
    /// What the camera sees of a picture, made from `full_res`. For a video,
    /// mpv projects the frames.
    pub sphere_image: Option<Arc<RenderImage>>,
    /// Whether a view is being made. `sphere_again` asks for another once it is
    /// done.
    pub sphere_busy: bool,
    pub sphere_again: bool,
    /// The picture last turned (Ctrl+R) here, which may be turned again while
    /// it loads turned. Kept across loads, so it matches only while that
    /// picture is the item.
    pub turning: Option<std::path::PathBuf>,
    /// Whether the frame has been drawn (by the player or picture in picture)
    /// since it came.
    ///
    /// A video's next frame waits for that. One window drawing nothing
    /// (minimized) kept every frame for seconds, a gigabyte at 1080p.
    pub frame_drawn: std::cell::Cell<bool>,
    /// The newest video frame that came while `frame` was not drawn yet, put on
    /// screen once it is.
    ///
    /// mpv sends one frame per change, so a paused video turned by a drag
    /// stayed on the old view when that frame was dropped. It is kept with the
    /// generation it came for, so it never shows over another item.
    pub frame_waiting: Option<(u64, Arc<RenderImage>)>,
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
    /// The picture on screen is a motion photo (Pixel, Samsung, iPhone Live).
    pub has_motion: bool,
    /// Its motion playing over the still. `motion_frame` is the latest frame of
    /// it.
    pub motion: Option<Video>,
    pub motion_frame: Option<Arc<RenderImage>>,
    /// The histogram and clipping overlay of `frame`, while the info panel
    /// or the overlay is on (see `Rosier::refresh_tones`).
    pub tones: Option<Tones>,
    /// Book views decoded ahead, at most two.
    pub book_ready: Vec<(BookKey, Ready)>,
    /// The sharp pictures made for those above and the one on screen.
    pub crisps: Vec<crate::viewer::crisp::Crisp>,
    /// How far the top page has scrolled above the pane in vertical scroll (see
    /// `strip`).
    ///
    /// `strip` holds the pages decoded for the column, `strip_loading` those
    /// being decoded, and `aspects` the height over width of every page seen,
    /// so the column keeps its length.
    pub scroll: f32,
    pub strip: Vec<StripPage>,
    pub strip_loading: Vec<PathBuf>,
    /// Pages of the column that could not be read, not tried again while
    /// this item is open.
    pub strip_failed: Vec<PathBuf>,
    /// Where End took the column. It is not the end any more once a page there
    /// is read and is taller than was thought.
    pub sent_to_end: Option<SentToEnd>,
    pub aspects: std::collections::HashMap<PathBuf, f32>,
    /// How much wider (or narrower) than usual the column is made, and for
    /// which book (None: the folder's pictures). Another book starts at the
    /// usual width.
    pub strip_scale: Option<(Option<PathBuf>, f32)>,
    /// The page of this book last noted as where reading stopped, and whether
    /// the book was read to its end and finished by then. Only a change is
    /// noted, as another pane may have the same book open.
    pub noted_page: Option<(usize, bool, bool)>,
    /// When a slideshow in vertical scroll, which glides down, last moved, and
    /// whether it has reached the end and waits for the next beat.
    pub glided_at: Option<Instant>,
    pub glide_stopped: bool,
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

/// The second a frame over the seek bar is of. For scenes it goes with the id of their video.
type PreviewOf = (i64, u32);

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

/// A page decoded for vertical scroll.
pub struct StripPage {
    pub path: PathBuf,
    /// Requested long side. Memory limits may make the decoded image smaller.
    pub long: u32,
    pub image: Arc<RenderImage>,
    /// Its blurred strip for the glass controls.
    pub glass: crate::pixels::Bgra,
    pub full: (u32, u32),
    /// Its file is an animation, shown here by its first frame.
    pub animated: bool,
}

/// A book view's pages, direction and decode size.
pub type BookKey = (Vec<PathBuf>, bool, u32, bool);

/// A number no pane had before. Requests from a removed pane must never match a
/// new pane in its slot.
fn next_generation() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Where End took a column.
pub struct SentToEnd {
    generation: u64,
    /// The item, the page and how far that is scrolled.
    place: (usize, usize, f32),
    private: bool,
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
        (self.frame_waiting.is_some() && self.frame_drawn.get()).then_some(self.generation)
    }

    /// Takes the pictures kept ready beside what is shown, to let go of.
    pub fn take_all_ready(&mut self) -> Vec<Arc<RenderImage>> {
        let ready = self.ready.drain(..).chain(self.book_ready.drain(..).map(|(_, r)| r));
        let images: Vec<_> = ready.map(|r| r.image).collect();
        images.into_iter().filter(|image| !self.retains_image(image)).collect()
    }

    /// Takes every uploaded image, once even when caches share the frame.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        let mut images = Vec::new();
        let mut add = |image: Arc<RenderImage>| {
            if !images.iter().any(|old| Arc::ptr_eq(old, &image)) {
                images.push(image);
            }
        };
        for image in [
            self.frame.take(),
            self.frame_waiting.take().map(|w| w.1),
            self.glass.take(),
            self.motion_frame.take(),
            self.tones.take().and_then(|t| t.mask),
            self.fade_from.take().map(|v| v.0),
            self.detail.take().map(|v| v.0),
            self.sphere_image.take(),
            self.preview.take().map(|v| v.1),
        ]
        .into_iter()
        .flatten()
        {
            add(image);
        }
        for page in self.strip.drain(..) {
            add(page.image);
        }
        for ready in self.ready.drain(..).chain(self.book_ready.drain(..).map(|(_, r)| r)) {
            add(ready.image);
        }
        for image in self.crisps.drain(..).filter_map(|c| c.image) {
            add(image);
        }
        images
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
            quiet_at: None,
            noted_place: None,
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
            seek_hover: None,
            preview: None,
            preview_busy: false,
            fade_from: None,
            frames: crate::frames::Frames::default(),
            full_res: None,
            full_wanted: std::time::Instant::now(),
            full_res_loading: None,
            detail: None,
            detail_busy: false,
            detail_again: false,
            sphere: None,
            sphere_told: None,
            sphere_view: crate::sphere::View::default(),
            sphere_named: None,
            sphere_image: None,
            sphere_busy: false,
            sphere_again: false,
            info: None,
            frame_drawn: std::cell::Cell::new(true),
            frame_waiting: None,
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
            has_motion: false,
            motion: None,
            motion_frame: None,
            tones: None,
            auto_step: false,
            auto_step_next: false,
            went_round: None,
            opened_private: false,
            place: 0,
            book_ready: Vec::new(),
            crisps: Vec::new(),
            scroll: 0.0,
            strip: Vec::new(),
            strip_loading: Vec::new(),
            strip_failed: Vec::new(),
            sent_to_end: None,
            noted_page: None,
            aspects: std::collections::HashMap::new(),
            strip_scale: None,
            glided_at: None,
            glide_stopped: false,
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
            scroll: self.scroll,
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
        self.motion = None;
        self.book = None;
        self.shown = None;
        self.shown_gen = 0;
        self.glass_src = None;
        self.full_res = None;
        self.full_res_loading = None;
        // What is still under way ends without saying so to this pane.
        (self.detail_busy, self.detail_again) = (false, false);
        (self.sphere_busy, self.sphere_again) = (false, false);
        self.preview_busy = false;
        #[cfg(feature = "devtools")]
        crate::optrace::reset(self);
        self.info = None;
        self.error = None;
        self.note = None;
        self.key_note = None;
        self.seek_hover = None;
        self.drag = None;
        self.turning = None;
        self.invalidate();
    }

    /// Forgets the place noted, as another file took the place of the one put
    /// away.
    pub fn forget_place(&mut self) {
        self.back_at = None;
        (self.page, self.scroll, self.resumed, self.end_seen) = (0, 0.0, false, false);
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
        (self.begun, self.quiet_at) = (None, None);
        (self.noted_page, self.noted_place) = (None, None);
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
                sphere: self.sphere_told,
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
        self.full_res = None;
        self.full_res_loading = None;
        self.detail_busy = false;
        self.detail_again = false;
        gone.extend(self.detail.take().map(|v| v.0));
        // Each item says for itself whether it is a sphere.
        (self.sphere, self.sphere_told) = (None, None);
        self.sphere_view = crate::sphere::View::default();
        self.sphere_named = None;
        self.sphere_busy = false;
        self.sphere_again = false;
        gone.extend(self.sphere_image.take());
        self.video = None;
        self.motion = None;
        self.has_motion = false;
        gone.extend(self.motion_frame.take());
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
        self.scroll = 0.0;
        self.strip_loading.clear();
        self.strip_failed.clear();
        self.invalidate();
        self.preview_busy = false;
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
        self.scroll = offset;
    }

    /// Notes that End took the column where it is now.
    pub fn note_end(&mut self, private: bool) {
        let place = (self.pos, self.page, self.scroll);
        self.sent_to_end = Some(SentToEnd { generation: self.generation, place, private });
    }

    /// Whether the column is still where End took it, and if so whether that was
    /// in private mode.
    pub fn at_end_since(&self) -> Option<bool> {
        let end = self.sent_to_end.as_ref()?;
        let here = end.generation == self.generation && end.place == (self.pos, self.page, self.scroll);
        here.then_some(end.private)
    }

    /// Whether the play button shows "pause": a video, an animated picture or a
    /// slideshow running.
    pub fn playing(&self) -> bool {
        !self.paused && (self.video.is_some() || self.slideshow || self.is_animation())
    }

    /// Whether an animated GIF, WebP or PNG is on screen, which plays and pauses
    /// as a video does. In vertical scroll the pages move on their own.
    pub fn is_animation(&self) -> bool {
        self.animation().is_some() || (self.partial && self.frame.is_some() && self.shows_one_picture())
    }

    fn shows_one_picture(&self) -> bool {
        // Looked around in (V), it is a view of the first frame.
        let still = self.sphere.is_some() || self.layout.is_some_and(|l| l.vertical);
        self.video.is_none() && self.error.is_none() && !still
    }

    /// The animation on screen, once all of its frames are there.
    pub fn animation(&self) -> Option<&Arc<RenderImage>> {
        self.frame.as_ref().filter(|f| f.frame_count() > 1 && self.shows_one_picture())
    }

    /// The blurred picture for the bars over it. An animation has none, as it
    /// would be of the first frame, whose colors stayed there over the others.
    pub fn blur_under_bars(&self) -> Option<Arc<RenderImage>> {
        self.glass.clone().filter(|_| !self.is_animation())
    }

    /// Moves the animation on to the frame due now, or keeps it still while the
    /// pane is paused. Returns whether it plays.
    pub fn play_frames(&mut self) -> bool {
        let Some(image) = self.animation().filter(|_| !self.paused).cloned() else {
            self.frames.stop();
            return false;
        };
        let delay = |k| Duration::from(image.delay(k));
        self.frames.play(Instant::now(), image.frame_count(), self.speed, delay);
        true
    }

    /// Puts the animation at the fraction `f` of its frames.
    pub fn seek_frame(&mut self, f: f64) {
        if let Some(n) = self.animation().map(|image| image.frame_count()) {
            self.frames.go((f.clamp(0.0, 1.0) * (n - 1) as f64).round() as usize);
        }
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
        self.glide_stopped = false;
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

    /// Takes the ready picture of `entry` if it was decoded at `long` or
    /// sharper.
    pub fn take_ready(&mut self, entry: usize, long: u32) -> Option<Ready> {
        let k = self.ready.iter().position(|r| r.entry == entry && r.long >= long)?;
        Some(self.ready.remove(k))
    }

    /// Takes the book view decoded ahead for `key`, if there is one.
    pub fn take_book_ready(&mut self, key: &BookKey) -> Option<Ready> {
        let k = self.book_ready.iter().position(|(k2, _)| k2 == key)?;
        Some(self.book_ready.remove(k).1)
    }

    /// Whether the book view for `key` is decoded already. It is wanted now, so
    /// the others go first when another comes.
    pub fn still_wants_book(&mut self, key: &BookKey) -> bool {
        let Some(k) = self.book_ready.iter().position(|(k2, _)| k2 == key) else { return false };
        let wanted = self.book_ready.remove(k);
        self.book_ready.push(wanted);
        true
    }

    /// Keeps a book view decoded ahead. Returns the images let go.
    pub fn keep_book_ready(&mut self, key: BookKey, r: Ready) -> Vec<Arc<RenderImage>> {
        let mut out = Vec::new();
        self.book_ready.retain(|(k, old)| {
            let same = *k == key;
            if same {
                out.push(old.image.clone());
            }
            !same
        });
        self.book_ready.push((key, r));
        while self.book_ready.len() > 2 {
            out.push(self.book_ready.remove(0).1.image);
        }
        out.retain(|i| !self.retains_image(i));
        out
    }

    pub fn is_ready(&self, entry: usize) -> bool {
        self.ready.iter().any(|r| r.entry == entry)
    }

    /// Keeps `r` ready, replacing an older copy of the same entry. Returns
    /// the images let go, for the renderer to free.
    pub fn keep(&mut self, r: Ready) -> Vec<Arc<RenderImage>> {
        let mut out: Vec<Arc<RenderImage>> = Vec::new();
        if let Some(k) = self.ready.iter().position(|o| o.entry == r.entry) {
            out.push(self.ready.remove(k).image);
        }
        self.ready.push(r);
        while self.ready.len() > READY_MAX {
            out.push(self.ready.remove(0).image);
        }
        // The picture on screen stays with the renderer.
        out.retain(|i| !self.retains_image(i));
        out
    }

    /// Lets go of every ready picture, as the file list changed. Returns their
    /// images.
    pub fn clear_ready(&mut self) -> Vec<Arc<RenderImage>> {
        let ready = std::mem::take(&mut self.ready);
        let ahead = std::mem::take(&mut self.book_ready);
        ready
            .into_iter()
            .chain(ahead.into_iter().map(|(_, r)| r))
            .map(|r| r.image)
            .filter(|i| !self.retains_image(i))
            .collect()
    }

    /// Whether an image is still displayed or cached by this pane.
    pub fn retains_image(&self, image: &Arc<RenderImage>) -> bool {
        [
            self.frame.as_ref(),
            self.fade_from.as_ref().map(|v| &v.0),
            self.glass.as_ref(),
            self.motion_frame.as_ref(),
            self.tones.as_ref().and_then(|t| t.mask.as_ref()),
            self.detail.as_ref().map(|v| &v.0),
            self.sphere_image.as_ref(),
            self.preview.as_ref().map(|v| &v.1),
        ]
        .into_iter()
        .flatten()
        .chain(self.ready.iter().map(|r| &r.image))
        .chain(self.book_ready.iter().map(|(_, r)| &r.image))
        .chain(self.strip.iter().map(|s| &s.image))
        .any(|retained| Arc::ptr_eq(retained, image))
    }

    /// Goes back to fit, or from fit to actual size, one picture pixel per
    /// screen pixel ("0"). Returns the long side to decode at, as `zoom_by`
    /// does.
    pub fn toggle_actual_size(&mut self) -> Option<u32> {
        let (fw, fh) = self.full;
        let (_, _, w, h) = self.rect;
        if self.zoom != 1.0 || self.video.is_some() || fw == 0 || fh == 0 || w <= 0.0 {
            self.reset_view();
            return None;
        }
        let scale = self.px_size.0 as f32 / w;
        let base = self.base(fw as f32, fh as f32);
        // Already one to one: the other way is the whole picture.
        let target = if self.fit == Fit::Actual { fit_rect(fw as f32, fh as f32, w, h).2 } else { fw as f32 / scale };
        // A tiny picture is less than the wheel zooms out to, and a very long one more than it
        // zooms in.
        self.zoom_to(target / base.2, (0.0, 0.0))
    }

    /// Handles the play button and Space. On a still image the first press
    /// starts the slideshow. After that, and for a video or an animation, it
    /// pauses and resumes.
    pub fn play_pause(&mut self) {
        if self.video.is_none() && !self.is_animation() && !self.slideshow {
            self.toggle_slideshow();
            self.paused = false;
        } else {
            self.toggle_pause();
        }
    }

    fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.shown_at = Instant::now();
        if let Some(v) = &self.video {
            v.set_paused(self.paused);
        }
    }

    /// Makes pictures move on by themselves (Play), or stay (Pause).
    ///
    /// A video plays to its end and the next item follows either way, unless
    /// the pane repeats one.
    pub fn toggle_slideshow(&mut self) {
        self.slideshow = !self.slideshow;
        self.shown_at = Instant::now();
        // Paused at one of its frames, an animation would hold it up unseen.
        if self.slideshow && self.is_animation() {
            self.paused = false;
        }
    }

    /// Goes to the next play order, as the play order button does.
    ///
    /// They are, in turn, in order stopping after the last, shuffled, round and
    /// round (after the last the first), and, for a video (`video`), that one
    /// again and again. A picture has no "one again", as it would only stay.
    pub fn next_mode(&mut self, video: bool) {
        self.order = match self.mode(video) {
            PlayOrder::InOrder => PlayOrder::Shuffle,
            PlayOrder::Shuffle => PlayOrder::Loop,
            PlayOrder::Loop if video => PlayOrder::RepeatOne,
            PlayOrder::Loop | PlayOrder::RepeatOne => PlayOrder::InOrder,
        };
        self.shown_at = Instant::now();
        if let Some(v) = &self.video {
            v.set_looping(self.repeats_video());
        }
    }

    /// Steps the slideshow interval by one second, within 1 to 60.
    pub fn step_interval(&mut self, dir: i32) {
        self.interval = crate::prefs::step_interval(self.interval, dir);
        self.shown_at = Instant::now();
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
        self.strip_failed.clear();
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

    pub fn seek_by(&mut self, secs: f64) {
        if self.reel.is_some() {
            return self.seek_to(self.bar_time().0 + secs);
        }
        let (pos, dur) = self.time;
        if let Some(v) = &self.video {
            v.seek(secs);
            if let Some(back) = &mut self.back_at {
                back.at = (back.at + secs).max(0.0);
                back.sent_back |= secs < 0.0;
            }
            self.time.0 = (pos + secs).clamp(0.0, dur.max(0.0));
            self.leave_ab_past(self.time.0);
        }
    }

    /// The time that goes with the seek bar, and how long that is. For scenes it is
    /// that of all of them.
    pub fn bar_time(&self) -> (f64, f64) {
        self.reel.as_ref().map_or(self.time, |playing| playing.time(self.time.0))
    }

    /// Which frame shows for `f` of the seek bar, and how far into its video that is.
    pub fn preview_at(&self, f: f32) -> (PreviewOf, f64) {
        let secs = preview_second(f, self.bar_time().1);
        let Some(playing) = &self.reel else { return ((0, secs as u32), secs) };
        let (k, pos) = playing.reel.find(secs);
        ((playing.reel.item(k), pos as u32), pos)
    }

    /// Goes to `secs` of the scenes, or notes it for `Rosier::settle_scenes` when that
    /// is in another one.
    pub fn seek_to(&mut self, secs: f64) {
        if let (Some(playing), Some(video)) = (&mut self.reel, &self.video)
            && let Some(pos) = playing.seek(secs)
        {
            video.seek_to(pos);
            if let Some(back) = &mut self.back_at {
                back.sent_back |= pos < back.at;
                back.at = pos;
            }
            self.time.0 = pos;
        }
    }

    pub fn seek(&mut self, f: f64) {
        if self.reel.is_some() {
            return self.seek_to(f * self.bar_time().1);
        }
        let dur = self.time.1;
        if let Some(v) = &self.video
            && dur > 0.0
        {
            v.seek_to(f * dur);
            if let Some(back) = &mut self.back_at {
                back.sent_back |= f * dur < back.at;
                back.at = f * dur;
            }
            self.time.0 = f * dur;
            self.leave_ab_past(self.time.0);
        }
    }

    /// Ends the A-B loop on a seek to `t` past its B.
    ///
    /// mpv loops only when playback crosses B, so from there the video played
    /// on to its end with the loop still lit. Before A is fine, as
    /// playback comes to the loop.
    pub(crate) fn leave_ab_past(&mut self, t: f64) {
        if let Some((_, b)) = self.ab
            && t > b
        {
            self.end_ab();
        }
    }

    /// Ends the A-B loop. Its marks stay, unless they are at the ends of the
    /// video.
    pub(crate) fn end_ab(&mut self) {
        self.ab_off = self.ab.take().filter(|&ab| !self.is_whole(ab));
        if let Some(v) = &self.video {
            v.set_ab(None);
        }
    }

    /// The A and B marks on the seek bar, with the loop on or off.
    pub(crate) fn ab_marks(&self) -> Option<(f64, f64)> {
        self.ab.or(self.ab_off)
    }

    /// How long the video is, by the longer of mpv's length and the last one
    /// noted. With mpv's alone, a little under the one seeks clamp to, a seek
    /// to the end went past B and ended the loop.
    pub(crate) fn video_length(&self) -> f64 {
        self.time.1.max(self.video.as_ref().map_or(0.0, |v| v.status().1))
    }

    /// Whether an A-B loop goes over the whole video, as one just made does.
    pub(crate) fn is_whole(&self, (a, b): (f64, f64)) -> bool {
        a <= 0.05 && b >= self.video_length() - 0.05
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(v) = &self.video {
            v.set_muted(self.muted);
        }
    }

    pub fn set_volume(&mut self, vol: f64) {
        self.volume = vol.clamp(0.0, MAX_VOLUME);
        if let Some(v) = &self.video {
            v.set_volume(self.volume);
        }
    }

    /// Plays a video at `speed` (one of `SPEEDS`), here and in the videos
    /// after it.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed;
        if let Some(v) = &self.video {
            v.set_speed(self.speed);
        }
    }

    /// Goes one step faster (`dir` > 0) or slower along `SPEEDS`. 0 goes back
    /// to normal speed.
    pub fn step_speed(&mut self, dir: i32) {
        let k = SPEEDS.iter().position(|&s| s >= self.speed).unwrap_or(SPEEDS.len() - 1);
        self.speed = match dir.signum() {
            0 => 1.0,
            1 => SPEEDS[(k + 1).min(SPEEDS.len() - 1)],
            _ => SPEEDS[k.saturating_sub(1)],
        };
        if let Some(v) = &self.video {
            v.set_speed(self.speed);
        }
    }

    /// Moves the video or animation one frame back or forward and pauses there
    /// ("," and "."). An animation goes round.
    pub fn frame_step(&mut self, forward: bool) {
        if let Some(n) = self.animation().map(|image| image.frame_count()) {
            let at = self.frames.at(n);
            self.frames.go(if forward { (at + 1) % n } else { (at + n - 1) % n });
            self.paused = true;
        }
        if let Some(v) = &self.video {
            v.frame_step(forward);
            self.paused = true;
        }
    }

    pub fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.pan = (0.0, 0.0);
    }

    /// Takes note that a whole-image decode at long side `need` is wanted, if
    /// it is over 25% larger than the one there. Returns whether it is.
    pub fn request_sharper(&mut self, need: u32) -> bool {
        if need > self.decoded_long + self.decoded_long / 4 {
            self.decoded_long = need;
            return true;
        }
        false
    }

    /// Whether a sharper decode at long side `need`, just finished, is to be
    /// shown. It is not when a larger one was asked for since.
    ///
    /// Zooming in twice asks twice, and the smaller one finishing last would
    /// blur the picture, while `decoded_long` says it is already sharp.
    pub fn sharper_arrived(&self, need: u32) -> bool {
        need >= self.decoded_long
    }

    /// Zooms by `factor` around `at` (relative to the pane's center), keeping
    /// that point of the image under the pointer.
    ///
    /// Returns the long side to decode the image at when the zoom outgrew the
    /// current decode.
    pub fn zoom_by(&mut self, factor: f32, at: (f32, f32)) -> Option<u32> {
        self.zoom_to((self.zoom * factor).clamp(self.zoom.min(0.25), self.zoom.max(16.0)), at)
    }

    /// The same, to the zoom `new`.
    fn zoom_to(&mut self, new: f32, at: (f32, f32)) -> Option<u32> {
        let old = self.zoom;
        // Below 1 the image shrinks inside the pane; above 1 it pans.
        if (new - old).abs() < f32::EPSILON {
            return None;
        }
        let (ux, uy) = ((at.0 - self.pan.0) / old, (at.1 - self.pan.1) / old);
        self.zoom = new;
        self.pan = if new <= 1.0 { (0.0, 0.0) } else { (at.0 - ux * new, at.1 - uy * new) };
        if (new - 1.0).abs() < 0.04 && (new - 1.0).abs() < (old - 1.0).abs() {
            // Snap back to exactly "fit" on the way to it. Not on the way
            // out, or the small steps of a pinch would never leave it.
            self.reset_view();
        }
        // The long side the picture is drawn at on screen, in pixels.
        let base = self.base(self.full.0 as f32, self.full.1 as f32);
        let base_px = if self.full.0 > 0 && self.rect.2 > 0.0 {
            base.2.max(base.3) * self.px_size.0 as f32 / self.rect.2
        } else {
            self.px_size.0.max(self.px_size.1) as f32
        };
        let need = (base_px * new).min(WHOLE_MAX as f32) as u32;
        if self.video.is_none() && self.request_sharper(need) {
            return Some(need);
        }
        None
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

/// Where an `iw`x`ih` picture sits in a `w`x`h` pane under `fit`, before
/// zoom. `full` is the picture's own size and `px_scale` the screen's
/// pixels per layout pixel, for actual size.
fn base_rect(fit: Fit, iw: f32, ih: f32, w: f32, h: f32, full: (u32, u32), px_scale: f32) -> (f32, f32, f32, f32) {
    let (dw, dh) = match fit {
        Fit::Contain => return fit_rect(iw, ih, w, h),
        Fit::Cover => {
            let s = (w / iw.max(1.0)).max(h / ih.max(1.0));
            (iw * s, ih * s)
        }
        Fit::Stretch => (w, h),
        Fit::Actual if full.0 > 0 && px_scale > 0.0 => (full.0 as f32 / px_scale, full.1 as f32 / px_scale),
        Fit::Actual => return fit_rect(iw, ih, w, h),
    };
    ((w - dw) / 2.0, (h - dh) / 2.0, dw, dh)
}

pub fn fit_rect(iw: f32, ih: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
    let s = (w / iw.max(1.0)).min(h / ih.max(1.0));
    let (dw, dh) = (iw * s, ih * s);
    ((w - dw) / 2.0, (h - dh) / 2.0, dw, dh)
}

/// The fitted rectangle `fit` after a zoom and pan in a `w`x`h` pane.
pub fn zoomed(fit: (f32, f32, f32, f32), w: f32, h: f32, zoom: f32, pan: (f32, f32)) -> (f32, f32, f32, f32) {
    let (zw, zh) = (fit.2 * zoom, fit.3 * zoom);
    (w / 2.0 - zw / 2.0 + pan.0, h / 2.0 - zh / 2.0 + pan.1, zw, zh)
}

/// From this many screen pixels per picture pixel a picture is enlarged without
/// smoothing.
const NEAREST_FROM: f32 = 2.0;

/// The part a `w`x`h` pane shows of a `full`-sized picture, as fractions of the
/// picture [x0, y0, x1, y1], and the size to cut it at. None when nothing of it
/// is on screen.
///
/// The picture is placed at `place` (x, y, width, height in logical pixels).
/// The size is that of its source pixels, but no more than the screen pixels it
/// covers (`px_scale` device pixels per logical pixel).
pub fn visible_part(
    full: (u32, u32),
    place: (f32, f32, f32, f32),
    w: f32,
    h: f32,
    px_scale: f32,
    upscale: bool,
) -> Option<([f32; 4], (u32, u32))> {
    let (ox, oy, dw, dh) = place;
    if dw <= 0.0 || dh <= 0.0 || full.0 == 0 || full.1 == 0 {
        return None;
    }
    let frac = |v: f32, len: f32| (v / len).clamp(0.0, 1.0);
    let n = [frac(-ox, dw), frac(-oy, dh), frac(w - ox, dw), frac(h - oy, dh)];
    if n[2] <= n[0] || n[3] <= n[1] {
        return None;
    }
    let size = |a: f32, b: f32, src: u32, shown: f32| {
        let source = (b - a) * src as f32;
        let screen = (b - a) * shown * px_scale;
        // Enlarged pictures are cut at screen size (scaled up without
        // smoothing); others at no more than their own pixels.
        if upscale { screen } else { source.min(screen) }.round().max(1.0) as u32
    };
    Some((n, (size(n[0], n[2], full.0, dw), size(n[1], n[3], full.1, dh))))
}

impl Pane {
    /// Whether the view shows the picture larger than `frame` holds it, and the
    /// full-size picture has more to give. Cut-outs are drawn then.
    pub fn wants_detail(&self) -> bool {
        let Some(frame) = &self.frame else { return false };
        // Nor an animation, which a cut-out of its first frame would cover.
        if self.video.is_some()
            || self.shown.is_none()
            || self.rect.2 <= 0.0
            || self.sphere.is_some()
            || frame.frame_count() > 1
        {
            return false;
        }
        let sz = frame.size(0);
        let have = i32::from(sz.width).max(i32::from(sz.height)).max(1) as f32;
        let full = self.full.0.max(self.full.1) as f32;
        let shown = self.drawn_long_px();
        (full > have * 1.05 && shown > have * 1.05) || self.enlarged()
    }

    /// Whether a sharper decode of the whole picture is under way that will hold all that is
    /// drawn. The full-size picture need not be read beside it then.
    pub fn sharper_comes(&self) -> bool {
        self.frame_long < self.decoded_long
            && self.drawn_long_px() <= self.decoded_long as f32 * 1.05
            && !self.enlarged()
    }

    /// Whether a still picture, zoomed in by the user, is shown at
    /// `NEAREST_FROM` screen pixels per picture pixel or more.
    ///
    /// From there it is scaled up without smoothing, so pixel art and fine
    /// detail stay crisp instead of going soft. Fitted pictures stay smooth.
    pub fn enlarged(&self) -> bool {
        let Some(frame) = &self.frame else { return false };
        if self.zoom <= 1.0 || self.video.is_some() || frame.frame_count() > 1 || self.rect.2 <= 0.0 || self.full.0 == 0
        {
            return false;
        }
        let shown = self.drawn_long_px();
        shown / self.full.0.max(self.full.1) as f32 >= NEAREST_FROM
    }

    fn drawn_long_px(&self) -> f32 {
        let (_, _, w, _) = self.rect;
        let fit = self.base(self.full.0 as f32, self.full.1 as f32);
        fit.2.max(fit.3) * self.zoom * (self.px_size.0 as f32 / w)
    }

    /// How far the picture reaches past the pane on either side, across and
    /// down (0 where it fits). Actual size and Fill overflow at zoom 1.
    pub fn overflow(&self) -> (f32, f32) {
        let (_, _, w, h) = self.rect;
        let (_, _, bw, bh) = self.base(self.full.0 as f32, self.full.1 as f32);
        (((bw * self.zoom - w) / 2.0).max(0.0), ((bh * self.zoom - h) / 2.0).max(0.0))
    }

    /// Whether dragging moves the picture, which it does zoomed in, or larger
    /// than the pane, or looked around in as a sphere.
    pub fn can_pan(&self) -> bool {
        if self.sphere.is_some() {
            return true;
        }
        let (ox, oy) = self.overflow();
        self.zoom > 1.0 || ox > 0.5 || oy > 0.5
    }

    /// Keeps a drag at zoom 1 within the edges of a picture larger than the
    /// pane (actual size, Fill), along the sides where it overflows. Zoomed in,
    /// the drag stays free.
    pub fn keep_in_view(&mut self) {
        if self.zoom > 1.0 {
            return;
        }
        self.clamp_pan();
    }

    /// Pans no further than the picture reaches past the pane.
    ///
    /// This is for a view carried over to another picture (Z, sync), which may
    /// be smaller and would otherwise sit off screen. Zoomed in, where a drag
    /// is free, the view is kept as long as the picture still covers the pane's
    /// middle.
    pub fn clamp_pan(&mut self) {
        let (ox, oy) = self.overflow();
        let (ox, oy) = if self.zoom > 1.0 {
            let (_, _, bw, bh) = self.base(self.full.0 as f32, self.full.1 as f32);
            (ox.max(bw * self.zoom / 2.0), oy.max(bh * self.zoom / 2.0))
        } else {
            (ox, oy)
        };
        self.pan = (self.pan.0.clamp(-ox, ox), self.pan.1.clamp(-oy, oy));
    }

    /// Where the picture sits in the pane now (x, y, width, height).
    pub fn placement(&self) -> (f32, f32, f32, f32) {
        let (_, _, w, h) = self.rect;
        zoomed(self.base(self.full.0 as f32, self.full.1 as f32), w, h, self.zoom, self.pan)
    }

    /// Where an `iw`x`ih` picture sits in this pane under its fit, before
    /// zoom.
    pub fn base(&self, iw: f32, ih: f32) -> (f32, f32, f32, f32) {
        let (_, _, w, h) = self.rect;
        base_rect(self.fit, iw, ih, w, h, self.full, self.px_size.0 as f32 / w.max(1.0))
    }
}

/// The long side to decode a picture of `full` size at for cut-outs. That is
/// all of it, unless it has more than 250 megapixels (a gigabyte in memory).
/// Then it is as large as fits in that.
pub fn full_res_long(full: (u32, u32)) -> u32 {
    const MAX_PIXELS: f64 = 250e6;
    let (w, h) = (f64::from(full.0.max(1)), f64::from(full.1.max(1)));
    let long = w.max(h);
    if w * h <= MAX_PIXELS {
        return long as u32;
    }
    (long * (MAX_PIXELS / (w * h)).sqrt()) as u32
}

/// The longest side a picture is decoded at for the whole view. Zooming further
/// shows cut-outs of the full-size picture instead (GPUs refuse textures much
/// larger, and memory would balloon).
pub const WHOLE_MAX: u32 = 8192;

/// Where `x` falls along a bar starting at `left` and `width` wide, from 0 at
/// its left end to 1 at its right. Outside it, the nearer end.
pub fn fraction_at(x: f32, left: f32, width: f32) -> f32 {
    ((x - left) / width.max(1.0)).clamp(0.0, 1.0)
}

/// The second the seek preview shows for fraction `f` of a `dur` second video.
///
/// It goes in whole seconds (or 1% steps of a long video), so nearby pointer
/// positions share one grabbed frame. It is never the very end, where there may
/// be no frame to grab.
fn preview_second(f: f32, dur: f64) -> f64 {
    let step = (dur / 100.0).max(1.0);
    ((f64::from(f) * dur / step).round() * step).min(dur - 0.5).max(0.0)
}

/// The next volume after the book `current` among `items` (a pane's position
/// and file), or the previous one when `fwd` is false.
///
/// That is the book in its folder that comes right after it, or right before
/// it, in name order, whatever order the list is in.
pub fn volume_beside<'a>(
    current: &Path,
    items: impl IntoIterator<Item = (usize, &'a Path)>,
    fwd: bool,
) -> Option<usize> {
    use std::cmp::Ordering;
    let folder = current.parent()?;
    let mut best: Option<(usize, &Path)> = None;
    for (k, p) in items {
        if p.parent() != Some(folder) || crate::media::kind_of(p) != Some(crate::media::Kind::Book) {
            continue;
        }
        let order = crate::media::natural_cmp(p, current);
        let on_side = if fwd { order == Ordering::Greater } else { order == Ordering::Less };
        let closer = best.is_none_or(|(_, b)| {
            let o = crate::media::natural_cmp(p, b);
            if fwd { o == Ordering::Less } else { o == Ordering::Greater }
        });
        if on_side && closer {
            best = Some((k, p));
        }
    }
    best.map(|(k, _)| k)
}

/// Where a step past either end of the book at `pos` in `items` (each
/// position's file) goes. Returns the position and whether the step went round.
///
/// That is the next volume of its folder by name, or the one before with `fwd`
/// false. Past the last volume, it is the next item of the list that is not one
/// of those volumes, and with none, the first volume again.
pub fn book_step(pos: usize, items: &[&Path], fwd: bool) -> Option<(usize, bool)> {
    let current = *items.get(pos)?;
    let listed = || items.iter().copied().enumerate();
    if let Some(next) = volume_beside(current, listed(), fwd) {
        return Some((next, false));
    }
    let folder = current.parent();
    let in_series = |p: &Path| p.parent() == folder && crate::media::kind_of(p) == Some(crate::media::Kind::Book);
    let n = items.len();
    for k in 1..n {
        let at = if fwd { (pos + k) % n } else { (pos + n - k) % n };
        if !in_series(items[at]) {
            let round = if fwd { at < pos } else { at > pos };
            return Some((at, round));
        }
    }
    // Only the series in the list: round to its first volume (its last,
    // going back).
    let ends = listed().filter(|(_, p)| in_series(p));
    let end = if fwd {
        ends.min_by(|a, b| crate::media::natural_cmp(a.1, b.1))
    } else {
        ends.max_by(|a, b| crate::media::natural_cmp(a.1, b.1))
    }?;
    Some((end.0, true))
}

/// Where a list played in order goes on after a step from `from` to `to`. A
/// volume whose series ends before `from` is passed over with the others of it,
/// as after it the list would be back there, over and over. None at the end.
pub fn past_series_behind(from: usize, to: usize, items: &[&Path]) -> Option<usize> {
    let is_book = |p: &Path| crate::media::kind_of(p) == Some(crate::media::Kind::Book);
    let volumes = |a: usize, b: usize| is_book(items[a]) && is_book(items[b]) && items[a].parent() == items[b].parent();
    // On in its own series.
    if volumes(from, to) {
        return Some(to);
    }
    let leads_back = |at: usize| {
        let series = (0..items.len()).filter(|&k| volumes(k, at));
        series.max_by(|&a, &b| crate::media::natural_cmp(items[a], items[b])).is_some_and(|last| last <= from)
    };
    (to..items.len()).find(|&at| !leads_back(at))
}

/// The shortest A-B loop the marks can be dragged to, in seconds.
pub const AB_MIN: f64 = 0.5;

/// The A-B loop `ab` of a video `dur` long once its end (`b`) or its start is
/// dragged to `t` seconds. It is kept inside the video and `AB_MIN` from the
/// other end. None while the length is not known yet, right after the video was
/// opened. B went to 0 then, before A.
pub fn drag_ab(ab: (f64, f64), b: bool, t: f64, dur: f64) -> Option<(f64, f64)> {
    let (a0, b0) = ab;
    (dur > 0.0).then(|| {
        if b { (a0, t.min(dur).max(a0 + AB_MIN).min(dur)) } else { (t.max(0.0).min(b0 - AB_MIN).max(0.0), b0) }
    })
}

#[cfg(test)]
mod volume_tests {
    use super::volume_beside;
    use std::path::{Path, PathBuf};

    #[test]
    fn the_next_volume_is_the_next_book_of_its_folder_by_name() {
        // Listed newest first, with a picture, another series' folder and
        // a video between the volumes.
        let list: Vec<PathBuf> = [
            "/m/A/vol10.cbz",
            "/m/A/cover.jpg",
            "/m/B/vol2.cbz",
            "/m/A/vol2.cbz",
            "/m/A/vol1.cbz",
            "/m/A/clip.mp4",
            "/m/A/extra/vol3.cbz",
            "/m/A/vol9.cbr",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        let items = || list.iter().enumerate().map(|(k, p)| (k, p.as_path()));
        let at = |p: &str, fwd| volume_beside(Path::new(p), items(), fwd);
        assert_eq!(at("/m/A/vol1.cbz", true), Some(3), "vol2, not B's");
        assert_eq!(at("/m/A/vol2.cbz", true), Some(7), "vol9: not in the subfolder");
        assert_eq!(at("/m/A/vol9.cbr", true), Some(0), "vol10 after vol9");
        assert_eq!(at("/m/A/vol10.cbz", true), None, "the last volume");
        assert_eq!(at("/m/A/vol10.cbz", false), Some(7));
        assert_eq!(at("/m/A/vol1.cbz", false), None, "the first volume");
        assert_eq!(at("/m/B/vol2.cbz", true), None, "alone in its folder");
    }

    /// Played in order, a list goes on past volumes whose last is behind, as they
    /// would lead back to where it was.
    #[test]
    fn a_list_played_in_order_does_not_go_back_through_a_series() {
        let past = |list: &[&str], from, to| {
            let paths: Vec<&Path> = list.iter().map(Path::new).collect();
            super::past_series_behind(from, to, &paths)
        };
        let desc = ["/m/A/3.cbz", "/m/A/2.mp4", "/m/A/1.cbz", "/m/A/0.jpg"];
        assert_eq!(past(&desc, 1, 2), Some(3), "1.cbz would go on to 3.cbz");
        assert_eq!(past(&desc[..3], 1, 2), None, "nothing is left");
        assert_eq!(past(&desc, 2, 0), Some(0), "on in the series itself");
        let asc = ["/m/A/1.cbz", "/m/A/2.mp4", "/m/A/3.cbz", "/m/A/4.jpg"];
        assert_eq!(past(&asc, 1, 2), Some(2), "its last volume is ahead");
        assert_eq!(past(&["/m/A/1.cbz", "/m/A/2.mp4", "/m/B/1.cbz"], 1, 2), Some(2), "another series");
        let two = ["/m/A/2.cbz", "/m/B/2.cbz", "/m/A/1.cbz", "/m/B/1.cbz", "/m/end.jpg"];
        assert_eq!(past(&two, 1, 2), Some(4), "both series are over");
        assert_eq!(past(&["/m/A/2.cbz", "/m/B/x.cbz", "/m/A/1.cbz"], 1, 2), None, "from a book of another folder");
    }

    #[test]
    fn past_the_last_volume_the_list_goes_on_outside_the_series() {
        use super::book_step;
        let step = |list: &[&str], from: usize, fwd| {
            let paths: Vec<&Path> = list.iter().map(Path::new).collect();
            book_step(from, &paths, fwd)
        };
        // Listed newest first: 3, 2, 1. Forward from 1 reads 2, then 3,
        // then (nothing else) 1 again, gone round; never back to 2.
        let desc = ["/m/A/v3.cbz", "/m/A/v2.cbz", "/m/A/v1.cbz"];
        assert_eq!(step(&desc, 2, true), Some((1, false)));
        assert_eq!(step(&desc, 1, true), Some((0, false)));
        assert_eq!(step(&desc, 0, true), Some((2, true)));
        assert_eq!(step(&desc, 2, false), Some((0, true)), "back from the first: the last");
        // Another folder's book and a picture in the list: after the last
        // volume, the next of them in list order.
        let mixed = ["/m/A/v1.cbz", "/m/A/pic.jpg", "/m/A/v2.cbz", "/m/B/x.cbz"];
        assert_eq!(step(&mixed, 0, true), Some((2, false)));
        assert_eq!(step(&mixed, 2, true), Some((3, false)), "B's book, not the picture before");
        assert_eq!(step(&mixed, 0, false), Some((3, true)), "back past v1: round to the end");
        let wrapped = ["/m/B/x.cbz", "/m/A/v1.cbz", "/m/A/v2.cbz"];
        assert_eq!(step(&wrapped, 2, true), Some((0, true)), "round to the start");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(entry: usize) -> Ready {
        let strip = crate::pixels::Bgra { width: 1, height: 1, pixels: vec![0; 4] };
        Ready {
            sphere: None,
            entry,
            long: 1,
            image: crate::render_images::to_render_image(strip.clone()).unwrap(),
            strip,
            full: (1, 1),
            partial: false,
            complete: true,
            first_missing: false,
        }
    }

    #[test]
    fn regression_new_generation_clears_pending_decodes() {
        let mut p = Pane::empty();
        p.detail_busy = true;
        p.detail_again = true;
        p.strip_loading.push(PathBuf::from("page.png"));
        p.begin_item(false);
        assert!(!p.detail_busy && !p.detail_again, "the new item can request its own crop");
        assert!(p.strip_loading.is_empty(), "old page requests cannot block the new generation");
    }

    #[test]
    fn beginning_an_item_preserves_only_locked_still_views() {
        for (locked, video_next, expected_view) in [
            (false, false, (1.0, (0.0, 0.0))),
            (false, true, (1.0, (0.0, 0.0))),
            (true, false, (3.0, (20.0, -10.0))),
            (true, true, (1.0, (0.0, 0.0))),
        ] {
            let mut p = pane(3);
            p.lock_view = locked;
            p.zoom = 3.0;
            p.pan = (20.0, -10.0);
            p.drag = Some((1.0, 2.0));
            p.scroll = 40.0;
            p.error = Some(PaneError { reason: "pane.reason_format", name: None });
            p.time = (12.0, 20.0);
            p.has_motion = true;
            p.preview_busy = true;
            p.paused = true;
            p.queue.pos = 1;
            p.page = 7;
            p.queue.upcoming = Some(2);
            p.auto_step = true;
            p.auto_step_next = true;
            p.glide_stopped = true;
            p.chapters = vec![2.0];
            p.detail_busy = true;
            p.detail_again = true;
            let frame = ready(0);
            p.shown = Some(0);
            p.frame = Some(frame.image.clone());
            p.glass_src = Some(frame.strip);
            p.decoded_long = 1;
            p.full = (1, 1);
            p.full_res = Some((0, Arc::new(ready(0).strip)));
            p.full_res_loading = Some(0);
            let detail = ready(0).image;
            let motion = ready(0).image;
            let preview = ready(0).image;
            p.detail = Some((detail.clone(), [0.0; 4]));
            p.motion_frame = Some(motion.clone());
            p.preview = Some(((0, 4), preview.clone()));
            let generation = p.generation;
            let before = Instant::now();
            let gone = p.begin_item(video_next);
            assert_eq!((p.zoom, p.pan), expected_view, "locked={locked}, video={video_next}");
            assert_ne!(p.generation, generation);
            assert_ne!(p.generation, Pane::empty().generation, "generations are process-wide");
            assert!(p.shown_at >= before);
            assert!(p.drag.is_none() && p.error.is_none() && p.shown.is_none());
            assert_eq!((p.scroll, p.time), (0.0, (0.0, 0.0)));
            assert!(!p.has_motion && !p.preview_busy);
            assert!(p.full_res.is_none() && p.full_res_loading.is_none());
            assert!(p.detail.is_none() && p.motion_frame.is_none());
            assert_eq!(gone.len(), 2);
            assert!(Arc::ptr_eq(&gone[0], &detail));
            assert!(Arc::ptr_eq(&gone[1], &motion));
            assert!(Arc::ptr_eq(p.frame.as_ref().unwrap(), &frame.image));
            assert!(Arc::ptr_eq(&p.ready[0].image, &frame.image));
            // Preview and chapters are cleared only after a video starts successfully.
            assert!(Arc::ptr_eq(&p.preview.as_ref().unwrap().1, &preview));
            assert_eq!(p.chapters, vec![2.0]);
            assert!(p.paused);
            assert!(!p.detail_busy && !p.detail_again);
            // Beginning a load is not a queue jump (nor a library remap).
            assert_eq!((p.pos, p.page, p.upcoming), (1, 7, Some(2)));
            assert!(p.auto_step && p.auto_step_next && p.glide_stopped);
            p.jump(2);
            assert_eq!((p.pos, p.page, p.upcoming), (2, 0, None));
            assert!(!p.auto_step && !p.auto_step_next && !p.glide_stopped);
        }
    }

    #[test]
    fn a_smaller_sharpening_finishing_last_is_not_shown() {
        let mut p = pane(1);
        p.decoded_long = 1000;
        // Zoomed in twice: 2000 asked for, then 4000.
        assert!(p.request_sharper(2000));
        assert!(p.request_sharper(4000));
        // 4000 finishes first and shows; 2000 finishing after it does not.
        assert!(p.sharper_arrived(4000));
        assert!(!p.sharper_arrived(2000));
        // In order, each shows as it comes.
        let mut p = pane(1);
        p.decoded_long = 1000;
        assert!(p.request_sharper(2000));
        assert!(p.sharper_arrived(2000));
    }

    /// Of the two book views kept, the one wanted again stays when the next
    /// comes, though it was decoded first.
    #[test]
    fn a_book_view_wanted_again_is_not_the_one_let_go() {
        let key = |long: u32| -> BookKey { (Vec::new(), false, long, false) };
        let mut p = pane(1);
        p.keep_book_ready(key(1), ready(0));
        p.keep_book_ready(key(4), ready(0));
        assert!(p.still_wants_book(&key(1)) && !p.still_wants_book(&key(3)));
        p.keep_book_ready(key(3), ready(0));
        assert!(p.take_book_ready(&key(1)).is_some() && p.take_book_ready(&key(3)).is_some());
        assert!(p.take_book_ready(&key(4)).is_none());
    }

    /// A picture left while a sharper decode is on its way is kept as what
    /// it is, so coming back to it asks for the sharper one again.
    #[test]
    fn a_picture_left_before_it_was_sharp_is_not_kept_as_sharp() {
        let mut p = pane(2);
        let shown = ready(0);
        p.shown = Some(0);
        p.frame = Some(shown.image);
        p.glass_src = Some(shown.strip);
        (p.decoded_long, p.frame_long) = (1000, 1000);
        assert!(p.request_sharper(2000));
        p.queue.pos = 1;
        p.begin_item(false);
        assert!(p.take_ready(0, 2000).is_none(), "it was never decoded that large");
        assert_eq!(p.take_ready(0, 1000).map(|r| r.long), Some(1000));
    }

    #[test]
    fn sharpening_requires_more_than_twenty_five_percent() {
        for have in [0, 1, 3, 4, 100, 103, 8192] {
            let mut p = pane(1);
            p.decoded_long = have;
            let threshold = have + have / 4;
            assert!(!p.request_sharper(threshold));
            assert_eq!(p.decoded_long, have);
            assert!(p.request_sharper(threshold + 1));
            assert_eq!(p.decoded_long, threshold + 1);
            assert!(!p.request_sharper(have));
        }
    }

    #[test]
    fn cache_eviction_releases_other_images_but_never_the_displayed_arc() {
        for books in [false, true] {
            for replace in [false, true] {
                let mut p = pane(1);
                let shown = ready(0);
                let frame = shown.image.clone();
                let other = ready(1);
                let other_image = other.image.clone();
                p.frame = Some(frame.clone());
                let mut keep = |r: Ready| {
                    if books {
                        p.keep_book_ready((vec![PathBuf::from(r.entry.to_string())], false, 1, false), r)
                    } else {
                        p.keep(r)
                    }
                };
                assert!(keep(shown).is_empty());
                assert!(keep(other).is_empty());
                let mut gone = Vec::new();
                if replace {
                    gone.extend(keep(ready(0)));
                    gone.extend(keep(ready(1)));
                } else {
                    for entry in 2..6 {
                        gone.extend(keep(ready(entry)));
                    }
                }
                assert!(!gone.iter().any(|i| Arc::ptr_eq(i, &frame)));
                assert!(gone.iter().any(|i| Arc::ptr_eq(i, &other_image)));
                assert!(Arc::ptr_eq(p.frame.as_ref().unwrap(), &frame));
            }
        }
    }

    #[test]
    fn clearing_both_caches_keeps_the_displayed_arc() {
        let mut p = pane(1);
        let shown = ready(0);
        let frame = shown.image.clone();
        p.frame = Some(frame.clone());
        p.keep(shown);
        p.keep_book_ready((vec![], false, 1, false), Ready { image: frame.clone(), ..ready(0) });
        let other = ready(1);
        let other_image = other.image.clone();
        p.keep(other);
        let gone = p.clear_ready();
        assert_eq!(gone.len(), 1);
        assert!(Arc::ptr_eq(&gone[0], &other_image));
        assert!(Arc::ptr_eq(p.frame.as_ref().unwrap(), &frame));
        assert!(p.ready.is_empty() && p.book_ready.is_empty());
    }

    #[test]
    fn the_seek_bar_maps_the_pointer_to_a_fraction() {
        assert_eq!(fraction_at(150.0, 100.0, 200.0), 0.25);
        assert_eq!(fraction_at(50.0, 100.0, 200.0), 0.0);
        assert_eq!(fraction_at(400.0, 100.0, 200.0), 1.0);
        // A bar not laid out yet (no width) does not divide by zero.
        assert_eq!(fraction_at(100.5, 100.0, 0.0), 0.5);
    }

    #[test]
    fn previews_snap_to_seconds_and_stay_off_the_end() {
        // Short video: whole seconds.
        assert_eq!(preview_second(0.26, 10.0), 3.0);
        // Long video: 1% steps (36 s of an hour).
        assert_eq!(preview_second(0.5, 3600.0), 1800.0);
        assert_eq!(preview_second(0.51, 3600.0), 1836.0);
        // The end is pulled back half a second; under a second it is 0.
        assert_eq!(preview_second(1.0, 10.0), 9.5);
        assert_eq!(preview_second(1.0, 0.3), 0.0);
    }

    fn pane(n: usize) -> Pane {
        let mut p = Pane::empty();
        p.queue.items = (0..n).collect();
        p
    }

    /// Sent back before mpv went anywhere, a video is not there yet though
    /// it is past the place. It took the place it left for the one to keep.
    #[test]
    fn a_video_sent_back_is_not_there_until_it_went_back() {
        let mut back = BackAt {
            path: "/v.mp4".into(),
            at: 30.0,
            ab: None,
            ab_off: None,
            tracks: None,
            scroll: 0.0,
            end_seen: false,
            sent_back: false,
        };
        assert!(!back.reached(0.0, 60.0) && !back.reached(30.0, 0.0), "not read yet");
        assert!(back.reached(29.5, 60.0) && back.reached(45.0, 60.0));
        (back.at, back.sent_back) = (20.0, true);
        assert!(!back.reached(30.0, 60.0), "still where it was");
        assert!(back.reached(20.3, 60.0));
    }

    /// The mark taken off at the end stays off while the video opens again
    /// there, which says 0 at first.
    #[test]
    fn an_end_seen_lasts_while_the_video_opens_again() {
        let mut p = pane(1);
        assert!(p.video_finished(58.0, 60.0));
        p.end_seen = true;
        for (pos, dur) in [(58.0, 60.0), (0.0, 0.0), (0.0, 60.0), (58.0, 60.0)] {
            assert!(!p.video_finished(pos, dur), "{pos} of {dur}");
        }
        assert!(!p.video_finished(30.0, 60.0));
        assert!(p.video_finished(58.0, 60.0), "seen again");
    }

    #[test]
    fn a_shuffle_step_picked_before_the_list_changed_is_picked_anew() {
        let mut rng = Rng::of(1);
        let mut p = pane(50);
        p.order = PlayOrder::Shuffle;
        // Picked ahead in a long list, then the pane is given a short one.
        let mut u = p.peek_next(&mut rng).unwrap();
        while u < 5 {
            p.queue.upcoming = None;
            u = p.peek_next(&mut rng).unwrap();
        }
        p.queue.items = (0..5).collect();
        p.queue.pos = 0;
        p.step(1, &mut rng);
        assert!(p.pos < 5, "{}", p.pos);
        // Jumped onto the step picked ahead: the next step goes elsewhere.
        let u = p.peek_next(&mut rng).unwrap();
        p.queue.pos = u;
        p.step(1, &mut rng);
        assert_ne!(p.pos, u);
    }

    /// The play order button goes in order, shuffled, round and round, and for
    /// a video one again and again. A picture skips that last one.
    #[test]
    fn the_play_order_button_skips_repeat_one_for_a_picture() {
        let mut p = Pane::empty();
        assert_eq!(p.mode(false), PlayOrder::Loop, "round and round at first");
        let mut seen = Vec::new();
        for _ in 0..4 {
            p.next_mode(false);
            seen.push(p.mode(false));
        }
        assert_eq!(seen, [PlayOrder::InOrder, PlayOrder::Shuffle, PlayOrder::Loop, PlayOrder::InOrder]);
        let mut seen = Vec::new();
        for _ in 0..4 {
            p.next_mode(true);
            seen.push(p.mode(true));
        }
        assert_eq!(seen, [PlayOrder::Shuffle, PlayOrder::Loop, PlayOrder::RepeatOne, PlayOrder::InOrder]);
        // Repeat one set on a video is round and round on a picture.
        for _ in 0..3 {
            p.next_mode(true);
        }
        assert_eq!((p.mode(true), p.mode(false)), (PlayOrder::RepeatOne, PlayOrder::Loop));
    }

    /// Shuffle in a book-like view puts the list in one random order, the
    /// picture on screen first, and gives the list back as it was.
    #[test]
    fn a_random_order_starts_at_the_picture_shown_and_goes_back() {
        let mut rng = Rng::of(7);
        let list: Vec<usize> = (10..40).collect();
        let mut p = Pane { queue: Queue { items: list.clone(), pos: 12, ..Queue::default() }, ..Pane::empty() };
        let shown = p.current();
        p.arrange(false, &mut rng);
        assert_eq!((p.items.clone(), p.pos), (list.clone(), 12), "in order already");
        p.arrange(true, &mut rng);
        assert_eq!((p.current(), p.pos), (shown, 0));
        assert_ne!(p.items, list);
        let mut sorted = p.items.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, list, "each once");
        assert_eq!(p.unshuffled.as_ref(), Some(&list));
        // Asked again, the order made stays.
        let order = p.items.clone();
        p.arrange(true, &mut rng);
        assert_eq!(p.items, order);
        // Back from further on, still on the picture shown.
        p.queue.pos = 5;
        let shown = p.current();
        p.arrange(false, &mut rng);
        assert_eq!((p.current(), p.items.clone(), p.unshuffled.clone()), (shown, list, None));
    }

    #[test]
    fn steps_wrap_around_and_shuffle_never_repeats() {
        let mut rng = Rng::of(7);
        let mut p = pane(3);
        p.step(-1, &mut rng);
        assert_eq!(p.pos, 2);
        p.step(1, &mut rng);
        assert_eq!(p.pos, 0);
        p.step(4, &mut rng);
        assert_eq!(p.pos, 1);
        p.order = PlayOrder::Shuffle;
        for _ in 0..50 {
            let before = p.pos;
            p.step(1, &mut rng);
            assert_ne!(p.pos, before);
            assert!(p.pos < 3);
        }
        // An empty pane stays put.
        let mut empty = pane(0);
        empty.step(1, &mut rng);
        assert_eq!(empty.pos, 0);
    }

    #[test]
    fn holding_back_in_shuffle_keeps_a_bounded_history() {
        let mut rng = Rng::of(5);
        let mut p = pane(2);
        p.order = PlayOrder::Shuffle;
        for _ in 0..5000 {
            p.step(-1, &mut rng);
        }
        assert!(p.shuffle_ahead.len() <= 1000, "{} steps kept", p.shuffle_ahead.len());
    }

    #[test]
    fn shuffle_goes_back_through_what_was_shown() {
        let mut rng = Rng::of(11);
        let mut p = pane(20);
        p.order = PlayOrder::Shuffle;
        let mut seen = vec![p.pos];
        for _ in 0..5 {
            p.step(1, &mut rng);
            seen.push(p.pos);
        }
        // Back: the same pictures, latest first.
        for want in seen.iter().rev().skip(1) {
            p.step(-1, &mut rng);
            assert_eq!(p.pos, *want);
        }
        // Forward again: where it was, and the next step is decoded ahead.
        assert_eq!(p.peek_next(&mut rng), Some(seen[1]));
        for want in &seen[1..] {
            p.step(1, &mut rng);
            assert_eq!(p.pos, *want);
        }
        // Past the first shown: another picture at random, and forward from
        // there comes back.
        let mut q = pane(20);
        q.order = PlayOrder::Shuffle;
        q.step(-1, &mut rng);
        assert_ne!(q.pos, 0);
        q.step(1, &mut rng);
        assert_eq!(q.pos, 0);
        // Going back, what was shown before is decoded ahead.
        p.went_back = true;
        assert_eq!(p.peek(&mut rng), Some(seen[4]));
        // Shuffle off, or a new list: the history is forgotten.
        q.step(1, &mut rng);
        q.jump(3);
        q.step(-1, &mut rng);
        assert_ne!(q.pos, 3);
        q.order = PlayOrder::Loop;
        q.step(-1, &mut rng);
        q.order = PlayOrder::Shuffle;
        assert!(q.shuffle_back.is_empty() && q.shuffle_ahead.is_empty());
    }

    #[test]
    fn play_starts_a_slideshow_then_pauses_it() {
        let mut p = pane(2);
        assert!(!p.playing());
        p.play_pause();
        assert!(p.slideshow && p.playing());
        p.play_pause();
        assert!(p.slideshow && p.paused && !p.playing());
        p.play_pause();
        assert!(p.playing());
    }

    #[test]
    fn slides_advance_only_when_running_and_due() {
        let mut p = pane(2);
        p.interval = Duration::ZERO;
        assert!(!p.slide_due());
        p.play_pause();
        assert!(p.slide_due());
        p.toggle_pause();
        assert!(!p.slide_due());
        p.toggle_pause();
        p.interval = Duration::from_secs(60);
        assert!(!p.slide_due());
    }

    #[test]
    fn slideshow_interval_moves_one_second_within_1_to_60() {
        let mut p = pane(1);
        let mut at = |secs: u64, dir: i32| {
            p.interval = Duration::from_secs(secs);
            p.step_interval(dir);
            p.interval.as_secs()
        };
        assert_eq!(at(5, 1), 6);
        assert_eq!(at(5, -1), 4);
        assert_eq!(at(1, -1), 1);
        assert_eq!(at(60, 1), 60);
        assert_eq!(at(0, -1), 1);
    }

    #[test]
    fn speed_steps_along_the_list_and_resets() {
        let mut p = pane(1);
        p.step_speed(1);
        assert_eq!(p.speed, 1.25);
        for _ in 0..20 {
            p.step_speed(1);
        }
        assert_eq!(p.speed, 4.0, "stops at the fastest");
        p.step_speed(0);
        assert_eq!(p.speed, 1.0);
        for _ in 0..20 {
            p.step_speed(-1);
        }
        assert_eq!(p.speed, 0.25, "stops at the slowest");
        // Without a video, frame steps change nothing.
        p.frame_step(true);
        assert!(!p.paused);
    }

    #[test]
    fn volume_stays_between_0_and_the_boost() {
        let mut p = pane(1);
        p.set_volume(140.0);
        assert_eq!(p.volume, 140.0);
        p.set_volume(160.0);
        assert_eq!(p.volume, MAX_VOLUME);
        p.set_volume(-5.0);
        assert_eq!(p.volume, 0.0);
    }

    #[test]
    fn zoom_keeps_the_point_under_the_pointer() {
        let mut p = pane(1);
        p.px_size = (1000, 500);
        p.decoded_long = 1000;
        // Zoom 2x around a point 100 px right of center.
        assert_eq!(p.zoom_by(2.0, (100.0, 0.0)), Some(2000), "needs a sharper decode");
        assert_eq!(p.zoom, 2.0);
        assert_eq!(p.pan, (-100.0, 0.0));
        // The image point under the pointer is the same before and after.
        let under = |p: &Pane| ((100.0 - p.pan.0) / p.zoom, (0.0 - p.pan.1) / p.zoom);
        let before = under(&p);
        assert_eq!(p.zoom_by(1.5, (100.0, 0.0)), Some(3000));
        assert_eq!(under(&p), before);
        // Small steps within the decoded size need no new decode.
        assert_eq!(p.zoom_by(1.1, (0.0, 0.0)), None);
    }

    #[test]
    fn zoom_snaps_to_fit_and_stays_in_range() {
        let mut p = pane(1);
        p.decoded_long = u32::MAX / 2;
        p.zoom_by(2.0, (50.0, 50.0));
        p.zoom_by(1.0 / 1.99, (50.0, 50.0));
        assert_eq!((p.zoom, p.pan), (1.0, (0.0, 0.0)));
        for _ in 0..40 {
            p.zoom_by(0.5, (0.0, 0.0));
        }
        assert_eq!(p.zoom, 0.25);
        assert_eq!(p.pan, (0.0, 0.0), "no panning below fit");
        assert_eq!(p.zoom_by(0.5, (0.0, 0.0)), None, "already at the minimum");
        for _ in 0..40 {
            p.zoom_by(2.0, (0.0, 0.0));
        }
        assert_eq!(p.zoom, 16.0);
        p.reset_view();
        assert_eq!((p.zoom, p.pan), (1.0, (0.0, 0.0)));
    }

    #[test]
    fn shuffle_decides_the_next_item_early() {
        let mut rng = Rng::of(11);
        let mut p = pane(10);
        assert_eq!(p.peek_next(&mut rng), Some(1), "in order without shuffle");
        assert_eq!(p.peek(&mut rng), Some(1));
        p.went_back = true;
        assert_eq!(p.peek(&mut rng), Some(p.items.len() - 1), "round to the last one going back");
        p.jump(0);
        assert_eq!(p.peek(&mut rng), Some(1), "forward again after a jump");
        p.order = PlayOrder::Shuffle;
        let next = p.peek_next(&mut rng).unwrap();
        assert_eq!(p.peek_next(&mut rng), Some(next), "asking again gives the same answer");
        p.step(1, &mut rng);
        assert_eq!(p.pos, next);
        assert_eq!(pane(0).peek_next(&mut rng), None);
        let mut one = pane(1);
        one.order = PlayOrder::Shuffle;
        assert_eq!(one.peek_next(&mut rng), Some(0));
    }

    #[test]
    fn actual_size_toggles_with_fit() {
        let mut p = pane(1);
        // A 4000x2000 picture in an 800x400 pane on a 2x screen.
        p.rect = (0.0, 0.0, 800.0, 400.0);
        p.px_size = (1600, 800);
        p.full = (4000, 2000);
        p.decoded_long = 1600;
        assert_eq!(p.toggle_actual_size(), Some(4000));
        assert_eq!(p.zoom, 2.5, "800 logical px wide at 2x is 1600 px; the picture has 4000");
        assert_eq!(p.toggle_actual_size(), None);
        assert_eq!(p.zoom, 1.0);
        // Without a known size, 0 only fits.
        p.full = (0, 0);
        p.toggle_actual_size();
        assert_eq!(p.zoom, 1.0);
    }

    #[test]
    fn a_picture_larger_than_the_pane_pans_only_to_its_edges() {
        let mut p = pane(1);
        // A tall 1000x2000 picture in an 800x400 pane, 1x screen.
        p.rect = (0.0, 0.0, 800.0, 400.0);
        p.px_size = (800, 400);
        p.full = (1000, 2000);
        // Fit: whole picture, nothing to drag.
        assert!(!p.can_pan());
        // Fill: 800 wide, 1600 tall: 600 over the pane above and below.
        p.fit = Fit::Cover;
        assert_eq!(p.overflow(), (0.0, 600.0));
        assert!(p.can_pan());
        p.pan = (50.0, 5000.0);
        p.keep_in_view();
        assert_eq!(p.pan, (0.0, 600.0), "down to the edge, and not across");
        // Actual size: 1000x2000, over on both sides.
        p.fit = Fit::Actual;
        assert_eq!(p.overflow(), (100.0, 800.0));
        // Stretch fills the pane exactly.
        p.fit = Fit::Stretch;
        assert!(!p.can_pan());
    }

    #[test]
    fn a_carried_over_view_is_brought_back_over_a_smaller_picture() {
        let mut p = pane(1);
        p.rect = (0.0, 0.0, 800.0, 600.0);
        p.px_size = (800, 600);
        p.fit = Fit::Actual;
        // Zoomed in 2x and dragged 600 px right on a large picture; the
        // next, 100x100, is 200 px wide at 2x and would sit off screen.
        p.zoom = 2.0;
        p.pan = (600.0, 0.0);
        p.full = (100, 100);
        p.keep_in_view();
        assert_eq!(p.pan, (600.0, 0.0), "a drag zoomed in stays free");
        p.clamp_pan();
        assert_eq!(p.pan, (100.0, 0.0), "the new picture comes back to the middle");
        // A pan the new picture still covers stays as it was.
        p.full = (1000, 400);
        p.pan = (700.0, -300.0);
        p.clamp_pan();
        assert_eq!(p.pan, (700.0, -300.0));
        p.pan = (5000.0, 0.0);
        p.clamp_pan();
        assert_eq!(p.pan, (1000.0, 0.0));
        // At 1x, only as far as the edges.
        p.zoom = 1.0;
        p.pan = (5000.0, 5000.0);
        p.clamp_pan();
        assert_eq!(p.pan, (100.0, 0.0));
    }

    #[test]
    fn split_layouts() {
        assert_eq!(layout(1, true), (1, 1));
        assert_eq!(layout(2, false), (1, 2));
        assert_eq!(layout(2, true), (2, 1));
        assert_eq!(layout(4, false), (2, 2));
    }

    #[test]
    fn media_is_fitted_and_centered() {
        // 2:1 media in a square: full width, centered vertically.
        assert_eq!(fit_rect(200.0, 100.0, 100.0, 100.0), (0.0, 25.0, 100.0, 50.0));
        assert_eq!(fit_rect(100.0, 200.0, 100.0, 100.0), (25.0, 0.0, 50.0, 100.0), "a tall one, across");
        // 200x100 in a 100x100 pane, 2 screen pixels per layout pixel.
        let b = |f| base_rect(f, 200.0, 100.0, 100.0, 100.0, (200, 100), 2.0);
        assert_eq!(b(Fit::Contain), (0.0, 25.0, 100.0, 50.0), "whole picture");
        assert_eq!(b(Fit::Cover), (-50.0, 0.0, 200.0, 100.0), "pane filled, sides cut");
        assert_eq!(b(Fit::Stretch), (0.0, 0.0, 100.0, 100.0), "pane filled, proportions ignored");
        assert_eq!(b(Fit::Actual), (0.0, 25.0, 100.0, 50.0), "200 picture pixels on 200 screen pixels");
        assert_eq!(Fit::from_key("cover"), Some(Fit::Cover));
        assert_eq!(Fit::from_key("nope"), None);
        // Zoom 2 around the center, then pan.
        let fit = fit_rect(200.0, 100.0, 100.0, 100.0);
        assert_eq!(zoomed(fit, 100.0, 100.0, 2.0, (10.0, 0.0)), (-40.0, 0.0, 200.0, 100.0));
    }

    #[test]
    fn full_size_is_capped_at_a_gigabyte() {
        assert_eq!(full_res_long((12000, 8000)), 12000);
        // 40000x20000 is 800 megapixels: decoded at 250.
        let long = full_res_long((40000, 20000));
        assert!((22360..=22361).contains(&long), "{long}");
    }

    #[test]
    fn the_visible_part_is_cut_at_screen_or_source_size() {
        // A 12000x8000 picture fitted into 1200x800 and zoomed 4x about the
        // center: the middle quarter shows, 3000x2000 source pixels on
        // 1200x800 logical (2400x1600 device) pixels.
        let place = zoomed(fit_rect(12000.0, 8000.0, 1200.0, 800.0), 1200.0, 800.0, 4.0, (0.0, 0.0));
        let (n, size) = visible_part((12000, 8000), place, 1200.0, 800.0, 2.0, false).unwrap();
        assert_eq!(n, [0.375, 0.375, 0.625, 0.625]);
        assert_eq!(size, (2400, 1600), "no more than the screen's pixels");
        // At 40x the source pixels are fewer than the screen's: cut at those.
        let place = zoomed(fit_rect(12000.0, 8000.0, 1200.0, 800.0), 1200.0, 800.0, 40.0, (0.0, 0.0));
        let (_, size) = visible_part((12000, 8000), place, 1200.0, 800.0, 2.0, false).unwrap();
        assert_eq!(size, (300, 200));
        // Panned to the left edge, and off screen entirely.
        let place = zoomed(fit_rect(12000.0, 8000.0, 1200.0, 800.0), 1200.0, 800.0, 4.0, (1800.0, 0.0));
        let (n, _) = visible_part((12000, 8000), place, 1200.0, 800.0, 1.0, false).unwrap();
        assert_eq!(n[0], 0.0);
        assert!(visible_part((12000, 8000), (5000.0, 0.0, 100.0, 100.0), 1200.0, 800.0, 1.0, false).is_none());
        // Enlarged: cut at screen size, past the picture's own pixels.
        let place = (0.0, 0.0, 1200.0, 800.0);
        assert_eq!(visible_part((120, 80), place, 1200.0, 800.0, 2.0, false).unwrap().1, (120, 80));
        assert_eq!(visible_part((120, 80), place, 1200.0, 800.0, 2.0, true).unwrap().1, (2400, 1600));
    }

    /// A never passes B in any run of drags, either mark anywhere (past the
    /// other, before the start, past the end), on videos long and shorter than
    /// `AB_MIN`.
    #[test]
    fn the_ab_marks_never_cross() {
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for dur in [0.2, 0.5, 0.75, 1.0, 37.3, 7200.0] {
            for _ in 0..2_000 {
                let mut ab = (0.0, dur);
                for _ in 0..50 {
                    let b = next() < 0.5;
                    // Up to half a video before the start and past the end.
                    let t = (next() * 2.0 - 0.5) * dur;
                    ab = drag_ab(ab, b, t, dur).unwrap();
                    let (a, bb) = ab;
                    assert!(a >= 0.0 && bb <= dur && a <= bb, "dur {dur}: {ab:?}");
                    if dur >= AB_MIN {
                        assert!(bb - a >= AB_MIN - 1e-9, "dur {dur}: {ab:?} closer than AB_MIN");
                    }
                }
            }
        }
    }

    #[test]
    fn the_ab_marks_stay_inside_the_video_and_apart() {
        let ab = (0.0, 60.0);
        assert_eq!(drag_ab(ab, false, 12.0, 60.0), Some((12.0, 60.0)));
        assert_eq!(drag_ab(ab, true, 20.0, 60.0), Some((0.0, 20.0)));
        assert_eq!(drag_ab(ab, false, -3.0, 60.0), Some((0.0, 60.0)), "not before the start");
        assert_eq!(drag_ab(ab, true, 99.0, 60.0), Some((0.0, 60.0)), "not past the end");
        assert_eq!(drag_ab((10.0, 20.0), false, 25.0, 60.0), Some((19.5, 20.0)), "A stops short of B");
        assert_eq!(drag_ab((10.0, 20.0), true, 5.0, 60.0), Some((10.0, 10.5)), "B stops short of A");
        assert_eq!(drag_ab((10.0, 20.0), true, 15.0, 0.0), None, "length not known yet");
    }

    /// A pane 800x400 on a 1x screen with a `frame` sized picture decoded
    /// from a file of `full`.
    fn showing(frame: (u32, u32), full: (u32, u32)) -> Pane {
        let mut p = pane(1);
        p.rect = (0.0, 0.0, 800.0, 400.0);
        p.px_size = (800, 400);
        p.full = full;
        p.shown = Some(0);
        p.decoded_long = frame.0.max(frame.1);
        let pixels = vec![0; (frame.0 * frame.1 * 4) as usize];
        p.frame =
            crate::render_images::to_render_image(crate::pixels::Bgra { width: frame.0, height: frame.1, pixels });
        p
    }

    /// `showing` with two frames, as an animation has.
    fn animated(frame: (u32, u32), full: (u32, u32)) -> Pane {
        let one = || image::Frame::new(image::RgbaImage::new(frame.0, frame.1));
        Pane { frame: Some(Arc::new(RenderImage::new(vec![one(), one()]))), ..showing(frame, full) }
    }

    #[test]
    fn cut_outs_are_drawn_only_when_the_file_has_more_to_show() {
        let zoomed_in = |frame, full, zoom| Pane { zoom, ..showing(frame, full) };
        assert!(!zoomed_in((800, 400), (4000, 2000), 1.0).wants_detail(), "decoded as large as it is drawn");
        assert!(zoomed_in((800, 400), (4000, 2000), 1.5).wants_detail());
        assert!(!zoomed_in((800, 400), (800, 400), 1.5).wants_detail(), "the file has no more");
        // On a 2x screen it is drawn at twice the pixels.
        let mut dense = showing((800, 400), (4000, 2000));
        dense.px_size = (1600, 800);
        assert!(dense.wants_detail());
        // Nothing loaded, or something a cut-out would cover.
        let mut p = zoomed_in((800, 400), (4000, 2000), 4.0);
        p.shown = None;
        assert!(!p.wants_detail(), "the next picture is still being read");
        let mut p = zoomed_in((800, 400), (4000, 2000), 4.0);
        p.sphere = Some(crate::sphere::MODES[0]);
        assert!(!p.wants_detail(), "a panorama");
        assert!(!Pane { zoom: 4.0, ..animated((800, 400), (4000, 2000)) }.wants_detail(), "an animation");
    }

    #[test]
    fn small_pictures_are_enlarged_crisply_only_when_zoomed_in() {
        let at = |full: (u32, u32), zoom| Pane { zoom, ..showing(full, full) }.enlarged();
        assert!(!at((100, 50), 1.0), "fitted, it stays smooth however small");
        assert!(at((100, 50), 1.5));
        assert!(!at((800, 400), 1.9));
        assert!(at((800, 400), 2.0), "two screen pixels for one of the picture's");
        assert!(!at((200, 400), 1.9) && at((200, 400), 2.0), "a tall one goes by its height");
        assert!(!Pane { zoom: 4.0, ..animated((100, 50), (100, 50)) }.enlarged(), "an animation");
        assert!(!at((0, 0), 4.0) && !Pane { zoom: 4.0, ..Pane::empty() }.enlarged());
    }

    #[test]
    fn zoom_asks_for_the_size_the_picture_is_drawn_at() {
        // Fitted, a tall picture is 200x400 in the pane; twice that on a 2x
        // screen.
        let mut p = showing((200, 400), (1000, 2000));
        p.px_size = (1600, 800);
        assert_eq!(p.zoom_by(2.0, (0.0, 0.0)), Some(1600));
        // Before the picture's size or the pane's is known, by the pane.
        let mut p = showing((800, 400), (0, 0));
        assert_eq!(p.zoom_by(2.0, (0.0, 0.0)), Some(1600));
        let mut p = showing((400, 200), (4000, 2000));
        p.rect = (0.0, 0.0, 0.0, 0.0);
        assert_eq!(p.zoom_by(2.0, (0.0, 0.0)), Some(1600));
        // At the limit nothing changes, so nothing is asked for.
        let mut p = showing((800, 400), (4000, 2000));
        p.zoom = 16.0;
        assert_eq!(p.zoom_by(2.0, (0.0, 0.0)), None);
    }

    #[test]
    fn zoom_keeps_the_point_under_the_pointer_in_both_directions() {
        let mut p = showing((800, 400), (4000, 2000));
        let at = (120.0, -60.0);
        let under = |p: &Pane| ((at.0 - p.pan.0) / p.zoom, (at.1 - p.pan.1) / p.zoom);
        p.zoom_by(2.0, at);
        assert_eq!((p.zoom, p.pan), (2.0, (-120.0, 60.0)));
        p.pan = (40.0, 16.0);
        let before = under(&p);
        p.zoom_by(2.0, at);
        assert_eq!((p.zoom, under(&p)), (4.0, before));
        p.zoom_by(0.5, at);
        assert_eq!((p.zoom, p.pan), (2.0, (40.0, 16.0)), "and back");
    }

    #[test]
    fn what_reaches_past_the_pane_grows_with_the_zoom() {
        let mut p = showing((800, 400), (4000, 2000));
        assert_eq!(p.overflow(), (0.0, 0.0));
        p.zoom = 3.0;
        assert_eq!(p.overflow(), (800.0, 400.0));
        // Fill, over on one side only: it can be dragged that way.
        let fill = |full| Pane { fit: Fit::Cover, ..showing((800, 400), full) };
        assert_eq!(fill((4000, 1000)).overflow(), (400.0, 0.0));
        assert!(fill((4000, 1000)).can_pan() && fill((1000, 1000)).can_pan());
        assert!(!fill((4000, 2000)).can_pan());
    }

    #[test]
    fn actual_size_is_fitted_until_the_size_is_known() {
        let actual = |full, scale| base_rect(Fit::Actual, 200.0, 100.0, 100.0, 100.0, full, scale);
        let fitted = fit_rect(200.0, 100.0, 100.0, 100.0);
        assert_eq!(actual((0, 0), 1.0), fitted);
        assert_eq!(actual((200, 100), 0.0), fitted);
        assert_eq!(actual((200, 100), 1.0), (-50.0, 0.0, 200.0, 100.0));
        // A tall picture zoomed and moved down.
        assert_eq!(zoomed((25.0, 0.0, 50.0, 100.0), 100.0, 100.0, 2.0, (0.0, 30.0)), (0.0, -20.0, 100.0, 200.0));
    }

    #[test]
    fn a_picture_without_a_size_has_no_visible_part() {
        let part = |full, dw, dh| visible_part(full, (0.0, 0.0, dw, dh), 100.0, 100.0, 1.0, false);
        assert!(part((10, 10), 50.0, 50.0).is_some());
        assert!(part((0, 10), 50.0, 50.0).is_none() && part((10, 0), 50.0, 50.0).is_none());
        assert!(part((10, 10), 0.0, 50.0).is_none() && part((10, 10), 50.0, 0.0).is_none());
    }

    #[test]
    fn shuffle_remembers_the_last_thousand() {
        let mut rng = Rng::of(3);
        let mut p = pane(50);
        p.order = PlayOrder::Shuffle;
        let mut seen = Vec::new();
        for _ in 0..1200 {
            seen.push(p.pos);
            p.step(1, &mut rng);
        }
        assert_eq!(p.shuffle_back, seen[200..]);
    }

    #[test]
    fn shuffle_going_back_passes_over_what_is_gone_or_on_screen() {
        let mut rng = Rng::of(3);
        let mut p = pane(5);
        p.order = PlayOrder::Shuffle;
        p.queue.pos = 2;
        p.queue.shuffle_back = vec![4, 5, 9, 2];
        p.step(-1, &mut rng);
        assert_eq!(p.pos, 4);
        // With nothing to go back to, any other item, and never the same.
        for _ in 0..200 {
            let before = p.pos;
            p.queue.shuffle_back.clear();
            p.step(-1, &mut rng);
            assert!(p.pos < 5 && p.pos != before);
        }
    }

    #[test]
    fn the_next_step_is_picked_anew_after_a_reset() {
        let mut p = pane(5);
        p.order = PlayOrder::Shuffle;
        p.queue.upcoming = Some(3);
        assert_eq!(p.peek_next(&mut Rng::of(1)), Some(3));
        p.queue.forget_shuffle();
        assert_eq!(p.upcoming, None);
    }

    #[test]
    fn decoded_pictures_are_taken_once_and_only_when_sharp_enough() {
        let mut p = pane(6);
        p.keep(Ready { long: 100, ..ready(1) });
        assert!(p.take_ready(1, 101).is_none() && p.take_ready(2, 1).is_none());
        assert!(p.take_ready(1, 100).is_some());
        assert!(p.take_ready(1, 100).is_none(), "taken already");
        // Three pictures are kept and two book views; the oldest goes.
        for entry in 0..READY_MAX {
            assert!(p.keep(ready(entry)).is_empty());
        }
        assert_eq!(p.keep(ready(5)).len(), 1);
        assert!(!p.is_ready(0) && p.is_ready(1) && p.is_ready(5));
        let key = |k: usize| (vec![PathBuf::from(k.to_string())], false, 1, false);
        assert!(p.keep_book_ready(key(0), ready(0)).is_empty() && p.keep_book_ready(key(1), ready(1)).is_empty());
        assert_eq!(p.keep_book_ready(key(1), ready(1)).len(), 1, "a newer copy replaces the older");
        assert_eq!(p.keep_book_ready(key(2), ready(2)).len(), 1);
        assert!(p.take_book_ready(&key(0)).is_none() && p.take_book_ready(&key(1)).is_some());
    }
}
