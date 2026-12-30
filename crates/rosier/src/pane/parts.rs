//! The parts of a pane's state that change together.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{ImageId, RenderImage};

use crate::entries::EntryIx;
use rosier_media::pixels::Bgra;
use rosier_media::sphere;
use rosier_media::video::Video;

/// Looking around in a 360° or 180° picture or video.
#[derive(Default)]
pub struct Around {
    /// The projection the user looks around in (V). None shows the file flat.
    pub mode: Option<sphere::Mode>,
    /// What the picture on screen says it is of these, whatever V made of it.
    pub told: Option<sphere::Mode>,
    /// Where the camera looks.
    pub view: sphere::View,
    /// The mode the video's name gives only weakly, with the degrees it says.
    /// It is taken at the first frame, if the video has the shape for it.
    pub named: Option<(sphere::Mode, u32)>,
    /// What the camera sees of a picture, made from its full size. For a video,
    /// mpv projects the frames.
    pub image: Option<Arc<RenderImage>>,
    /// Whether a view is being made. `again` asks for another once it is done.
    pub busy: bool,
    pub again: bool,
}

impl Around {
    /// Goes to the next projection, or from the last to the flat file.
    pub fn next_mode(&mut self) {
        self.named = None;
        self.mode = sphere::Mode::next(self.mode);
        self.look_ahead();
    }

    pub fn look_in(&mut self, mode: sphere::Mode) {
        self.mode = Some(mode);
    }

    /// Looks to where the view starts.
    pub fn look_ahead(&mut self) {
        self.view = sphere::View::default();
    }

    /// Whether a view is being made. Another is made after it then.
    pub fn waits(&mut self) -> bool {
        self.again |= self.busy;
        self.busy
    }

    pub fn begin(&mut self) {
        (self.busy, self.again) = (true, false);
    }

    pub fn end(&mut self) {
        self.busy = false;
    }

    /// The view asked for while one was being made is not wanted any more.
    pub fn forget_again(&mut self) {
        self.again = false;
    }
}

/// A page decoded for vertical scroll.
pub struct StripPage {
    pub path: PathBuf,
    /// Requested long side. Memory limits may make the decoded image smaller.
    pub long: u32,
    pub image: Arc<RenderImage>,
    /// Its blurred strip for the glass controls.
    pub glass: rosier_media::pixels::Bgra,
    pub full: (u32, u32),
    /// Its file is an animation, shown here by its first frame.
    pub animated: bool,
}

/// The pages in vertical scroll.
#[derive(Default)]
pub struct Column {
    /// How far the top page reaches above the pane.
    pub scroll: f32,
    /// The pages decoded, and those being decoded.
    pub pages: Vec<StripPage>,
    pub loading: Vec<PathBuf>,
    /// Pages that could not be read, not tried again while this item is open.
    pub failed: Vec<PathBuf>,
    /// Where End took the column. It is not the end any more once a page there
    /// is read and is taller than was thought.
    pub sent_to_end: Option<SentToEnd>,
    /// Height over width of every page seen, so the column keeps its length.
    pub aspects: HashMap<PathBuf, f32>,
    /// How much wider (or narrower) than usual the column is made, and for
    /// which book (None: the folder's pictures). Another book starts at the
    /// usual width.
    pub scale: Option<(Option<PathBuf>, f32)>,
    /// When a slideshow last glided down, and whether it has reached the end and waits for the next
    /// beat.
    pub glided_at: Option<Instant>,
    pub stopped: bool,
}

impl Column {
    /// Starts at the top for another item. The pages seen stay.
    pub(super) fn begin(&mut self) {
        self.scroll = 0.0;
        self.loading.clear();
        self.failed.clear();
    }

    /// Scrolls to `scroll` in the page at the top.
    pub fn scroll_to(&mut self, scroll: f32) {
        self.scroll = scroll;
    }

    /// Makes the column of the book at `of` wider or narrower (see `scale`).
    pub fn set_scale(&mut self, of: Option<PathBuf>, scale: f32) {
        self.scale = Some((of, scale));
    }

    /// Has a slideshow glide on once it goes down again.
    pub fn go_on(&mut self) {
        self.stopped = false;
    }

    /// Notes that a slideshow is at the end.
    pub fn stop(&mut self) {
        self.stopped = true;
    }

    /// Has the next frame of a slideshow be its first.
    pub fn end_glide(&mut self) {
        self.glided_at = None;
    }
}

/// Where End took a column.
pub struct SentToEnd {
    pub(super) generation: u64,
    /// The item, the page and how far that is scrolled.
    pub(super) place: (usize, usize, f32),
    pub(super) private: bool,
}

/// The full-size picture, decoded once a zoom needs more than `Pane::frame` has.
pub struct Sharp {
    /// The entry and its pixels.
    pub whole: Option<(EntryIx, Arc<Bgra>)>,
    /// When that was last of use. It takes 4 bytes a pixel, and goes a while after.
    pub wanted_at: Instant,
    /// The entry whose full-size picture is being decoded.
    pub loading: Option<EntryIx>,
    /// The visible part cut out at screen resolution, and where it lies ([x0, y0, x1, y1] as
    /// fractions of the picture).
    pub cut: Option<(Arc<RenderImage>, [f32; 4])>,
    /// Whether a cut is being made. `again` asks for another once it is done.
    pub busy: bool,
    pub again: bool,
}

impl Default for Sharp {
    fn default() -> Self {
        Self { whole: None, wanted_at: Instant::now(), loading: None, cut: None, busy: false, again: false }
    }
}

impl Sharp {
    pub fn begin_loading(&mut self, entry: EntryIx) {
        self.loading = Some(entry);
    }

    pub fn end_loading(&mut self) {
        self.loading = None;
    }

    pub fn keep_whole(&mut self, entry: EntryIx, pixels: Arc<Bgra>) {
        self.whole = Some((entry, pixels));
    }

    /// Lets go of the full-size picture once it was not `wanted` for `kept`.
    pub fn age(&mut self, wanted: bool, kept: Duration) {
        if wanted {
            self.wanted_at = Instant::now();
        } else if self.wanted_at.elapsed() >= kept {
            self.whole = None;
        }
    }

    /// Whether a cut is being made. Another is made after it then.
    pub fn waits(&mut self) -> bool {
        self.again |= self.busy;
        self.busy
    }

    pub fn begin(&mut self) {
        (self.busy, self.again) = (true, false);
    }

    pub fn end(&mut self) {
        self.busy = false;
    }
}

/// The moving part of a motion photo (Pixel, Samsung, iPhone Live).
#[derive(Default)]
pub struct Motion {
    /// Whether the picture on screen has one.
    pub has: bool,
    /// The video playing over the still, and its latest frame.
    pub video: Option<Video>,
    pub frame: Option<Arc<RenderImage>>,
}

impl Motion {
    pub fn found(&mut self) {
        self.has = true;
    }

    pub fn play(&mut self, video: Video) {
        self.video = Some(video);
    }

    /// Goes back to the still. Returns the frame that was over it.
    pub fn end(&mut self) -> Option<Arc<RenderImage>> {
        self.video = None;
        self.frame.take()
    }
}

/// The second a frame over the seek bar is of. For scenes it goes with the id of their video.
pub type PreviewOf = (i64, u32);

/// The small frame over the seek bar.
#[derive(Default)]
pub struct SeekPreview {
    /// Where the pointer is over the bar (0 to 1), while it is.
    pub at: Option<f32>,
    /// The frame at that place, and the second it is from.
    pub image: Option<(PreviewOf, Arc<RenderImage>)>,
    /// A frame is being grabbed.
    pub busy: bool,
}

impl SeekPreview {
    pub fn hover(&mut self, at: Option<f32>) {
        self.at = at;
    }

    pub fn begin(&mut self) {
        self.busy = true;
    }

    pub fn end(&mut self) {
        self.busy = false;
    }
}

/// The place last noted for the item on screen. Only a change is noted.
#[derive(Default)]
pub struct Noted {
    /// The place in the video, and whether it was finished by then.
    pub place: Option<(f64, bool)>,
    /// The place where reading stopped (see `BackAt`), and whether the book was read to its end
    /// and finished by then. Another pane may have the same book open, so an unchanged place is
    /// not noted again.
    pub page: Option<(f64, bool, bool)>,
    /// Whether the user sought to the very start. A video that is about to resume reads 0 too,
    /// and that place must not be saved.
    pub sought_start: bool,
    /// Where private mode left the video, which is not noted while it stands there.
    pub quiet_at: Option<f64>,
}

impl Noted {
    /// Takes note of the video being at `pos`, `finished` by then or not. Returns whether that
    /// is to be saved.
    pub fn is_at(&mut self, pos: f64, finished: bool) -> bool {
        // A seek settles some milliseconds from where it was sent.
        if self.place.is_some_and(|(at, was)| (at - pos).abs() < 0.1 && was == finished) {
            return false;
        }
        self.place = Some((pos, finished));
        if self.quiet_at.is_some_and(|at| (at - pos).abs() < 1.0) {
            return false;
        }
        self.quiet_at = None;
        true
    }

    /// Has the video not be noted while it stands at `at`.
    pub fn quiet(&mut self, at: Option<f64>) {
        self.quiet_at = at;
    }
}

/// Hands the frames of a video to the screen one at a time.
pub struct NextFrame {
    /// Whether the player or picture in picture has drawn the frame on screen.
    ///
    /// The next frame waits for that. A minimized window draws nothing, and used to keep every
    /// frame for seconds, a gigabyte at 1080p.
    drawn: Cell<bool>,
    /// The newest frame that arrived before the one on screen was drawn. It goes up next.
    ///
    /// mpv sends one frame per change, so dropping it left a paused video on the old view after a
    /// drag. Its generation keeps it from showing over another item.
    waiting: Option<(u64, Arc<RenderImage>)>,
}

impl Default for NextFrame {
    fn default() -> Self {
        Self { drawn: Cell::new(true), waiting: None }
    }
}

impl NextFrame {
    /// Notes that the frame on screen was drawn.
    pub fn was_drawn(&self) {
        self.drawn.set(true);
    }

    /// Whether the next frame may go on screen.
    pub fn may_show(&self) -> bool {
        self.drawn.get()
    }

    /// Whether a waiting frame may go on screen now.
    pub(super) fn is_due(&self) -> bool {
        self.waiting.is_some() && self.may_show()
    }

    /// Keeps `image`, a frame of `generation`, until the one on screen has been drawn.
    pub fn wait(&mut self, generation: u64, image: Arc<RenderImage>) {
        self.waiting = Some((generation, image));
    }

    /// Notes that a new frame went on screen, and drops any that waited, as it is older.
    pub fn shown(&mut self) {
        self.waiting = None;
        self.drawn.set(false);
    }

    #[cfg(test)]
    pub fn waiting(&self) -> Option<&Arc<RenderImage>> {
        self.waiting.as_ref().map(|(_, image)| image)
    }

    /// Takes the waiting frame and its generation.
    pub fn take(&mut self) -> Option<(u64, Arc<RenderImage>)> {
        self.waiting.take()
    }
}

/// The sharp picture made for another one.
pub struct Crisp {
    pub of: ImageId,
    pub size: (u32, u32),
    /// With the network for the lines of comics.
    pub lines: bool,
    /// None when it could not be made, which is not tried again.
    pub image: Option<Arc<RenderImage>>,
}

/// The parts of a pane that have methods of their own, for what goes on in one of them alone.
impl super::Pane {
    pub fn queue_mut(&mut self) -> &mut crate::queue::Queue {
        &mut self.state.queue
    }

    pub fn around_mut(&mut self) -> &mut Around {
        &mut self.state.around
    }

    pub fn column_mut(&mut self) -> &mut Column {
        &mut self.state.column
    }

    pub fn sharp_mut(&mut self) -> &mut Sharp {
        &mut self.state.sharp
    }

    pub fn motion_mut(&mut self) -> &mut Motion {
        &mut self.state.motion
    }

    pub fn seek_preview_mut(&mut self) -> &mut SeekPreview {
        &mut self.state.seek_preview
    }

    pub fn noted_mut(&mut self) -> &mut Noted {
        &mut self.state.noted
    }

    pub fn next_frame_mut(&mut self) -> &mut NextFrame {
        &mut self.state.next_frame
    }

    pub fn book_mut(&mut self) -> Option<&mut crate::open_book::OpenBook> {
        self.state.book.as_mut()
    }

    pub fn reel_mut(&mut self) -> Option<&mut crate::reel::Playing> {
        self.state.reel.as_mut()
    }

    pub fn compared_mut(&mut self) -> Option<&mut super::Compared> {
        self.state.compared.as_mut()
    }

    pub fn tones_mut(&mut self) -> Option<&mut super::Tones> {
        self.state.tones.as_mut()
    }
}
