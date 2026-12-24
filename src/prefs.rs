//! Pane settings that are plain data. The session file keeps them for each
//! pane, and the player bar changes them. Nothing here draws.

use std::time::Duration;

/// Settings of a pane that last between runs, shared by fresh panes and session
/// defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanePreferences {
    pub shuffle: bool,
    /// The item on screen plays again and again (a video loops, a picture
    /// stays) instead of the next following.
    pub repeat_one: bool,
    /// Stops after the last item instead of going round to the first (the
    /// slideshow pauses, a video stays at its end).
    pub stop_at_end: bool,
    pub lock_view: bool,
    pub fit: Fit,
    pub muted: bool,
    pub interval: Duration,
    pub volume: f64,
    pub speed: f64,
}

/// The loudest a video plays. 100 is as recorded, and above it quiet videos are
/// boosted.
///
/// mpv's volume is cubic, so 150 is about +10.6 dB. Measured on the sample
/// films, quiet scenes then clip on 0.002% of samples or fewer (at 200, about
/// 0.1%). Loud scenes clip even at 120, but need no boost.
pub const MAX_VOLUME: f64 = 150.0;

impl Default for PanePreferences {
    fn default() -> Self {
        Self {
            shuffle: false,
            repeat_one: false,
            stop_at_end: false,
            lock_view: false,
            fit: Fit::Contain,
            muted: false,
            interval: Duration::from_secs(5),
            volume: 80.0,
            speed: 1.0,
        }
    }
}

/// How a picture fills its pane before any zoom, which the zoom then multiplies
/// (see `base_rect`). Chosen per pane from the player bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// The whole picture, as large as fits.
    #[default]
    Contain,
    /// The pane filled, the overflow cut off.
    Cover,
    /// The pane filled, the picture's proportions ignored.
    Stretch,
    /// One picture pixel per screen pixel.
    Actual,
}

impl Fit {
    pub const ALL: [Fit; 4] = [Fit::Contain, Fit::Cover, Fit::Stretch, Fit::Actual];

    /// The word in the session file and the message key's suffix.
    pub fn key(self) -> &'static str {
        match self {
            Fit::Contain => "contain",
            Fit::Cover => "cover",
            Fit::Stretch => "stretch",
            Fit::Actual => "actual",
        }
    }

    pub fn from_key(k: &str) -> Option<Fit> {
        Fit::ALL.into_iter().find(|f| f.key() == k)
    }
}
