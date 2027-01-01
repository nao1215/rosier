//! Settings that are plain data. The session file keeps them, those of a pane
//! for each pane. The player bar and the settings window change them. Nothing
//! here draws.

use rosier_media::book::FirstBook;
use std::time::Duration;

/// What the play order button steps through: in order stopping after the last,
/// shuffled, round and round, and one again and again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayOrder {
    /// The slideshow pauses at the last item, a video stays at its end.
    InOrder,
    Shuffle,
    #[default]
    Loop,
    /// A video loops, a picture stays.
    RepeatOne,
}

/// Settings of a pane that last between runs, shared by fresh panes and session
/// defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanePreferences {
    pub order: PlayOrder,
    pub lock_view: bool,
    pub fit: Fit,
    pub muted: bool,
    pub interval: Duration,
    pub volume: f64,
    pub speed: f64,
}

impl Default for PanePreferences {
    fn default() -> Self {
        Self {
            order: PlayOrder::default(),
            lock_view: false,
            fit: Fit::Contain,
            muted: false,
            interval: FIRST_INTERVAL,
            volume: 80.0,
            speed: 1.0,
        }
    }
}

/// How long a slideshow shows each picture until it is set to another time.
const FIRST_INTERVAL: Duration = Duration::from_secs(5);

/// `interval` one second longer (`dir` above 0) or shorter, within what a
/// slideshow takes.
pub fn step_interval(interval: Duration, dir: i32) -> Duration {
    let secs = interval.as_secs();
    clamp_interval(if dir > 0 { secs + 1 } else { secs.saturating_sub(1) })
}

/// `secs` as a slideshow's interval, 1 second to a minute.
pub fn clamp_interval(secs: u64) -> Duration {
    Duration::from_secs(secs.clamp(1, 60))
}

/// The pages of the settings window that put their settings back as rosier comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    General,
    Viewer,
    Books,
    Library,
    Privacy,
}

/// What the settings window sets that no pane, book or list keeps for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// rosier starts in the library, also when it was closed in the player.
    pub start_in_library: bool,
    /// Memory comes before speed (see `Rosier::apply_memory`).
    pub save_memory: bool,
    /// The wheel over a picture zooms, and with Ctrl it steps. Otherwise the
    /// other way round.
    pub wheel_zooms: bool,
    /// When a video plays in its tile.
    pub video_tiles: TileMotion,
    /// When a book flips through its pages in its tile.
    pub book_tiles: TileMotion,
    /// Which scenes of videos the sidebar has, to play one after another.
    pub scenes: ScenesOf,
    /// The RAW and JPEG of a photo are one tile.
    pub raw_with_jpeg: bool,
    /// The photos of a burst are one tile.
    pub stack_bursts: bool,
    /// The search also looks in the prompts of AI-generated pictures.
    pub search_prompts: bool,
    /// The library's thumbnails are blurred until the file is opened.
    pub blur_thumbs: bool,
    /// How much, from 0 to 100.
    pub blur_strength: u8,
    /// File names show only in the info panel.
    pub hide_file_names: bool,
    /// Folders have a number for a name.
    pub hide_folder_names: bool,
    /// Which of rosier's pictures the lock screen shows.
    pub background: Background,
    /// It shows the user's own picture instead.
    pub own_background: bool,
    /// After how many minutes without a key or the mouse rosier locks. 0 is never.
    pub lock_after: u8,
    /// How large the magnifier is, from 0 to 100.
    pub magnifier: u8,
    /// The histogram of the info panel is open.
    pub histogram: bool,
    /// A filmstrip comes up under the picture.
    pub filmstrip: bool,
    /// How large, from 0 to 100.
    pub filmstrip_size: u8,
    pub first_book: FirstBook,
    /// Photos smaller than they are shown are enlarged with Lanczos, which keeps
    /// edges clearer than the GPU does as it draws.
    pub sharp_photos: bool,
    /// The pages of books are, with a small model that draws their lines again.
    /// It would make drawn lines of fur and grass in a photo.
    pub sharp_books: bool,
    /// Files can be favorites, by the heart.
    pub favorites: bool,
    /// Files can have stars.
    pub stars: bool,
    pub tags: bool,
    /// Folders can have the color tags of the system.
    pub folder_colors: bool,
    /// Pictures can be put on boards.
    pub boards: bool,
    /// The seek bar of a video shows the frame under the pointer.
    pub seek_frames: bool,
    /// The window opens in the middle of the screen, not where it was closed.
    pub center_window: bool,
}

/// What can be turned off as a whole, and is gone from the screen and the keys then. What it
/// left on files stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Favorites,
    Stars,
    Tags,
    FolderColors,
    Boards,
    SeekFrames,
}

impl Feature {
    pub const ALL: [Feature; 6] = [
        Feature::Favorites,
        Feature::Stars,
        Feature::Tags,
        Feature::FolderColors,
        Feature::Boards,
        Feature::SeekFrames,
    ];

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// Which features are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features(u8);

impl Features {
    /// Those that `on` says are.
    pub fn of(on: impl Fn(Feature) -> bool) -> Self {
        Features(Feature::ALL.into_iter().filter(|&f| on(f)).fold(0, |all, f| all | f.bit()))
    }

    pub fn has(self, feature: Feature) -> bool {
        self.0 & feature.bit() != 0
    }

    /// Those on here that are not in `other`.
    pub fn without(self, other: Features) -> Features {
        Features(self.0 & !other.0)
    }

    pub fn iter(self) -> impl Iterator<Item = Feature> {
        Feature::ALL.into_iter().filter(move |&f| self.has(f))
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_in_library: false,
            save_memory: false,
            wheel_zooms: false,
            video_tiles: TileMotion::Pointed,
            book_tiles: TileMotion::Pointed,
            scenes: ScenesOf::None,
            raw_with_jpeg: true,
            stack_bursts: true,
            search_prompts: false,
            blur_thumbs: false,
            blur_strength: 50,
            hide_file_names: false,
            hide_folder_names: false,
            background: Background::Paper,
            own_background: false,
            lock_after: 0,
            magnifier: 50,
            histogram: true,
            filmstrip: true,
            filmstrip_size: 50,
            first_book: FirstBook::default(),
            sharp_photos: false,
            sharp_books: false,
            favorites: true,
            stars: true,
            tags: true,
            folder_colors: true,
            boards: true,
            seek_frames: true,
            center_window: false,
        }
    }
}

/// How many pixels the longer side of a blurred thumbnail keeps, with the
/// lightest blur and with the strongest.
const BLURS: [f32; 2] = [176.0, 24.0];

impl Settings {
    /// Which features are on. Nothing else reads them from the settings.
    pub fn features(&self) -> Features {
        Features::of(|feature| match feature {
            Feature::Favorites => self.favorites,
            Feature::Stars => self.stars,
            Feature::Tags => self.tags,
            Feature::FolderColors => self.folder_colors,
            Feature::Boards => self.boards,
            Feature::SeekFrames => self.seek_frames,
        })
    }

    /// How many times as large as usual the filmstrip is, 0.6 to 1.7.
    pub fn filmstrip_scale(&self) -> f32 {
        1.7f32.powf(f32::from(self.filmstrip_size.min(100)) / 50.0 - 1.0)
    }

    /// How many times as large as usual the magnifier is, half to twice.
    pub fn magnifier_scale(&self) -> f32 {
        2f32.powf(f32::from(self.magnifier.min(100)) / 50.0 - 1.0)
    }

    /// How many pixels the thumbnails are blurred to, or None as they are.
    ///
    /// Each step of the strength takes the same part of them away, which looks
    /// even from one end to the other.
    pub fn blur(&self) -> Option<u32> {
        let [light, strong] = BLURS;
        let at = f32::from(self.blur_strength.min(100)) / 100.0;
        self.blur_thumbs.then(|| (light * (strong / light).powf(at)).round() as u32)
    }
}

/// The settings as the user chose them. They read as `Settings`, and change only through
/// `change`, which says what else the change asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chosen(Settings);

impl std::ops::Deref for Chosen {
    type Target = Settings;

    fn deref(&self) -> &Settings {
        &self.0
    }
}

/// A test sets them as it likes, without what else that would ask for.
#[cfg(test)]
impl std::ops::DerefMut for Chosen {
    fn deref_mut(&mut self) -> &mut Settings {
        &mut self.0
    }
}

impl Chosen {
    pub fn change(&mut self, f: impl FnOnce(&mut Settings)) -> Changes {
        let before = self.0;
        f(&mut self.0);
        before.changes(&self.0)
    }

    /// Turns the sharp enlarging of photos, or of the pages of books, on or off.
    pub fn toggle_sharp(&mut self, pages: bool) {
        self.change_alone(|s| {
            let on = if pages { &mut s.sharp_books } else { &mut s.sharp_photos };
            *on ^= true;
        });
    }

    /// Changes one that asks for nothing else, as debug builds check.
    pub fn change_alone(&mut self, f: impl FnOnce(&mut Settings)) {
        let changes = self.change(f);
        debug_assert_eq!(changes, Changes::default(), "this change asks for more");
    }
}

/// What else a change of the settings asks for. Each that is set is done by whoever changed
/// them, so a setting changed from anywhere has the same done.
#[must_use]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The memory the pictures may take.
    pub memory: bool,
    /// Which files are one tile: a RAW with its JPEG, a burst.
    pub tiles_of: bool,
    /// What a tile playing now goes by: when tiles play, and whether they are blurred.
    pub tile_playing: bool,
    /// Which scenes the sidebar lists.
    pub scenes: bool,
    /// How a book opens that was never set to another view.
    pub first_book: bool,
    /// Whether the search looks in prompts.
    pub prompts: bool,
    /// Whether files are named, which the status bar may do.
    pub file_names: bool,
    /// The features turned on, which read what they show anew.
    pub turned_on: Features,
    /// The features turned off, which a list, a pane or a window goes with.
    pub turned_off: Features,
}

impl Settings {
    /// What changing these to `to` asks for.
    pub fn changes(&self, to: &Settings) -> Changes {
        Changes {
            memory: self.save_memory != to.save_memory,
            tiles_of: (self.raw_with_jpeg, self.stack_bursts) != (to.raw_with_jpeg, to.stack_bursts),
            tile_playing: (self.video_tiles, self.book_tiles, self.blur_thumbs)
                != (to.video_tiles, to.book_tiles, to.blur_thumbs),
            scenes: self.scenes != to.scenes,
            first_book: self.first_book != to.first_book,
            prompts: self.search_prompts != to.search_prompts,
            file_names: self.hide_file_names != to.hide_file_names,
            turned_on: to.features().without(self.features()),
            turned_off: self.features().without(to.features()),
        }
    }
}

/// The pictures for the lock screen that come with rosier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    Paper,
    Crystal,
    Dunes,
    Mist,
    Aurora,
}

impl Background {
    pub const ALL: [Background; 5] =
        [Background::Paper, Background::Crystal, Background::Dunes, Background::Mist, Background::Aurora];

    /// The word in the session file.
    pub fn key(self) -> &'static str {
        match self {
            Background::Paper => "paper",
            Background::Crystal => "crystal",
            Background::Dunes => "dunes",
            Background::Mist => "mist",
            Background::Aurora => "aurora",
        }
    }

    pub fn from_key(k: &str) -> Option<Background> {
        Background::ALL.into_iter().find(|b| b.key() == k)
    }
}

/// Which parts of videos are scenes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenesOf {
    None,
    /// The A-B loops.
    Loops,
    /// The parts watched again and again.
    Watched,
    Both,
}

impl ScenesOf {
    pub const ALL: [ScenesOf; 4] = [ScenesOf::None, ScenesOf::Loops, ScenesOf::Watched, ScenesOf::Both];

    pub fn loops(self) -> bool {
        matches!(self, ScenesOf::Loops | ScenesOf::Both)
    }

    pub fn watched(self) -> bool {
        matches!(self, ScenesOf::Watched | ScenesOf::Both)
    }

    /// The word in the session file.
    pub fn key(self) -> &'static str {
        match self {
            ScenesOf::None => "none",
            ScenesOf::Loops => "loops",
            ScenesOf::Watched => "watched",
            ScenesOf::Both => "both",
        }
    }

    /// 0.26.0 knew all or none, and wrote 1 for all.
    pub fn from_key(k: &str) -> Option<ScenesOf> {
        if k == "1" { Some(ScenesOf::Both) } else { ScenesOf::ALL.into_iter().find(|s| s.key() == k) }
    }
}

/// Which of the library's tiles of a kind move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileMotion {
    Never,
    /// The one the pointer rests on.
    Pointed,
    /// Those on screen, a few at a time (see `turns`).
    All,
}

impl TileMotion {
    pub const ALL: [TileMotion; 3] = [TileMotion::Never, TileMotion::Pointed, TileMotion::All];

    /// The word in the session file.
    pub fn key(self) -> &'static str {
        match self {
            TileMotion::Never => "never",
            TileMotion::Pointed => "pointed",
            TileMotion::All => "all",
        }
    }

    pub fn from_key(k: &str) -> Option<TileMotion> {
        TileMotion::ALL.into_iter().find(|m| m.key() == k)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A change asks for what it changes, and nothing for a setting that asks for nothing.
    #[test]
    fn a_change_asks_for_what_it_changes() {
        let mut chosen = Chosen::default();
        assert_eq!(chosen.change(|s| s.magnifier = 90), Changes::default());
        assert_eq!(chosen.change(|s| s.save_memory = true), Changes { memory: true, ..Changes::default() });
        assert_eq!(chosen.change(|s| s.blur_thumbs = true), Changes { tile_playing: true, ..Changes::default() });
        let both = chosen.change(|s| (s.stack_bursts, s.hide_file_names) = (false, true));
        assert_eq!(both, Changes { tiles_of: true, file_names: true, ..Changes::default() });
        assert_eq!(chosen.change(|s| s.save_memory = true), Changes::default(), "as it was");
        assert!(chosen.save_memory && chosen.magnifier == 90);
    }
}
