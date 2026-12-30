//! The parts of a pane's state that change together.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use gpui::{ImageId, RenderImage};

use crate::entries::EntryIx;
use crate::pixels::Bgra;
use crate::sphere;
use crate::video::Video;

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

/// The moving part of a motion photo (Pixel, Samsung, iPhone Live).
#[derive(Default)]
pub struct Motion {
    /// Whether the picture on screen has one.
    pub has: bool,
    /// The video playing over the still, and its latest frame.
    pub video: Option<Video>,
    pub frame: Option<Arc<RenderImage>>,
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

/// The place last noted for the item on screen. Only a change is noted.
#[derive(Default)]
pub struct Noted {
    /// The place in the video, and whether it was finished by then.
    pub place: Option<(f64, bool)>,
    /// The page where reading stopped, and whether the book was read to its end and finished by
    /// then. Another pane may have the same book open, so an unchanged page is not noted again.
    pub page: Option<(usize, bool, bool)>,
    /// Whether the user sought to the very start. A video that is about to resume reads 0 too,
    /// and that place must not be saved.
    pub sought_start: bool,
    /// Where private mode left the video, which is not noted while it stands there.
    pub quiet_at: Option<f64>,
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
