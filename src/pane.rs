//! One cell of the split view: a folder (or the favorites) shown one item at
//! a time, as a slideshow or with video playback.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::RenderImage;

use crate::video::Video;

pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);

/// Where a pane takes its items from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PaneSource {
    Folder(PathBuf),
    Favorites,
}

pub struct Pane {
    pub source: Option<PaneSource>,
    /// Entry indices to play, in order.
    pub items: Vec<usize>,
    /// Position in `items` of what is shown now.
    pub pos: usize,
    pub slideshow: bool,
    pub shuffle: bool,
    pub interval: Duration,
    /// Paused by the user (slideshow timer and video both stop).
    pub paused: bool,
    /// What is on screen: a decoded image or the latest video frame.
    pub frame: Option<Arc<RenderImage>>,
    /// The part of the blurred strip under the glass controls, ready to draw.
    pub glass: Option<Arc<RenderImage>>,
    /// Latest blurred bottom strip of `frame` (small, CPU side).
    pub glass_src: Option<crate::turbo::Bgra>,
    pub video: Option<Video>,
    /// Playback position and duration in seconds, polled from mpv.
    pub time: (f64, f64),
    /// 0..=100.
    pub volume: f64,
    /// Bumped whenever the shown item changes, so late results are ignored.
    pub generation: u64,
    pub shown_at: Instant,
    pub error: Option<String>,
    /// Size of the media area in physical pixels at the last layout.
    pub px_size: (u32, u32),
    /// Zoom over the fitted size (1 = fit) and pan in logical pixels.
    pub zoom: f32,
    pub pan: (f32, f32),
    /// Last pointer position while dragging to pan.
    pub drag: Option<(f32, f32)>,
    /// Pane rectangle in window coordinates at the last layout.
    pub rect: (f32, f32, f32, f32),
    /// Long side the current image was decoded at, to know when zooming in
    /// needs a sharper decode.
    pub decoded_long: u32,
}

impl Pane {
    pub fn empty() -> Self {
        Pane {
            source: None,
            items: Vec::new(),
            pos: 0,
            slideshow: false,
            shuffle: false,
            interval: DEFAULT_INTERVAL,
            paused: false,
            frame: None,
            glass: None,
            glass_src: None,
            video: None,
            time: (0.0, 0.0),
            volume: 80.0,
            generation: 0,
            shown_at: Instant::now(),
            error: None,
            px_size: (1280, 720),
            zoom: 1.0,
            pan: (0.0, 0.0),
            drag: None,
            rect: (0.0, 0.0, 1.0, 1.0),
            decoded_long: 0,
        }
    }

    pub fn current(&self) -> Option<usize> {
        self.items.get(self.pos).copied()
    }
}

/// Tiny xorshift so shuffle needs no extra dependency.
pub struct Rng(u64);

impl Rng {
    pub fn seeded() -> Self {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Rng(t | 1)
    }

    pub fn below(&mut self, n: usize) -> usize {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x % n.max(1) as u64) as usize
    }
}

/// "1:05" or "1:02:05".
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn clock_formats() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(-3.0), "0:00");
    }
}
