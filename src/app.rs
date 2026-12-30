//! The main view's state and everything the user can do to it.
//!
//! Drawing is in the `ui_*` modules and key handling in `keys`. The rules for
//! what the library shows live in `library`, and pane behavior in `pane`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Context, Entity, FocusHandle, ListAlignment, ListState, MouseButton, RenderImage, Window, div, prelude::*, px,
};

mod backdrop;
pub(crate) mod boards;
#[cfg(feature = "devtools")]
mod busy;
mod clock;
mod controls;
mod details;
mod folder_colors;
mod follow;
mod frames;
mod gates;
mod given;
pub(crate) mod hide;
mod library;
mod little_window;
mod marks;
mod menus;
mod names;
mod page_thumbs;
mod picks;
mod playing;
mod presses;
mod private;
pub(crate) mod readers;
mod recent;
mod rescan;
mod restore;
pub(crate) mod saved;
pub(crate) mod scenes;
pub(crate) mod sidebar;
mod sources;
mod split;
pub(crate) mod tags;
pub(crate) mod tile_play;
mod tiles;
mod writer;

use playing::ListShown;

pub(crate) use given::Dropped;
use given::Opening;

#[cfg(feature = "devtools")]
pub(crate) use busy::report_busy;

pub(crate) use controls::Slider;
pub(crate) use marks::plays_listed;
pub(crate) use menus::PaneMenu;
pub(crate) use recent::{Fan, RecentRow};

pub(crate) use folder_colors::FolderMenu;

#[cfg(test)]
pub(crate) use clock::video_moved;

use crate::entries::EntryIx;
use crate::library::{KindFilter, Library, Orientation, Scope, SortBy, Subfolders};
use crate::pane::Pane;
use crate::queue::Rng;
use crate::session::Session;
use crate::thumbcache::{self, ThumbCache};
use crate::viewer::loupe::HeldBy;
use crate::{db, grid, i18n, pip, theme, thumbpool, ui, watch};

/// How long a note such as "3 new" stays in the status bar.
const NOTE_SHOWN: Duration = Duration::from_secs(6);
/// How long a picture takes to fade into the next.
pub const FADE: Duration = Duration::from_millis(350);

/// How long the controls stay up without pointer movement.
pub const CONTROLS_IDLE: Duration = Duration::from_millis(2500);

/// `CONTROLS_IDLE`, or in a devtools build ROSIER_CONTROLS_IDLE_MS.
///
/// The screenshot tests set it long, so a shot of the controls taken on a slow
/// runner still finds them up. For the shots without them, they have the
/// pointer rest at once with a .rest file beside ROSIER_BUSY_FILE (see
/// `report_busy`).
pub fn controls_idle() -> Duration {
    #[cfg(feature = "devtools")]
    {
        static IDLE: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
        *IDLE.get_or_init(|| {
            std::env::var("ROSIER_CONTROLS_IDLE_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .map_or(CONTROLS_IDLE, Duration::from_millis)
        })
    }
    #[cfg(not(feature = "devtools"))]
    CONTROLS_IDLE
}

/// The place in `line`, as "640 400" and the end of the line. None until all of
/// it is there: a shell makes the file first and writes to it after, and taken
/// in between the magnifier did not come up.
#[cfg(any(test, feature = "devtools"))]
fn place_in(line: &str) -> Option<(f32, f32)> {
    let (x, y) = line.strip_suffix('\n')?.trim_end().split_once(' ')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

/// Whether the backdrop behind the library is left out, which
/// ROSIER_NO_BACKDROP asks for in a devtools build.
///
/// The screenshot tests set it, because their approved pictures have a plain
/// background. The tiny sprite the backdrop once was let neighbouring atlas
/// tiles show in it.
fn no_backdrop() -> bool {
    #[cfg(feature = "devtools")]
    {
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *OFF.get_or_init(|| std::env::var_os("ROSIER_NO_BACKDROP").is_some())
    }
    #[cfg(not(feature = "devtools"))]
    false
}

/// Has quitting wait for what was given to a writer through `given` to be
/// saved, a few seconds at most, as another program may keep the database busy.
/// The writer drops the other end of `done` as it ends.
///
/// It is registered on the app, not the view, so it runs even when the view is
/// gone. Not in tests, whose background tasks only run between steps.
fn wait_at_quit<T: 'static>(
    given: async_channel::Sender<T>,
    done: std::sync::mpsc::Receiver<()>,
    cx: &mut Context<Rosier>,
) {
    #[cfg(not(test))]
    {
        let app: &mut gpui::App = cx;
        app.on_app_quit(move |_| {
            given.close();
            let _ = done.recv_timeout(Duration::from_secs(5));
            async {}
        })
        .detach();
    }
    #[cfg(test)]
    let _ = (given, done, cx);
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

pub(crate) fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    /// First run: pick the folders.
    Onboarding,
    Browse,
    Split,
}

/// A change to save: stars, a favorite, a file hidden or shown again.
#[derive(Clone, Debug)]
pub(crate) enum Mark {
    /// What lies on a board.
    Board(i64, Arc<crate::board::Board>, Arc<writer::Saving>),
    /// How a board is looked at, alone.
    BoardView(i64, crate::board::View, Arc<writer::Saving>),
    BoardName(i64, String),
    BoardGone(i64),
    /// One that was deleted is there again.
    BoardBack(i64, String, Arc<crate::board::Board>, Arc<writer::Saving>),
    Rating(i64, u8),
    Favorite(i64, bool),
    Hidden(i64, bool),
    Tag(crate::tags::Change),
    Search(crate::saved::Change),
    /// Where a video stopped, and how long it is.
    Watch(i64, db::Watch),
    /// A video or book is not finished after all.
    Unfinished(i64),
    /// Which parts of a video were watched, and for how long.
    Heat(i64, Vec<f32>),
    /// The A-B loop of a video, or none any more.
    Loop(i64, Option<(f64, f64)>),
    /// A picture turned by the user, in quarters (0: as the file has it).
    Turn(PathBuf, u8),
    /// Pages of a book bookmarked (true) or not any more, in one change.
    Bookmarks(PathBuf, Vec<(usize, bool)>),
    /// The pages of a book set alone in a spread (Shift+B)
    /// or skipped, as they were and as they are now.
    Shift(PathBuf, crate::library::BookShift, crate::library::BookShift),
    /// The book view of a folder or book (None: one item at a time).
    Layout(PathBuf, Option<i64>),
    /// Whether the margins of a book are cropped.
    Crop(PathBuf, bool),
    /// A folder or book opened, and when in ms since 1970 (None: taken off the
    /// list).
    Recent(PathBuf, Option<i64>),
    /// The folders added and the tags made in private mode, forgotten as rosier quits.
    ForgetPrivate(Vec<PathBuf>, Vec<String>),
    /// Every prompt kept for the search.
    ForgetPrompts,
    /// Nothing to save. Says that all given before it is, or failed.
    Saved(async_channel::Sender<()>),
    /// Nothing to save. Has those that failed tried again.
    Again,
}

/// A mark to save, with the file it was given to as that was then.
type Given = (Mark, Option<(PathBuf, crate::media::Version)>);

/// What the wheel or the touchpad scrolls by whole notches, by the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WheelOver {
    Picture(usize),
    Magnifier(usize),
    SeekBar(usize),
    Volume(usize),
}

/// What a mark is about.
enum About<'a> {
    /// A file of the library, by its number there.
    File(i64),
    /// The contents of that file. The mark is dropped if another file was written over it.
    Content(i64),
    /// A file or folder, by its path.
    Path(&'a std::path::Path),
    /// No file. The mark is always saved.
    Nothing,
}

impl Mark {
    /// What the mark is about. The match has no catch-all arm, so a new kind of mark has to be
    /// placed here.
    fn about(&self) -> About<'_> {
        match self {
            Self::Watch(id, _) | Self::Heat(id, _) | Self::Loop(id, _) => About::Content(*id),
            Self::Rating(id, _)
            | Self::Favorite(id, _)
            | Self::Hidden(id, _)
            | Self::Unfinished(id)
            | Self::Tag(crate::tags::Change::Put { id, .. }) => About::File(*id),
            Self::Turn(p, _)
            | Self::Bookmarks(p, _)
            | Self::Shift(p, ..)
            | Self::Layout(p, _)
            | Self::Crop(p, _)
            | Self::Recent(p, _) => About::Path(p),
            Self::Tag(_)
            | Self::Search(_)
            | Self::Board(..)
            | Self::BoardView(..)
            | Self::BoardName(..)
            | Self::BoardGone(_)
            | Self::BoardBack(..)
            | Self::ForgetPrivate(..)
            | Self::ForgetPrompts
            | Self::Saved(_)
            | Self::Again => About::Nothing,
        }
    }

    /// The file of the library it is about, by its number there.
    fn id(&self) -> Option<i64> {
        match self.about() {
            About::File(id) | About::Content(id) => Some(id),
            About::Path(_) | About::Nothing => None,
        }
    }

    /// Who waits for it to be saved, and whether it is all of a board.
    fn saving(&self) -> Option<(&writer::Saving, bool)> {
        match self {
            Self::Board(_, _, saving) | Self::BoardBack(_, _, _, saving) => Some((saving, true)),
            Self::BoardView(_, _, saving) => Some((saving, false)),
            _ => None,
        }
    }
}

/// How long a picture at full size is kept once the view does not need it.
const FULL_KEPT: Duration = Duration::from_secs(10);

/// The whole of the main window, with the library, the panes and what is open over them.
pub struct Rosier {
    /// How many times the grid's files were listed.
    #[cfg(test)]
    pub(crate) test_recomputed: usize,
    #[cfg(test)]
    pub(crate) test_loads: usize,
    #[cfg(test)]
    pub(crate) test_decode_completed: HashMap<&'static str, usize>,
    #[cfg(test)]
    pub(crate) test_strip_requests: usize,
    #[cfg(test)]
    pub(crate) test_seek_requests: usize,
    #[cfg(test)]
    pub(crate) test_gates: HashMap<&'static str, async_channel::Receiver<()>>,
    pub(crate) db_path: PathBuf,
    /// What the user marked or set, for the one writer that saves it in the
    /// order given (see `start_marks`).
    marks: async_channel::Sender<Given>,
    /// The last save that failed, shown for a while over the viewer too.
    pub(crate) save_error: Option<String>,
    colors: folder_colors::Colors,
    pub(crate) lib: Library,
    /// True once the index has been read the first time.
    pub(crate) loaded: bool,
    /// True while the database is read or sources are rescanned.
    pub(crate) indexing: bool,
    /// Watches the sources for changes on disk.
    pub(crate) watch: Option<watch::Watch>,
    /// Folders picked during onboarding, not yet added.
    pub(crate) pending_sources: Vec<PathBuf>,
    pub(crate) sync_note: Option<String>,

    pub(crate) screen: Screen,
    // Browse.
    pub(crate) scope: Scope,
    pub(crate) kind: KindFilter,
    pub(crate) orientation: Orientation,
    /// The counts of the sidebar while an orientation is chosen.
    pub(crate) narrowed: Option<crate::library::Narrowed>,
    /// The counts in `narrowed` are from before a file was marked.
    pub(crate) narrowed_stale: bool,
    /// The menu of the filter buttons that is open.
    pub(crate) filter_menu: Option<crate::ui_filter::Filter>,
    /// The pointer is on the filter buttons.
    pub(crate) over_filters: bool,
    pub(crate) sort: SortBy,
    /// Which way `sort` runs; None for the list's own order.
    pub(crate) sort_dir: Option<crate::library::Dir>,
    /// Target tile width in logical pixels (status bar slider).
    pub(crate) tile_size: f32,
    /// Entry indices the grid shows, in display order.
    pub(crate) shown: Vec<EntryIx>,
    pub(crate) rows: grid::Layout,
    /// Pictures kept in shape and packed into rows (the status bar's
    /// layout button) instead of square tiles.
    pub(crate) justified: bool,
    /// Whether the folder shown includes its subfolders' files (the status
    /// bar's subfolder button). Each folder opens with them included.
    pub(crate) subfolders: Subfolders,
    /// Width the grid's rows fill, tiles and the gap after each, in px.
    pub(crate) grid_w: f32,
    pub(crate) list: ListState,
    pub(crate) selected: Option<EntryIx>,
    /// The scrollbar being dragged, and where on its thumb it was grabbed.
    pub(crate) scroll_drag: Option<(crate::ui_scrollbar::Bar, f32)>,
    pub(crate) cols: usize,
    pub(crate) cell_w: f32,
    pub(crate) grid_h: f32,
    /// Whether the shortcut sheet (?) is open.
    pub(crate) show_help: bool,
    /// Where the shortcut sheet is scrolled to (the keys scroll it too).
    pub(crate) help_scroll: gpui::ScrollHandle,
    /// The settings window, while it is open.
    pub(crate) settings_window: Option<crate::ui_settings::SettingsWindow>,
    /// What it sets that has no other place here.
    pub(crate) settings: crate::prefs::Settings,
    /// The source folder the remove dialog asks about.
    pub(crate) confirm_remove: Option<i64>,
    /// Light or dark as chosen in the settings; None follows the system.
    pub(crate) scheme_choice: Option<bool>,
    /// Nobody chose the tile selected. It is the first of the list, or took the place of one
    /// that left it.
    pub(crate) selected_first: bool,
    pub(crate) tagging: tags::Tagging,
    pub(crate) keeping: saved::Keeping,
    /// Where the pointer was pressed on a tile.
    pub(crate) tile_pressed_at: gpui::Point<gpui::Pixels>,
    /// Slideshow pictures cross-fade into the next one (a toggle in the
    /// controls).
    pub(crate) fade: bool,
    /// The info panel (I) is open in every pane showing a picture.
    pub(crate) show_info: bool,
    /// O shows red over the clipped highlights of the picture on screen and
    /// blue over its clipped shadows. Off each time rosier starts.
    pub(crate) show_clipping: bool,
    /// The book's own page the filmstrip's menu is for, and where it was opened,
    /// in the strip's area.
    pub(crate) menu_page: (usize, f32),
    /// How far the open table of contents is scrolled.
    pub(crate) contents_scroll: gpui::ScrollHandle,
    /// Small pictures of pages for the bookmarks and the table of contents, by page path.
    pub(crate) bookmark_thumbs: HashMap<PathBuf, Option<Arc<RenderImage>>>,
    /// Zooming or panning one pane does the same in the others showing a
    /// picture (Y, or the link in the toolbar), to compare them side by side.
    pub(crate) sync_view: bool,
    /// What is set for one pane goes to all. `settings_shared` is what they
    /// last shared.
    pub(crate) sync_settings: bool,
    pub(crate) settings_shared: Option<crate::prefs::PanePreferences>,
    /// Book pages are shown without their margins (the book menu).
    pub(crate) crop_margins: bool,
    /// Wide book pages are shown as their two halves (the book menu).
    pub(crate) split_wide: bool,
    /// Private mode (Ctrl+Shift+N): nothing watched or read is remembered,
    /// and the session is not written. Off at every start.
    pub(crate) private: bool,
    /// The library list open when private mode came on.
    ///
    /// The session keeps it, not a folder looked at in private mode, until the
    /// list is changed with private mode off.
    public_scope: Option<Scope>,
    /// Split pane waiting for the user to pick something in the grid.
    pub(crate) picking_for: Option<usize>,
    /// The user asked to pick for it, from the pane. Otherwise it is only the
    /// first empty one.
    pub(crate) pick_asked: bool,
    /// The tile the player was left at, and the list it is in. Opened again from
    /// there, the panes go on as they were.
    left_at: Option<(i64, ListShown)>,

    pub(crate) thumbs: ThumbCache<Arc<RenderImage>>,
    /// The viewer's own, while the library's are blurred or too small for it.
    pub(crate) strip_thumbs: ThumbCache<Arc<RenderImage>>,
    /// Whether the viewer shows `strip_thumbs`, and their size (see
    /// `settle_viewer_thumbs`).
    pub(crate) viewer_apart: bool,
    pub(crate) viewer_side: u32,
    /// The pages in the filmstrip of the book on screen.
    pub(crate) page_thumbs: page_thumbs::PageThumbs,
    /// What the workers were last asked for, so the log says each change once
    /// and an unchanged frame hands them nothing.
    thumbs_asked: [thumbcache::Ask; 2],
    /// Which way the grid moves, for the thumbnails made ahead.
    pub(crate) grid_motion: grid::Motion,
    /// Where the grid was when it was last drawn, and when it came there by
    /// scrolling, for the month beside the scrollbar.
    pub(crate) month_shown: (Option<f32>, Option<Instant>),
    pool: thumbpool::Pool,
    /// The thumbnails the pool made, not taken yet.
    pub(crate) thumbs_made: async_channel::Receiver<thumbpool::Done>,

    /// Onboarding: add rosier to the app menu when done.
    pub(crate) register_app: bool,
    /// Height of rosier's own title bar. It is 0 unless the desktop leaves
    /// window decorations to the app (GNOME on Wayland).
    pub(crate) titlebar_h: f32,
    /// The menu of a sidebar folder, while it is open.
    pub(crate) folder_menu: Option<folder_colors::FolderMenu>,
    /// The file hidden last from the viewer, while it can be brought back.
    pub(crate) just_hidden: Option<hide::JustHidden>,
    /// The tiles that stand for several files.
    pub(crate) stacks: crate::stacks::Stacks,
    /// The picture being made sharp.
    pub(crate) crisping: Option<crate::viewer::crisp::Making>,
    /// The display language follows the system's (none was chosen).
    pub(crate) lang_system: bool,
    /// The main window, so PiP can bring it forward.
    pub(crate) main_window: Option<gpui::AnyWindowHandle>,
    /// The picture-in-picture window, if one is open.
    pub(crate) pip: Option<gpui::WindowHandle<pip::PipView>>,
    pub(crate) boards: boards::Boards,
    pub(crate) scenes: scenes::Scenes,
    /// A PiP window is being opened.
    pub(crate) pip_opening: bool,
    /// Touchpad scrolling not yet worth a whole wheel notch, and what it was over.
    pub(crate) wheel_rest: (WheelOver, f32),
    /// The magnifier, while the right button or X holds it up. `loupe_zoom` is
    /// how much larger it shows things.
    pub(crate) loupe: Option<crate::viewer::loupe::Loupe>,
    pub(crate) loupe_zoom: f32,
    window_was_active: bool,
    /// The key pressed last, while it was not heard to go up, and whether that is heard at
    /// all (see `repeats`).
    pub(crate) key_down: Option<(String, Instant)>,
    pub(crate) keys_go_up: bool,
    /// Whether the key going down now repeats.
    pub(crate) key_repeats: bool,
    /// Where the press that last closed a menu from outside went down, and the
    /// menu's name.
    ///
    /// A press on the menu's own button closes it that way first, and its click
    /// must not open it again.
    menu_closed_at: Option<(gpui::Point<gpui::Pixels>, &'static str)>,
    /// When a key or the mouse was last used, or a video or a slideshow last
    /// ran. By the clock of the PC, which goes on while it sleeps.
    pub(crate) used_at: std::time::SystemTime,
    /// The row of folders and books opened last, while an empty pane shows it.
    pub(crate) recent: Option<RecentRow>,
    /// The item of that row whose menu is open, and where.
    pub(crate) recent_menu: Option<(PathBuf, gpui::Point<gpui::Pixels>)>,
    /// When a click opened an item of the row, until the next click.
    pub(crate) recent_clicked: Option<Instant>,
    /// What was on screen when a click began (see `second_press`).
    pub(crate) pressed_on: Option<presses::OnScreen>,
    /// What the system was last told the window is called.
    pub(crate) window_name: String,
    /// The layout menu under the top bar's layout button is open.
    pub(crate) layout_open: bool,
    /// Two panes side by side instead of stacked (stacked fits wide video better).
    pub(crate) split_side: bool,
    /// The user chose how many panes there are in this run.
    pub(crate) split_chosen: bool,
    /// What each pane showed, by its place, before a file only looked at.
    pub(crate) panes_before: HashMap<usize, crate::session::PaneState>,
    /// The places of the panes that stayed empty as rosier started with a file
    /// to open, which are saved with what they showed the last time.
    pub(crate) not_back: HashSet<usize>,
    pub(crate) panes: Vec<Pane>,
    pub(crate) focused: usize,
    pub(crate) rng: Rng,

    pub(crate) backdrop: backdrop::Backdrop,
    pub(crate) controls: controls::Controls,
    pub(crate) pointed: tile_play::PointedTile,
    pub(crate) unsaved: marks::Unsaved,
    pub(crate) index: rescan::IndexReads,
    pub(crate) packing: tiles::Packing,
    pub(crate) picks: picks::Picks,
    pub(crate) private_files: private::PrivateFiles,
    pub(crate) sidebar: sidebar::Sidebar,
    pub(crate) strip: crate::ui_filmstrip::Strip,

    /// How often something was dropped on the window.
    drops: u64,

    /// The selected tile is to be in view once the grid is drawn.
    pub(crate) reveal_again: bool,

    /// Since when the viewer is not on screen, nor picture in picture.
    pub(crate) away_since: Option<Instant>,

    /// Set by tests to make rescans wait, to see what happens before the
    /// library notices.
    #[cfg(test)]
    pub(crate) hold_rescans: bool,
    /// Set by tests so that columns glide only when a test moves them. gpui
    /// draws again at once in tests, so a slideshow would glide to the end of
    /// its column in one step.
    #[cfg(test)]
    pub(crate) hold_glides: bool,
    /// The last session, waiting for the library to put the panes back.
    pub(crate) restore: Option<Session>,
    /// The last session's files are all gone. This is checked in the background
    /// at start, as stat can block on a drive that is unplugged or asleep.
    session_files_gone: bool,
    /// The files given from outside that wait for the library to have them, one for
    /// each pane they are to open in.
    opening: Vec<Opening>,
    /// The folders of files opened from outside the library, with their files
    /// (without subfolders), to step through while rosier runs.
    ///
    /// They are not the library's, and rosier does not list, watch or save them
    /// (`library::with_visit`).
    pub(crate) looked: crate::library::Looked,
    /// The panes taken away by a smaller split, by their place in it. They come
    /// back when there are that many again, and are forgotten on quit.
    pub(super) set_aside: std::collections::BTreeMap<usize, split::SetAside>,
    /// What the file opened next is compared as, from the board.
    pub(super) comparing: Option<crate::pane::Compared>,
    /// The command line's picture, decoding since startup (see `Early`).
    pub(crate) early: Option<crate::viewer::Early>,
    /// The first page of the book opened from it, until the book shows.
    pub(crate) early_page: Option<crate::viewer::EarlyPage>,
    /// The session as last written, so it is written only when it changes.
    saved_session: String,
    pub(crate) ticks: u32,
    /// Those that play or flip without it.
    pub(crate) moving_tiles: tile_play::MovingTiles,
    /// Whether any of the window can be seen (it is not minimized, say).
    pub(crate) window_visible: bool,
    /// The pane whose menu is open, and which one.
    pub(crate) pane_menu: Option<(usize, PaneMenu)>,
    /// The narrow top bar's "…" menu is open.
    pub(crate) top_more: bool,
    /// The line of the info panel copied last, its text and when, while it says
    /// so.
    pub(crate) copied: Option<(String, String, std::time::Instant)>,
    /// What is read from the files in the background.
    pub(crate) reading: readers::Readers,

    /// The search box over the sidebar, and what it narrows the grid to.
    pub(crate) search: Entity<crate::search::SearchInput>,
    pub(crate) query: crate::query::Query,

    pub(crate) focus: FocusHandle,

    /// The lock screen, while it is over everything.
    pub(crate) locked: Option<crate::ui_lock::Locked>,
    /// A box that had the keys is gone, so they go back to the window.
    pub(crate) keys_back: bool,
    /// When a drag of the slider of the blur last reached the thumbnails.
    blurred_at: Option<Instant>,
    /// The physical pixels in one of the window's, as it was drawn last.
    pub(crate) scale: f32,
    /// Counts what was picked for its screen, so that only the last is kept.
    pub(crate) lock_pick: u32,
    /// What it asks for, if there is one.
    pub(crate) password: Option<crate::lock::Password>,
}

impl Rosier {
    pub fn new(
        db_path: PathBuf,
        initial: Vec<PathBuf>,
        early: Option<crate::viewer::Early>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::spawn_clock(cx);
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let (pool, thumbs_made) = thumbpool::Pool::start(cores.saturating_sub(4).max(2));
        let made = thumbs_made.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(d) = made.recv().await {
                let taken = this.update(cx, |this, cx| {
                    if this.take_thumbs(Some(d), cx) {
                        cx.notify();
                    }
                });
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        let marks = Self::start_marks(db_path.clone(), cx);
        let lang_system = !crate::dirs::lang_file(&db_path).exists();
        let focus = cx.focus_handle();
        let search =
            cx.new(|cx| crate::search::SearchInput::new(i18n::t("search.placeholder").into(), focus.clone(), cx));
        cx.subscribe(&search, |this, _, ev, cx| this.on_search(ev, cx)).detach();
        Self::watch_keys(cx);
        let mut this = Self {
            #[cfg(test)]
            test_recomputed: 0,
            #[cfg(test)]
            test_loads: 0,
            #[cfg(test)]
            test_decode_completed: HashMap::new(),
            #[cfg(test)]
            test_strip_requests: 0,
            #[cfg(test)]
            test_seek_requests: 0,
            #[cfg(test)]
            test_gates: HashMap::new(),
            db_path,
            marks,
            colors: folder_colors::Colors::new(Self::start_color_writer(cx)),
            save_error: None,
            lib: Library::default(),
            loaded: false,
            indexing: false,
            watch: None,
            pending_sources: Vec::new(),
            sync_note: None,
            screen: Screen::Browse,
            scope: Scope::All,
            kind: KindFilter::All,
            orientation: Orientation::All,
            narrowed: None,
            narrowed_stale: false,
            filter_menu: None,
            over_filters: false,
            sort: SortBy::Name,
            sort_dir: None,
            tile_size: theme::TILE_DEFAULT,
            shown: Vec::new(),
            rows: grid::Layout::default(),
            justified: false,
            subfolders: Subfolders::Included,
            grid_w: 0.0,
            // Overdraw doubles as prefetch: rows this far past the screen are
            // laid out, so their thumbnails are requested early.
            list: ListState::new(0, ListAlignment::Top, px(1600.0)),
            selected: None,
            scroll_drag: None,
            cols: 1,
            cell_w: theme::TILE_DEFAULT,
            grid_h: 600.0,
            show_help: false,
            settings_window: None,
            settings: Default::default(),
            help_scroll: gpui::ScrollHandle::new(),
            confirm_remove: None,
            scheme_choice: None,
            selected_first: true,
            tagging: Default::default(),
            keeping: Default::default(),
            tile_pressed_at: Default::default(),
            fade: true,
            show_info: false,
            show_clipping: false,
            menu_page: (0, 0.0),
            contents_scroll: gpui::ScrollHandle::new(),
            bookmark_thumbs: HashMap::new(),
            sync_view: false,
            sync_settings: false,
            settings_shared: None,
            crop_margins: false,
            split_wide: false,
            private: false,
            public_scope: None,
            picking_for: None,
            pick_asked: false,
            left_at: None,
            thumbs: ThumbCache::new(),
            strip_thumbs: ThumbCache::apart(),
            viewer_apart: false,
            viewer_side: crate::thumb::SQUARE_PX,
            page_thumbs: Default::default(),
            thumbs_asked: Default::default(),
            grid_motion: grid::Motion::default(),
            month_shown: (None, None),
            pool,
            thumbs_made,
            folder_menu: None,
            lang_system,
            titlebar_h: 0.0,
            register_app: true,
            main_window: None,
            pip: None,
            boards: boards::Boards::default(),
            scenes: scenes::Scenes::default(),
            pip_opening: false,
            wheel_rest: (WheelOver::Picture(0), 0.0),
            loupe: None,
            loupe_zoom: crate::viewer::loupe::FIRST_ZOOM,
            window_was_active: false,
            key_down: None,
            keys_go_up: false,
            key_repeats: false,
            menu_closed_at: None,
            used_at: std::time::SystemTime::now(),
            recent: None,
            recent_menu: None,
            recent_clicked: None,
            pressed_on: None,
            window_name: String::new(),
            layout_open: false,
            split_side: false,
            split_chosen: false,
            panes_before: HashMap::new(),
            not_back: HashSet::new(),
            panes: vec![Pane::empty()],
            focused: 0,
            rng: Rng::seeded(),
            backdrop: Default::default(),
            controls: Default::default(),
            pointed: tile_play::PointedTile::new(),
            unsaved: Default::default(),
            index: Default::default(),
            packing: Default::default(),
            picks: Default::default(),
            private_files: Default::default(),
            sidebar: Default::default(),
            strip: Default::default(),
            drops: 0,
            reveal_again: false,
            away_since: None,
            #[cfg(test)]
            hold_rescans: false,
            #[cfg(test)]
            hold_glides: false,
            restore: None,
            session_files_gone: false,
            opening: Vec::new(),
            looked: Default::default(),
            set_aside: Default::default(),
            comparing: None,
            early,
            early_page: None,
            saved_session: String::new(),
            ticks: 0,
            just_hidden: None,
            stacks: Default::default(),
            crisping: None,
            moving_tiles: tile_play::MovingTiles::default(),
            window_visible: true,
            // The tests drive the hover by hand, with no pointer.
            pane_menu: None,
            top_more: false,
            copied: None,
            reading: readers::Readers::default(),
            search,
            query: crate::query::Query::default(),
            focus,
            locked: None,
            keys_back: false,
            blurred_at: None,
            scale: 1.0,
            lock_pick: 0,
            password: None,
        };
        this.take_last_session(cx);
        this.take_given(&initial);
        // A folder given is only looked at, unless the library holds it already
        // (see `load_library`).
        let folders: Vec<PathBuf> = initial.iter().filter(|p| p.is_dir()).cloned().collect();
        this.password = crate::lock::read(&this.db_path);
        this.check_lock_picture(cx);
        if this.password.is_some() {
            this.start_locked(cx);
        }
        this.load_library(folders, cx);
        this.show_early(cx);
        this
    }

    /// Draws again when the system turned light or dark. rosier follows it
    /// unless the user chose one in the settings.
    pub(crate) fn system_scheme_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// The library, or the first screen while the library has no folder (a
    /// file opened from outside it shows meanwhile).
    fn library_screen(&self) -> Screen {
        if self.loaded && self.lib.sources.is_empty() { Screen::Onboarding } else { Screen::Browse }
    }

    /// Whether the library is drawn light.
    pub(crate) fn light_scheme(&self, window: &Window) -> bool {
        theme::pinned_light().or(self.scheme_choice).unwrap_or_else(|| theme::system_light(window.appearance()))
    }

    /// Pauses the videos and saves where they are, as the player is left for
    /// the library.
    ///
    /// The timer that saves places runs only while the videos show. With
    /// picture in picture open they play on.
    pub(crate) fn leave_player(&mut self) {
        self.note_video_places();
        self.save_watch();
        self.pause_videos();
    }

    // ---- Library -------------------------------------------------------

    /// Shows `note` in the status bar for a few seconds.
    pub(crate) fn flash_note(&mut self, note: String, cx: &mut Context<Self>) {
        self.show_a_while(|r| &mut r.sync_note, note, cx);
    }

    /// Puts `note` where `place` says for a few seconds, or until another one is
    /// put there.
    fn show_a_while(&mut self, place: fn(&mut Self) -> &mut Option<String>, note: String, cx: &mut Context<Self>) {
        *place(self) = Some(note.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTE_SHOWN).await;
            let _ = this.update(cx, |this, cx| {
                if place(this).as_ref() == Some(&note) {
                    *place(this) = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ---- Thumbnails ----------------------------------------------------

    // ---- Grid selection --------------------------------------------------

    // ---- Split view ------------------------------------------------------

    /// How many panes the player shows: 1, 2 or 4.
    pub(crate) fn split(&self) -> usize {
        self.panes.len()
    }

    /// Focuses pane `i`, or the last pane when `i` is past them.
    ///
    /// A click or a wheel turn on a pane just removed reaches its old listener,
    /// as gpui sends mouse events to the frame before.
    pub(crate) fn set_focus(&mut self, i: usize) {
        self.focused = i.min(self.panes.len().saturating_sub(1));
        let focused = self.focused;
        self.close_over_panes(|ix| ix != focused);
    }

    /// Whether a dialog covers the window: the shortcuts, the settings or
    /// the question before a folder is taken out.
    pub(crate) fn dialog_open(&self) -> bool {
        self.show_help || self.settings_window.is_some() || self.confirm_remove.is_some()
    }

    /// Switches the display language and remembers it for next time.
    pub(crate) fn set_language(&mut self, lang: usize, cx: &mut Context<Self>) {
        i18n::set(lang);
        let path = crate::dirs::lang_file(&self.db_path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, i18n::LANGS[i18n::current()].0);
        self.lang_system = false;
        crate::ui_app_menu::show(cx);
        cx.notify();
    }

    /// Forgets the chosen language and uses the system's, now and at the next
    /// starts.
    pub(crate) fn follow_system_language(&mut self, cx: &mut Context<Self>) {
        i18n::set(i18n::system_language());
        let _ = std::fs::remove_file(crate::dirs::lang_file(&self.db_path));
        self.lang_system = true;
        crate::ui_app_menu::show(cx);
        cx.notify();
    }

    pub(crate) fn go_browse(&mut self, picking_for: Option<usize>, cx: &mut Context<Self>) {
        self.pick_asked = picking_for.is_some();
        // Leaving a split with empty panes: the next pick fills the first one.
        self.picking_for = picking_for
            .or_else(|| (self.split() > 1).then(|| self.panes.iter().position(|p| p.source.is_none())).flatten());
        if self.screen == Screen::Split {
            self.leave_player();
            self.forget_page_thumbs(cx);
            // The selection moves to what the viewer showed last, when the
            // grid has it, so the library picks up where the viewer was.
            // Asked of the list, not of the grid's rows: a rescan while the
            // viewer was open moved the entries, and the rows are rebuilt
            // (revealing the selection) only when the grid draws again.
            self.left_at = None;
            let last = self.panes.get(self.focused).and_then(|p| p.current());
            if let Some(i) = last.map(|i| self.stacks.tile_of(i)).filter(|i| self.shown.contains(i)) {
                self.select(i);
                // The window may have another height now, which is known once it is drawn.
                self.reveal_again = true;
                self.left_at = Some((self.lib.entries[i].id, self.list_shown()));
                // Where the grid was when a rescan came is not where to go
                // back to: the rebuild reveals the file chosen here.
                self.packing.let_go();
            }
        }
        // Back from a file looked at with nothing in the library yet, the
        // first screen shows, to add folders.
        self.screen = self.library_screen();
        self.controls.on_bar = None;
        cx.notify();
    }

    pub(crate) fn go_split(&mut self, cx: &mut Context<Self>) {
        self.picking_for = None;
        self.show_panes(cx);
    }

    /// Brings the player up, with every pane going on where it was.
    fn show_panes(&mut self, cx: &mut Context<Self>) {
        self.count_slides_anew();
        self.screen = Screen::Split;
        self.load_waiting_panes(cx);
        // One zoomed in may have let go of its full size.
        (0..self.panes.len()).for_each(|ix| self.update_detail(ix, cx));
        self.resume_videos();
        cx.notify();
    }

    /// Starts the slideshow count anew as the panes are about to show again.
    /// The time they were out of sight in the library does not count.
    pub(crate) fn count_slides_anew(&mut self) {
        if self.screen != Screen::Split && self.pip.is_none() {
            for p in &mut self.panes {
                p.shown_at = std::time::Instant::now();
            }
        }
    }
}

/// Saves what is not saved yet when the window closes before the app quits, as
/// the system does it on Windows. The writer is given it here, and the quit
/// then waits for the writer.
impl Drop for Rosier {
    fn drop(&mut self) {
        // A test that failed has nothing to save, and a second panic here would stop the others.
        #[cfg(test)]
        if std::thread::panicking() {
            return;
        }
        self.save_video_places();
        self.save_session();
        self.forget_private_sources();
        self.forget_prompts_at_quit();
    }
}

impl Rosier {
    /// Tells the system what the window is called, for the task bar and for the
    /// title bar some desktops draw.
    ///
    /// It is the file shown, but in private mode and locked only rosier.
    fn name_window(&mut self, window: &mut Window) {
        let app = i18n::t("app.title");
        let name = match self.title().filter(|_| !self.private && self.locked.is_none()) {
            Some((name, Some(place))) => format!("{name} — {place} — {app}"),
            Some((name, None)) => format!("{name} — {app}"),
            None => app.to_string(),
        };
        if name != self.window_name {
            window.set_window_title(&name);
            self.window_name = name;
        }
    }
}

/// How often the thumbnails are made anew at most while the slider of their blur
/// is dragged. At each move none would be done before the next.
const BLUR_STEP: Duration = Duration::from_millis(120);

impl Rosier {
    /// Has the thumbnails blurred as the settings say.
    fn blur_thumbs(&mut self, cx: &mut Context<Self>) {
        let dragged = self.controls.slider == Some(Slider::Blur);
        if dragged && self.blurred_at.is_some_and(|at| at.elapsed() < BLUR_STEP) {
            return;
        }
        let blur = self.settings.blur();
        if self.thumbs.blur() != blur {
            self.blur_boards(cx);
        }
        let gone = self.thumbs.set_blur(blur);
        self.blurred_at = dragged.then(Instant::now);
        self.blur_sample(cx);
        crate::render_images::drop_images(gone, cx);
    }
}

impl Rosier {
    /// Follows a dragged tile past the window's edge and over the board's window, which
    /// hears nothing of it.
    fn tile_let_go(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity().downgrade();
        ui::on_window(move |window| {
            let moves = view.clone();
            // As on the desktop, where the board's window can have another scale.
            let main = |window: &Window| {
                let main = gpui::Bounds { origin: window.bounds().origin, size: window.viewport_size() };
                ui::on_desk(main, ui::desk_scale(window))
            };
            window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, window, app| {
                if phase == gpui::DispatchPhase::Capture && app.has_active_drag() {
                    let _ = moves.update(app, |this, cx| {
                        if this.boards.dragged.is_some() {
                            this.tile_dragged(ev.position * ui::desk_scale(window), main(window), cx);
                        }
                    });
                }
            });
            window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, window, app| {
                if phase != gpui::DispatchPhase::Capture || !app.has_active_drag() {
                    return;
                }
                let went = view.update(app, |this, cx| {
                    this.tile_let_go_of(ev.position * ui::desk_scale(window), main(window), cx)
                });
                // What lies under the board's window here does not take it as well.
                if went.unwrap_or(false) {
                    app.stop_active_drag(window);
                    app.stop_propagation();
                }
                // Over with it, once whoever it was let go of over has heard.
                let view = view.clone();
                app.defer(move |app| {
                    let _ = view.update(app, |this, cx| {
                        if this.boards.dragged.take().is_some() {
                            cx.notify();
                        }
                    });
                });
            });
        })
    }
}

impl Rosier {
    /// Ends what is held down when the window loses focus, as it does not hear the key or button
    /// let go over another window.
    fn let_go_with_the_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.loupe.is_some()
            && (self.screen != Screen::Split || self.window_was_active && !window.is_window_active())
        {
            self.close_loupe(cx);
        }
        if self.window_was_active && !window.is_window_active() {
            self.controls.interval = None;
        }
        self.window_was_active = window.is_window_active();
    }

    /// Gives the keys back to the window when what had them is no longer on screen.
    fn give_keys_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The search box is drawn on the library only: a picture opened
        // while it had the keys (a drop, a click) would get none of them,
        // Esc and the arrows included, until a click.
        if self.screen != Screen::Browse && self.search.read(cx).is_focused(window) {
            window.focus(&self.focus, cx);
        }
        // Nor has the board beside the library the keys where it is not on screen, or
        // under a dialog.
        let covered = self.screen != Screen::Browse || self.dialog_open();
        if covered && self.boards.dock.as_ref().is_some_and(|b| b.read(cx).has_keys(window, cx)) {
            window.focus(&self.focus, cx);
        }
        self.close_undrawn_menus(f32::from(window.viewport_size().width));
        self.settle_keeping(window, cx);
        // What was written just closed with what it was for.
        if std::mem::take(&mut self.keys_back) {
            window.focus(&self.focus, cx);
        }
    }

    /// Tells of a failed save over the viewer. In the library the status bar does.
    fn save_alert(&self) -> Option<gpui::Div> {
        self.save_error.clone().filter(|_| self.screen == Screen::Split).map(|note| {
            div().absolute().left_0().bottom(px(96.0)).w_full().flex().justify_center().child(
                div()
                    .max_w(px(640.0))
                    .px_3()
                    .py_1()
                    .rounded(px(theme::RADIUS))
                    .bg(gpui::rgba(0x000000c8))
                    .text_sm()
                    .text_color(theme::danger())
                    .truncate()
                    .child(note),
            )
        })
    }
}

impl Render for Rosier {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        ui::forget_drawn();
        crate::render_images::main_drawn();
        let light = self.light_scheme(window);
        theme::set_light(self.screen != Screen::Split && light);
        #[cfg(feature = "devtools")]
        crate::optrace::frame(window, cx);
        self.blur_thumbs(cx);
        self.take_thumbs(None, cx);
        self.rest_board_plays();
        // rosier draws its own title bar (see ui::decorations).
        let csd = ui::own_titlebar(window);
        self.titlebar_h = if csd { ui::TITLEBAR_H } else { 0.0 };
        self.foresee_panes(window);
        self.scale = window.scale_factor();
        self.settle_viewer_thumbs(self.scale, cx);
        if self.screen != Screen::Split {
            self.close_recent(cx);
            self.let_go_of_strip();
        }
        self.let_go_with_the_window(window, cx);
        if std::mem::take(&mut self.keys_back) {
            window.focus(&self.focus, cx);
        }
        if self.locked.is_some() {
            self.stop_unwanted_tiles(cx);
            self.name_window(window);
            return self.render_locked(window, cx);
        }
        self.stop_unwanted_tiles(cx);
        self.give_keys_back(window, cx);
        if self.screen == Screen::Split {
            self.refresh_tones(cx);
        }
        self.name_window(window);
        let browse = self.screen == Screen::Browse;
        // The language may have changed since the box was made. A dialog
        // over the library keeps the box from taking clicks and text.
        let covered = self.dialog_open();
        self.search.update(cx, |s, _| {
            s.set_placeholder(i18n::t("search.placeholder").into());
            s.set_enabled(!covered);
        });
        let body = match self.screen {
            Screen::Onboarding => self.render_onboarding(cx),
            Screen::Browse => self.render_browse(window, cx),
            Screen::Split => self.render_split(window, cx),
        };
        if self.screen != Screen::Browse {
            self.drop_faces(cx);
        }
        // With the panes laid out. Picture in picture shows them over the library.
        if self.screen == Screen::Split || self.pip.is_some() {
            self.refresh_crisps(cx);
        }
        let help = self.show_help.then(|| self.render_help(f32::from(window.viewport_size().width), cx));
        let settings = self.render_settings(window, cx);
        let confirm = self.render_confirm_remove(cx);
        let alert = self.save_alert();
        // One hidden last from the viewer, which has come back to the library.
        let hidden = (browse && self.just_hidden.is_some())
            .then(|| self.hidden_note_at(64.0, f32::from(window.viewport_size().width), cx));
        let root = div().id("rosier");
        #[cfg(feature = "devtools")]
        let root = root.child(crate::optrace::input_layer());
        root.track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, _| this.key_goes_down(ev)))
            .on_key_down(cx.listener(Self::on_key))
            .on_key_up(cx.listener(|this, ev: &gpui::KeyUpEvent, _, cx| {
                this.key_went_up();
                if ev.keystroke.key == "x" {
                    this.loupe_down(HeldBy::Key, cx);
                }
            }))
            // First, so it hears a press before what the press closes.
            .child(crate::ui_lock::watch_mouse(cx.entity().downgrade()))
            .child(self.second_press(cx))
            .child(ui::files_after_a_key())
            .child(self.side_buttons(cx))
            .child(self.tile_let_go(cx))
            .child(self.loupe_follower(cx))
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| this.dropped(paths.paths(), None, cx)))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                this.pointer_seen(cx);
                // A slider or a button no longer drawn does not hear the
                // button let go.
                if ev.pressed_button != Some(MouseButton::Left)
                    && (this.let_go_of_slider() | this.controls.interval.take().is_some())
                {
                    cx.notify();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_color(theme::text())
            // The library's backdrop reaches under the title bar.
            .when(browse, |d| d.child(self.browse_backdrop()))
            .children(csd.then(|| {
                let search = browse.then(|| self.search_box(cx));
                let panels = browse.then(|| self.panel_buttons(cx));
                ui::titlebar(
                    window,
                    browse,
                    self.title(),
                    search,
                    panels,
                    cx.listener(|this, _, _, cx| this.toggle_help(cx)),
                )
            }))
            // The overlays cover the body only: the title bar stays usable.
            .child(
                div()
                    .relative()
                    .flex_grow_1()
                    .min_h_0()
                    .child(body)
                    .children(self.boards.homing.then(|| {
                        // Where the board's window goes when it is let go of now.
                        let w = self.boards.dock_shown.max(200.0);
                        let place = div().absolute().top_0().right_0().bottom_0().w(px(w)).occlude();
                        place.bg(theme::accent_soft()).border_2().border_color(theme::accent())
                    }))
                    .children(hidden)
                    .children(alert)
                    .children(help)
                    .children(settings)
                    .children(confirm),
            )
            .children(ui::own_resize_edges(window).then(|| ui::resize_edges(window)).into_iter().flatten())
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
