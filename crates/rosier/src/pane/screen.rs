//! The picture or frame of a video that is on screen in a pane.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use gpui::{Context, RenderImage};

use super::parts::{NextFrame, read_through};
use crate::entries::EntryIx;
use crate::library::Replaced;
use crate::render_images::swap_image;
use rosier_media::pixels::Bgra;

/// What is on screen, how large it was decoded, and the frames that come before and after it.
pub struct Screen {
    pub(super) s: ScreenState,
}

pub struct ScreenState {
    /// What is on screen, a decoded image or the latest video frame.
    pub frame: Option<Arc<RenderImage>>,
    /// The part of the blurred strip under the glass controls, ready to draw.
    pub glass: Option<Arc<RenderImage>>,
    /// Latest blurred bottom strip of `frame` (small, CPU side).
    pub glass_src: Option<rosier_media::pixels::Bgra>,
    /// Entry of the picture in `frame` (None for video frames).
    pub shown: Option<EntryIx>,
    /// The generation whose picture is on screen. Until it equals `generation`,
    /// the last item's picture still shows (see `on_screen`).
    pub shown_gen: u64,
    /// Long side `frame` was decoded at.
    pub frame_long: u32,
    /// Long side the current image was decoded at, or is being decoded at
    /// again, to know when zooming in needs a sharper decode.
    pub decoded_long: u32,
    /// Whether `frame` is only the first frame of an animation, whose rest is
    /// being decoded (see `Rosier::show_ready`).
    pub partial: bool,
    /// The picture shown before, and since when it fades out.
    pub fade_from: Option<(Arc<RenderImage>, Instant)>,
    /// Which frame of `frame` shows, when it is an animation.
    pub frames: crate::frames::Frames,
    /// The current item is the one of a pair that could not be read, so it is not
    /// what is seen.
    pub first_missing: bool,
    /// One of the pages of the book side by side could not be read.
    pub page_missing: bool,
    pub next_frame: NextFrame,
    /// What shows in black and white, which ends when another takes its place.
    pub gray: Option<std::path::PathBuf>,
    /// While `frame` is still of the item before, whether that was in black and white.
    pub gray_left: Option<bool>,
    /// Whether the picture that fades out is.
    pub fades_gray: bool,
}

read_through!(Screen, ScreenState);

impl Default for Screen {
    fn default() -> Self {
        let s = ScreenState {
            frame: None,
            glass: None,
            glass_src: None,
            shown: None,
            shown_gen: 0,
            frame_long: 0,
            decoded_long: 0,
            partial: false,
            fade_from: None,
            frames: crate::frames::Frames::default(),
            first_missing: false,
            page_missing: false,
            next_frame: NextFrame::default(),
            gray: None,
            gray_left: None,
            fades_gray: false,
        };
        Self { s }
    }
}

impl Screen {
    /// Puts `image` up in place of the frame there.
    pub fn swap_frame<T: 'static>(&mut self, image: Arc<RenderImage>, cx: &mut Context<T>) {
        swap_image(&mut self.s.frame, image, cx);
    }

    /// Puts `image` under the glass controls.
    pub fn swap_glass<T: 'static>(&mut self, image: Arc<RenderImage>, cx: &mut Context<T>) {
        swap_image(&mut self.s.glass, image, cx);
    }

    /// Fades `from` out from its moment on, or nothing. Returns what still did.
    pub fn fade_out(&mut self, from: Option<(Arc<RenderImage>, Instant)>) -> Option<Arc<RenderImage>> {
        std::mem::replace(&mut self.s.fade_from, from).map(|(image, _)| image)
    }

    /// The picture that faded out, once `over` says so of when it began.
    pub fn take_faded(&mut self, over: impl Fn(Instant) -> bool) -> Option<Arc<RenderImage>> {
        self.s.fade_from.take_if(|(_, at)| over(*at)).map(|(image, _)| image)
    }

    /// Starts an animation at its first frame.
    pub fn restart_frames(&mut self) {
        self.s.frames.restart();
    }

    /// Notes that the picture is decoded again at long side `long`.
    pub fn expect_long(&mut self, long: u32) {
        self.s.decoded_long = long;
    }

    /// Notes that `frame` is now the whole picture at long side `long`.
    pub fn is_sharper(&mut self, long: u32) {
        (self.s.frame_long, self.s.partial) = (long, false);
    }

    /// The sharper decode failed. A later zoom may ask again.
    pub fn no_sharper(&mut self) {
        self.s.decoded_long = self.frame_long;
    }

    /// Takes note that a whole-image decode at long side `need` is wanted, if
    /// it is over 25% larger than the one there. Returns whether it is.
    pub fn request_sharper(&mut self, need: u32) -> bool {
        if need > self.decoded_long + self.decoded_long / 4 {
            self.s.decoded_long = need;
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

    /// Shows the file at `of` in black and white, or in color again.
    pub fn toggle_gray(&mut self, of: Option<PathBuf>) {
        self.s.gray = if self.gray.is_some() { None } else { of };
    }

    /// Has the item count as another than the one on screen, though it may be the same file.
    pub fn forget_shown(&mut self) {
        self.s.shown = None;
    }

    /// Takes the blurred strip of a new frame.
    pub fn take_strip(&mut self, strip: Bgra) {
        self.s.glass_src = Some(strip);
    }

    pub fn next_frame_mut(&mut self) -> &mut NextFrame {
        &mut self.s.next_frame
    }

    /// Whether `frame` is drawn in black and white. While the next item loads, or could
    /// not be opened, that is still the one before.
    pub fn draws_gray(&self) -> bool {
        self.gray_left.unwrap_or(self.gray.is_some())
    }
}

/// What becomes of each field as the pane goes on, which is settled for all of them here.
impl Screen {
    /// Points it at the same file after the library was replaced.
    pub(super) fn follow(&mut self, to: &Replaced) {
        let ScreenState {
            frame: _,
            glass: _,
            glass_src: _,
            shown,
            shown_gen: _,
            frame_long: _,
            decoded_long: _,
            partial: _,
            fade_from: _,
            frames: _,
            first_missing: _,
            page_missing: _,
            next_frame: _,
            gray: _,
            gray_left: _,
            fades_gray: _,
        } = &mut self.s;
        *shown = shown.and_then(|i| to.now(i));
    }

    /// Lets go of what belongs to the file on screen.
    pub(super) fn forget_item(&mut self) {
        let ScreenState {
            frame: _,
            glass: _,
            glass_src,
            shown,
            shown_gen,
            frame_long: _,
            decoded_long: _,
            partial: _,
            fade_from: _,
            frames: _,
            first_missing: _,
            page_missing: _,
            next_frame: _,
            gray: _,
            gray_left: _,
            fades_gray: _,
        } = &mut self.s;
        (*shown, *shown_gen, *glass_src) = (None, 0, None);
    }

    /// Begins with the item that loads now.
    pub(super) fn begin_item(&mut self) {
        let ScreenState {
            frame: _,
            glass: _,
            glass_src: _,
            shown,
            shown_gen: _,
            frame_long: _,
            decoded_long: _,
            partial: _,
            fade_from: _,
            frames: _,
            first_missing,
            page_missing,
            next_frame: _,
            gray: _,
            gray_left: _,
            fades_gray: _,
        } = &mut self.s;
        *shown = None;
        (*first_missing, *page_missing) = (false, false);
    }
}
