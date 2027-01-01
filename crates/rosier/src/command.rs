//! What the keys ask for.
//!
//! A key is turned into a `Command` here, by what is on screen alone, and `keys` carries it
//! out. What lies over the screen, such as a menu, takes the keys first.

/// A key that went down, with what was held with it.
#[derive(Clone, Copy, Debug)]
pub struct Press<'a> {
    pub key: &'a str,
    /// With the key of rosier's shortcuts, which is Command on macOS and Control elsewhere.
    pub shortcut: bool,
    pub shift: bool,
    /// With Control, Command or Alt.
    pub held_with: bool,
    /// With nothing at all.
    pub plain: bool,
}

impl Press<'_> {
    /// The stars that Ctrl with a digit gives.
    pub fn stars(self) -> Option<u8> {
        self.key.parse().ok().filter(|&n| self.shortcut && n <= 5)
    }

    /// Whether it acts once for each press, however long it is held.
    ///
    /// These turn something on and off, and flipped it back and forth. Delete held would
    /// hide one file after another, and stars go to the file that took the place of one gone
    /// from the list. Escape goes one step back. Space pages through the library as it does
    /// through a web page, held or not, and plays or pauses everywhere else.
    pub fn acts_once(self, in_library: bool) -> bool {
        const KEYS: [&str; 26] = [
            "f11", "?", "space", "p", "f", "m", "2", "i", "o", "y", "v", "s", "r", "z", "b", "d", "n", "c", "a", "x",
            "e", "delete", "escape", "0", "g", "t",
        ];
        let digit = self.shortcut && self.key.parse::<u8>().is_ok();
        let pages = in_library && self.key == "space";
        !pages && (digit || KEYS.contains(&self.key) || self.key == "h" && self.shift)
    }
}

/// What the pane chosen in the viewer has, as far as the keys mean different things for it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Viewing {
    pub video: bool,
    pub scenes: bool,
    /// Its pages are in vertical scroll.
    pub column: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    // Whatever is open over the screen.
    Fullscreen,
    Help,
    Settings,
    Search,
    /// One step back, which closes what is open first.
    Close,
    // On both screens.
    Stars(u8),
    PasteOnBoard,
    Private,
    Sidebar,
    Unhide,
    Split(usize),
    LittleWindow,
    AddToBoard,
    Board,
    Tags,
    // In the library.
    Move(isize),
    MoveRow(isize),
    MovePage(isize),
    MoveEnd(bool),
    Open,
    FavoritePicked,
    PickNone,
    // In the viewer.
    Info,
    Clipping,
    SyncView,
    SyncSettings,
    Magnifier,
    Sphere,
    Library,
    LeaveScenes,
    NextPane,
    /// To what is on the right of the screen, or on the left.
    Step {
        right: bool,
    },
    Mirror,
    Turn {
        back: bool,
    },
    PlayPause,
    ActualSize,
    Slideshow,
    Order,
    Hide,
    LockView,
    ShiftPairs,
    BookView,
    Bookmark,
    Mute,
    Favorite,
    Scroll {
        down: bool,
    },
    Page(isize),
    End(bool),
    Volume {
        up: bool,
    },
    ColumnWidth {
        wider: bool,
    },
    Interval(i32),
    /// Faster, slower, or with 0 back to normal.
    Speed(i32),
    Frame {
        forward: bool,
    },
    Chapter(isize),
    NextTrack {
        audio: bool,
    },
    Seek(f64),
}

/// What `press` asks for above all, whether or not something is open over the screen.
pub fn over_all(press: Press) -> Option<Command> {
    match press.key {
        "f11" => Some(Command::Fullscreen),
        "?" => Some(Command::Help),
        "/" if press.shift => Some(Command::Help),
        "," if press.shortcut => Some(Command::Settings),
        "f" if press.shortcut => Some(Command::Search),
        "escape" => Some(Command::Close),
        _ => None,
    }
}

/// Whether `press` is for the window though the board beside the library has the keys. A letter
/// goes into a note while the board `writes` one.
pub fn passes_board(press: Press, writes: bool) -> bool {
    matches!(press.key, "g" | "f11") && !writes
        || press.shortcut && matches!(press.key, "f" | "b" | ",")
        || press.shortcut && press.shift && press.key == "n"
}

/// Whether `press` is one the open fit menu shows beside its rows.
pub fn is_in_fit_menu(press: Press) -> bool {
    press.key == "0" && press.plain
        || press.key == "r" && press.shortcut
        || press.key == "h" && press.shift && !press.shortcut
}

/// Whether `key` holds the magnifier up.
pub fn is_magnifier(key: &str) -> bool {
    key == "x"
}

/// Whether `press` gives the keys to the sidebar, or takes them back.
pub fn is_to_sidebar(press: Press) -> bool {
    press.key == "tab" && press.plain
}

/// Whether `press` does something to the tile selected in the library.
pub fn acts_on_selected(press: Press) -> bool {
    let named = press.plain && matches!(press.key, "f" | "enter" | "t") || press.stars().is_some();
    named || of_both(press) == Some(Command::AddToBoard)
}

/// What `press` asks for on either screen before anything else there hears it. `board`
/// says whether a board is in view, for what is pasted.
impl Command {
    /// The feature it is of, which the settings may have turned off.
    pub fn feature(self) -> Option<crate::features::Feature> {
        use crate::features::Feature;
        Some(match self {
            Self::Stars(_) => Feature::Stars,
            Self::PasteOnBoard | Self::AddToBoard | Self::Board => Feature::Boards,
            Self::Tags => Feature::Tags,
            Self::Favorite | Self::FavoritePicked => Feature::Favorites,
            Self::Fullscreen
            | Self::Help
            | Self::Settings
            | Self::Search
            | Self::Close
            | Self::Private
            | Self::Sidebar
            | Self::Unhide
            | Self::Split(_)
            | Self::LittleWindow
            | Self::Move(_)
            | Self::MoveRow(_)
            | Self::MovePage(_)
            | Self::MoveEnd(_)
            | Self::Open
            | Self::PickNone
            | Self::Info
            | Self::Clipping
            | Self::SyncView
            | Self::SyncSettings
            | Self::Magnifier
            | Self::Sphere
            | Self::Library
            | Self::LeaveScenes
            | Self::NextPane
            | Self::Step { .. }
            | Self::Mirror
            | Self::Turn { .. }
            | Self::PlayPause
            | Self::ActualSize
            | Self::Slideshow
            | Self::Order
            | Self::Hide
            | Self::LockView
            | Self::ShiftPairs
            | Self::BookView
            | Self::Bookmark
            | Self::Mute
            | Self::Scroll { .. }
            | Self::Page(_)
            | Self::End(_)
            | Self::Volume { .. }
            | Self::ColumnWidth { .. }
            | Self::Interval(_)
            | Self::Speed(_)
            | Self::Frame { .. }
            | Self::Chapter(_)
            | Self::NextTrack { .. }
            | Self::Seek(_) => return None,
        })
    }
}

pub fn of_window(press: Press, board: bool) -> Option<Command> {
    if let Some(stars) = press.stars() {
        return Some(Command::Stars(stars));
    }
    match press.key {
        "v" if press.shortcut && board => Some(Command::PasteOnBoard),
        "n" if press.shortcut && press.shift => Some(Command::Private),
        "b" if press.shortcut => Some(Command::Sidebar),
        _ => None,
    }
}

/// Whether `press` is no key of a screen. A letter, digit or sign held with Ctrl (Command on
/// macOS) or Alt is no plain key. Ctrl+S started a slideshow, Ctrl+C turned the subtitles,
/// and Command+H went back. Only the turn (Ctrl+R), bringing a hidden file back (Ctrl+Z) and
/// the column's width (Ctrl with plus or minus) take them.
pub fn is_of_no_screen(press: Press) -> bool {
    let taken = press.shortcut && matches!(press.key, "r" | "z" | "=" | "+" | "-");
    press.held_with && press.key.chars().count() == 1 && !taken
}

/// Whether `press` sets how something plays. An empty pane plays nothing, so what these set
/// went unseen and held for the picture chosen next.
pub fn is_for_playing(press: Press) -> bool {
    const KEYS: [&str; 15] = ["space", "s", "m", "r", "z", "=", "+", "-", "<", ">", ",", ".", "backspace", "[", "]"];
    KEYS.contains(&press.key) && !press.shortcut
}

/// What `press` asks for on both screens.
pub fn of_both(press: Press) -> Option<Command> {
    Some(match press.key {
        "z" if press.shortcut => Command::Unhide,
        "1" => Command::Split(1),
        "2" => Command::Split(2),
        "4" => Command::Split(4),
        "p" => Command::LittleWindow,
        "g" if press.shift => Command::AddToBoard,
        "g" => Command::Board,
        "t" if press.plain => Command::Tags,
        _ => return None,
    })
}

/// What `press` asks for on the tiles of the library, some of which may be `picked`.
pub fn of_library(press: Press, picked: bool) -> Option<Command> {
    Some(match press.key {
        "right" | "l" => Command::Move(1),
        "left" | "h" => Command::Move(-1),
        "down" | "j" => Command::MoveRow(1),
        "up" | "k" => Command::MoveRow(-1),
        "pagedown" => Command::MovePage(1),
        "pageup" => Command::MovePage(-1),
        // As in a web browser.
        "space" if !press.held_with => Command::MovePage(if press.shift { -1 } else { 1 }),
        "home" => Command::MoveEnd(false),
        "end" => Command::MoveEnd(true),
        "enter" => Command::Open,
        "f" if press.plain => Command::FavoritePicked,
        "escape" if picked => Command::PickNone,
        _ => return None,
    })
}

/// What `press` asks for in the viewer, on a pane that has what `on` says.
pub fn of_viewer(press: Press, on: Viewing) -> Option<Command> {
    let Press { key, shortcut, shift, plain, .. } = press;
    Some(match key {
        "i" => Command::Info,
        "o" if plain => Command::Clipping,
        "y" => Command::SyncView,
        "e" if plain => Command::SyncSettings,
        "x" if plain => Command::Magnifier,
        "v" if plain => Command::Sphere,
        "escape" => Command::Library,
        "enter" if on.scenes => Command::LeaveScenes,
        "tab" => Command::NextPane,
        "right" | "l" => Command::Step { right: true },
        "h" if shift && !shortcut => Command::Mirror,
        "left" | "h" => Command::Step { right: false },
        "space" => Command::PlayPause,
        "0" => Command::ActualSize,
        "s" => Command::Slideshow,
        "r" if shortcut => Command::Turn { back: shift },
        "r" => Command::Order,
        "delete" if plain => Command::Hide,
        "z" => Command::LockView,
        "b" if shift && !shortcut => Command::ShiftPairs,
        "b" if !shortcut => Command::BookView,
        "d" if plain => Command::Bookmark,
        "m" => Command::Mute,
        "f" if plain => Command::Favorite,
        "up" | "down" if on.column => Command::Scroll { down: key == "down" },
        // A video keeps these for its chapters.
        "pageup" | "pagedown" if !on.video => Command::Page(if key == "pagedown" { 1 } else { -1 }),
        "home" | "end" if !on.video => Command::End(key == "end"),
        "up" | "down" if on.video => Command::Volume { up: key == "up" },
        "=" | "+" | "-" if shortcut => Command::ColumnWidth { wider: key != "-" },
        "=" | "+" => Command::Interval(1),
        "-" => Command::Interval(-1),
        // The shifted "," and "." are "<" and ">".
        "<" => Command::Speed(-1),
        ">" => Command::Speed(1),
        "," | "." if shift => Command::Speed(if key == "." { 1 } else { -1 }),
        "backspace" => Command::Speed(0),
        "," | "." => Command::Frame { forward: key == "." },
        "pageup" | "pagedown" => Command::Chapter(if key == "pagedown" { 1 } else { -1 }),
        "c" | "a" if on.video => Command::NextTrack { audio: key == "a" },
        "]" => Command::Seek(10.0),
        "[" => Command::Seek(-10.0),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn press(key: &str) -> Press<'_> {
        Press { key, shortcut: false, shift: false, held_with: false, plain: true }
    }

    /// What a key means in the viewer goes by what the pane shows.
    #[test]
    fn up_and_page_down_go_by_what_is_on_screen() {
        let video = Viewing { video: true, ..Viewing::default() };
        let column = Viewing { column: true, ..Viewing::default() };
        assert_eq!(of_viewer(press("up"), Viewing::default()), None);
        assert_eq!(of_viewer(press("up"), video), Some(Command::Volume { up: true }));
        assert_eq!(of_viewer(press("up"), column), Some(Command::Scroll { down: false }));
        assert_eq!(of_viewer(press("pagedown"), column), Some(Command::Page(1)));
        assert_eq!(of_viewer(press("pagedown"), video), Some(Command::Chapter(1)));
    }

    #[test]
    fn a_digit_held_with_the_shortcut_key_is_stars() {
        let held = |key| Press { shortcut: true, held_with: true, plain: false, ..press(key) };
        assert_eq!(of_window(held("3"), false), Some(Command::Stars(3)));
        assert_eq!((held("6").stars(), press("3").stars()), (None, None));
        assert!(is_of_no_screen(held("s")) && !is_of_no_screen(held("r")));
    }
}
