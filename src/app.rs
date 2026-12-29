//! The main view's state and everything the user can do to it.
//!
//! Drawing is in the `ui_*` modules and key handling in `keys`. The rules for
//! what the library shows live in `library`, and pane behavior in `pane`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Context, Entity, FocusHandle, ListAlignment, ListState, MouseButton, PathPromptOptions, RenderImage, Window, div,
    prelude::*, px,
};

pub(crate) mod boards;
mod controls;
mod folder_colors;
mod follow;
mod gates;
pub(crate) mod hide;
mod library;
mod marks;
mod menus;
mod names;
mod page_thumbs;
mod presses;
pub(crate) mod readers;
mod recent;
mod rescan;
mod restore;
pub(crate) mod saved;
pub(crate) mod scenes;
mod sidebar;
mod split;
pub(crate) mod tags;
pub(crate) mod tile_play;
mod tiles;
mod writer;

pub(crate) use marks::to_save;
use marks::{note_place, only_looked_into, plays_listed};
pub(crate) use menus::PaneMenu;
pub(crate) use recent::{Fan, RecentRow};

pub(crate) use folder_colors::FolderMenu;

use crate::library::{KindFilter, Library, Orientation, Scope, SortBy, Subfolders};
use crate::media::Kind;
use crate::pane::{Pane, PaneSource};
use crate::queue::Rng;
use crate::render_images::{swap_image, to_render_image};
use crate::session::Session;
use crate::thumbcache::{self, ThumbCache};
use crate::ui_tags::Room;
use crate::video::Msg;
use crate::viewer::loupe::HeldBy;
use crate::{db, desktop, grid, i18n, pip, session, theme, thumbpool, ui, watch};

/// Whether a video's place, length or volume moved since the last tick,
/// so the window has something new to draw.
pub(crate) fn video_moved(was: (f64, f64), now: (f64, f64), was_volume: f64, volume: f64) -> bool {
    was != now || was_volume != volume
}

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

/// Keeps ROSIER_BUSY_FILE saying "busy" or "idle" for the screenshot tests
/// (tests/screens), so a step can wait until rosier has settled.
#[cfg(feature = "devtools")]
pub fn report_busy(view: &gpui::Entity<Rosier>, cx: &mut gpui::App) {
    let Some(path) = std::env::var_os("ROSIER_BUSY_FILE").map(PathBuf::from) else { return };
    // A note over a pane counts too: a screenshot is taken after it has gone,
    // not as it may or may not still show. (Only here: the latency trace must
    // not wait for it.)
    let busy = |r: &Rosier| {
        let note = r.month_shown.1.is_some() || r.panes.iter().any(|p| p.note.is_some());
        r.busy_reason().or(note.then_some("note"))
    };
    let last = std::rc::Rc::new(std::cell::Cell::new(None));
    // Work that starts is told at once. The timer below can come too late for
    // it on a busy runner: the support page was shot without its pictures.
    let (told, to) = (last.clone(), path.clone());
    cx.observe(view, move |view, cx| {
        if let Some(reason) = busy(view.read(cx))
            && told.get() != Some(Some(reason))
        {
            let _ = std::fs::write(&to, format!("busy: {reason}"));
            told.set(Some(Some(reason)));
        }
    })
    .detach();
    let view = view.downgrade();
    cx.spawn(async move |cx| {
        // A file next to it ending in .quit asks rosier to close as if the
        // user had: a coverage build writes its counts only when the
        // process exits normally, not when the test runner kills it.
        let quit = path.with_extension("quit");
        // And one ending in .rest has the pointer rest at once, so the
        // controls go without a test waiting out controls_idle. The test
        // writes "busy" to the busy file first, and the state is written
        // again after the rest, so a wait for "idle" waits for the rest.
        let rest = path.with_extension("rest");
        // One ending in .magnify, holding a place in the window ("640 400"),
        // puts the magnifier up there as X held does: the test runner
        // presses keys and buttons but cannot hold them.
        let magnify = path.with_extension("magnify");
        loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            if quit.exists() {
                cx.update(|cx| cx.quit());
                return;
            }
            if let Some((x, y)) = std::fs::read_to_string(&magnify).ok().and_then(|at| place_in(&at)) {
                let _ = std::fs::remove_file(&magnify);
                let _ = view.update(cx, |r, cx| r.loupe_at(gpui::point(px(x), px(y)), HeldBy::Key, cx));
                last.set(None);
            }
            if rest.exists() {
                let _ = std::fs::remove_file(&rest);
                let Ok(()) = view.update(cx, |r, cx| r.rest_pointer(cx)) else { return };
                // Written on the next pass, after the frame without them.
                last.set(None);
                continue;
            }
            let Ok(reason) = view.read_with(cx, |r, _| busy(r)) else { return };
            if last.get() != Some(reason) {
                let _ = std::fs::write(&path, reason.map_or("idle".to_string(), |r| format!("busy: {r}")));
                last.set(Some(reason));
            }
        }
    })
    .detach();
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

/// Whether `path` is of private mode alone. The folders are those added there, those of them
/// that were kept, those looked at and the files given there. `held` says whether the library
/// has it.
fn private_source(
    [added, kept, looked, given]: [&[PathBuf]; 4],
    path: &std::path::Path,
    held: impl FnOnce() -> bool,
) -> bool {
    let within = |dirs: &[PathBuf]| dirs.iter().any(|dir| path.starts_with(dir));
    // A page of a book there is not in the folder itself.
    let seen = || {
        path.ancestors().any(|p| given.iter().any(|f| f == p))
            || path.ancestors().skip(1).any(|dir| looked.iter().any(|d| d == dir))
    };
    (within(added) && !within(kept)) || (seen() && !held())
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

/// Files given from outside that open in a pane once the library has them.
struct Opening {
    /// In the library's order. Several are a list of their own.
    files: Vec<PathBuf>,
    /// Whether several were given, also when one is left of them.
    several: bool,
    pane: usize,
    /// The number of the drop, while the disk is asked what it is. `files` is empty then.
    looking: Option<u64>,
    /// A read of the library that took them in is over, so one still missing is not
    /// there.
    read: bool,
    compared: Option<crate::pane::Compared>,
}

impl Opening {
    fn new(files: Vec<PathBuf>, pane: usize) -> Self {
        let several = files.len() > 1;
        Self { files, several, pane, looking: None, read: false, compared: None }
    }

    /// What was dropped on `pane`, while the disk is asked about it. Whatever else is opened
    /// there meanwhile takes its place, as it does of files being read.
    fn looked_at(pane: usize, id: u64) -> Self {
        Self { looking: Some(id), ..Self::new(Vec::new(), pane) }
    }

    /// Which entries of `lib` they are, once they can open. Several wait for each
    /// other until they are read.
    fn found(&self, lib: &Library) -> Option<Vec<usize>> {
        let found: Vec<usize> = self.files.iter().filter_map(|f| lib.find(f)).collect();
        (!found.is_empty() && (self.read || found.len() == self.files.len())).then_some(found)
    }
}

/// What was dropped, as the disk says.
///
/// Sources and files are kept by their canonical path (/private/var on macOS, \\?\C:\ on
/// Windows), so these are looked up the same way.
pub(crate) struct Dropped {
    dirs: Vec<PathBuf>,
    folders_as_given: Vec<PathBuf>,
    files: Vec<PathBuf>,
    /// Whether several files were given, also when one is left of them.
    several: bool,
    /// The files as they are now.
    now: Vec<crate::media::Entry>,
}

impl Dropped {
    pub(crate) fn look(paths: &[PathBuf]) -> Self {
        let folders_as_given: Vec<PathBuf> = paths.iter().filter(|p| p.is_dir()).cloned().collect();
        let dirs = folders_as_given.iter().map(|p| crate::media::canonical_or_original(p)).collect();
        let files = given_files(paths);
        let entry = |f: &PathBuf| crate::media::entry(f.clone(), || std::fs::metadata(f).ok());
        let now = files.iter().filter_map(entry).collect();
        let several = paths.iter().filter(|p| crate::media::kind_of(p).is_some() && !folders_as_given.contains(p));
        Dropped { dirs, several: several.count() > 1, folders_as_given, files, now }
    }
}

/// The pictures, videos and books among `paths`, by the path the library keeps them
/// by and in its order.
fn given_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let files = paths.iter().filter(|p| p.is_file() && crate::media::kind_of(p).is_some());
    let mut files: Vec<PathBuf> = files.map(|f| crate::media::canonical_or_original(f)).collect();
    files.sort_by(|a, b| crate::media::natural_cmp(a, b));
    files.dedup();
    files
}

impl Mark {
    /// The file of the library it is about, by its number there.
    fn id(&self) -> Option<i64> {
        match self {
            Self::Rating(id, _)
            | Self::Favorite(id, _)
            | Self::Hidden(id, _)
            | Self::Watch(id, _)
            | Self::Unfinished(id)
            | Self::Heat(id, _)
            | Self::Loop(id, _)
            | Self::Tag(crate::tags::Change::Put { id, .. }) => Some(*id),
            _ => None,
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

/// See `Rosier::list_shown`.
type ListShown = (Scope, Subfolders, KindFilter, Orientation, SortBy, Option<crate::library::Dir>, crate::query::Query);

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
    pub(crate) lib: Library,
    /// True once the index has been read the first time.
    pub(crate) loaded: bool,
    /// True while the database is read or sources are rescanned.
    pub(crate) indexing: bool,
    /// Another rescan was asked for while one ran.
    /// How many reads of the library began, and which of them is the latest shown.
    loads: (u64, u64),
    pub(crate) rescan_again: bool,
    /// The folders added since the library's were read, which the next read begins with.
    added_sources: Vec<PathBuf>,
    /// A rescan wrote changes to the database but left the library as it was.
    ///
    /// The sources changed while it ran and another rescan was queued. That one
    /// must rebuild the library even when it finds nothing new on disk.
    index_stale: bool,
    /// The index as the library was last read from it. It differs from the
    /// database once another rosier has put in what it found.
    index_stamp: Option<crate::db::Stamp>,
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
    pub(crate) shown: Vec<usize>,
    pub(crate) rows: grid::Layout,
    /// Set when `rows` must be rebuilt (filters, entries or columns changed).
    pub(crate) rows_dirty: bool,
    /// What `rows` was built for: columns, width and whether justified.
    rows_key: (usize, u32, bool),
    /// Pictures kept in shape and packed into rows (the status bar's
    /// layout button) instead of square tiles.
    pub(crate) justified: bool,
    /// Whether the folder shown includes its subfolders' files (the status
    /// bar's subfolder button). Each folder opens with them included.
    pub(crate) subfolders: Subfolders,
    /// Width the grid's rows fill, tiles and the gap after each, in px.
    pub(crate) grid_w: f32,
    /// Shapes came in since the justified rows were packed.
    reflow: bool,
    /// When the justified rows were last packed again for shapes.
    /// `reflow_waiting` says whether a packing is already waiting for its turn.
    last_reflow: Option<Instant>,
    reflow_waiting: bool,
    /// The tile the last reflow kept in place.
    flow_anchor: Option<(usize, f32, f32)>,
    pub(crate) list: ListState,
    pub(crate) selected: Option<usize>,
    /// The entry a tile resize keeps under the pointer: (entry, where in the
    /// tile the pointer was as a fraction of its height, pointer y in the
    /// list).
    pub(crate) resize_anchor: Option<(usize, f32, f32)>,
    /// Where the grid was scrolled, in pixels, for a rebuild that has no
    /// tile to keep in place (the one at the top went).
    pub(crate) scroll_keep: Option<f32>,
    /// The sidebar's scroll position, kept while the viewer is open. The
    /// sidebar is not drawn there and would start again at the top.
    pub(crate) sidebar_scroll: gpui::ScrollHandle,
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
    /// Whether the library sidebar is shown (Ctrl+B).
    pub(crate) sidebar_visible: bool,
    /// See `sidebar_drawn`.
    pub(crate) sidebar_gives_way: bool,
    /// Light or dark as chosen in the settings; None follows the system.
    pub(crate) scheme_choice: Option<bool>,
    pub(crate) sidebar_w: f32,
    /// The width drawn in the window's current size (`theme::sidebar_fit`).
    pub(crate) sidebar_shown: f32,
    /// Where the pointer went down on the sidebar's edge and the width then,
    /// while the edge is dragged.
    pub(crate) sidebar_drag: Option<(f32, f32)>,
    /// The tiles picked with Ctrl or Shift, by their files, and the one a range begins
    /// at. They are dragged to the board together.
    pub(crate) tiles_picked: std::collections::HashSet<PathBuf>,
    pub(crate) tagging: tags::Tagging,
    pub(crate) keeping: saved::Keeping,
    pub(crate) tiles_from: Option<PathBuf>,
    /// Where the pointer was pressed on a tile.
    pub(crate) tile_pressed_at: gpui::Point<gpui::Pixels>,
    /// The width the pointer asks for while the edge is dragged, before the
    /// limits. Let go under `SIDEBAR_CLOSE`, the sidebar closes.
    pub(crate) sidebar_pull: f32,
    /// Sidebar folders whose subfolders are listed under them.
    pub(crate) open_folders: HashSet<PathBuf>,
    /// Library folders whose folders are not listed under them. They are
    /// open until closed, unlike the folders in them.
    pub(crate) closed_sources: HashSet<PathBuf>,
    /// The row the sidebar's cursor is on while the sidebar has the keys (Tab).
    pub(crate) side_cursor: Option<Scope>,
    /// Set when the keys moved the sidebar's cursor, so that it scrolls into
    /// view.
    pub(crate) side_cursor_moved: bool,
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
    /// The folders whose colors are being read in the background, and
    /// those to read once that is done.
    reading_colors: Option<HashSet<PathBuf>>,
    colors_queued: HashSet<PathBuf>,
    /// The one writer of folder colors, which makes them in the order asked
    /// and finishes them when the window closes first.
    color_writer: async_channel::Sender<folder_colors::ColorSave>,
    /// Color changes given to it whose folders are not read back yet.
    colors_saving: usize,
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
    /// Folders a drop added to the library in private mode, forgotten when
    /// rosier quits.
    private_sources: Vec<PathBuf>,
    /// The folders inside those that were added for good since (see
    /// `keep_sources`).
    kept_in_private: Vec<PathBuf>,
    /// The folders looked at that files given in private mode are in.
    private_looked: Vec<PathBuf>,
    /// The files given in private mode, and not in public since.
    private_given: Vec<PathBuf>,
    /// Set once they are forgotten, as rosier quits.
    private_forgotten: bool,
    /// The pane under the pointer. The controls and the cursor hide when
    /// `pointer_moved_at` is `CONTROLS_IDLE` ago.
    pub(crate) hover_pane: Option<usize>,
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
    pub(crate) pointer_moved_at: Instant,
    /// When a key or the mouse was last used, or a video or a slideshow last
    /// ran. By the clock of the PC, which goes on while it sleeps.
    pub(crate) used_at: std::time::SystemTime,
    /// Whether controls were drawn in the last frame (for the idle timer).
    pub(crate) controls_shown: bool,
    /// Where the pointer is over the filmstrip (window x), for its
    /// magnification; None when it is elsewhere.
    pub(crate) strip_x: Option<f32>,
    /// The pane whose bottom bar the pointer rests on. The bar stays up while
    /// it does, as the top bar and the filmstrip do.
    pub(crate) bar_hover: Option<usize>,
    /// How far the filmstrip has been scrolled past the current picture (by
    /// resting on its ends), as (pane, position, shift).
    pub(crate) strip_shift: (usize, usize, f32),
    /// The end of the filmstrip the pointer rests on (-1 left, 1 right, 0
    /// none), since when, and the last frame it moved on.
    pub(crate) strip_edge: (i8, Instant, Instant),
    /// How many thumbnails the filmstrip last had room for.
    pub(crate) strip_slots: usize,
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
    /// The pane whose star row is open (the pointer is over it).
    pub(crate) stars_open: Option<usize>,
    /// The pane whose volume column is up over its speaker button (the
    /// pointer is over them).
    pub(crate) vol_open: Option<usize>,
    /// The slider the left button went down on and still holds. It follows the
    /// pointer anywhere in the window until let go.
    pub(crate) slider_held: Option<gpui::SharedString>,
    /// Where the pointer was last heard of on the slider held.
    pub(crate) slider_at: Option<gpui::Point<gpui::Pixels>>,
    /// When a slider was last let go (see `DRAG_TAIL`).
    pub(crate) slider_let_go: Option<Instant>,
    /// The star under the pointer in the open row: the rating a click gives.
    pub(crate) star_hover: Option<u8>,
    /// The layout menu under the top bar's layout button is open.
    pub(crate) layout_open: bool,
    /// The slideshow interval button held down (pane, -1 or 1, since when),
    /// which repeats.
    pub(crate) interval_held: Option<(usize, i32, Instant)>,
    /// Whether the press of the interval's - or + held now (or last) has
    /// repeated. Its click then adds nothing more.
    pub(crate) interval_repeated: bool,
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

    /// Blurred image of the selection, behind the glass panels.
    pub(crate) ambient: Option<Arc<RenderImage>>,
    /// The file `ambient` is of, by its id, as it was then.
    ambient_for: Option<(i64, crate::media::Version)>,
    ambient_size: (u32, u32),
    /// The backdrop for `ambient_for` is being made.
    ambient_loading: bool,
    /// Set when `ambient_for`'s thumbnail was not cached yet, to try again when
    /// it is.
    ambient_missing: bool,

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
    /// Video positions noted since the last save, by item id.
    pub(crate) watch_unsaved: HashMap<i64, db::Watch>,
    /// Videos and books taken off Continue watching while a pane holds
    /// them, by item id, with where they stood (seconds, or the book's
    /// page). Their place is not noted again until they move on from there.
    pub(crate) dropped_places: HashMap<i64, f64>,
    /// Videos whose watch profile changed since the last save.
    pub(crate) heat_unsaved: HashSet<i64>,
    /// The tile under the pointer in the library once the pointer has rested on
    /// it, a video playing muted or a book flipping through its pages.
    pub(crate) tile_play: Option<tile_play::TilePlay>,
    /// Those that play or flip without it.
    pub(crate) moving_tiles: tile_play::MovingTiles,
    /// Whether any of the window can be seen (it is not minimized, say).
    pub(crate) window_visible: bool,
    /// Whether the pointer has moved over the window since it opened.
    ///
    /// Until then a tile it happens to rest on (the window opened under it)
    /// does not play or flip. `hover_waiting` keeps that tile's size for when
    /// it does.
    pub(crate) pointer_moved: bool,
    hover_waiting: Option<(u32, u32)>,
    /// The library tile under the pointer, if it is a video or a book.
    pub(crate) tile_hovered: Option<usize>,
    /// Counts tile hovers, so a late start for a tile already left is dropped.
    tile_hover_seq: u64,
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
        let color_writer = Self::start_color_writer(cx);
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
            color_writer,
            colors_saving: 0,
            save_error: None,
            lib: Library::default(),
            loaded: false,
            indexing: false,
            loads: (0, 0),
            rescan_again: false,
            added_sources: Vec::new(),
            index_stale: false,
            index_stamp: None,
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
            rows_dirty: true,
            rows_key: (0, 0, false),
            justified: false,
            subfolders: Subfolders::Included,
            grid_w: 0.0,
            reflow: false,
            last_reflow: None,
            reflow_waiting: false,
            flow_anchor: None,
            // Overdraw doubles as prefetch: rows this far past the screen are
            // laid out, so their thumbnails are requested early.
            list: ListState::new(0, ListAlignment::Top, px(1600.0)),
            selected: None,
            resize_anchor: None,
            scroll_keep: None,
            sidebar_scroll: gpui::ScrollHandle::new(),
            scroll_drag: None,
            cols: 1,
            cell_w: theme::TILE_DEFAULT,
            grid_h: 600.0,
            show_help: false,
            settings_window: None,
            settings: Default::default(),
            help_scroll: gpui::ScrollHandle::new(),
            confirm_remove: None,
            sidebar_visible: true,
            sidebar_gives_way: false,
            scheme_choice: None,
            sidebar_w: theme::SIDEBAR_W,
            sidebar_shown: theme::SIDEBAR_W,
            sidebar_drag: None,
            tiles_picked: Default::default(),
            tagging: Default::default(),
            keeping: Default::default(),
            tiles_from: None,
            tile_pressed_at: Default::default(),
            sidebar_pull: theme::SIDEBAR_W,
            open_folders: HashSet::new(),
            closed_sources: HashSet::new(),
            side_cursor: None,
            side_cursor_moved: false,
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
            reading_colors: None,
            colors_queued: HashSet::new(),
            lang_system,
            titlebar_h: 0.0,
            register_app: true,
            main_window: None,
            pip: None,
            boards: boards::Boards::default(),
            scenes: scenes::Scenes::default(),
            pip_opening: false,
            private_sources: Vec::new(),
            kept_in_private: Vec::new(),
            private_looked: Vec::new(),
            private_given: Vec::new(),
            private_forgotten: false,
            hover_pane: None,
            wheel_rest: (WheelOver::Picture(0), 0.0),
            loupe: None,
            loupe_zoom: crate::viewer::loupe::FIRST_ZOOM,
            window_was_active: false,
            key_down: None,
            keys_go_up: false,
            key_repeats: false,
            menu_closed_at: None,
            pointer_moved_at: Instant::now(),
            used_at: std::time::SystemTime::now(),
            controls_shown: false,
            strip_x: None,
            bar_hover: None,
            strip_shift: (0, 0, 0.0),
            strip_edge: (0, Instant::now(), Instant::now()),
            strip_slots: 1,
            recent: None,
            recent_menu: None,
            recent_clicked: None,
            pressed_on: None,
            window_name: String::new(),
            stars_open: None,
            vol_open: None,
            slider_held: None,
            slider_at: None,
            slider_let_go: None,
            star_hover: None,
            layout_open: false,
            interval_held: None,
            interval_repeated: false,
            split_side: false,
            split_chosen: false,
            panes_before: HashMap::new(),
            not_back: HashSet::new(),
            panes: vec![Pane::empty()],
            focused: 0,
            rng: Rng::seeded(),
            ambient: None,
            ambient_for: None,
            ambient_size: (1, 1),
            ambient_loading: false,
            ambient_missing: false,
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
            watch_unsaved: HashMap::new(),
            dropped_places: HashMap::new(),
            just_hidden: None,
            stacks: Default::default(),
            crisping: None,
            heat_unsaved: HashSet::new(),
            tile_play: None,
            moving_tiles: tile_play::MovingTiles::default(),
            window_visible: true,
            // The tests drive the hover by hand, with no pointer.
            pointer_moved: cfg!(test),
            hover_waiting: None,
            tile_hovered: None,
            tile_hover_seq: 0,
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

    /// Does not put the last session's panes back, as files given open in place of
    /// them.
    fn leave_last_session(&mut self) {
        if let Some(s) = self.restore.take() {
            // The board's window would lie over the file that was asked for. It waits for
            // the next start, and the board beside the library comes with that.
            (self.boards.waits, self.boards.dock_waits) = (s.board, s.board_side.open && !s.board_side.apart);
            self.not_back = self.panes_before.keys().copied().collect();
        }
    }

    /// Takes the view and the settings of the last session. Its panes open once
    /// the library is read.
    fn take_last_session(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = Session::load(&session::file(&self.db_path), self.session()) {
            self.saved_session = s.to_text();
            self.apply_view(&s);
            let s = Session { in_player: s.in_player && !s.settings.start_in_library, ..s };
            if s.in_player {
                self.check_session_files(&s, cx);
            }
            self.restore = Some(s);
        }
    }

    /// Notes the files given on the command line, or that what was given is not
    /// there.
    fn take_given(&mut self, initial: &[PathBuf]) {
        // A file on the command line (a double-click) opens in the viewer
        // once its folder is indexed, instead of the last session's panes.
        let files = given_files(initial);
        // Asked for what is not there: the library says so, in place of the last
        // session's pictures.
        if let Some(gone) = initial.first().filter(|_| !initial.iter().any(|p| p.exists())) {
            if let Some(s) = &mut self.restore {
                s.in_player = false;
            }
            let name = gone.file_name().unwrap_or(gone.as_os_str()).to_string_lossy().into_owned();
            self.sync_note = Some(if self.settings.hide_file_names {
                i18n::t("pane.reason_missing").to_string()
            } else {
                i18n::tf("status.source_missing", &[("name", name)])
            });
        }
        if !files.is_empty() {
            self.leave_last_session();
            self.opening.push(Opening::new(files, 0));
        }
    }

    /// Shows the picture or book decoded since rosier started (see `Early`)
    /// from the first frame on, alone in its list.
    ///
    /// The rest of its folder comes with the library. Waiting for the database
    /// and the folder's list first cost one or two frames. A book in the
    /// library waits for it all the same, to open where it was left.
    fn show_early(&mut self, cx: &mut Context<Self>) {
        // Several files wait for the list of them.
        let (Some(early), Some([file])) = (&self.early, self.opening.first().map(|o| o.files.as_slice())) else {
            return;
        };
        let Some(outside) = early.outside() else { return self.show_alone(&file.clone(), cx) };
        let file = file.clone();
        cx.spawn(async move |this, cx| {
            if outside.recv().await == Ok(true) {
                let _ = this.update(cx, |this, cx| {
                    let waits = this.opening.iter().any(|o| o.files == [file.clone()]);
                    if waits && this.lib.entries.is_empty() {
                        this.show_alone(&file, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Shows `file`, waiting to open, as the only one there is.
    fn show_alone(&mut self, file: &std::path::Path, cx: &mut Context<Self>) {
        let Some(entry) = crate::media::entry(file.to_path_buf(), || std::fs::metadata(file).ok()) else { return };
        let index = crate::library::Index::build(&[], crate::library::visit_entries(vec![entry]));
        self.replace_library(|lib| lib.set_index(index), cx);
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

    /// Calls `tick` five times a second, to advance image slideshows and
    /// refresh video position and volume for the controls.
    fn spawn_clock(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The books the viewer shows.
    fn books_on_screen(&self) -> Vec<PathBuf> {
        if self.screen != Screen::Split {
            return Vec::new();
        }
        self.panes
            .iter()
            .filter_map(|p| p.book.as_ref())
            .filter_map(|b| self.lib.entries.get(b.entry))
            .map(|e| e.path.clone())
            .collect()
    }

    /// A source that is not watched (a drive not plugged in at start, or
    /// taken out since) and is there now is watched from now on, and
    /// read. In the library too, where the user waits for its files.
    /// This looks at each source off this thread, so a network drive
    /// that does not answer does not hold up the window.
    fn look_for_missed_source(&self, cx: &mut Context<Self>) {
        if let Some(check) = self.watch.as_ref().and_then(crate::watch::Watch::missed_one_is_back) {
            cx.spawn(async move |this, cx| {
                let back = cx.background_executor().spawn(async move { check() }).await;
                let _ = this.update(cx, |this, cx| {
                    if back && this.watch.is_some() {
                        this.watch_again(cx);
                        this.rescan(cx);
                    }
                });
            })
            .detach();
        }
    }

    /// Takes over where the panes' videos are, and what has been watched of them.
    /// Tells whether something plays, and whether something shown changed.
    fn follow_videos(&mut self, now: i64) -> (bool, bool) {
        let mut changed = false;
        // Not one whose last file went.
        let mut runs = self.panes.iter().any(|p| p.slideshow && !p.paused && p.current().is_some());
        for p in &mut self.panes {
            // The file the video was opened from is still the one listed
            // (not written over by a new export since).
            let plays_listed = p.current().is_some_and(|i| plays_listed(&self.lib, p, i));
            if let Some(v) = &p.video {
                if !p.paused {
                    v.keep_playing();
                }
                let (pos, dur, vol) = v.status();
                // Playback since the last tick counts toward the profile;
                // a jump (a seek) does not.
                let last = p.time.0;
                // Not one that waits for its file.
                runs |= !p.paused && pos != last;
                if !self.private
                    && !p.opened_private
                    && plays_listed
                    // The scenes are what is watched most as it is.
                    && p.reel.is_none()
                    && (0.0..2.0).contains(&(pos - last))
                    && pos > last
                    && let Some(i) = p.current()
                    && let Some(id) = self.lib.add_watched(i, last, dur, pos - last)
                {
                    self.heat_unsaved.insert(id);
                }
                // Redrawn only when something shown changed: a paused video
                // redrew the whole window five times a second.
                if video_moved(p.time, (pos, dur), p.volume, vol) {
                    changed = true;
                }
                p.time = (pos, dur);
                if let Some(playing) = &mut p.reel {
                    playing.is_at(pos);
                }
                p.back_at.take_if(|b| b.reached(pos, dur));
                // The video's own size, not the picture's before it.
                if let Some(size) = v.source_size().filter(|&s| s != p.full) {
                    p.full = size;
                    changed = true;
                }
                if let Some(tracks) = v.new_tracks() {
                    p.tracks = tracks;
                    changed = true;
                }
                if p.chapters.is_empty() {
                    p.chapters = v.chapters();
                    changed |= !p.chapters.is_empty();
                }
                p.volume = vol;
                if self.private {
                    p.video_finished(pos, dur);
                } else {
                    let noted = note_place(&mut self.lib, &mut self.dropped_places, p, (pos, dur), now);
                    to_save(&mut self.watch_unsaved, noted);
                }
            }
        }
        (runs, changed)
    }

    pub(crate) fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks = self.ticks.wrapping_add(1);
        self.lock_when_left(cx);
        self.early.take_if(|e| e.left());
        self.let_boards_go();
        // A page turned or scrolled under the magnifier.
        self.update_loupe(cx);
        if self.ticks.is_multiple_of(5) {
            self.save_session();
            // A book left open keeps its drive from being ejected.
            let shown = self.books_on_screen();
            cx.background_executor().spawn(async move { crate::book::close_unused(Instant::now(), &shown) }).detach();
        }
        if self.ticks.is_multiple_of(150) {
            self.look_for_missed_source(cx);
        }
        self.note_scroll();
        self.turn_tiles(cx);
        let away = self.screen != Screen::Split && self.pip.is_none();
        for p in self.panes.iter().filter(|p| p.paused || away) {
            if let Some(v) = &p.video {
                v.keep_paused();
            }
        }
        if self.boards.playing() {
            self.used(cx);
        }
        for p in self.panes.iter_mut().filter(|p| p.full_res.is_some()) {
            if !away && (p.wants_detail() || p.sphere.is_some()) {
                p.full_wanted = Instant::now();
            } else if p.full_wanted.elapsed() >= FULL_KEPT {
                p.full_res = None;
            }
        }
        self.keep_ready_while_seen(away, cx);
        self.keep_scenes(cx);
        self.settle_scenes(cx);
        self.open_scenes_ahead();
        if away {
            return;
        }
        self.end_fades(cx);
        // Videos blur the strip under the controls only while they show.
        let shown: Vec<bool> = (0..self.panes.len()).map(|ix| self.controls_visible(ix)).collect();
        for (p, on) in self.panes.iter().zip(shown) {
            if let Some(v) = &p.video {
                v.want_glass(on);
            }
        }
        // A tile preview stops once the library is left.
        let on_row = self.recent.as_ref().is_some_and(RecentRow::flipping);
        if self.screen != Screen::Browse && self.tile_play.is_some() && !on_row {
            self.hover_tile(None, (0, 0), cx);
        }
        let now = now_secs();
        let (runs, mut changed) = self.follow_videos(now);
        if runs {
            self.used(cx);
        }
        changed |= self.note_book_pages(now);
        if self.ticks.is_multiple_of(25) {
            changed |= self.save_watch();
        }
        // What is looked at through the magnifier stays, and has its whole
        // time again once the magnifier is gone.
        if let Some(p) = self.loupe.as_ref().and_then(|l| self.panes.get_mut(l.pane)) {
            p.shown_at = Instant::now();
        }
        // A picture still loading is not skipped: its time starts when it shows.
        let due: Vec<usize> =
            (0..self.panes.len()).filter(|&i| self.panes[i].slide_due() && self.mark_ready(i)).collect();
        for i in due {
            self.panes[i].auto_step_next = true;
            self.advance(i, 1, cx);
        }
        if self.controls_shown && self.pointer_moved_at.elapsed() >= controls_idle() {
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// What rosier is still busy with, for the screenshot tests. None once it
    /// has settled.
    #[cfg(feature = "devtools")]
    pub(crate) fn busy_reason(&self) -> Option<&'static str> {
        // A pane still showing the item before (until the new one's picture or
        // first video frame arrives) is waiting too. A column of pages scrolls
        // without a new frame of its own: it waits only while it has none.
        // Only in the player: a pane restored with the library on screen
        // loads its picture when the player opens.
        let waiting_pane = self.screen == Screen::Split
            && self.panes.iter().enumerate().any(|(ix, p)| {
                p.current().is_some() && !p.on_screen() && (p.frame.is_none() || self.strip_at(ix).is_none())
            });
        // The selected tile is on show with its thumbnail, but not yet its
        // backdrop (a selection the filters hide gets none).
        let backdrop = !no_backdrop()
            && self.selected.is_some_and(|i| {
                self.screen == Screen::Browse
                    && !self.has_ambient_of(i)
                    && !self.thumbs.failed(i)
                    && self.shown.contains(&i)
            });
        // A book tile under the resting pointer, before its first page
        // shows: a shot taken then would have the still cover or the page,
        // depending on the moment. It flips once the pointer has moved.
        let flip_pending = self.tile_hovered.filter(|_| self.pointer_moved).is_some_and(|i| {
            (self.screen == Screen::Browse || self.recent_flips(i)) && {
                self.lib.entries.get(i).is_some_and(|e| e.kind == Kind::Book) && self.tile_frame(i).is_none()
            }
        });
        [
            (self.indexing, "indexing"),
            (self.looks_at_drops(), "what was dropped"),
            (self.reading.lengths, "video lengths"),
            (self.reading.taken, "dates taken"),
            (self.reading.prompts.is_some(), "prompts"),
            (self.reading.shapes, "picture sizes"),
            (self.reading.pages, "book pages"),
            (self.colors_busy(), "folder colors"),
            (self.ambient_loading || backdrop, "backdrop"),
            (self.thumbs.pending > 0 || self.strip_thumbs.pending > 0, "thumbnails"),
            (self.page_thumbs.busy(), "pages in the filmstrip"),
            (flip_pending, "book flip"),
            (waiting_pane, "pane picture"),
            (self.panes.iter().any(|p| p.detail_busy || p.full_res_loading.is_some()), "full resolution"),
            // A picture decoded again at a larger size swaps in over the one
            // on screen. A shot taken before it lands has the first decode,
            // whose edges resample differently.
            (self.panes.iter().any(crate::optrace::sharpening), "sharper picture"),
            (self.panes.iter().any(|p| p.sphere_busy || p.sphere_again), "sphere view"),
            (self.crisping.is_some(), "sharp enlarging"),
            (self.loupe_busy(), "magnifier"),
            (self.boards.busy(), "board"),
            (self.settings_window.as_ref().is_some_and(|w| w.loading()), "settings"),
        ]
        .into_iter()
        .find_map(|(on, why)| on.then_some(why))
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

    /// Opens `paths`, given to the rosier that runs by the system (the Finder's
    /// "Open With").
    pub(crate) fn open_given(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.look_at_dropped(paths, None, true, cx);
    }

    /// Takes files or folders dropped on the window, or on pane `pane`, once the disk has said
    /// what they are. A drive that is asleep or gone takes a while to.
    pub(crate) fn dropped(&mut self, paths: &[PathBuf], pane: Option<usize>, cx: &mut Context<Self>) {
        self.look_at_dropped(paths, pane, false, cx);
    }

    /// Whether the disk is still asked about something that was dropped.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn looks_at_drops(&self) -> bool {
        self.opening.iter().any(|o| o.looking.is_some())
    }

    /// `dropped`. `given` by the system, a file opens from the first screen too.
    fn look_at_dropped(&mut self, paths: &[PathBuf], pane: Option<usize>, given: bool, cx: &mut Context<Self>) {
        let (paths, private) = (paths.to_vec(), self.private);
        self.drops += 1;
        let id = self.drops;
        self.opening.push(Opening::looked_at(pane.unwrap_or(self.focused), id));
        cx.spawn(async move |this, cx| {
            let dropped = cx.background_executor().spawn(async move { Dropped::look(&paths) }).await;
            let _ = this.update(cx, |this, cx| {
                let waits = this.opening.iter().position(|o| o.looking == Some(id));
                let waits = waits.map(|k| this.opening.remove(k).pane);
                // One dropped there before, on a slower drive, is not to come after it.
                // One with nothing in it for rosier changes nothing.
                if !(dropped.files.is_empty() && dropped.dirs.is_empty()) {
                    this.opening.retain(|o| waits != Some(o.pane) || o.looking.is_none_or(|other| other > id));
                }
                // Dropped in private mode, it is not for what comes after that.
                if private && !this.private {
                    return;
                }
                // The first screen asks for folders. A file opens all the same, as one
                // given at the start does.
                if given && this.screen == Screen::Onboarding && !dropped.files.is_empty() {
                    this.screen = Screen::Browse;
                }
                match waits {
                    Some(ix) => {
                        // Files open in the pane that had the keys at the drop.
                        let pane = pane.map(|_| ix).or((!dropped.files.is_empty()).then_some(ix));
                        this.take_dropped(dropped, pane, true, cx);
                    }
                    // Something else was opened there since. A folder joins the library all
                    // the same.
                    None => this.take_dropped(Dropped { files: Vec::new(), ..dropped }, None, false, cx),
                }
            });
        })
        .detach();
    }

    /// Takes what was dropped on the window, or on pane `pane`.
    ///
    /// A folder is shown in the library (added first if it is new). A picture,
    /// video or book opens in `pane` or the focused one. One from outside the
    /// library opens with its folder, which is only looked at (see `looked`).
    /// Without `show` a folder is only added.
    pub(crate) fn take_dropped(&mut self, dropped: Dropped, pane: Option<usize>, show: bool, cx: &mut Context<Self>) {
        // The first screen lists the folders to add, in the order dropped
        // (the list leaves out repeats). It takes folders only. A picture
        // dropped there brought in its whole folder, more than was chosen.
        // It shows them as the user dropped them.
        if self.screen == Screen::Onboarding {
            self.folders_picked(dropped.folders_as_given, cx);
            return;
        }
        let Dropped { dirs, files, now, several, .. } = dropped;
        let covered = |p: &std::path::Path| db::source_of(&self.lib.sources, p).is_some();
        // In private mode not a folder that holds a library folder. Adding
        // it would take that folder's files over, and the parent would stay
        // in the library for good. It is shown as far as the library has it.
        let holds_source = |d: &std::path::Path| self.lib.sources.iter().any(|s| s.path.starts_with(d));
        // One that private mode added goes with it, unless it is added again after.
        let stays_out = |d: &std::path::Path| {
            if self.private { covered(d) || holds_source(d) } else { covered(d) && !self.in_private_source(d) }
        };
        let add: Vec<PathBuf> = dirs.iter().filter(|d| !stays_out(d)).cloned().collect();
        // A file the library has not seen: one outside it is looked at, one
        // in a library folder (saved there a moment ago) goes in first and
        // opens, as from the command line, without waiting for a rescan.
        let mut read = false;
        // What a folder only looked at holds leaves nothing on the disk, if that was
        // in private mode.
        let held = |f: &std::path::Path| crate::library::held_by(&self.lib.sources, &self.lib.excluded, f);
        let folders: Vec<PathBuf> =
            files.iter().filter(|f| !held(f)).filter_map(|f| f.parent()).map(PathBuf::from).collect();
        if self.private {
            self.private_looked.extend(folders);
            self.private_given.extend(files.iter().cloned());
        } else {
            self.private_looked.retain(|d| !folders.contains(d));
            self.private_given.retain(|f| !files.contains(f));
        }
        if !files.is_empty() {
            // Given while the library is read for the first time.
            self.leave_last_session();
            let ix = pane.unwrap_or(self.focused);
            // One only looked at is read again when it was written over since.
            let now: HashMap<&std::path::Path, _> = now.iter().map(|e| (e.path.as_path(), e)).collect();
            let as_it_was = |i: &usize| {
                let e = &self.lib.entries[*i];
                crate::library::kept(e.id) || now.get(e.path.as_path()).is_some_and(|now| now.same_version(e))
            };
            let found: Vec<usize> = files.iter().filter_map(|f| self.lib.find(f)).filter(as_it_was).collect();
            if found.len() == files.len() {
                self.play_files(ix, found, several, cx);
            } else {
                read = true;
                // What was dropped there later is still looked at.
                self.opening.retain(|o| o.pane != ix || o.looking.is_some());
                self.opening.push(Opening { several, compared: self.comparing.take(), ..Opening::new(files, ix) });
            }
        } else if let Some(dir) = dirs.first().filter(|_| show) {
            if self.screen == Screen::Split {
                self.leave_player();
            }
            self.screen = Screen::Browse;
            self.bar_hover = None;
            (self.picking_for, self.pick_asked) = (pane, pane.is_some());
            self.set_scope(Scope::Folder(dir.clone()), cx);
        }
        // In private mode a drop leaves no trace: what it added to the
        // library is forgotten when rosier quits.
        if self.private {
            self.private_sources.extend(add.iter().cloned());
        } else {
            self.keep_sources(add.clone());
        }
        if !add.is_empty() || read {
            self.load_library(add, cx);
        }
        cx.notify();
    }

    /// Makes the folders `add` the library's for good.
    ///
    /// They were added outside private mode, or picked with "Add folder". One
    /// that a private drop added is the library's now, and so is one inside
    /// them. Of a private folder around one, only that one is kept.
    fn keep_sources(&mut self, add: Vec<PathBuf>) {
        self.private_sources.retain(|d| !add.iter().any(|a| d.starts_with(a)));
        let inside = |a: &PathBuf| self.private_sources.iter().any(|d| a.starts_with(d));
        self.kept_in_private.extend(add.into_iter().filter(inside));
    }

    /// Whether the library holds the file at `path`, or the book it is a page of.
    fn held(&self, path: &std::path::Path) -> bool {
        crate::library::held_by(&self.lib.sources, &self.lib.excluded, path)
    }

    /// What the log says for the file at `path`. Nothing seen in private mode is named there.
    pub(crate) fn name_in_log(&self, path: &std::path::Path) -> String {
        if self.private || self.in_private_source(path) { "a private file".into() } else { path.display().to_string() }
    }

    /// Whether the file at `path` is in a folder added in private mode. What is
    /// made of it stays off the disk after the mode too, as the folder is
    /// forgotten on quit.
    pub(crate) fn in_private_source(&self, path: &std::path::Path) -> bool {
        let given = [&self.private_sources, &self.kept_in_private, &self.private_looked, &self.private_given];
        private_source(given.map(Vec::as_slice), path, || self.held(path))
    }

    /// Forgets the folders a drop added in private mode (see `dropped`), as
    /// rosier quits.
    ///
    /// The writer of the marks does it, after the marks given before. A
    /// bookmark made just before is kept by path, and stayed when it was saved
    /// after the folder went.
    ///
    /// The list of them stays, as the session is written once more after this
    /// and leaves them out.
    pub(crate) fn forget_private_sources(&mut self) {
        let any = !self.private_sources.is_empty() || !self.tagging.private.is_empty();
        if any && !std::mem::replace(&mut self.private_forgotten, true) {
            self.save(Mark::ForgetPrivate(self.private_sources.clone(), self.tagging.private.clone()));
        }
    }

    fn current_path(&self, p: &Pane) -> Option<PathBuf> {
        p.current().and_then(|i| self.lib.path(i)).map(PathBuf::from)
    }

    /// The actions for the tiles chosen as the title bar has them, with where they begin and
    /// what gives way to them.
    fn chosen_in_titlebar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (f32, Option<Room>, Option<gpui::AnyElement>) {
        if self.screen != Screen::Browse {
            return (0.0, None, None);
        }
        // Over the tiles, unless that leaves too little. The system's own buttons are first on
        // macOS.
        let first = if cfg!(target_os = "macos") { 84.0 } else { 12.0 };
        let over =
            if self.sidebar_drawn() { self.sidebar_shown + 2.0 * theme::GUTTER + theme::GRID_PAD + 1.0 } else { first };
        let (all, panels) = (f32::from(window.viewport_size().width), ui::titlebar_side(true));
        let row = |left: f32, cx: &mut Context<Self>| Some((left, self.chosen_row(all - left, panels, cx)?));
        let found = row(over.max(first), cx).filter(|(_, (room, _))| matches!(room, Room::Names | Room::Icons));
        match found.or_else(|| row(first, cx)) {
            Some((left, (room, row))) => (left, Some(room), Some(row)),
            None => (0.0, None, None),
        }
    }

    pub(crate) fn add_folders(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(i18n::t("onboard.folders.add").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && !paths.is_empty()
            {
                let _ = this.update(cx, |this, cx| this.folders_picked(paths, cx));
            }
        })
        .detach();
    }

    pub(crate) fn folders_picked(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.screen == Screen::Onboarding {
            for p in paths {
                if !self.pending_sources.contains(&p) {
                    self.pending_sources.push(p);
                }
            }
            cx.notify();
        } else {
            self.keep_sources(paths.iter().map(|p| crate::media::canonical_or_original(p)).collect());
            self.load_library(paths, cx);
        }
    }

    /// Onboarding: register the picked folders and start indexing.
    pub(crate) fn finish_folder_step(&mut self, cx: &mut Context<Self>) {
        let add = std::mem::take(&mut self.pending_sources);
        if self.register_app && desktop::supported() {
            // Off the UI thread: Windows starts PowerShell for the shortcut.
            std::thread::spawn(|| {
                if let Err(e) = desktop::install() {
                    eprintln!("adding rosier to the app menu failed: {e}");
                }
            });
        }
        // Reading is quick; the library fills in as it goes.
        self.screen = Screen::Browse;
        self.bar_hover = None;
        self.load_library(add, cx);
        cx.notify();
    }

    /// Forgets a source folder (the files on disk are untouched).
    pub(crate) fn remove_source(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(src) = self.lib.sources.iter().find(|s| s.id == id)
            && matches!(&self.scope, Scope::Folder(p) if p.starts_with(&src.path))
        {
            self.scope = Scope::All;
        }
        let dir = self.lib.sources.iter().find(|s| s.id == id).map(|s| s.path.clone());
        let dir_asked = dir.clone();
        let gone = move |this: &mut Self, files: Vec<crate::media::Entry>| {
            let ids: HashSet<i64> = files.iter().map(|e| e.id).collect();
            crate::thumb::forget_all(files);
            this.lib.source_removed(&ids);
            if let Some(dir) = &dir {
                this.forget_recent_under(dir);
                if this.private_sources.contains(dir) {
                    crate::turn::forget_in(dir);
                }
                this.kept_in_private.retain(|k| !k.starts_with(dir));
            }
            this.watch_unsaved.retain(|id, _| !ids.contains(id));
            this.heat_unsaved.retain(|id| !ids.contains(id));
        };
        // Another rosier may have taken it out, and added one that has its number.
        let same = move |s: &db::Source| s.id == id && dir_asked.as_ref() == Some(&s.path);
        let remove = move |conn: &rusqlite::Connection| {
            if db::sources(conn)?.iter().any(same) { db::remove_source(conn, id) } else { Ok(Vec::new()) }
        };
        self.change_db(remove, gone, cx);
    }

    /// Whether pane `ix` shows its current item, so stars and favorites given
    /// there go to what is seen.
    ///
    /// A column in vertical scroll draws its pages as they come. Otherwise the
    /// item's own picture must have arrived.
    pub(crate) fn mark_ready(&self, ix: usize) -> bool {
        let Some(p) = self.panes.get(ix) else { return false };
        if self.strip_at(ix).is_none() {
            return p.on_screen();
        }
        if p.book.is_some() {
            return true;
        }
        // In a column of pictures it is the topmost, which may still be read.
        let path = p.current().and_then(|i| self.lib.path(i));
        path.is_some_and(|path| p.strip.iter().any(|s| s.path == path) || p.strip_failed.iter().any(|f| f == path))
    }

    /// The pane loading or showing `generation`'s item, wherever it is now.
    pub(crate) fn pane_of(&self, generation: u64) -> Option<usize> {
        self.panes.iter().position(|p| p.generation == generation)
    }

    // ---- Thumbnails ----------------------------------------------------

    // ---- Grid selection --------------------------------------------------

    // ---- Split view ------------------------------------------------------

    /// Rebuilds pane `ix`'s list after the library changed. Returns whether the
    /// pane now shows another file.
    ///
    /// The list comes from its source, or for a list opened from the library
    /// from the files of `kept` still there. The pane stays on `current`. When
    /// that is gone it goes to `next`, the first file after it that is still
    /// there, or to what took its place.
    fn refresh_pane_items(
        &mut self,
        ix: usize,
        current: Option<PathBuf>,
        next: Option<usize>,
        kept: Option<Vec<usize>>,
        moved: &std::collections::HashMap<usize, usize>,
    ) -> bool {
        let Some(source) = self.panes[ix].source.clone() else { return false };
        let items = match kept {
            Some(items) if self.panes[ix].listed => items,
            _ => {
                let mut items = self.lib.items_for(&source);
                // A hidden file opened from outside, which the folder leaves out.
                if let Some(i) = self.panes[ix].asked.as_ref().and_then(|f| self.lib.find(f))
                    && let Err(at) = items.binary_search(&i)
                {
                    items.insert(at, i);
                }
                items
            }
        };
        let found = current.as_ref().and_then(|p| items.iter().position(|&k| self.lib.entries[k].path == *p));
        if let Some(at) = next.filter(|_| found.is_none()).and_then(|n| items.iter().position(|&k| k == n)) {
            self.panes[ix].go_to(at);
        }
        self.panes[ix].replace_items(items, None, found, current.is_some(), |i| moved.get(&i).copied())
    }

    /// Plays entry `i` in pane `ix`, with the rest of its folder (or of the
    /// favorites, when picked from there) queued around it.
    pub(crate) fn play_in_pane(&mut self, ix: usize, i: usize, cx: &mut Context<Self>) {
        self.play(ix, i, None, cx);
    }

    /// Plays the entries `given` from outside (the command line, or dropped on the
    /// window) in pane `ix`. One plays with the rest of its folder. Where `several`
    /// were given they are a list of their own, also when one is left of them.
    ///
    /// What the library happens to list has nothing to do with it, and right
    /// after start the library lists the file alone.
    fn play_files(&mut self, ix: usize, given: Vec<usize>, several: bool, cx: &mut Context<Self>) {
        if let Some(&first) = given.first() {
            self.play(ix, first, Some((given, several)), cx);
        }
    }

    /// Plays `videos` in pane `ix`, a list of their own.
    pub(crate) fn play_several(&mut self, ix: usize, videos: Vec<usize>, cx: &mut Context<Self>) {
        self.play_files(ix, videos, true, cx);
    }

    /// Plays entry `i` in pane `ix` with the rest of its folder.
    pub(crate) fn play_with_folder(&mut self, ix: usize, i: usize, cx: &mut Context<Self>) {
        self.play_files(ix, vec![i], false, cx);
    }

    /// Plays entry `i` in the first pane as a file opened from a file manager.
    #[cfg(test)]
    pub(crate) fn open_from_outside_for_test(&mut self, i: usize, cx: &mut Context<Self>) {
        self.play_files(0, vec![i], false, cx);
    }

    fn play(&mut self, ix: usize, i: usize, given: Option<(Vec<usize>, bool)>, cx: &mut Context<Self>) {
        let from_outside = given.is_some();
        let several = given.filter(|(_, several)| *several).map(|(given, _)| given);
        let is_given = several.is_some();
        // Chosen after a file dropped from outside, so that one, still
        // being read, does not take the pane when it is.
        self.opening.retain(|o| o.pane != ix || from_outside && o.looking.is_some());
        // The favorites leave out one that is hidden or only looked at.
        let picked = !from_outside && self.scope == Scope::Favorites && self.lib.is_favorite(i);
        let source = if picked && self.lib.favorite_entries().contains(&i) {
            PaneSource::Favorites
        } else {
            match self.lib.path(i).and_then(|p| p.parent()) {
                Some(p) => PaneSource::Folder(p.to_path_buf()),
                None => return,
            }
        };
        // Opened from the library: the pane goes through what the library
        // lists, in its order (across folders when it shows several), so the
        // next picture is the next tile. The favorites too: with only photos
        // shown, a favorite video does not come next. Otherwise the
        // picture's folder.
        let from_grid = !from_outside && self.screen == Screen::Browse && self.shown.contains(&i);
        let own_list = from_grid || several.is_some();
        let mut items = match several {
            Some(given) => given,
            None if from_grid => self.stacks.opened(&self.shown),
            None => self.lib.items_for(&source),
        };
        let mut asked = None;
        // A hidden file opened from outside: its folder's list leaves it
        // out, but it is the one asked for (folder lists are in path order,
        // as entry indices are).
        if !own_list
            && let Err(at) = items.binary_search(&i)
            && matches!(source, PaneSource::Folder(_))
        {
            asked = self.lib.path(i).map(PathBuf::from);
            items.insert(at, i);
        }
        let pos = items.iter().position(|&k| k == i).unwrap_or(0);
        // What was hidden from the list before does not come back into this one.
        if let Some(hidden) = &mut self.just_hidden {
            hidden.leave(self.panes[ix].place);
        }
        // The folder's remembered book view, if it has one; else the pane
        // keeps the one it reads in.
        let remembered = self.lib.path(i).and_then(|p| p.parent()).and_then(|d| self.lib.layouts.get(d)).copied();
        let pane = &mut self.panes[ix];
        if remembered.is_some() {
            pane.folder_layout = remembered;
        }
        pane.source = Some(source);
        pane.open_list(items, pos);
        pane.listed = own_list;
        pane.given = is_given;
        pane.asked = asked;
        pane.compared = self.comparing.take();
        pane.reel = self.scenes.opening.take();
        let compared_or_scenes = pane.compared.is_some() || pane.reel.is_some();
        pane.only = if from_grid {
            crate::library::Only { kind: self.kind, orientation: self.orientation, query: self.query.clone() }
        } else {
            crate::library::Only::default()
        };
        pane.forget_begun();
        pane.jump(pos);
        // One opened from outside at a start that is locked waits.
        pane.paused = self.locked.is_some();
        self.picking_for = None;
        // With picture in picture open, the main window stays on the library
        // so the user can keep sending files to the PiP panes.
        if self.pip.is_none() {
            self.count_slides_anew();
            self.screen = Screen::Split;
        }
        self.set_focus(ix);
        self.resume_videos();
        self.load_current(ix, cx);
        // The others too, not shown since rosier started in the library.
        if self.screen == Screen::Split {
            self.load_waiting_beside(Some(ix), cx);
        }
        if !compared_or_scenes {
            self.note_opened(ix);
            self.keep_what_opened();
        }
        cx.notify();
    }

    /// Opens entry `i` from the grid: into the pane being picked for, or the
    /// focused pane.
    pub(crate) fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        let as_left = |(id, list): &(i64, ListShown)| self.lib.entries[i].id == *id && self.list_shown() == *list;
        // Picture in picture may have gone on to another file since.
        let there = self.panes.get(self.focused).and_then(|p| p.current()).map(|k| self.stacks.tile_of(k)) == Some(i);
        // Nor is a file in it that was hidden since and is gone from the library.
        let hidden = |p: &crate::pane::Pane| {
            p.items.iter().any(|&k| self.lib.is_hidden(k) && !self.shown.contains(&self.stacks.tile_of(k)))
        };
        let there = there && !self.panes.iter().any(|p| p.listed && hidden(p));
        // Nor one that left the list since (its stars, say), which the pane still goes through.
        let there =
            there && self.panes.get(self.focused).is_none_or(|p| !p.listed || p.given || self.goes_through_shown(p));
        if there && self.pip.is_none() && !self.pick_asked && self.left_at.as_ref().is_some_and(as_left) {
            // Chosen after what was dropped and is still looked at, as in `play`.
            self.opening.retain(|o| o.pane != self.focused);
            self.go_split(cx);
            return;
        }
        let ix = self.picking_for.unwrap_or(self.focused).min(self.panes.len() - 1);
        self.play_in_pane(ix, i, cx);
    }

    /// Whether pane `p` goes through what the library lists now.
    fn goes_through_shown(&self, p: &Pane) -> bool {
        p.goes_through(&self.stacks.opened(&self.shown))
    }

    /// What picks and orders the tiles of the library now.
    fn list_shown(&self) -> ListShown {
        (self.scope.clone(), self.subfolders, self.kind, self.orientation, self.sort, self.sort_dir, self.query.clone())
    }

    /// Opens or closes the info panel in every pane (I).
    pub(crate) fn toggle_info(&mut self, cx: &mut Context<Self>) {
        self.show_info = !self.show_info;
        if self.show_info {
            for ix in 0..self.panes.len() {
                self.read_info(ix, cx);
            }
        }
        cx.notify();
    }

    /// Opens or closes the histogram in the info panel, for every picture.
    pub(crate) fn toggle_histogram(&mut self, cx: &mut Context<Self>) {
        self.settings.histogram = !self.settings.histogram;
        cx.notify();
    }

    /// Shows or hides the clipping overlay in every pane (O).
    pub(crate) fn toggle_clipping(&mut self, cx: &mut Context<Self>) {
        self.show_clipping = !self.show_clipping;
        // Off, the overlays go: each is as large as the picture.
        if !self.show_clipping {
            for p in &mut self.panes {
                if let Some(t) = p.tones.as_mut() {
                    t.masked = false;
                    let mask = t.mask.take();
                    crate::render_images::clear_image(mask, cx);
                }
            }
        }
        cx.notify();
    }

    /// Works out in the background what the info panel's histogram and the
    /// clipping overlay need, while either is on.
    ///
    /// Each pane's picture is worked out once. Videos are left out, and so are
    /// the columns of vertical scroll, which are not one picture.
    pub(crate) fn refresh_tones(&mut self, cx: &mut Context<Self>) {
        if !(self.show_info && self.settings.histogram) && !self.show_clipping {
            return;
        }
        for ix in 0..self.panes.len() {
            let column = self.strip_at(ix).is_some();
            let p = &mut self.panes[ix];
            let Some(frame) = p.frame.clone().filter(|_| p.video.is_none() && p.error.is_none() && !column) else {
                continue;
            };
            let same = p.tones.as_ref().is_some_and(|t| std::ptr::eq(t.of.as_ptr(), Arc::as_ptr(&frame)));
            // No overlay on an animation: it would stay on its first frame
            // while the picture moves on.
            let still = frame.frame_count() <= 1;
            let need_mask = self.show_clipping && still && !p.tones.as_ref().is_some_and(|t| same && t.masked);
            if same && (p.tones.as_ref().is_some_and(|t| t.busy) || !need_mask) {
                continue;
            }
            let size = frame.size(0);
            let (w, h) = (i32::from(size.width) as u32, i32::from(size.height) as u32);
            let old = p.tones.replace(crate::pane::Tones {
                of: Arc::downgrade(&frame),
                histogram: p.tones.as_ref().filter(|_| same).and_then(|t| t.histogram.clone()),
                mask: None,
                masked: false,
                busy: true,
            });
            crate::render_images::clear_image(old.and_then(|t| t.mask), cx);
            let generation = p.generation;
            let picture = frame.clone();
            cx.spawn(async move |this, cx| {
                let (histogram, mask) = cx
                    .background_executor()
                    .spawn(async move {
                        // Read where it lies: a copy on the UI thread cost a
                        // frame's time on a large picture.
                        let bytes = picture.as_bytes(0).unwrap_or_default();
                        let histogram = crate::tones::histogram(bytes);
                        let mask = need_mask.then(|| crate::tones::clip_mask(bytes)).flatten().and_then(|m| {
                            crate::render_images::to_render_image(crate::pixels::Bgra {
                                width: w,
                                height: h,
                                pixels: m,
                            })
                        });
                        (histogram, mask)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    // Turned off while it was made: the overlay is not kept.
                    let (mask, need_mask) = if this.show_clipping {
                        (mask, need_mask)
                    } else {
                        crate::render_images::clear_image(mask, cx);
                        (None, false)
                    };
                    // By generation: the pane may have moved (a split
                    // collapsed to the focused pane).
                    let p = this.pane_of(generation).and_then(|ix| this.panes.get_mut(ix));
                    let Some(t) = p.and_then(|p| p.tones.as_mut()).filter(|t| t.of.upgrade().is_some()) else {
                        crate::render_images::clear_image(mask, cx);
                        return;
                    };
                    if !std::ptr::eq(t.of.as_ptr(), Arc::as_ptr(&frame)) {
                        crate::render_images::clear_image(mask, cx);
                        return;
                    }
                    t.histogram = Some(histogram);
                    t.mask = mask;
                    t.masked = need_mask;
                    t.busy = false;
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Reads what the info panel says about the item pane `ix` shows, in the
    /// background: a picture's Exif lines and prompt, a video's prompt, or a
    /// book's ComicInfo.xml.
    pub(crate) fn read_info(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(i) = self.panes.get(ix).and_then(|p| p.current()) else { return };
        if self.panes[ix].info.as_ref().is_some_and(|(at, _)| *at == i) {
            return;
        }
        // A book is asked again only for an open panel: it was as it opened. A video
        // says nothing that shows elsewhere.
        let wanted = |kind| kind == Kind::Image || self.show_info;
        let Some(e) = self.lib.entries.get(i).filter(|e| wanted(e.kind)) else { return };
        let read_from = e.clone();
        let generation = self.panes[ix].generation;
        let (path, kind) = (e.path.clone(), e.kind);
        cx.spawn(async move |this, cx| {
            let info = cx
                .background_executor()
                .spawn(async move {
                    if kind == Kind::Book {
                        let comic = crate::book::comic_info(&path, None);
                        return crate::camera::Info { comic, ..Default::default() };
                    }
                    let generation = crate::ai_meta::read(&path);
                    if kind == Kind::Video {
                        return crate::camera::Info { generation, ..Default::default() };
                    }
                    let mut info = crate::camera::info(&path);
                    info.generation = generation;
                    info.canvas = crate::layered::larger_canvas(&path);
                    info
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The file read, where it is now: a rescan meanwhile may
                // have moved it, or found it written over (its details are
                // then read again).
                let Some(i) = this.lib.unchanged(&read_from) else { return };
                // The pane may have moved (1 pane kept from a split).
                let Some(ix) = this.pane_of(generation) else { return };
                if this.panes[ix].current() == Some(i) {
                    this.panes[ix].info = Some((i, info));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Calls `show_waiting_frame` once the drawing under way is done.
    ///
    /// Both windows that draw panes ask for it: the main one, and PiP while the
    /// main one shows the library.
    pub(crate) fn show_waiting_frame_later(rosier: gpui::WeakEntity<Rosier>, generation: u64, cx: &mut gpui::App) {
        cx.defer(move |cx| {
            let _ = rosier.update(cx, |this, cx| this.show_waiting_frame(generation, cx));
        });
    }

    /// Puts on screen the video frame that waited for the last one to be drawn,
    /// if a pane still shows `generation`'s item.
    pub(crate) fn show_waiting_frame(&mut self, generation: u64, cx: &mut Context<Self>) {
        let Some(ix) = self.pane_of(generation) else { return };
        let pane = &mut self.panes[ix];
        if !pane.frame_drawn.get() {
            return;
        }
        let Some((came_for, image)) = pane.frame_waiting.take() else { return };
        // A waiting frame was never drawn, so the renderer holds nothing
        // of it: dropped here, not queued like an uploaded image.
        if came_for != generation {
            return;
        }
        swap_image(&mut pane.frame, image, cx);
        pane.frame_drawn.set(false);
        cx.notify();
    }

    /// Lets go of the pictures the panes have ready to step to once the library has been on
    /// screen for a while, and reads them again back in the viewer. Three photos of 24
    /// megapixels take 288 MB.
    fn keep_ready_while_seen(&mut self, away: bool, cx: &mut Context<Self>) {
        match self.away_since {
            None if away => self.away_since = Some(Instant::now()),
            Some(since) if away && since.elapsed() >= FULL_KEPT => {
                let ready = self.panes.iter_mut().flat_map(Pane::take_all_ready).collect();
                crate::render_images::drop_images(ready, cx);
            }
            Some(since) if !away => {
                self.away_since = None;
                if since.elapsed() >= FULL_KEPT {
                    for ix in 0..self.panes.len() {
                        if self.reads_pages(ix) {
                            self.prefetch_spread(ix, cx);
                        } else {
                            self.prefetch(ix, cx);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Handles a message from the video of the pane that plays `generation`'s item. Returns whether to keep
    /// listening.
    pub(crate) fn on_video(&mut self, generation: u64, msg: Msg, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.pane_of(generation) else { return false };
        // A scene that is over before anything of it showed is not there.
        let nothing_shown = self.panes[ix].reel.is_some() && !self.panes[ix].on_screen();
        let msg = if nothing_shown && matches!(msg, Msg::Ended) { Msg::Failed } else { msg };
        // Its seek bar and A-B marks are gone with it: one held lets go,
        // as the button let go is never heard there.
        if matches!(msg, Msg::Ended | Msg::Failed) {
            self.let_go_of_seek_bar(ix);
        }
        let pane = &mut self.panes[ix];
        // So are its volume and what the bar's "…" holds.
        if matches!(msg, Msg::Ended | Msg::Failed) {
            let volume = format!("vol-{ix}");
            self.slider_held.take_if(|h| h.as_ref() == volume);
            self.vol_open.take_if(|open| *open == ix);
            let of_video = [PaneMenu::More, PaneMenu::Speed, PaneMenu::Tracks];
            self.pane_menu.take_if(|(at, menu)| *at == ix && of_video.contains(menu));
        }
        match msg {
            Msg::Frame {
                image: b,
                strip: s,
                #[cfg(feature = "devtools")]
                epoch,
            } => {
                // Named like a VR video, and in the shape of one: this frame
                // is flat still, and the next comes looked around in.
                if let Some((mode, degrees)) = pane.sphere_named.take()
                    && let Some(size) = pane.video.as_ref().and_then(crate::video::Video::decoded_size)
                    && crate::sphere::shape_fits(degrees, size)
                {
                    pane.sphere = Some(mode);
                    self.apply_sphere(ix, cx);
                    return true;
                }
                // The frame before not drawn yet (no window drawing these
                // panes): this one waits for it, in place of any that
                // waited before. The first frame of an item always comes in.
                // The frame it replaces was never drawn: dropped at once. Put
                // in the release queue it was held 5 s, and a minimized
                // player at 30 frames a second held about 1 GiB at 1080p.
                if pane.shown_gen == pane.generation && pane.frame.is_some() && !pane.frame_drawn.get() {
                    if let Some(image) = to_render_image(b) {
                        pane.frame_waiting = Some((pane.generation, image));
                    }
                    return true;
                }
                if let Some(image) = to_render_image(b) {
                    pane.frame_waiting = None;
                    swap_image(&mut pane.frame, image, cx);
                    pane.frame_drawn.set(false);
                    pane.frame_arrived();
                    #[cfg(feature = "devtools")]
                    crate::optrace::video_received(pane, epoch);
                }
                if let Some(s) = s {
                    pane.glass_src = Some(s);
                    self.refresh_glass(ix, cx);
                }
                cx.notify();
                true
            }
            Msg::Ended => {
                // Played to the end: next time it starts over.
                let seen = pane.end_seen;
                if !self.private
                    && !pane.opened_private
                    && let Some(i) = pane.current()
                    && plays_listed(&self.lib, pane, i)
                    && !only_looked_into(&self.lib, pane, i)
                    && let Some(d) = self.lib.duration(i)
                    && let Some((id, w)) = self.lib.record(i, d, d, !seen, now_secs())
                {
                    to_save(&mut self.watch_unsaved, Some((id, w)));
                }
                // Not a step by hand: in order, the last one stays at its end.
                self.panes[ix].auto_step_next = true;
                self.advance(ix, 1, cx);
                false
            }
            Msg::Failed => {
                match pane.current().and_then(|i| self.lib.path(i)).map(PathBuf::from) {
                    Some(path) if self.load_failed(ix, &path, crate::viewer::Failure::of(&path), cx) => return false,
                    Some(_) if nothing_shown && self.leave_scene_out(ix, cx) => return false,
                    // It says why.
                    Some(_) => {}
                    None => {
                        self.panes[ix].error =
                            Some(crate::pane::PaneError { reason: "pane.reason_format", name: None });
                    }
                }
                let p = &mut self.panes[ix];
                // The player that failed goes: left in place, it kept a
                // slideshow waiting on a video that never ends. The error
                // shows for the slide's time, then the next item follows.
                p.video = None;
                p.shown_at = std::time::Instant::now();
                cx.notify();
                false
            }
        }
    }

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

    pub(crate) fn pause_videos(&self) {
        // Picture in picture keeps everything playing.
        if self.pip.is_some() {
            return;
        }
        for p in &self.panes {
            if let Some(v) = &p.video {
                v.set_paused(true);
            }
        }
    }

    fn resume_videos(&self) {
        for p in &self.panes {
            if let Some(v) = &p.video {
                v.set_paused(p.paused || self.locked.is_some());
            }
        }
    }

    /// Opens picture in picture (the split view in a small, chrome-less window
    /// kept above others), or closes it.
    pub(crate) fn toggle_pip(&mut self, cx: &mut Context<Self>) {
        if self.pip_opening || self.locked.is_some() {
            return;
        }
        // Opening or closing a window from inside this update would make the
        // PiP view read Rosier while it is still borrowed (gpui panics), so
        // both happen after the current update finishes.
        if let Some(handle) = self.pip.take() {
            cx.defer(move |app| {
                let _ = handle.update(app, |_, window, _| window.remove_window());
            });
            cx.notify();
            return;
        }
        self.open_pip(None, cx);
    }

    /// Opens picture in picture, at `at` when it was open there before.
    pub(crate) fn open_pip(&mut self, at: Option<gpui::Bounds<gpui::Pixels>>, cx: &mut Context<Self>) {
        if self.pip_opening || self.panes.iter().all(|p| p.source.is_none()) {
            return;
        }
        self.pip_opening = true;
        let me = cx.entity();
        cx.defer(move |app| {
            let opening = pip::open(me.clone(), at, app);
            app.spawn(async move |cx| {
                let opened = opening.await;
                me.update(cx, |this, cx| {
                    this.pip_opening = false;
                    if let (Some(handle), Some(locked)) = (opened, this.locked.as_mut()) {
                        // Locked while it opened. It opens again with the
                        // window.
                        locked.pip = Some(at);
                        cx.defer(move |app| {
                            let _ = handle.update(app, |_, window, _| window.remove_window());
                        });
                    } else if let Some(handle) = opened {
                        this.count_slides_anew();
                        this.pip = Some(handle);
                        // Panes restored from the session and not shown yet
                        // load now, for picture in picture to show.
                        this.load_waiting_panes(cx);
                        this.resume_videos();
                        cx.notify();
                    }
                });
            })
            .detach();
        });
    }

    /// Has the next picture chosen open in pane `ix`, shown by picture in
    /// picture.
    pub(crate) fn aim_pip(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.set_focus(ix);
        // The empty pane that was waiting for one waits no more.
        self.picking_for = None;
        cx.notify();
    }

    /// Brings the main window forward on the library, ready to send a file to
    /// the focused PiP pane.
    pub(crate) fn show_library_for_pip(&mut self, cx: &mut Context<Self>) {
        self.screen = self.library_screen();
        self.bar_hover = None;
        self.picking_for = None;
        if let Some(main) = self.main_window {
            cx.defer(move |app| {
                let _ = main.update(app, |_, window, _| window.activate_window());
            });
        }
        cx.notify();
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
                self.resize_anchor = None;
                self.scroll_keep = None;
            }
        }
        // Back from a file looked at with nothing in the library yet, the
        // first screen shows, to add folders.
        self.screen = self.library_screen();
        self.bar_hover = None;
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
        let dragged = self.slider_held.as_ref().is_some_and(|h| h.as_ref() == crate::ui_settings::BLUR_SLIDER);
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
        // The key or button let go over another window is not heard.
        if self.loupe.is_some()
            && (self.screen != Screen::Split || self.window_was_active && !window.is_window_active())
        {
            self.close_loupe(cx);
        }
        if self.window_was_active && !window.is_window_active() {
            self.interval_held = None;
        }
        self.window_was_active = window.is_window_active();
        if std::mem::take(&mut self.keys_back) {
            window.focus(&self.focus, cx);
        }
        if self.locked.is_some() {
            self.stop_unwanted_tiles(cx);
            self.name_window(window);
            return self.render_locked(window, cx);
        }
        self.stop_unwanted_tiles(cx);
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
        // A save that failed, over the viewer (the library's status bar says
        // it there).
        let alert = self.save_error.clone().filter(|_| self.screen == Screen::Split).map(|note| {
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
        });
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
                    && (this.let_go_of_slider() | this.interval_held.take().is_some())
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
                let (left, room, chosen) = self.chosen_in_titlebar(window, cx);
                let as_box = !room.is_some_and(Room::search_is_icon);
                let search = browse.then(|| (self.search_in(room, cx), as_box));
                let panels = browse.then(|| self.panel_buttons(cx)).filter(|_| room.is_none_or(Room::has_panels));
                ui::titlebar(
                    window,
                    browse,
                    chosen.map_or_else(|| ui::Name::Of(self.title()), |row| ui::Name::Instead(row, left)),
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
mod tests {
    use super::place_in;

    #[test]
    fn a_place_is_read_once_all_of_it_is_there() {
        for early in ["", "11", "1100 7", "1100 770"] {
            assert_eq!(place_in(early), None, "{early:?}");
        }
        assert_eq!(place_in("1100 770\n"), Some((1100.0, 770.0)));
        assert_eq!(place_in("1100 770 \r\n"), Some((1100.0, 770.0)), "as cmd.exe writes it");
    }
}
