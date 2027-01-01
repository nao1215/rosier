//! The picture or frame of a video that is on screen in a pane.

use std::path::PathBuf;
use std::time::Instant;

use super::parts::{NextFrame, read_through};
use crate::entries::EntryIx;
use crate::library::Replaced;
use crate::render_images::Drawable;
use rosier_media::pixels::Bgra;

/// What is on screen, how large it was decoded, and the frames that come before and after it.
pub struct Screen {
    pub(super) s: ScreenState,
}

pub struct ScreenState {
    /// What is on screen, a decoded image or the latest video frame.
    pub frame: Option<Drawable>,
    /// The part of the blurred strip under the glass controls, ready to draw.
    pub glass: Option<Drawable>,
    /// Latest blurred bottom strip of `frame` (small, CPU side).
    pub glass_src: Option<rosier_media::pixels::Bgra>,
    /// Entry of the picture in `frame` (None for video frames).
    pub shown: Option<EntryIx>,
    /// While `frame` is still of the item before, the entry of that.
    pub leaving: Option<EntryIx>,
    /// The generation whose picture is on screen. Until it equals `generation`,
    /// the last item's picture still shows (see `on_screen`).
    pub shown_gen: u64,
    /// Long side `frame` was decoded at.
    pub frame_long: u32,
    /// Long side the current image was decoded at, or is being decoded at
    /// again, to know when zooming in needs a sharper decode.
    pub decoded_long: u32,
    /// Whether `frame` is only the first frame of an animation, whose rest is
    /// being decoded (see `Opener::show_ready`).
    pub partial: bool,
    /// The picture shown before, and since when it fades out.
    pub fade_from: Option<(Drawable, Instant)>,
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
    /// The tile of a video opened from the library, grown out of its place to the pane's, until
    /// the video's first frame fades in over it.
    pub stand_in: Option<StandIn>,
}

/// The tile of a video opened from the library, which stays in its place until the video's first
/// frame comes. That frame then grows out of the tile to the pane, sharp, as the tile's picture
/// fades out where it is. The thumbnail is never seen large: it is small, cut to the tile's shape
/// in a square grid, and blurred where the thumbnails are.
pub struct StandIn {
    /// The tile's picture, or None where the thumbnails are blurred.
    pub image: Option<Drawable>,
    /// Where the tile is in the window.
    pub from: super::Rect,
    /// When the first frame came, from which it grows.
    pub frame_at: Option<Instant>,
}

/// How long the first frame takes to grow from the tile to the pane.
pub const GROW: std::time::Duration = std::time::Duration::from_millis(300);

/// How long the tile's picture takes to fade out under it.
const TILE_FADE: std::time::Duration = std::time::Duration::from_millis(150);

impl StandIn {
    /// How far the first frame has grown, 0 to 1: slow to start and slow to stop.
    fn grown(&self) -> f32 {
        let t = self.frame_at.map_or(0.0, |at| (at.elapsed().as_secs_f32() / GROW.as_secs_f32()).min(1.0));
        if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
    }

    /// Where the tile is in a pane at `origin` in the window.
    pub fn tile(&self, origin: (f32, f32)) -> super::Rect {
        let (x, y, w, h) = self.from;
        (x - origin.0, y - origin.1, w, h)
    }

    /// Where the first frame is drawn in a pane at `origin`, on its way from the tile to `to`,
    /// where the pane fits it. It starts as large as the tile holds it whole.
    pub fn rect(&self, to: super::Rect, origin: (f32, f32)) -> super::Rect {
        let (x, y, w, h) = self.tile(origin);
        let scale = (w / to.2.max(1.0)).min(h / to.3.max(1.0));
        let (fw, fh) = (to.2 * scale, to.3 * scale);
        let from = (x + (w - fw) / 2.0, y + (h - fh) / 2.0, fw, fh);
        let e = self.grown();
        let mix = |a: f32, b: f32| a + (b - a) * e;
        (mix(from.0, to.0), mix(from.1, to.1), mix(from.2, to.2), mix(from.3, to.3))
    }

    /// How much of the tile's picture still shows, 1 until the first frame and 0 once it faded out.
    pub fn tile_opacity(&self) -> f32 {
        self.frame_at.map_or(1.0, |at| 1.0 - (at.elapsed().as_secs_f32() / TILE_FADE.as_secs_f32()).min(1.0))
    }

    /// Whether the first frame is still on its way to the pane.
    pub fn grows(&self) -> bool {
        self.frame_at.is_some_and(|at| at.elapsed() < GROW)
    }
}

read_through!(Screen, ScreenState);

impl Default for Screen {
    fn default() -> Self {
        let s = ScreenState {
            frame: None,
            glass: None,
            glass_src: None,
            shown: None,
            leaving: None,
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
            stand_in: None,
        };
        Self { s }
    }
}

impl Screen {
    /// Puts `image` under the glass controls.
    pub fn put_glass(&mut self, image: Drawable) {
        self.s.glass = Some(image);
    }

    /// Starts an animation at its first frame.
    pub fn restart_frames(&mut self) {
        self.s.frames.restart();
    }

    /// Notes that the picture is decoded again at long side `long`.
    pub fn expect_long(&mut self, long: u32) {
        self.s.decoded_long = long;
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

    /// Shows the picture decoded at long side `need`, or None when that failed, for a later zoom
    /// to ask again. Returns false for one that is not shown, as a larger one was asked for
    /// since.
    ///
    /// Zooming in twice asks twice, and the smaller one finishing last would
    /// blur the picture, while `decoded_long` says it is already sharp.
    pub fn take_sharper(&mut self, need: u32, image: Option<Drawable>) -> bool {
        if need < self.decoded_long {
            return false;
        }
        match image {
            Some(image) => (self.s.frame, self.s.frame_long, self.s.partial) = (Some(image), need, false),
            None => self.s.decoded_long = self.frame_long,
        }
        true
    }

    /// Shows the file at `of` in black and white, or in color again.
    pub fn toggle_gray(&mut self, of: Option<PathBuf>) {
        self.s.gray = if self.gray.is_some() { None } else { of };
    }

    /// Has the item count as another than the one on screen, though it may be the same file.
    pub fn forget_shown(&mut self) {
        (self.s.shown, self.s.leaving) = (None, None);
    }

    /// Takes the blurred strip of a new frame.
    pub fn take_strip(&mut self, strip: Bgra) {
        self.s.glass_src = Some(strip);
    }

    /// Whether the picture before is fading out.
    pub fn fades(&self) -> bool {
        self.fade_from.as_ref().is_some_and(|(_, at)| at.elapsed() < super::FADE)
            || self.stand_in.as_ref().is_some_and(StandIn::grows)
    }

    /// Notes when the video's first frame came, from which it grows, and lets go of the tile
    /// once it has grown.
    pub fn end_stand_in(&mut self) {
        let s = &mut self.s;
        if let Some(t) = s.stand_in.as_mut().filter(|t| s.frame.is_some() && t.frame_at.is_none()) {
            t.frame_at = Some(Instant::now());
        }
        if s.stand_in.as_ref().is_some_and(|t| t.frame_at.is_some() && !t.grows()) {
            s.stand_in = None;
        }
    }

    /// Has `image`, the tile of the video that opens, stand in for it from `from` on.
    pub fn stand_in(&mut self, image: Option<Drawable>, from: super::Rect) {
        self.s.stand_in = Some(StandIn { image, from, frame_at: None });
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
            leaving,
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
            stand_in: _,
        } = &mut self.s;
        *shown = shown.and_then(|i| to.now(i));
        *leaving = leaving.and_then(|i| to.now(i));
    }

    /// Lets go of the picture on screen and of all drawn from it, so nothing of it shows again:
    /// the frame, the blurred strip and the one fading out.
    pub(super) fn let_go_of_pictures(&mut self) {
        let ScreenState { frame, glass, glass_src, fade_from, stand_in, .. } = &mut self.s;
        (*frame, *glass, *glass_src, *fade_from, *stand_in) = (None, None, None, None, None);
        self.forget_item();
    }

    /// Lets go of what belongs to the file on screen.
    pub(super) fn forget_item(&mut self) {
        let ScreenState {
            frame: _,
            glass: _,
            glass_src,
            shown,
            leaving,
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
            stand_in: _,
        } = &mut self.s;
        (*shown, *leaving, *shown_gen, *glass_src) = (None, None, 0, None);
    }

    /// Begins with the item that loads now.
    pub(super) fn begin_item(&mut self) {
        let ScreenState {
            frame: _,
            glass: _,
            glass_src: _,
            shown,
            leaving,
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
            stand_in,
        } = &mut self.s;
        *leaving = shown.take().or(*leaving);
        (*first_missing, *page_missing, *stand_in) = (false, false, None);
    }
}
