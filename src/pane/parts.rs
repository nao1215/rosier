//! What a pane keeps for one way of looking at a file, each apart from the others.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use gpui::{ImageId, RenderImage};

use crate::pixels::Bgra;
use crate::sphere;
use crate::video::Video;

/// Looking around in a 360° or 180° picture or video.
#[derive(Default)]
pub struct Around {
    /// The kind it is looked around in as (V), None when it is flat.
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
    /// How far the top page has scrolled above the pane.
    pub scroll: f32,
    /// The pages decoded, and those being decoded.
    pub pages: Vec<StripPage>,
    pub loading: Vec<PathBuf>,
    /// Pages that could not be read, not tried again while this item is open.
    pub failed: Vec<PathBuf>,
    /// Where End took the column. It is not the end any more once a page there
    /// is read and is taller than was thought.
    pub sent_to_end: Option<SentToEnd>,
    /// The height over width of every page seen, so the column keeps its length.
    pub aspects: HashMap<PathBuf, f32>,
    /// How much wider (or narrower) than usual the column is made, and for
    /// which book (None: the folder's pictures). Another book starts at the
    /// usual width.
    pub scale: Option<(Option<PathBuf>, f32)>,
    /// When a slideshow, which glides down, last moved, and whether it has
    /// reached the end and waits for the next beat.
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

/// The picture on screen at full size, once zooming needs more than the whole view was
/// decoded at.
pub struct Sharp {
    /// It as (entry, pixels).
    pub whole: Option<(usize, Arc<Bgra>)>,
    /// When that was last of use. It takes 4 bytes a pixel, and goes a while after.
    pub wanted_at: Instant,
    /// The entry whose full-size picture is being decoded.
    pub loading: Option<usize>,
    /// The visible part cut from it at screen resolution, and which part
    /// ([x0, y0, x1, y1] fractions of the picture).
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
    /// The picture on screen is one.
    pub has: bool,
    /// It playing over the still, and the latest frame of it.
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
    /// The frame there, and for which second it is.
    pub image: Option<(PreviewOf, Arc<RenderImage>)>,
    /// One is being grabbed.
    pub busy: bool,
}

/// Where the item on screen was last noted to be. Only a change is noted.
#[derive(Default)]
pub struct Noted {
    /// The place in the video, and whether it was finished by then.
    pub place: Option<(f64, bool)>,
    /// The page of the book where reading stopped, and whether the book was read to its
    /// end and finished by then. Another pane may have the same book open.
    pub page: Option<(usize, bool, bool)>,
    /// Where private mode left the video, which is not noted while it stands there.
    pub quiet_at: Option<f64>,
}

/// Handing the frames of a video to the screen one at a time.
pub struct NextFrame {
    /// Whether the frame on screen has been drawn (by the player or picture in picture)
    /// since it came.
    ///
    /// A video's next frame waits for that. One window drawing nothing
    /// (minimized) kept every frame for seconds, a gigabyte at 1080p.
    drawn: Cell<bool>,
    /// The newest frame that came while that was not drawn yet, put on
    /// screen once it is.
    ///
    /// mpv sends one frame per change, so a paused video turned by a drag
    /// stayed on the old view when that frame was dropped. It is kept with the
    /// generation it came for, so it never shows over another item.
    waiting: Option<(u64, Arc<RenderImage>)>,
}

impl Default for NextFrame {
    fn default() -> Self {
        Self { drawn: Cell::new(true), waiting: None }
    }
}

impl NextFrame {
    /// Takes note that the frame on screen was drawn.
    pub fn was_drawn(&self) {
        self.drawn.set(true);
    }

    /// Whether another frame can be put on screen.
    pub fn may_show(&self) -> bool {
        self.drawn.get()
    }

    /// Whether one waits that can.
    pub fn is_due(&self) -> bool {
        self.waiting.is_some() && self.may_show()
    }

    /// Keeps `image`, which came for `generation`, until the one on screen was drawn.
    pub fn wait(&mut self, generation: u64, image: Arc<RenderImage>) {
        self.waiting = Some((generation, image));
    }

    /// Takes note that a frame was put on screen, which is newer than the one waiting.
    pub fn shown(&mut self) {
        self.waiting = None;
        self.drawn.set(false);
    }

    #[cfg(test)]
    pub fn waiting(&self) -> Option<&Arc<RenderImage>> {
        self.waiting.as_ref().map(|(_, image)| image)
    }

    /// Takes the one waiting, with what it came for.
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
