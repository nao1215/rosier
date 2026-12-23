//! The main view's state and everything the user can do to it. Drawing is
//! in the `ui_*` modules and key handling in `keys`; the rules for what the
//! library shows live in `library`, and pane behavior in `pane`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Context, Entity, FocusHandle, ListAlignment, ListOffset, ListState, MouseButton, PathPromptOptions, RenderImage,
    Window, div, prelude::*, px,
};

mod folder_colors;
mod library;
mod sidebar;

pub(crate) use folder_colors::FolderMenu;

use crate::library::{KindFilter, Library, Scope, SortBy, Subfolders};
use crate::media::{Entry, Kind};
use crate::pane::{Pane, PaneSource, Rng};
use crate::render_images::{clear_image, drop_images, swap_image, to_render_image};
use crate::session::{PaneState, Session};
use crate::thumbcache::{self, ThumbCache};
use crate::video::{Msg, Video};
use crate::viewer::loupe::HeldBy;
use crate::{db, desktop, glass, grid, i18n, pip, session, theme, thumb, thumbpool, ui, watch};

/// How long the pointer rests on a video or book tile before it starts
/// playing or flipping.
pub(crate) const TILE_PLAY_DELAY: Duration = Duration::from_millis(450);
/// How long each page shows while a book's tile flips through it.
pub(crate) const TILE_FLIP_PAGE: Duration = Duration::from_millis(800);
/// Pages a book's tile flips through at most, spread over the book.
const TILE_FLIP_PAGES: usize = 12;

/// A video playing muted in its library tile, or a book flipping through
/// its pages there (no video).
pub(crate) struct TilePlay {
    pub entry: usize,
    _video: Option<Video>,
    pub frame: Option<Arc<RenderImage>>,
}

/// Whether a video's place, length or volume moved since the last tick,
/// so the window has something new to draw.
pub(crate) fn video_moved(was: (f64, f64), now: (f64, f64), was_volume: f64, volume: f64) -> bool {
    was != now || was_volume != volume
}

/// Which of a book's `n` pages its tile flips through: all of a short
/// book, else `TILE_FLIP_PAGES` spread evenly from the cover to the last.
pub(crate) fn flip_pages(n: usize) -> Vec<usize> {
    if n <= TILE_FLIP_PAGES {
        return (0..n).collect();
    }
    (0..TILE_FLIP_PAGES).map(|k| k * (n - 1) / (TILE_FLIP_PAGES - 1)).collect()
}

/// How long a note such as "3 new" stays in the status bar.
const NOTE_SHOWN: Duration = Duration::from_secs(6);
/// Videos whose length is read at once (each in a helper process).
const PROBE_WORKERS: usize = 3;
/// How long lengths that arrive are gathered before one save and redraw.
#[cfg(not(test))]
const PROBE_BATCH: Duration = Duration::from_millis(200);
/// The pause before a video whose length could not be read is tried again.
const PROBE_RETRY: Duration = Duration::from_secs(1);
/// Books whose pages are counted before one save and redraw.
const PAGES_BATCH: usize = 8;

/// Reads a video's length with `probe`, and when that fails, once more
/// after `pause`. A failure can be temporary: the file is still being
/// written, or a busy machine ran past the read's deadline. A video that fails twice is left
/// without a length until its file changes.
fn probe_with_retry(probe: impl Fn() -> Option<f64>, pause: impl FnOnce()) -> Option<f64> {
    probe().or_else(|| {
        pause();
        probe()
    })
}

/// How long each page of a flipping book tile shows: TILE_FLIP_PAGE, or in
/// a devtools build ROSIER_TILE_FLIP_MS. The screenshot tests set it long,
/// so the first page holds still for the shot.
pub fn tile_flip_page() -> Duration {
    #[cfg(feature = "devtools")]
    {
        static PAGE: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
        *PAGE.get_or_init(|| {
            std::env::var("ROSIER_TILE_FLIP_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .map_or(TILE_FLIP_PAGE, Duration::from_millis)
        })
    }
    #[cfg(not(feature = "devtools"))]
    TILE_FLIP_PAGE
}

/// How long a picture takes to fade into the next.
pub const FADE: Duration = Duration::from_millis(350);

/// Player controls fade out after this long without pointer movement.
pub const CONTROLS_IDLE: Duration = Duration::from_millis(2500);

/// How long the controls stay after the pointer last moved: CONTROLS_IDLE,
/// or in a devtools build ROSIER_CONTROLS_IDLE_MS. The screenshot tests set
/// it long, so a shot of the controls taken on a slow runner still finds
/// them up, and have the pointer rest at once (a .rest file beside
/// ROSIER_BUSY_FILE, see report_busy) for the shots without them.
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

/// For the screenshot tests (tests/screens): keeps ROSIER_BUSY_FILE
/// saying "busy" or "idle", so a step can wait until rosier has settled.
#[cfg(feature = "devtools")]
pub fn report_busy(view: &gpui::Entity<Rosier>, cx: &mut gpui::App) {
    let Some(path) = std::env::var_os("ROSIER_BUSY_FILE").map(PathBuf::from) else { return };
    let view = view.downgrade();
    cx.spawn(async move |cx| {
        let mut last = None;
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
            if let Ok(at) = std::fs::read_to_string(&magnify) {
                let _ = std::fs::remove_file(&magnify);
                let mut at = at.split_whitespace().filter_map(|v| v.parse::<f32>().ok());
                if let (Some(x), Some(y)) = (at.next(), at.next()) {
                    let at = gpui::point(px(x), px(y));
                    let _ = view.update(cx, |r, cx| r.loupe_at(at, HeldBy::Key, cx));
                }
                last = None;
            }
            if rest.exists() {
                let _ = std::fs::remove_file(&rest);
                let Ok(()) = view.update(cx, |r, cx| r.rest_pointer(cx)) else { return };
                // Written on the next pass, after the frame without them.
                last = None;
                continue;
            }
            // The note of where a step landed counts too: a screenshot is
            // taken after it has gone, not as it may or may not still show.
            // (Only here: the latency trace must not wait for it.)
            let busy = |r: &Rosier| r.busy_reason().or(r.panes.iter().any(|p| p.note.is_some()).then_some("note"));
            let Ok(reason) = view.read_with(cx, |r, _| busy(r)) else { return };
            if last != Some(reason) {
                let _ = std::fs::write(&path, reason.map_or("idle".to_string(), |r| format!("busy: {r}")));
                last = Some(reason);
            }
        }
    })
    .detach();
}

/// Keep screenshot fixtures on their approved, plain library background.
/// Historically the tiny ambient sprite bled neighbouring atlas tiles;
/// devtools can still omit it with ROSIER_NO_BACKDROP.
fn no_backdrop() -> bool {
    #[cfg(feature = "devtools")]
    {
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *OFF.get_or_init(|| std::env::var_os("ROSIER_NO_BACKDROP").is_some())
    }
    #[cfg(not(feature = "devtools"))]
    false
}

pub(crate) fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Whether the video pane `p` plays is still the file entry `i` lists, so
/// where it is in it can be kept for that file. Written over since (a new
/// export under its name), the old one plays on and its place is not the
/// new file's.
fn plays_listed(lib: &crate::library::Library, p: &crate::pane::Pane, i: usize) -> bool {
    match (&p.video_of, lib.entries.get(i)) {
        (Some(was), Some(now)) => was.path == now.path && was.same_version(now),
        _ => true,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    /// First run: pick the folders.
    Onboarding,
    Browse,
    Split,
}

/// The first page of the last spread or page of a book of `n` pages laid
/// out as `l` (with the pages `alone` says stand alone).
fn book_last(l: crate::book::Layout, n: usize, alone: &dyn Fn(usize) -> bool) -> usize {
    l.view_start_in(n.saturating_sub(1), alone)
}

/// Reads a value from each file of `batch` (off the UI thread) and keeps
/// it in the library database in one transaction, while each item is
/// still the file read; for the background readers of dates taken and
/// picture sizes. Returns the files with what was read.
fn read_and_keep<T>(
    db_path: &std::path::Path,
    batch: Vec<Entry>,
    read: impl Fn(&Entry) -> T,
    keep: impl Fn(&rusqlite::Connection, &Entry, &T) -> anyhow::Result<bool>,
) -> Vec<(Entry, T)> {
    let values: Vec<(Entry, T)> = batch
        .into_iter()
        .map(|e| {
            let v = read(&e);
            (e, v)
        })
        .collect();
    if let Ok(conn) = db::open(db_path) {
        let _ = conn.execute_batch("BEGIN");
        // A file only looked at has no row to keep it in.
        for (e, v) in values.iter().filter(|(e, _)| crate::library::kept(e.id)) {
            let _ = keep(&conn, e, v);
        }
        let _ = conn.execute_batch("COMMIT");
    }
    values
}

/// A change to save: stars, a favorite, a file hidden or shown again.
#[derive(Clone, Debug)]
pub(crate) enum Mark {
    Rating(i64, u8),
    Favorite(i64, bool),
    Hidden(i64, bool),
    /// Where a video stopped, and how long it is.
    Watch(i64, db::Watch),
    /// Which parts of a video were watched, and for how long.
    Heat(i64, Vec<f32>),
    /// A picture turned by the user, in quarters (0: as the file has it).
    Turn(PathBuf, u8),
    /// Pages of a book bookmarked (true) or not any more, in one change.
    Bookmarks(PathBuf, Vec<(usize, bool)>),
    /// The pages of a book set alone in a spread (Shift+B).
    Shift(PathBuf, crate::library::BookShift),
    /// The book view of a folder or book (None: one item at a time).
    Layout(PathBuf, Option<i64>),
}

pub struct Rosier {
    #[cfg(test)]
    pub(crate) test_prefetch_completed: usize,
    /// How many times the grid's files were listed.
    #[cfg(test)]
    pub(crate) test_recomputed: usize,
    #[cfg(test)]
    pub(crate) test_decode_completed: HashMap<&'static str, usize>,
    #[cfg(test)]
    pub(crate) test_strip_requests: usize,
    #[cfg(test)]
    pub(crate) test_seek_requests: usize,
    #[cfg(test)]
    pub(crate) test_gates: HashMap<&'static str, async_channel::Receiver<()>>,
    /// Where the appearance button was last drawn.
    #[cfg(test)]
    pub(crate) test_scheme_button: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    pub(crate) db_path: PathBuf,
    /// Stars, favorites and hidden files to save, in the order given.
    marks: async_channel::Sender<Mark>,
    /// The last save that failed, shown for a while over the viewer too.
    pub(crate) save_error: Option<String>,
    pub(crate) lib: Library,
    /// True once the index has been read the first time.
    pub(crate) loaded: bool,
    /// True while the database is read or sources are rescanned.
    pub(crate) indexing: bool,
    /// Another rescan was asked for while one ran.
    pub(crate) rescan_again: bool,
    /// A rescan wrote changes to the database but left the library as it
    /// was, because the sources changed while it ran and another rescan
    /// was queued: that one must rebuild the library even when it finds
    /// nothing new on disk.
    index_stale: bool,
    /// Watches the sources for changes on disk.
    pub(crate) watch: Option<watch::Watch>,
    /// Folders picked during onboarding, not yet added.
    pub(crate) pending_sources: Vec<PathBuf>,
    pub(crate) sync_note: Option<String>,

    pub(crate) screen: Screen,
    // Browse.
    pub(crate) scope: Scope,
    pub(crate) kind: KindFilter,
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
    /// Reading picture shapes for the justified grid in the background.
    reading_shapes: bool,
    /// Shapes came in since the justified rows were packed.
    reflow: bool,
    /// When the justified rows were last packed again for shapes, and
    /// whether a packing is already waiting for its turn.
    last_reflow: Option<Instant>,
    reflow_waiting: bool,
    /// The tile the last reflow kept in place.
    flow_anchor: Option<(usize, f32, f32)>,
    pub(crate) list: ListState,
    pub(crate) selected: Option<usize>,
    /// Tile resize keeps this entry under the pointer: (entry, where in the
    /// tile the pointer was as a fraction of its height, pointer y in the list).
    pub(crate) resize_anchor: Option<(usize, f32, f32)>,
    /// Where the grid was scrolled, in pixels, for a rebuild that has no
    /// tile to keep in place (the one at the top went).
    pub(crate) scroll_keep: Option<f32>,
    /// The sidebar's scroll position, kept while the viewer is open (the
    /// sidebar is not drawn there and would start again at the top).
    pub(crate) sidebar_scroll: gpui::ScrollHandle,
    /// Dragging the grid's scrollbar: where on the thumb it was grabbed.
    pub(crate) scroll_drag: Option<f32>,
    pub(crate) cols: usize,
    pub(crate) cell_w: f32,
    pub(crate) grid_h: f32,
    /// Whether the shortcut sheet (?) is open.
    pub(crate) show_help: bool,
    /// Where the shortcut sheet is scrolled to (the keys scroll it too).
    pub(crate) help_scroll: gpui::ScrollHandle,
    /// Whether the sponsor dialog is open.
    pub(crate) show_sponsor: bool,
    /// The source folder the remove dialog asks about.
    pub(crate) confirm_remove: Option<i64>,
    /// Whether the library sidebar is shown (Ctrl+B).
    pub(crate) sidebar_visible: bool,
    /// Light or dark as chosen with the status bar button; None follows the
    /// system.
    pub(crate) scheme_choice: Option<bool>,
    pub(crate) sidebar_w: f32,
    /// The width drawn in the window's current size (`theme::sidebar_fit`).
    pub(crate) sidebar_shown: f32,
    /// While the sidebar's edge is dragged: where the pointer went down and
    /// the width then.
    pub(crate) sidebar_drag: Option<(f32, f32)>,
    /// While the edge is dragged: the width the pointer asks for, before
    /// the limits (under SIDEBAR_CLOSE, letting go closes the sidebar).
    pub(crate) sidebar_pull: f32,
    /// Sidebar folders whose subfolders are listed under them.
    pub(crate) open_folders: HashSet<PathBuf>,
    /// Library folders whose folders are not listed under them. They are
    /// open until closed, unlike the folders in them.
    pub(crate) closed_sources: HashSet<PathBuf>,
    /// While the sidebar has the keys (Tab), the row they are on.
    pub(crate) side_cursor: Option<Scope>,
    /// The keys moved the sidebar's cursor: it scrolls into view.
    pub(crate) side_cursor_moved: bool,
    /// Dates taken are being read in the background.
    reading_taken: bool,
    /// Slideshow pictures cross-fade into the next one (a toggle in the
    /// controls).
    pub(crate) fade: bool,
    /// The info panel (I) is open in every pane showing a picture.
    pub(crate) show_info: bool,
    /// O: red over the clipped highlights of the picture on screen, blue
    /// over its clipped shadows. Off each time rosier starts.
    pub(crate) show_clipping: bool,
    counting_pages: bool,
    /// Books whose pages could not be counted, not tried again this run.
    pages_failed: HashSet<i64>,
    /// Pane whose book menu is open.
    /// Small pictures of bookmarked pages for the book menu, by page path.
    pub(crate) bookmark_thumbs: HashMap<PathBuf, Option<Arc<RenderImage>>>,
    pub(crate) book_menu: Option<usize>,
    /// Zooming or panning one pane does the same in the others showing a
    /// picture (Y, or the link in the toolbar), to compare them side by side.
    pub(crate) sync_view: bool,
    /// What is set for one pane goes to all, and what they last shared.
    pub(crate) sync_settings: bool,
    pub(crate) settings_shared: Option<crate::prefs::PanePreferences>,
    /// Book pages are shown without their margins (the book menu).
    pub(crate) crop_margins: bool,
    /// Wide book pages are shown as their two halves (the book menu).
    pub(crate) split_wide: bool,
    /// Private mode (Ctrl+Shift+N): nothing watched or read is remembered,
    /// and the session is not written. Off at every start.
    pub(crate) private: bool,
    /// The library list open when private mode came on: the session keeps
    /// it, not a folder looked at in private mode, until the list is
    /// changed with private mode off.
    public_scope: Option<Scope>,
    /// Split pane waiting for the user to pick something in the grid.
    pub(crate) picking_for: Option<usize>,

    pub(crate) thumbs: ThumbCache<Arc<RenderImage>>,
    /// What the workers were last asked for. The log says each change once,
    /// and an unchanged frame hands them nothing.
    thumbs_asked: thumbcache::Ask,
    pool: thumbpool::Pool,

    /// Onboarding: add rosier to the app menu when done.
    pub(crate) register_app: bool,
    /// Height of rosier's own title bar: 0 unless the desktop leaves window
    /// decorations to the app (GNOME on Wayland).
    pub(crate) titlebar_h: f32,
    /// The language list in the sidebar is open.
    pub(crate) lang_menu: bool,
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
    /// The display language follows the system's (none was chosen).
    pub(crate) lang_system: bool,
    /// The main window, so PiP can bring it forward.
    pub(crate) main_window: Option<gpui::AnyWindowHandle>,
    /// The picture-in-picture window, if one is open.
    pub(crate) pip: Option<gpui::WindowHandle<pip::PipView>>,
    /// A PiP window is being opened.
    pip_opening: bool,
    /// Folders a drop added to the library in private mode, forgotten when
    /// rosier quits.
    private_sources: Vec<PathBuf>,
    /// Pane under the pointer and when the pointer last moved; controls
    /// and the cursor hide after CONTROLS_IDLE without movement.
    pub(crate) hover_pane: Option<usize>,
    /// Touchpad scrolling not yet worth a whole wheel notch.
    pub(crate) wheel_rest: f32,
    /// The magnifier, while the right button or X holds it up, and how much
    /// larger it shows things.
    pub(crate) loupe: Option<crate::viewer::loupe::Loupe>,
    pub(crate) loupe_zoom: f32,
    window_was_active: bool,
    /// Where the press that last closed a menu from outside went down.
    /// A press on the menu's own button closes it that way first; its
    /// click must not open it again.
    menu_closed_at: Option<(gpui::Point<gpui::Pixels>, &'static str)>,
    pub(crate) pointer_moved_at: Instant,
    /// Whether controls were drawn in the last frame (for the idle timer).
    pub(crate) controls_shown: bool,
    /// Where the pointer is over the filmstrip (window x), for its
    /// magnification; None when it is elsewhere.
    pub(crate) strip_x: Option<f32>,
    /// The pane whose bottom bar the pointer rests on: the bar stays up
    /// while it does, as the top bar and the filmstrip do.
    pub(crate) bar_hover: Option<usize>,
    /// How far the filmstrip has been scrolled past the current picture
    /// (by resting on its ends), and for which position of which pane.
    pub(crate) strip_shift: (usize, usize, f32),
    /// The end of the filmstrip the pointer rests on: -1 left, 1 right; and
    /// since when, and the last frame it moved on.
    pub(crate) strip_edge: (i8, Instant, Instant),
    /// How many thumbnails the filmstrip last had room for.
    pub(crate) strip_slots: usize,
    /// The pane whose star row is open (the pointer is over it).
    pub(crate) stars_open: Option<usize>,
    /// The pane whose volume column is up over its speaker button (the
    /// pointer is over them).
    pub(crate) vol_open: Option<usize>,
    /// The slider the left button went down on and is still held: it
    /// follows the pointer anywhere in the window until let go.
    pub(crate) slider_held: Option<gpui::SharedString>,
    /// When a slider was last let go (see `DRAG_TAIL`).
    pub(crate) slider_let_go: Option<Instant>,
    /// The star under the pointer in the open row: the rating a click gives.
    pub(crate) star_hover: Option<u8>,
    /// The layout menu under the top bar's layout button is open.
    pub(crate) layout_open: bool,
    /// The slideshow interval button held down (pane, -1 or 1): repeats.
    pub(crate) interval_held: Option<(usize, i32, Instant)>,
    /// Whether the press of the interval's - or + held now (or last) has
    /// repeated: its click then adds nothing more.
    pub(crate) interval_repeated: bool,
    /// Two panes side by side instead of stacked (stacked fits wide video better).
    pub(crate) split_side: bool,
    pub(crate) panes: Vec<Pane>,
    pub(crate) focused: usize,
    pub(crate) rng: Rng,

    /// Blurred image of the selection, behind the glass panels.
    pub(crate) ambient: Option<Arc<RenderImage>>,
    ambient_for: Option<usize>,
    ambient_size: (u32, u32),
    /// The backdrop for `ambient_for` is being made.
    ambient_loading: bool,
    /// `ambient_for`'s thumbnail was not cached yet: try again when it is.
    ambient_missing: bool,

    /// The last session, waiting for the library to put the panes back.
    /// Tests: rescans wait, to see what happens before the library notices.
    #[cfg(test)]
    pub(crate) hold_rescans: bool,
    pub(crate) restore: Option<Session>,
    /// The last session's files are all gone (checked in the background at
    /// start, as stat can block on a drive that is unplugged or asleep).
    session_files_gone: bool,
    /// A dropped file outside the library: opened once its folder is read.
    open_when_found: Option<(PathBuf, usize)>,
    /// The folders of files opened from outside the library, and their
    /// files (without subfolders), to step through while rosier runs. They
    /// are not the library's, and rosier does not list, watch or save them
    /// (`library::with_visit`).
    pub(crate) looked: crate::library::Looked,
    /// The command line's picture, decoding since startup (see `Early`).
    pub(crate) early: Option<crate::viewer::Early>,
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
    /// The video tile under the pointer in the library, playing muted once
    /// the pointer has rested on it: its entry, the player, the newest frame.
    pub(crate) tile_play: Option<TilePlay>,
    /// The pointer has moved over the window since it opened. Until then a
    /// tile it happens to rest on (the window opened under it) does not
    /// play or flip: `hover_waiting` keeps that tile's size for when it does.
    pub(crate) pointer_moved: bool,
    hover_waiting: Option<(u32, u32)>,
    /// The library tile under the pointer, if it is a video.
    pub(crate) tile_hovered: Option<usize>,
    /// Counts tile hovers, so a late start for a tile already left is dropped.
    tile_hover_seq: u64,
    /// The pane whose audio and subtitle menu is open.
    pub(crate) track_menu: Option<usize>,
    /// The pane whose speed menu is open.
    pub(crate) speed_menu: Option<usize>,
    /// The pane whose narrow player bar has its "…" menu open.
    pub(crate) bar_more: Option<usize>,
    /// The narrow top bar's "…" menu is open.
    pub(crate) top_more: bool,
    /// The pane whose fit menu is open.
    pub(crate) fit_menu: Option<usize>,
    /// Whether video lengths are being read in the background.
    pub(crate) probing: bool,
    /// Videos whose length could not be read, not tried again this run.
    pub(crate) probe_failed: HashSet<i64>,

    /// The search box over the sidebar, and what it narrows the grid to.
    pub(crate) search: Entity<crate::search::SearchInput>,
    pub(crate) query: crate::query::Query,

    pub(crate) focus: FocusHandle,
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
        let (pool, done) = thumbpool::Pool::start(cores.saturating_sub(4).max(2));
        cx.spawn(async move |this, cx| {
            while let Ok(d) = done.recv().await {
                if this.update(cx, |this, cx| this.on_thumb(d, cx)).is_err() {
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
        let mut this = Self {
            #[cfg(test)]
            test_prefetch_completed: 0,
            #[cfg(test)]
            test_recomputed: 0,
            #[cfg(test)]
            test_decode_completed: HashMap::new(),
            #[cfg(test)]
            test_strip_requests: 0,
            #[cfg(test)]
            test_seek_requests: 0,
            #[cfg(test)]
            test_gates: HashMap::new(),
            #[cfg(test)]
            test_scheme_button: Default::default(),
            db_path,
            marks,
            color_writer,
            colors_saving: 0,
            save_error: None,
            lib: Library::default(),
            loaded: false,
            indexing: false,
            rescan_again: false,
            index_stale: false,
            watch: None,
            pending_sources: Vec::new(),
            sync_note: None,
            screen: Screen::Browse,
            scope: Scope::All,
            kind: KindFilter::All,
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
            reading_shapes: false,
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
            show_sponsor: false,
            help_scroll: gpui::ScrollHandle::new(),
            confirm_remove: None,
            sidebar_visible: true,
            scheme_choice: None,
            sidebar_w: theme::SIDEBAR_W,
            sidebar_shown: theme::SIDEBAR_W,
            sidebar_drag: None,
            sidebar_pull: theme::SIDEBAR_W,
            open_folders: HashSet::new(),
            closed_sources: HashSet::new(),
            side_cursor: None,
            side_cursor_moved: false,
            fade: true,
            show_info: false,
            show_clipping: false,
            counting_pages: false,
            pages_failed: HashSet::new(),
            book_menu: None,
            bookmark_thumbs: HashMap::new(),
            sync_view: false,
            sync_settings: false,
            settings_shared: None,
            crop_margins: false,
            split_wide: false,
            private: false,
            public_scope: None,
            reading_taken: false,
            picking_for: None,
            thumbs: ThumbCache::new(),
            thumbs_asked: thumbcache::Ask::default(),
            pool,
            lang_menu: false,
            folder_menu: None,
            reading_colors: None,
            colors_queued: HashSet::new(),
            lang_system,
            titlebar_h: 0.0,
            register_app: true,
            main_window: None,
            pip: None,
            pip_opening: false,
            private_sources: Vec::new(),
            hover_pane: None,
            wheel_rest: 0.0,
            loupe: None,
            loupe_zoom: crate::viewer::loupe::FIRST_ZOOM,
            window_was_active: false,
            menu_closed_at: None,
            pointer_moved_at: Instant::now(),
            controls_shown: false,
            strip_x: None,
            bar_hover: None,
            strip_shift: (0, 0, 0.0),
            strip_edge: (0, Instant::now(), Instant::now()),
            strip_slots: 1,
            stars_open: None,
            vol_open: None,
            slider_held: None,
            slider_let_go: None,
            star_hover: None,
            layout_open: false,
            interval_held: None,
            interval_repeated: false,
            split_side: false,
            panes: vec![Pane::empty()],
            focused: 0,
            rng: Rng::seeded(),
            ambient: None,
            ambient_for: None,
            ambient_size: (1, 1),
            ambient_loading: false,
            ambient_missing: false,
            #[cfg(test)]
            hold_rescans: false,
            restore: None,
            session_files_gone: false,
            open_when_found: None,
            looked: Default::default(),
            early,
            saved_session: String::new(),
            ticks: 0,
            watch_unsaved: HashMap::new(),
            dropped_places: HashMap::new(),
            heat_unsaved: HashSet::new(),
            tile_play: None,
            // The tests drive the hover by hand, with no pointer.
            pointer_moved: cfg!(test),
            hover_waiting: None,
            tile_hovered: None,
            tile_hover_seq: 0,
            track_menu: None,
            speed_menu: None,
            bar_more: None,
            top_more: false,
            fit_menu: None,
            probing: false,
            probe_failed: HashSet::new(),
            search,
            query: crate::query::Query::default(),
            focus,
        };
        if let Some(s) = Session::load(&session::file(&this.db_path), this.session()) {
            this.saved_session = s.to_text();
            this.apply_view(&s);
            if s.in_player {
                this.check_session_files(&s, cx);
            }
            this.restore = Some(s);
        }
        // A file on the command line (a double-click) opens in the viewer
        // once its folder is indexed, instead of the last session's panes.
        let file = initial
            .iter()
            .find(|p| p.is_file() && crate::media::kind_of(p).is_some())
            .map(|f| crate::media::canonical_or_original(f));
        // Its folder is only looked at, unless the library holds it already
        // (see `load_library`).
        let folders: Vec<PathBuf> = initial.iter().filter(|p| p.is_dir()).cloned().collect();
        if let Some(f) = file {
            this.restore = None;
            this.open_when_found = Some((f, 0));
        }
        this.load_library(folders, cx);
        this.show_early(cx);
        this
    }

    /// Shows the picture decoded since rosier started (see `Early`) from the
    /// first frame on, alone in its list. The rest of its folder comes with
    /// the library. Waiting for the database and the folder's list first cost
    /// one or two frames.
    fn show_early(&mut self, cx: &mut Context<Self>) {
        let Some((file, _)) = self.open_when_found.clone().filter(|_| self.early.is_some()) else { return };
        let Some(entry) = crate::media::entry(file.clone(), || std::fs::metadata(&file).ok()) else { return };
        let index = crate::library::Index::build(&[], crate::library::visit_entries(vec![entry]));
        self.replace_library(|lib| lib.set_index(index), cx);
    }

    /// What to remember of this run (see `session`).
    pub(crate) fn session(&self) -> Session {
        let panes = self
            .panes
            .iter()
            .map(|p| {
                // Nor a file only looked at, so the next start has no trace of it.
                if p.opened_private || self.looking_at(p) {
                    return None;
                }
                Some(PaneState {
                    source: p.source.clone()?,
                    file: self.current_path(p),
                    listed: p.listed,
                    preferences: p.preferences(),
                })
            })
            .collect();
        Session {
            scope: self.public_scope.clone().unwrap_or_else(|| self.scope.clone()),
            kind: self.kind,
            sort: self.sort,
            sort_dir: self.sort_dir,
            tile_size: self.tile_size,
            justified: self.justified,
            sidebar: self.sidebar_visible,
            light: self.scheme_choice,
            sidebar_w: self.sidebar_w,
            fade: self.fade,
            sync_view: self.sync_view,
            sync_settings: self.sync_settings,
            crop_margins: self.crop_margins,
            split_wide: self.split_wide,
            split: self.panes.len(),
            split_side: self.split_side,
            in_player: self.screen == Screen::Split,
            focused: self.focused,
            panes,
        }
    }

    /// Ctrl+Shift+N: private mode on or off. Going in, what was noted so
    /// far is saved first. Coming out, a pane still showing what it opened
    /// in private mode stays out of the record (see `Pane::opened_private`).
    pub(crate) fn toggle_private(&mut self, cx: &mut Context<Self>) {
        if !self.private {
            self.note_video_places();
            self.save_watch();
            self.save_session();
            // Kept from an earlier private spell if the list has not been
            // changed in public since.
            self.public_scope.get_or_insert_with(|| self.scope.clone());
        }
        self.private = !self.private;
        // What is looked at in private mode leaves no thumbnail on disk.
        self.thumbs.keep = !self.private;
        let text = i18n::t(if self.private { "note.private_on" } else { "note.private_off" }).to_string();
        match self.screen {
            Screen::Split => self.note_key(self.focused, text, cx),
            _ => self.flash_note(text, cx),
        }
        cx.notify();
    }

    /// The system turned light or dark: without a choice from the button,
    /// rosier follows it; a choice from the button stays.
    pub(crate) fn system_scheme_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// Whether pane `p` shows a folder only looked at (see `looked`).
    pub(crate) fn looking_at(&self, p: &Pane) -> bool {
        let file = p.current().and_then(|i| self.lib.entries.get(i));
        file.is_some_and(|e| !crate::library::kept(e.id))
            || matches!(&p.source, Some(PaneSource::Folder(d)) if self.looked.has(d))
    }

    /// The library, or the first screen while the library has no folder (a
    /// file opened from outside it shows meanwhile).
    fn library_screen(&self) -> Screen {
        if self.loaded && self.lib.sources.is_empty() { Screen::Onboarding } else { Screen::Browse }
    }

    /// Writes the session when it changed since the last write. While a
    /// pane shows a folder only looked at, the panes from before stay for
    /// the next start, and only the settings are written.
    pub(crate) fn save_session(&mut self) {
        if !self.loaded || self.screen == Screen::Onboarding || self.restore.is_some() || self.private {
            return;
        }
        let mut now = self.session();
        if self.panes.iter().any(|p| self.looking_at(p)) {
            let before = Session::parse(&self.saved_session, self.session());
            now.split = before.split;
            now.split_side = before.split_side;
            now.in_player = before.in_player;
            now.focused = before.focused;
            now.panes = before.panes;
        }
        let text = now.to_text();
        if text != self.saved_session && session::write(&session::file(&self.db_path), &text).is_ok() {
            self.saved_session = text;
        }
    }

    /// The library settings of a session; the panes wait for the library.
    fn apply_view(&mut self, s: &Session) {
        self.scope = s.scope.clone();
        self.kind = s.kind;
        self.sort = s.sort;
        self.sort_dir = s.sort_dir;
        self.tile_size = s.tile_size.clamp(theme::TILE_MIN, theme::TILE_MAX);
        self.justified = s.justified;
        self.sidebar_visible = s.sidebar;
        self.scheme_choice = s.light;
        self.sidebar_w = s.sidebar_w.clamp(theme::SIDEBAR_MIN, theme::SIDEBAR_MAX);
        self.fade = s.fade;
        self.sync_view = s.sync_view;
        self.sync_settings = s.sync_settings;
        self.crop_margins = s.crop_margins;
        self.split_wide = s.split_wide;
        self.split_side = s.split_side;
        self.panes = (0..s.split).map(|_| Pane::empty()).collect();
        self.focused = s.focused.min(s.split - 1);
    }

    /// Puts the last session's panes back once the library is read: each
    /// on the file it showed, if that file is still there.
    fn restore_panes(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.restore.take() else { return };
        if let Scope::Folder(p) = &self.scope
            && !self.lib.sources.iter().any(|src| p.starts_with(&src.path))
        {
            self.scope = Scope::All;
            self.recompute_shown();
        }
        if let Scope::Folder(dir) = self.scope.clone() {
            self.reveal_folder(&dir);
        }
        // Back in the viewer only if a file it showed is still there: one
        // moved or deleted meanwhile (often a picture opened from a file
        // manager) opens the library instead. The index can still list it
        // until the rescan, which left the viewer on "Loading" for good.
        let still_there = !self.session_files_gone;
        for (ix, state) in s.panes.into_iter().enumerate() {
            let Some(state) = state else { continue };
            if ix >= self.panes.len() {
                continue;
            }
            // A pane opened from the library goes on through what the
            // library lists (restored above with its filter and order), as
            // long as its file is still in it; else through its source.
            let entries = &self.lib.entries;
            let at =
                |items: &[usize]| state.file.as_ref().and_then(|f| items.iter().position(|&k| entries[k].path == *f));
            let listed = state.listed && at(&self.shown).is_some();
            let items = if listed { self.shown.clone() } else { self.lib.items_for(&state.source) };
            if items.is_empty() {
                continue;
            }
            let pos = at(&items).unwrap_or(0);
            let pane = &mut self.panes[ix];
            pane.pos = pos;
            pane.items = items;
            pane.unshuffled = None;
            pane.listed = listed;
            pane.source = Some(state.source);
            pane.restore_preferences(state.preferences);
            // What was playing comes back paused: a video starting by itself
            // on launch is a surprise.
            pane.paused = true;
        }
        if s.in_player && still_there && self.panes.iter().any(|p| p.source.is_some()) {
            self.screen = Screen::Split;
            self.load_waiting_panes(cx);
        }
    }

    /// Checks, off the main thread, whether any file the last session showed
    /// is still there. None is: the viewer is not restored, or if it already
    /// was (the library read first), the library opens. Started before the
    /// library is read, so the answer usually comes first.
    fn check_session_files(&mut self, s: &Session, cx: &mut Context<Self>) {
        let files: Vec<PathBuf> = s.panes.iter().flatten().filter_map(|p| p.file.clone()).collect();
        let check = files.clone();
        cx.spawn(async move |this, cx| {
            // With no file listed, none of them is gone.
            let gone = cx
                .background_executor()
                .spawn(async move { !check.is_empty() && !check.iter().any(|f| f.exists()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !gone {
                    return;
                }
                this.session_files_gone = true;
                // Only while the viewer still shows what was restored: not
                // once the user has opened something else.
                let restored = this.panes.iter().all(|p| this.current_path(p).is_none_or(|f| files.contains(&f)));
                if this.restore.is_none() && this.screen == Screen::Split && restored {
                    this.go_browse(None, cx);
                }
            });
        })
        .detach();
    }

    /// Loads what panes restored from the last session show, the first time
    /// the player is on screen.
    fn load_waiting_panes(&mut self, cx: &mut Context<Self>) {
        for ix in 0..self.panes.len() {
            let p = &self.panes[ix];
            if p.frame.is_none() && p.video.is_none() && p.error.is_none() && p.current().is_some() {
                // One still loading what it opened in private mode stays
                // private.
                let private = p.opened_private;
                self.load_current(ix, cx);
                self.panes[ix].opened_private |= private;
            }
        }
    }

    /// Five times a second: advance image slideshows and refresh video
    /// position/volume for the controls.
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
            .filter_map(|(b, _)| self.lib.entries.get(*b))
            .map(|e| e.path.clone())
            .collect()
    }

    pub(crate) fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks = self.ticks.wrapping_add(1);
        // A page turned or scrolled under the magnifier.
        self.update_loupe(cx);
        if self.ticks.is_multiple_of(5) {
            self.save_session();
            // A book left open keeps its drive from being ejected.
            let shown = self.books_on_screen();
            cx.background_executor().spawn(async move { crate::book::close_unused(Instant::now(), &shown) }).detach();
        }
        // A source that is not watched (a drive not plugged in at start, or
        // taken out since) and is there now is watched from now on, and
        // read. In the library too, where the user waits for its files.
        // This looks at each source off this thread, so a network drive
        // that does not answer does not hold up the window.
        if self.ticks.is_multiple_of(150)
            && let Some(check) = self.watch.as_ref().and_then(crate::watch::Watch::missed_one_is_back)
        {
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
        if self.screen != Screen::Split && self.pip.is_none() {
            return;
        }
        let mut changed = false;
        self.end_fades(cx);
        // Videos blur the strip under the controls only while they show.
        let shown: Vec<bool> = (0..self.panes.len()).map(|ix| self.controls_visible(ix)).collect();
        for (p, on) in self.panes.iter().zip(shown) {
            if let Some(v) = &p.video {
                v.want_glass(on);
            }
        }
        // A tile preview stops once the library is left.
        if self.screen != Screen::Browse && self.tile_play.is_some() {
            self.hover_tile(None, (0, 0), cx);
        }
        let now = now_secs();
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
                if !self.private
                    && !p.opened_private
                    && plays_listed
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
                // The video's own size, not the picture's before it.
                if let Some(size) = v.source_size().filter(|&s| s != p.full) {
                    p.full = size;
                    changed = true;
                }
                let tracks = v.tracks();
                if tracks != p.tracks {
                    p.tracks = tracks;
                    changed = true;
                }
                if p.chapters.is_empty() {
                    p.chapters = v.chapters();
                    changed |= !p.chapters.is_empty();
                }
                p.volume = vol;
                // A just-started video reads 0 until it reaches its resume
                // point; that must not wipe the point.
                if pos > 0.5
                    && !self.private
                    && !p.opened_private
                    && plays_listed
                    && let Some(i) = p.current()
                    && !still_dropped(&mut self.dropped_places, self.lib.entries.get(i).map(|e| e.id), pos)
                    && let Some((id, w)) = self.lib.record(i, pos, dur, now)
                {
                    self.watch_unsaved.insert(id, w);
                }
            }
        }
        changed |= self.note_book_pages(now);
        if self.ticks.is_multiple_of(25) {
            changed |= self.save_watch();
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

    /// The pointer is at `f` (0 to 1) over pane `ix`'s seek bar, or left it
    /// (None). Grabs the frame there in the background, one at a time; the
    /// latest spot is fetched once the one in flight is done.
    pub(crate) fn hover_seek(&mut self, ix: usize, f: Option<f32>, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        p.seek_hover = f;
        cx.notify();
        let (Some(f), Some(i)) = (f, p.current()) else { return };
        let dur = p.time.1;
        if dur <= 0.0 || p.preview_busy {
            return;
        }
        let secs = crate::pane::preview_second(f, dur);
        let key = secs as u32;
        if p.preview.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        p.preview_busy = true;
        let path = self.lib.entries[i].path.clone();
        let generation = p.generation;
        #[cfg(test)]
        let gate = {
            self.test_seek_requests += 1;
            self.test_gates.get("seek").cloned()
        };
        cx.spawn(async move |this, cx| {
            let grabbed = cx
                .background_executor()
                .spawn(async move { crate::mpv::grab_frame(&path, &format!("{secs:.1}"), 240) })
                .await;
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            let _ = this.update(cx, |this, cx| {
                let Some(ix) = this.pane_of(generation) else { return };
                let p = &mut this.panes[ix];
                p.preview_busy = false;
                if let Some(image) = grabbed.ok().and_then(to_render_image)
                    && let Some((_, old)) = p.preview.replace((key, image))
                {
                    drop_images(vec![old], cx);
                }
                // The pointer moved on while this one was grabbed.
                let now = p.seek_hover;
                if now.is_some_and(|f| crate::pane::preview_second(f, p.time.1) as u32 != key) {
                    this.hover_seek(ix, now, cx);
                }
            });
        })
        .detach();
    }

    /// The pointer entered (`Some`) or left (`None`) library tile `i`. A video
    /// tile starts playing, muted, once the pointer has rested on it.
    /// The pointer rests on tile `i` (None: on none), drawn `px` (width,
    /// height) physical pixels.
    pub(crate) fn hover_tile(&mut self, i: Option<usize>, px: (u32, u32), cx: &mut Context<Self>) {
        self.tile_hover_seq += 1;
        if let Some(old) = self.tile_play.take()
            && let Some(f) = old.frame
        {
            drop_images(vec![f], cx);
            cx.notify();
        }
        let i = i.filter(|&i| self.lib.entries.get(i).is_some_and(|e| matches!(e.kind, Kind::Video | Kind::Book)));
        self.tile_hovered = i;
        self.hover_waiting = None;
        let Some(i) = i else { return };
        // A window opened under the pointer starts no video or book under
        // it: it waits until the pointer moves (see `pointer_seen`).
        if !self.pointer_moved {
            self.hover_waiting = Some(px);
            return;
        }
        let seq = self.tile_hover_seq;
        let path = self.lib.entries[i].path.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TILE_PLAY_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.tile_hover_seq == seq
                    && this.screen == Screen::Browse
                    && this.thumbs.visible.contains(&i)
                    && this.lib.path(i) == Some(path.as_path())
                {
                    if this.lib.entries[i].kind == Kind::Book {
                        this.start_tile_flip(i, px, cx);
                    } else {
                        this.start_tile_play(i, px.1, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The pointer moved over the window: from now on a tile under it plays
    /// or flips, the one it rests on first.
    pub(crate) fn pointer_seen(&mut self, cx: &mut Context<Self>) {
        if self.pointer_moved {
            return;
        }
        self.pointer_moved = true;
        if let (Some(i), Some(px)) = (self.tile_hovered, self.hover_waiting.take()) {
            self.hover_tile(Some(i), px, cx);
        }
    }

    fn start_tile_play(&mut self, i: usize, side_px: u32, cx: &mut Context<Self>) {
        let path = self.lib.entries[i].path.clone();
        // From where the tile's still was taken, so the picture moves on.
        let start = self.lib.duration(i).map_or(0.0, |d| d * 0.1);
        let Ok((video, rx)) = Video::start(&path, true, true, 0.0, 1.0, start) else { return };
        video.set_target(side_px.max(2), side_px.max(2));
        let seq = self.tile_hover_seq;
        self.tile_play = Some(TilePlay { entry: i, _video: Some(video), frame: None });
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let keep = this
                    .update(cx, |this, cx| {
                        if this.tile_hover_seq != seq {
                            return false;
                        }
                        let Some(tp) = this.tile_play.as_mut() else { return false };
                        match msg {
                            Msg::Frame { image: b, .. } => {
                                if let Some(image) = to_render_image(b) {
                                    swap_image(&mut tp.frame, image, cx);
                                }
                                cx.notify();
                                true
                            }
                            Msg::Ended | Msg::Failed => false,
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    /// Flips book `i`'s tile through its pages (see `flip_pages`), each
    /// whole in the tile, until the pointer leaves it. Pages are read once
    /// and kept while it flips.
    fn start_tile_flip(&mut self, i: usize, px: (u32, u32), cx: &mut Context<Self>) {
        let book = self.lib.entries[i].clone();
        let seq = self.tile_hover_seq;
        let (w, h) = (px.0.max(2), px.1.max(2));
        self.tile_play = Some(TilePlay { entry: i, _video: None, frame: None });
        cx.spawn(async move |this, cx| {
            // A book none of whose pages can be read stops flipping: its
            // tile keeps its cover, and the pointer no longer counts as on it.
            let give_up = |this: &mut Self, cx: &mut Context<Self>| {
                if this.tile_hover_seq == seq {
                    this.tile_play = None;
                    this.tile_hovered = None;
                    cx.notify();
                }
            };
            let path = book.path.clone();
            // A solid 7z flips through the pages its first read decodes:
            // one past them decoded the whole book, up to 512 MB, for a
            // pointer resting on its tile.
            let names = cx
                .background_executor()
                .spawn(async move {
                    let mut names = crate::book::pages(&path)?;
                    // The cover is read first: the cheap pages are those its
                    // read leaves decoded, by name (the order stored, not the
                    // pages' order), and the cover itself.
                    if let Some(first) = names.first().cloned()
                        && let Some(cheap) = crate::book::cheap_pages(&path, &first)
                    {
                        names.retain(|n| *n == first || cheap.contains(n));
                    }
                    anyhow::Ok(names)
                })
                .await;
            let picks = names.as_ref().map(|n| flip_pages(n.len())).unwrap_or_default();
            if picks.is_empty() {
                let _ = this.update(cx, give_up);
                return;
            }
            let names = names.unwrap_or_default();
            let mut pages: Vec<Option<crate::pixels::Bgra>> = vec![None; picks.len()];
            let mut unreadable = vec![false; picks.len()];
            for k in (0..picks.len()).cycle() {
                let still = |this: &mut Self| this.tile_hover_seq == seq && this.tile_play.is_some();
                if !this.update(cx, |this, _| still(this)).unwrap_or(false) {
                    return;
                }
                if unreadable.iter().all(|&u| u) {
                    let _ = this.update(cx, give_up);
                    return;
                }
                if unreadable[k] {
                    continue;
                }
                if pages[k].is_none() {
                    let page = crate::book::page_entry(&book, &names[picks[k]]);
                    let made = cx
                        .background_executor()
                        .spawn(async move {
                            let d = thumb::decode_first_for_tile(&page, w.max(h)).ok()?;
                            thumb::on_tile(&d.image, w, h).ok()
                        })
                        .await;
                    let Some(made) = made else {
                        unreadable[k] = true;
                        continue;
                    };
                    pages[k] = Some(made);
                }
                let shown = this
                    .update(cx, |this, cx| {
                        if !still(this) {
                            return false;
                        }
                        let Some(tp) = this.tile_play.as_mut() else { return false };
                        if let Some(image) = pages[k].clone().and_then(to_render_image) {
                            swap_image(&mut tp.frame, image, cx);
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !shown {
                    return;
                }
                cx.background_executor().timer(tile_flip_page()).await;
            }
        })
        .detach();
    }

    /// What the screenshot tests are waiting for, if anything.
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
                    && self.ambient_for != Some(i)
                    && !self.thumbs.failed(i)
                    && self.shown.contains(&i)
            });
        // A book tile under the resting pointer, before its first page
        // shows: a shot taken then would have the still cover or the page,
        // depending on the moment.
        let flip_pending = self.screen == Screen::Browse
            && self.tile_hovered.is_some_and(|i| {
                self.lib.entries.get(i).is_some_and(|e| e.kind == Kind::Book)
                    && !self.tile_play.as_ref().is_some_and(|tp| tp.entry == i && tp.frame.is_some())
            });
        [
            (self.indexing, "indexing"),
            (self.probing, "video lengths"),
            (self.reading_taken, "dates taken"),
            (self.reading_shapes, "picture sizes"),
            (self.counting_pages, "book pages"),
            (self.colors_busy(), "folder colors"),
            (self.ambient_loading || backdrop, "backdrop"),
            (self.thumbs.pending > 0, "thumbnails"),
            (flip_pending, "book flip"),
            (waiting_pane, "pane picture"),
            (self.panes.iter().any(|p| p.detail_busy || p.full_res_loading.is_some()), "full resolution"),
            // A picture decoded again at a larger size swaps in over the one
            // on screen. A shot taken before it lands has the first decode,
            // whose edges resample differently.
            (self.panes.iter().any(crate::optrace::sharpening), "sharper picture"),
            (self.panes.iter().any(|p| p.sphere_busy || p.sphere_again), "sphere view"),
            (self.loupe_busy(), "magnifier"),
        ]
        .into_iter()
        .find_map(|(on, why)| on.then_some(why))
    }

    /// Picks an audio or subtitle track in pane `ix` (None: subtitles off).
    pub(crate) fn set_track(
        &mut self,
        ix: usize,
        kind: crate::mpv::TrackKind,
        id: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = self.panes.get_mut(ix)
            && let Some(v) = &p.video
        {
            v.set_track(kind, id);
            p.tracks = v.tracks();
        }
        cx.notify();
    }

    /// Gives the writer the places and watched parts not saved yet, after
    /// the stars and favorites given before them; a save that fails says
    /// so like theirs. Returns whether the grid lists them in a new order.
    pub(crate) fn save_watch(&mut self) -> bool {
        if self.watch_unsaved.is_empty() && self.heat_unsaved.is_empty() {
            return false;
        }
        for (id, w) in std::mem::take(&mut self.watch_unsaved) {
            self.save(Mark::Watch(id, w));
        }
        for id in std::mem::take(&mut self.heat_unsaved) {
            if let Some(bins) = self.lib.heat.get(&id) {
                self.save(Mark::Heat(id, bins.clone()));
            }
        }
        let listed = self.scope == Scope::Continue;
        if listed {
            self.reshow();
        }
        listed
    }

    /// Leaving the player for the library (unless picture in picture plays
    /// on): the videos pause, and where they are is saved, since the timer
    /// saving it runs only while they show.
    pub(crate) fn leave_player(&mut self) {
        self.note_video_places();
        self.save_watch();
        self.pause_videos();
    }

    /// Quitting, or the window closing: saves where the videos are, if they
    /// show (the player, or picture in picture). In the library they were
    /// saved on the way out, and taking their place again would put back an
    /// older one another rosier may have saved since.
    pub(crate) fn save_video_places(&mut self) {
        if self.screen == Screen::Split || self.pip.is_some() {
            self.note_video_places();
        }
        self.save_watch();
    }

    /// Takes note of where each video is now, as the next tick would: for
    /// leaving the player or quitting before that tick, or the save on the
    /// timer, comes.
    pub(crate) fn note_video_places(&mut self) {
        if self.private {
            return;
        }
        let now = now_secs();
        for p in self.panes.iter().filter(|p| !p.opened_private) {
            let (Some(v), Some(i)) = (&p.video, p.current()) else { continue };
            let (pos, dur, _) = v.status();
            if still_dropped(&mut self.dropped_places, self.lib.entries.get(i).map(|e| e.id), pos) {
                continue;
            }
            // Not a file written over while the old one plays on (see
            // `plays_listed`), whose place is the old video's.
            if pos > 0.5
                && plays_listed(&self.lib, p, i)
                && let Some((id, w)) = self.lib.record(i, pos, dur, now)
            {
                self.watch_unsaved.insert(id, w);
            }
        }
        self.note_book_pages(now);
    }

    /// Takes note of the page each open book is at, to open it there next
    /// time: only once its remembered page was applied, so that one is not
    /// lost before it shows. Returns whether anything changed, which the
    /// library's tiles may show.
    pub(crate) fn note_book_pages(&mut self, now: i64) -> bool {
        if self.private {
            return false;
        }
        let mut noted = false;
        for ix in 0..self.panes.len() {
            let p = &self.panes[ix];
            let (Some((b, pages)), Some(l)) = (&p.book, p.layout) else { continue };
            if !p.resumed || p.opened_private {
                continue;
            }
            let (b, n, page) = (*b, pages.len(), p.page);
            // In vertical scroll a book is read through when its column is
            // scrolled to the end: that can leave a row before the last at
            // the top, and a last page several screens tall at the top is
            // not read yet. In the book's own page numbers (see
            // Pane::page_orig). Otherwise it is decided on the pages shown:
            // on the first half of a wide last page, the book's last page is
            // not read yet though it is the page shown.
            let read = if l.vertical { self.strip_at_end(ix) } else { page >= book_last(l, n, &self.alone(ix)) };
            let (page, n) = (p.orig_page(page), p.orig_count());
            if still_dropped(&mut self.dropped_places, self.lib.entries.get(b).map(|e| e.id), page as f64) {
                continue;
            }
            self.panes[ix].end_seen &= read;
            let finished = read && !self.panes[ix].end_seen && self.panes[ix].error.is_none();
            let last = if read { page } else { usize::MAX };
            if self.panes[ix].noted_page.replace((page, read, finished)) == Some((page, read, finished)) {
                continue;
            }
            if let Some((id, w)) = self.lib.record_page(b, page, n, last, finished, now) {
                self.watch_unsaved.insert(id, w);
                noted = true;
            }
        }
        noted
    }

    /// Reads, in the background, the length of every video that does not
    /// have one yet, for the tiles.
    fn probe_durations(&mut self, cx: &mut Context<Self>) {
        if self.probing {
            log::info!("lengths: a read is under way, the rest wait for it");
            return;
        }
        let todo: Vec<Entry> =
            self.lib.without_duration().into_iter().filter(|e| !self.probe_failed.contains(&e.id)).collect();
        if todo.is_empty() {
            return;
        }
        log::info!("lengths: reading {} video(s)", todo.len());
        self.probing = true;
        let path = self.db_path.clone();
        let queue = Arc::new(std::sync::Mutex::new(todo.into_iter().collect::<std::collections::VecDeque<_>>()));
        let (one_tx, one_rx) = async_channel::unbounded::<(Entry, Option<f64>)>();
        // A few at a time: each waits mostly on its helper process. Fewer
        // than the thumbnail workers, which the screen waits for.
        for _ in 0..PROBE_WORKERS {
            let queue = queue.clone();
            let one_tx = one_tx.clone();
            cx.background_executor()
                .spawn(async move {
                    // libmpv is loaded only once there are videos to measure,
                    // and here: loading it takes the main thread tens of ms.
                    if !crate::mpv::can_load() {
                        return;
                    }
                    loop {
                        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                        let Some(e) = next else { return };
                        let d = probe_with_retry(
                            || {
                                crate::mpv::probe_duration(&e.path)
                                    .inspect_err(|err| {
                                        log::warn!("could not read the length of {}: {err:#}", e.path.display())
                                    })
                                    .ok()
                            },
                            || std::thread::sleep(PROBE_RETRY),
                        );
                        if one_tx.send((e, d)).await.is_err() {
                            return;
                        }
                    }
                })
                .detach();
        }
        drop(one_tx);
        // Saved and shown in batches: one transaction and one redraw for
        // what arrived in the last moment, not one per video.
        let (tx, rx) = async_channel::unbounded::<Vec<(Entry, Option<f64>)>>();
        #[cfg(not(test))]
        let timer = cx.background_executor().clone();
        cx.background_executor()
            .spawn(async move {
                let conn = db::open(&path).ok();
                while let Ok(first) = one_rx.recv().await {
                    // Tests run on a clock that only moves when told to.
                    #[cfg(not(test))]
                    timer.timer(PROBE_BATCH).await;
                    let mut batch = vec![first];
                    while let Ok(more) = one_rx.try_recv() {
                        batch.push(more);
                    }
                    if let Some(c) = &conn {
                        let _ = c.execute_batch("BEGIN");
                        for (e, d) in batch.iter().filter(|(e, _)| crate::library::kept(e.id)) {
                            if let Some(d) = d {
                                let _ = db::set_duration_if_unchanged(c, e, *d);
                            }
                        }
                        let _ = c.execute_batch("COMMIT");
                    }
                    if tx.send(batch).await.is_err() {
                        return;
                    }
                }
            })
            .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(batch) = rx.recv().await {
                let alive = this.update(cx, |this, cx| this.apply_probes(batch, cx)).is_ok();
                if !alive {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.probing = false;
                // Files that arrived while reading get their turn (libmpv
                // is loaded by now, or known to be missing).
                if crate::mpv::can_load() {
                    this.probe_durations(cx);
                }
            });
        })
        .detach();
    }

    /// The lengths read for `batch` (each video as it was when its read
    /// began), or None where reading failed.
    pub(crate) fn apply_probes(&mut self, batch: Vec<(Entry, Option<f64>)>, cx: &mut Context<Self>) {
        for (e, d) in batch {
            // Replaced while it was read (a copy heard of half written):
            // the answer is for the old file. The new one is read in turn.
            let now = self.lib.find_id(e.id).map(|i| &self.lib.entries[i]);
            if !now.is_some_and(|now| now.path == e.path && now.same_version(&e)) {
                log::info!("lengths: {} changed while read, answer {d:?} left out", e.path.display());
                continue;
            }
            log::info!("lengths: {} is {d:?}", e.path.display());
            match d {
                Some(d) => self.lib.set_duration(e.id, d),
                None => _ = self.probe_failed.insert(e.id),
            }
        }
        cx.notify();
    }

    /// Reads, in the background, when each picture not seen before was
    /// taken, a batch at a time, and keeps it in the database. Sorting by
    /// date taken picks the dates up as they come.
    fn read_taken(&mut self, cx: &mut Context<Self>) {
        if self.reading_taken {
            return;
        }
        let todo = self.lib.without_taken();
        if todo.is_empty() {
            return;
        }
        self.reading_taken = true;
        let path = self.db_path.clone();
        cx.spawn(async move |this, cx| {
            // Sorted by date taken, the grid is put in order again at most
            // twice a second and once at the end. Every 256 dates, a large
            // folder being read sorted the whole library hundreds of times.
            const EVERY: Duration = Duration::from_millis(500);
            let mut sorted: Option<Instant> = None;
            let mut unsorted = false;
            for batch in todo.chunks(256).map(<[Entry]>::to_vec) {
                let path = path.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        read_and_keep(
                            &path,
                            batch,
                            |e| crate::camera::taken(&e.path).unwrap_or(0),
                            |conn, e, at| db::set_taken_if_unchanged(conn, e, *at),
                        )
                    })
                    .await;
                let alive = this
                    .update(cx, |this, cx| {
                        // Read from the file as it was: a scan that found it
                        // edited since has the date read again.
                        for (e, at) in read {
                            if this
                                .lib
                                .find(&e.path)
                                .and_then(|i| this.lib.entries.get(i))
                                .is_some_and(|now| now.same_version(&e))
                            {
                                this.lib.taken.insert(e.id, at);
                            }
                        }
                        unsorted = true;
                        if this.sort == SortBy::Taken && sorted.is_none_or(|t| t.elapsed() >= EVERY) {
                            this.reshow();
                            sorted = Some(Instant::now());
                            unsorted = false;
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.reading_taken = false;
                if unsorted && this.sort == SortBy::Taken {
                    this.reshow();
                    cx.notify();
                }
                // Files that arrived while reading get their turn.
                this.read_taken(cx);
            });
        })
        .detach();
    }

    /// Packs the justified rows again for shapes that came in, at most
    /// twice a second: thumbnails arriving one per frame each packed 200,000
    /// tiles on the UI thread. One late enough waits for the next turn.
    fn reflow_soon(&mut self, cx: &mut Context<Self>) {
        const EVERY: Duration = Duration::from_millis(500);
        let since = self.last_reflow.map_or(EVERY, |t| t.elapsed());
        if since >= EVERY {
            self.rows_dirty = true;
            self.reflow = true;
            return;
        }
        if std::mem::replace(&mut self.reflow_waiting, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(EVERY - since).await;
            let _ = this.update(cx, |this, cx| {
                this.reflow_waiting = false;
                this.rows_dirty = true;
                this.reflow = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// Switches the grid between square tiles and justified rows, keeping
    /// the tile at the screen's top left in view.
    pub(crate) fn toggle_justified(&mut self, cx: &mut Context<Self>) {
        self.resize_anchor = self.anchor_at(theme::GRID_PAD, 0.0);
        self.justified = !self.justified;
        self.rows_dirty = true;
        self.read_shapes(cx);
        cx.notify();
    }

    /// Reads, in the background, the width and height of the pictures not
    /// measured yet, a batch at a time, while the grid is justified. Done
    /// only then, so the square grid's index never waits on it. Each batch
    /// packs the rows again.
    pub(crate) fn read_shapes(&mut self, cx: &mut Context<Self>) {
        if self.reading_shapes || !self.justified {
            return;
        }
        let todo = self.lib.without_shape();
        if todo.is_empty() {
            return;
        }
        self.reading_shapes = true;
        let path = self.db_path.clone();
        cx.spawn(async move |this, cx| {
            // Packing 200,000 tiles again after every batch kept the UI
            // thread busy enough to double the time to the first screen:
            // at most twice a second, and once at the end.
            let batches = todo.len().div_ceil(512);
            let mut packed = Instant::now();
            let mut owed = false;
            for (n, batch) in todo.chunks(512).map(<[Entry]>::to_vec).enumerate() {
                let last = n + 1 == batches;
                let path = path.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        read_and_keep(
                            &path,
                            batch,
                            |e| thumb::header_shape(e).unwrap_or((0, 0)),
                            |conn, e, wh| db::set_shape_if_unchanged(conn, e, *wh),
                        )
                    })
                    .await;
                let go_on = this
                    .update(cx, |this, cx| {
                        let mut moved = false;
                        for (e, wh) in read {
                            // By id, and still at the same path. SQLite can
                            // give a removed file's id to a file added since.
                            let Some(i) = this.lib.find_id(e.id).filter(|&i| this.lib.entries[i].path == e.path) else {
                                continue;
                            };
                            if !this.lib.entries.get(i).is_some_and(|now| now.same_version(&e)) {
                                continue;
                            }
                            let before = this.lib.shape(i);
                            // A thumbnail may have told it meanwhile.
                            this.lib
                                .shapes
                                .entry(e.id)
                                .and_modify(|v| {
                                    if wh.0 > 0 {
                                        *v = wh;
                                    }
                                })
                                .or_insert(wh);
                            moved |= (this.lib.shape(i) - before).abs() > 0.01;
                        }
                        // Packed again only when a tile changes shape: a
                        // batch of squares, or of headers that said
                        // nothing, leaves the rows as they are.
                        owed |= moved;
                        if owed && this.justified && (last || packed.elapsed() >= Duration::from_millis(500)) {
                            this.rows_dirty = true;
                            this.reflow = true;
                            owed = false;
                            packed = Instant::now();
                            cx.notify();
                        }
                        this.justified
                    })
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.reading_shapes = false;
                // Files that arrived while reading get their turn.
                this.read_shapes(cx);
            });
        })
        .detach();
    }

    /// Counts, in the background, the pages of books on screen whose tiles
    /// do not know them yet (only each archive's directory is read), and
    /// keeps the counts in the library database outside private mode.
    pub(crate) fn count_pages(&mut self, cx: &mut Context<Self>) {
        if self.counting_pages {
            return;
        }
        let mut on_screen: Vec<usize> = self.thumbs.visible.iter().copied().collect();
        on_screen.sort_unstable();
        let todo: Vec<Entry> = on_screen
            .into_iter()
            .filter(|&i| self.lib.duration(i).is_none())
            .filter_map(|i| self.lib.entries.get(i))
            .filter(|e| e.kind == Kind::Book && !self.pages_failed.contains(&e.id))
            .take(PAGES_BATCH)
            .cloned()
            .collect();
        if todo.is_empty() {
            return;
        }
        self.counting_pages = true;
        let path = self.db_path.clone();
        let keep = !self.private;
        cx.spawn(async move |this, cx| {
            let counted = cx
                .background_executor()
                .spawn(async move {
                    read_and_keep(
                        &path,
                        todo,
                        |e| crate::book::pages(&e.path).map(|pages| pages.len()).ok(),
                        |conn, e, n| match n {
                            Some(n) if keep => db::set_duration_if_unchanged(conn, e, *n as f64),
                            _ => Ok(false),
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.counting_pages = false;
                for (e, n) in counted {
                    // Counted in the file as it was: a scan that found it
                    // edited since has it counted again.
                    let same = this
                        .lib
                        .find(&e.path)
                        .and_then(|i| this.lib.entries.get(i))
                        .is_some_and(|now| now.same_version(&e));
                    if !same {
                        continue;
                    }
                    match n {
                        Some(n) => this.lib.watch.entry(e.id).or_default().duration = Some(n as f64),
                        None => _ = this.pages_failed.insert(e.id),
                    }
                }
                // The next books on screen are counted after the redraw.
                cx.notify();
            });
        })
        .detach();
    }

    // ---- Library -------------------------------------------------------

    /// Shows `note` in the status bar for a few seconds.
    pub(crate) fn flash_note(&mut self, note: String, cx: &mut Context<Self>) {
        self.sync_note = Some(note.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTE_SHOWN).await;
            let _ = this.update(cx, |this, cx| {
                if this.sync_note.as_ref() == Some(&note) {
                    this.sync_note = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Files or folders dropped on the window, or on pane `pane`. A folder
    /// is shown in the library (added first if it is new); a picture or
    /// video plays, in `pane` or the focused one. One from outside the
    /// library plays with its folder, which is only looked at (see
    /// `visit`).
    pub(crate) fn dropped(&mut self, paths: &[PathBuf], pane: Option<usize>, cx: &mut Context<Self>) {
        // Sources and files are kept by their canonical path (/private/var
        // on macOS, \\?\C:\ on Windows), so dropped ones are looked up the
        // same way. The onboarding list shows them as the user dropped them.
        let paths: Vec<PathBuf> = if self.screen == Screen::Onboarding {
            paths.to_vec()
        } else {
            paths.iter().map(|p| crate::media::canonical_or_original(p)).collect()
        };
        // The first screen lists the folders to add, in the order dropped
        // (the list leaves out repeats). It takes folders only. A picture
        // dropped there brought in its whole folder, more than was chosen.
        if self.screen == Screen::Onboarding {
            let add = paths.iter().filter(|p| p.is_dir()).cloned().collect();
            self.folders_picked(add, cx);
            return;
        }
        let dirs: Vec<PathBuf> = paths.iter().filter(|p| p.is_dir()).cloned().collect();
        let file = paths.iter().find(|p| p.is_file() && crate::media::kind_of(p).is_some());
        let covered = |p: &std::path::Path| self.lib.sources.iter().any(|s| p.starts_with(&s.path));
        // In private mode not a folder that holds a library folder. Adding
        // it would take that folder's files over, and the parent would stay
        // in the library for good. It is shown as far as the library has it.
        let holds_source = |d: &std::path::Path| self.lib.sources.iter().any(|s| s.path.starts_with(d));
        let add: Vec<PathBuf> =
            dirs.iter().filter(|d| !covered(d) && !(self.private && holds_source(d))).cloned().collect();
        // A file the library has not seen: one outside it is looked at, one
        // in a library folder (saved there a moment ago) goes in first and
        // opens, as from the command line, without waiting for a rescan.
        let mut read = false;
        if let Some(f) = file {
            let ix = pane.unwrap_or(self.focused);
            match self.lib.find(f) {
                Some(i) => self.play_file(ix, i, cx),
                None => {
                    read = true;
                    self.open_when_found = Some((f.clone(), ix));
                }
            }
        } else if let Some(dir) = dirs.first() {
            if self.screen == Screen::Split {
                self.leave_player();
            }
            self.screen = Screen::Browse;
            self.bar_hover = None;
            self.picking_for = pane;
            self.set_scope(Scope::Folder(dir.clone()), cx);
        }
        // In private mode a drop leaves no trace: what it added to the
        // library is forgotten when rosier quits.
        if self.private {
            self.private_sources.extend(add.iter().cloned());
        } else {
            self.keep_sources(&add);
        }
        if !add.is_empty() || read {
            self.load_library(add, cx);
        }
        cx.notify();
    }

    /// The folders `add` are added for good: outside private mode, or picked
    /// with "Add folder". One that a private drop added is the library's now.
    fn keep_sources(&mut self, add: &[PathBuf]) {
        let add: Vec<PathBuf> = add.iter().map(|p| crate::media::canonical_or_original(p)).collect();
        self.private_sources.retain(|d| !add.contains(d));
    }

    /// Forgets the folders a drop added in private mode (see `dropped`).
    /// Run as rosier quits.
    fn forget_private_sources(&mut self) {
        let dirs = std::mem::take(&mut self.private_sources);
        if dirs.is_empty() {
            return;
        }
        if let Ok(conn) = db::open(&self.db_path) {
            for d in &dirs {
                let _ = db::forget_private_source(&conn, d);
            }
        }
    }

    fn current_path(&self, p: &Pane) -> Option<PathBuf> {
        p.current().and_then(|i| self.lib.path(i)).map(PathBuf::from)
    }

    /// The grid's files again where only their order or a few of them
    /// changed (dates taken read, a video's place saved, one dropped from
    /// Continue): the tile at the top left stays there.
    pub(crate) fn reshow(&mut self) {
        self.anchor_top_left();
        self.recompute_shown();
    }

    /// Recomputes which files the grid shows from scope, kind and sort.
    pub(crate) fn recompute_shown(&mut self) {
        #[cfg(test)]
        {
            self.test_recomputed += 1;
        }
        let (scope, subfolders) = (&self.scope, self.subfolders);
        self.shown = self.lib.shown_matching(scope, subfolders, self.kind, self.sort, self.sort_dir, &self.query);
        self.rows_dirty = true;
    }

    /// The search box changed or let the keys go.
    fn on_search(&mut self, ev: &crate::search::SearchEvent, cx: &mut Context<Self>) {
        use crate::query::Query;
        use crate::search::SearchEvent;
        match ev {
            SearchEvent::Changed => {
                let query = Query::new(&self.search.read(cx).text());
                if query == self.query {
                    return;
                }
                self.query = query;
                self.recompute_shown();
                self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) });
                self.selected = None;
            }
            // After Enter or Down the first match takes the selection, so
            // the arrows and Enter go on from there.
            SearchEvent::Confirm => {
                self.selected = self.shown.first().copied();
                // The keys go to the tiles, also when the box was clicked
                // while the sidebar had them.
                self.side_cursor = None;
            }
            SearchEvent::Leave => self.side_cursor = None,
        }
        cx.notify();
    }

    /// Ctrl+F (Command+F on macOS) gives the keys to the search box.
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.side_cursor = None;
        self.search.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        // Also when it is shown already, so a folder dropped again opens the
        // sidebar folders above it if they were closed since.
        if let Scope::Folder(dir) = &scope {
            self.reveal_folder(dir);
        }
        // A row clicked while the sidebar has the keys takes the cursor.
        if self.side_cursor.is_some() {
            self.side_cursor = Some(scope.clone());
            self.settle_side_cursor();
        }
        if self.scope != scope {
            self.scope = scope;
            self.subfolders = Subfolders::Included;
            if !self.private {
                self.public_scope = None;
            }
            // Files hidden or shown again on the last list leave it now.
            self.lib.lingering.clear();
            self.recompute_shown();
            self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) });
            self.selected = None;
        }
        cx.notify();
    }

    /// Opens the sidebar folders between `dir` and its source, so `dir` is
    /// listed.
    fn reveal_folder(&mut self, dir: &Path) {
        let Some(src) = self.lib.sources.iter().find(|s| dir.starts_with(&s.path)) else {
            return;
        };
        if dir != src.path {
            self.closed_sources.remove(&src.path);
        }
        let above = dir.ancestors().skip(1).take_while(|d| *d != src.path);
        self.open_folders.extend(above.map(Path::to_path_buf));
    }

    /// Rebuilds grid rows when filters, entries or the column count changed.
    pub(crate) fn ensure_rows(&mut self) {
        // The width counts only for justified rows; square ones follow the
        // column count.
        let key = (self.cols, if self.justified { self.grid_w.round() as u32 } else { 0 }, self.justified);
        let h = self.cell_w.max(1.0);
        if !self.rows_dirty && self.rows_key == key {
            // The same columns at a new width: the tiles are wider, and
            // where each lies (for the pointer) follows without packing the
            // rows again or moving the list.
            if !self.justified {
                self.rows.set_pitch(h);
            }
            return;
        }
        // Justified rows packed again for shapes read or a new width keep
        // the tile at the screen's top left where it was.
        let reflow = self.justified && self.rows_key.2 && (self.reflow || self.rows_key.1 != key.1);
        self.reflow = false;
        if reflow {
            self.last_reflow = Some(Instant::now());
        }
        if reflow && self.resize_anchor.is_none() && self.scroll_keep.is_none() && !self.rows.rows.is_empty() {
            // The same tile across a run of reflows while the screen stays
            // on its row: the one now at the top left may be an earlier one
            // that the last packing moved up, and anchoring it would walk
            // the screen back a row at a time.
            let now = self.anchor_at(theme::GRID_PAD, 0.0);
            let kept = self.flow_anchor.filter(|a| {
                now.is_some_and(|n| self.rows.row_of(n.0).is_some() && self.rows.row_of(n.0) == self.rows.row_of(a.0))
            });
            // That tile, at where the screen is on its row now: the user may
            // have scrolled a little since the last reflow.
            self.resize_anchor = kept.zip(now).map(|(k, n)| (k.0, n.1, n.2)).or(now);
            self.flow_anchor = self.resize_anchor;
        }
        self.rows = if self.justified {
            let lib = &self.lib;
            grid::justify(lib.entries.len(), &self.shown, |i| lib.shape(i), self.grid_w, h, theme::TILE_GAP)
        } else {
            grid::build(self.lib.entries.len(), &self.shown, self.cols, h)
        };
        self.rows_key = key;
        self.rows_dirty = false;
        self.list.reset(self.rows.rows.len());
        match self.selected {
            Some(i) if self.rows.contains(i) => self.reveal(i),
            _ => self.selected = self.rows.order.first().copied(),
        }
        let keep = self.scroll_keep.take();
        if let Some((entry, frac, py)) = self.resize_anchor.take()
            && let Some(row) = self.rows.row_of(entry)
        {
            let (item_ix, offset) = grid::row_offset(row as f32 * h + frac * h - py, h);
            self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
        } else if let Some(top) = keep {
            let (item_ix, offset) = grid::row_offset(top, h);
            self.list.scroll_to(ListOffset {
                item_ix: item_ix.min(self.rows.rows.len().saturating_sub(1)),
                offset_in_item: px(offset),
            });
        }
    }

    /// How far down the grid list is scrolled, in pixels.
    pub(crate) fn scroll_top(&self) -> f32 {
        let top = self.list.logical_scroll_top();
        top.item_ix as f32 * self.cell_w.max(1.0) + f32::from(top.offset_in_item)
    }

    /// The entry at (x, y) in the grid list's coordinates, with where in its
    /// tile the point falls (fraction of the row height) and y itself.
    pub(crate) fn anchor_at(&self, x: f32, y: f32) -> Option<(usize, f32, f32)> {
        let (entry, frac) = self.rows.hit(self.scroll_top(), x, y, self.cell_w.max(1.0))?;
        Some((entry, frac, y))
    }

    /// Ctrl + wheel over the grid: tiles grow or shrink by `step`, keeping
    /// the tile at (x, y) under the pointer.
    pub(crate) fn resize_tiles(&mut self, step: f32, x: f32, y: f32) {
        self.resize_anchor = self.anchor_at(x, y);
        self.tile_size = (self.tile_size * step).clamp(theme::TILE_MIN, theme::TILE_MAX);
        self.rows_dirty = true;
    }

    /// Keeps the tile at the grid's top left in place when the rows are next
    /// built again.
    pub(crate) fn anchor_top_left(&mut self) {
        if self.resize_anchor.is_none() {
            self.resize_anchor = self.anchor_at(theme::GRID_PAD, 0.0);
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
            self.keep_sources(&paths);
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

    /// Runs `change` on the database in the background, then reloads.
    fn change_db(
        &mut self,
        change: impl FnOnce(&rusqlite::Connection) -> anyhow::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let db_path = self.db_path.clone();
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { change(&db::open(&db_path)?) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = res {
                    this.sync_note = Some(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]));
                }
                this.load_library(Vec::new(), cx);
            });
        })
        .detach();
    }

    /// Hides a folder inside a source from the library, or shows it again.
    pub(crate) fn set_hidden(&mut self, path: PathBuf, hidden: bool, cx: &mut Context<Self>) {
        if hidden && matches!(&self.scope, Scope::Folder(p) if p.starts_with(&path)) {
            self.scope = Scope::All;
        }
        self.change_db(move |conn| db::set_excluded(conn, &path, hidden), cx);
    }

    /// Forgets a source folder (the files on disk are untouched).
    pub(crate) fn remove_source(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(src) = self.lib.sources.iter().find(|s| s.id == id)
            && matches!(&self.scope, Scope::Folder(p) if p.starts_with(&src.path))
        {
            self.scope = Scope::All;
        }
        self.change_db(move |conn| db::remove_source(conn, id), cx);
    }

    /// Gives entry `i` 1 to 5 stars (0 takes them away) and saves it.
    /// Rebuilds the list shown after a file left it by a change made to it
    /// (stars taken below three, a favorite removed): the selection goes to
    /// the file that took its place, or the one before at the end, instead
    /// of back to the first.
    fn recompute_keeping_place(&mut self) {
        let at = self.selected.and_then(|i| self.shown.iter().position(|&k| k == i));
        self.recompute_shown();
        if let Some(k) = at
            && self.selected.is_some_and(|i| !self.shown.contains(&i))
        {
            self.selected = self.shown.get(k.min(self.shown.len().saturating_sub(1))).copied();
        }
    }

    pub(crate) fn set_rating(&mut self, i: usize, stars: u8, cx: &mut Context<Self>) {
        let Some((id, stars)) = self.lib.set_rating(i, stars) else { return };
        if self.scope == Scope::Rated {
            self.recompute_keeping_place();
        }
        self.save(Mark::Rating(id, stars));
        cx.notify();
    }

    /// Whether pane `ix` shows its current item, so stars and favorites given
    /// there go to what is seen: a column in vertical scroll draws its pages
    /// as they come; otherwise the item's own picture must have arrived.
    pub(crate) fn mark_ready(&self, ix: usize) -> bool {
        self.strip_at(ix).is_some() || self.panes.get(ix).is_some_and(|p| p.on_screen())
    }

    /// The pane loading or showing `generation`'s item, wherever it is now.
    pub(crate) fn pane_of(&self, generation: u64) -> Option<usize> {
        self.panes.iter().position(|p| p.generation == generation)
    }

    /// The file stars and favorites given in pane `ix` go to: the one on
    /// screen, or none while the item stepped to has not shown yet (a key
    /// pressed then would mark a file not seen).
    pub(crate) fn mark_target(&self, ix: usize) -> Option<usize> {
        self.mark_ready(ix).then(|| self.panes.get(ix)?.current()).flatten()
    }

    /// Starts the one writer of what the user marks or sets (stars,
    /// favorites, hidden files, where videos stopped, turns, bookmarks and
    /// book views): it saves them one after another in the order they were
    /// made, so a quick
    /// change of mind ends with the last one saved, and a save that fails
    /// says so in the status bar instead of going unnoticed.
    fn start_marks(db_path: PathBuf, cx: &mut Context<Self>) -> async_channel::Sender<Mark> {
        let (tx, rx) = async_channel::unbounded::<Mark>();
        let (err_tx, err_rx) = async_channel::unbounded::<String>();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        cx.background_executor()
            .spawn(async move {
                let _done = done_tx;
                let mut conn: Option<rusqlite::Connection> = None;
                while let Ok(mark) = rx.recv().await {
                    let saved = (|| -> anyhow::Result<()> {
                        if conn.is_none() {
                            conn = Some(db::open(&db_path)?);
                        }
                        let c = conn.as_ref().expect("opened above");
                        match mark {
                            Mark::Rating(id, stars) => db::set_rating(c, id, stars),
                            Mark::Favorite(id, on) => db::set_favorite(c, id, on),
                            Mark::Hidden(id, on) => db::set_hidden_item(c, id, on),
                            Mark::Watch(id, w) => db::set_position(c, id, &w),
                            Mark::Heat(id, bins) => db::set_heat(c, id, &bins),
                            Mark::Turn(path, q) => db::set_turn(c, &path, q),
                            Mark::Bookmarks(path, changes) => {
                                changes.into_iter().try_for_each(|(k, on)| db::set_bookmark(c, &path, k, on))
                            }
                            Mark::Shift(path, shift) => db::set_shift(c, &path, &shift),
                            Mark::Layout(path, bits) => db::set_layout(c, &path, bits),
                        }
                    })();
                    if let Err(e) = saved {
                        // Also on stderr: a save made while quitting has no
                        // status bar left to show it.
                        eprintln!("saving to the library failed: {e:#}");
                        // Opened again for the next one: the database may
                        // have been busy, or moved.
                        conn = None;
                        let _ = err_tx.send(format!("{e:#}")).await;
                    }
                }
            })
            .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(error) = err_rx.recv().await {
                let note = i18n::tf("status.save_error", &[("error", error)]);
                if this.update(cx, |this, cx| this.save_failed(note, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Where the videos are now, given before the writer stops: here
        // while the view lives, or from `Drop` where the window went first
        // (closed from the system, as on Windows).
        cx.on_app_quit(|this, _| {
            this.save_video_places();
            // The session too: it is written every second, and a change
            // made just before quitting (the file shown, the split) was lost.
            this.save_session();
            this.forget_private_sources();
            async {}
        })
        .detach();
        // Quitting then waits for what was given to be saved (a few seconds
        // at most, for a database another program keeps busy). Registered
        // after the one above, so it runs after it; and on the app, not the
        // view, so it runs even when the view is gone.
        // (Not in tests: their background tasks only run between steps.)
        let marks = tx.clone();
        #[cfg(not(test))]
        {
            let app: &mut gpui::App = cx;
            app.on_app_quit(move |_| {
                marks.close();
                let _ = done_rx.recv_timeout(std::time::Duration::from_secs(5));
                async {}
            })
            .detach();
        }
        #[cfg(test)]
        let _ = (marks, done_rx);
        tx
    }

    /// A save failed: said in the library's status bar and over the viewer.
    fn save_failed(&mut self, note: String, cx: &mut Context<Self>) {
        self.save_error = Some(note.clone());
        self.flash_note(note.clone(), cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTE_SHOWN).await;
            let _ = this.update(cx, |this, cx| {
                if this.save_error.as_ref() == Some(&note) {
                    this.save_error = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Saves `mark`, unless it is about a file or folder only looked at
    /// (opened from outside the library), which leaves nothing behind.
    pub(crate) fn save(&self, mark: Mark) {
        let held = |p: &std::path::Path| self.lib.sources.iter().any(|s| p.starts_with(&s.path));
        let keep = match &mark {
            Mark::Rating(id, _)
            | Mark::Favorite(id, _)
            | Mark::Hidden(id, _)
            | Mark::Watch(id, _)
            | Mark::Heat(id, _) => crate::library::kept(*id),
            Mark::Turn(p, _) | Mark::Bookmarks(p, _) | Mark::Shift(p, _) | Mark::Layout(p, _) => held(p),
        };
        if keep {
            let _ = self.marks.try_send(mark);
        }
    }

    pub(crate) fn toggle_favorite(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, on)) = self.lib.toggle_favorite(i) else { return };
        if self.scope == Scope::Favorites {
            self.recompute_keeping_place();
        }
        for ix in 0..self.panes.len() {
            if self.panes[ix].source == Some(PaneSource::Favorites) {
                let cur = self.current_path(&self.panes[ix]);
                // Opened from the grid, the pane keeps the grid's filter and
                // order: a favorite taken out leaves it, one put back comes
                // last, as it does in the favorites.
                let kept = self.panes[ix].listed.then(|| {
                    let pane = &self.panes[ix];
                    let mut keep: Vec<usize> =
                        pane.items.iter().copied().filter(|&k| self.lib.is_favorite(k)).collect();
                    // Not a file only looked at, which the favorites leave out.
                    if on && crate::library::kept(id) && !keep.contains(&i) {
                        keep.push(i);
                    }
                    keep
                });
                if self.refresh_pane_items(ix, cur, kept) {
                    self.panes[ix].shown = None;
                    self.load_current(ix, cx);
                }
                // The last favorite taken out: nothing is left to show, and
                // its picture does not stay on as if still listed.
                if self.panes[ix].items.is_empty() {
                    let p = &mut self.panes[ix];
                    let gone = p.take_images();
                    p.video = None;
                    p.source = None;
                    drop_images(gone, cx);
                }
            }
        }
        if self.screen == Screen::Split && self.panes.iter().all(|p| p.current().is_none()) {
            self.go_browse(None, cx);
        }
        self.save(Mark::Favorite(id, on));
        cx.notify();
    }

    /// Hides tile `i` from the library, or shows it again. The tile stays
    /// where it is until the grid changes list.
    pub(crate) fn toggle_hidden(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, on)) = self.lib.toggle_hidden(i) else { return };
        self.save(Mark::Hidden(id, on));
        cx.notify();
    }

    /// Takes entry `i` off Continue watching (its button on the tile). The
    /// list shows without it at once.
    pub(crate) fn drop_from_continue(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, w)) = self.lib.forget_place(i) else { return };
        self.watch_unsaved.remove(&id);
        // Where a pane holding it stands, so that place is not noted again.
        let video = self.panes.iter().filter(|p| p.current() == Some(i)).find_map(|p| p.video.as_ref());
        let book = self.panes.iter().find(|p| p.book.as_ref().is_some_and(|(b, _)| *b == i));
        if let Some(v) = video {
            self.dropped_places.insert(id, v.status().0);
        } else if let Some(p) = book {
            self.dropped_places.insert(id, p.orig_page(p.page) as f64);
        }
        self.save(Mark::Watch(id, w));
        if self.scope == Scope::Continue {
            self.reshow();
        }
        cx.notify();
    }

    /// Takes the mark of a finished book off book `i`. The panes that show it
    /// do not put it back until another page of it is seen there, or it is
    /// opened again.
    pub(crate) fn unfinish(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, w)) = self.lib.unfinish(i) else { return };
        self.watch_unsaved.remove(&id);
        for p in self.panes.iter_mut().filter(|p| p.book.as_ref().is_some_and(|(b, _)| *b == i)) {
            p.end_seen = true;
        }
        self.save(Mark::Watch(id, w));
        cx.notify();
    }

    // ---- Thumbnails ----------------------------------------------------

    /// Switches thumbnail resolution (after a tile resize or a move to a screen
    /// with another scale factor) and drops the ones made at the old size.
    pub(crate) fn set_thumb_side(&mut self, side: u32, cx: &mut Context<Self>) {
        drop_images(self.thumbs.set_side(side), cx);
    }

    /// Refreshes the ambient backdrop when the selection moves.
    pub(crate) fn update_ambient(&mut self, size: (u32, u32), cx: &mut Context<Self>) {
        if self.ambient_size != size {
            self.ambient_size = size;
            self.ambient_for = None;
        }
        let Some(i) = self.selected else { return };
        if self.ambient_for == Some(i) || self.ambient_loading || no_backdrop() {
            return;
        }
        self.ambient_for = Some(i);
        self.ambient_loading = true;
        self.ambient_missing = false;
        let Some(entry) = self.lib.entries.get(i).cloned() else { return };
        let side = self.thumbs.side();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    // The justified grid makes only whole-picture thumbnails.
                    thumb::cached(&entry, thumb::SQUARE_PX)
                        .or_else(|| thumb::cached(&entry, side))
                        .map(|b| glass::ambient(&b, size))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.ambient_loading = false;
                // The selection moved on meanwhile: make the one for it.
                if this.selected != Some(i) || this.ambient_size != size {
                    this.ambient_for = None;
                    cx.notify();
                    return;
                }
                match res.and_then(to_render_image) {
                    Some(image) => swap_image(&mut this.ambient, image, cx),
                    // Made from the tile's cached thumbnail: none yet (a new
                    // library). It is tried again when the tile's thumbnail
                    // arrives; meanwhile no backdrop rather than the last
                    // selection's.
                    None => {
                        this.ambient_missing = true;
                        clear_image(this.ambient.take(), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Hands this frame's wanted tiles to the workers, replacing older work.
    /// A frame that asks for the same as the last one leaves the workers
    /// alone. Hovering a video tile draws the grid on every frame of the
    /// video, and the queue the workers hold is already that work.
    pub(crate) fn flush_wanted(&mut self) {
        let ask = self.thumbs.ask();
        if ask == self.thumbs_asked {
            return;
        }
        // Each change of what is asked for goes to the log. On a macOS
        // runner a tile written over stayed empty while rosier said it was
        // idle.
        log::info!("thumbnails: asking for {:?}", ask.tiles);
        let jobs = self.thumbs.jobs(&ask, &self.lib.entries);
        self.thumbs_asked = ask;
        self.pool.set_wanted(jobs);
    }

    fn on_thumb(&mut self, d: thumbpool::Done, cx: &mut Context<Self>) {
        let whole = d.image.as_ref().filter(|_| d.side & thumb::WHOLE != 0).map(|b| (b.width, b.height));
        // An image the renderer cannot take counts as unreadable.
        let image = d.image.and_then(to_render_image);
        let (used, evicted) = self.thumbs.finish(d.i, d.side, d.epoch, image);
        log::info!("thumbnails: tile {} made, {}", d.i, if used { "shown" } else { "not used" });
        drop_images(evicted, cx);
        // A whole picture says its shape, for files whose header did not;
        // only one taken for this list (an older one may be another file's).
        if used
            && let Some(wh) = whole
            && self.lib.learn_shape(d.i, wh)
            && self.justified
        {
            self.reflow_soon(cx);
        }
        // The selected tile's thumbnail is cached now: its backdrop can be made.
        if self.ambient_missing && self.ambient_for == Some(d.i) {
            self.ambient_missing = false;
            self.ambient_for = None;
        }
        if used {
            cx.notify();
        }
    }

    // ---- Grid selection --------------------------------------------------

    pub(crate) fn select(&mut self, i: usize) {
        self.selected = Some(i);
        self.reveal(i);
    }

    /// Scrolls the grid just enough to show tile `i`. Worked out from the
    /// row height, which every row shares: the list's own
    /// `scroll_to_reveal_item` counts only rows it has drawn since the last
    /// rebuild, so End stopped a page or so down instead of at the end.
    fn reveal(&mut self, i: usize) {
        let Some(row) = self.rows.row_of(i) else { return };
        let h = self.cell_w.max(1.0);
        let top = self.scroll_top();
        let view = f32::from(self.list.viewport_bounds().size.height);
        let view = if view > 0.0 { view } else { self.grid_h };
        let (row_top, row_bottom) = (row as f32 * h, (row + 1) as f32 * h);
        let goal = if row_top < top {
            row_top
        } else if row_bottom > top + view {
            row_bottom - view
        } else {
            return;
        };
        let (item_ix, offset) = grid::row_offset(goal, h);
        self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
    }

    /// When the selection is off screen (the grid was scrolled away from
    /// it with the wheel), selects the first tile on screen instead and
    /// returns true: the keys then go on from what is in view, not jump
    /// back to where the selection was left.
    pub(crate) fn select_in_view(&mut self) -> bool {
        // The rows at least half on screen, worked out from the scroll
        // position (the tiles drawn last frame include rows the list draws
        // ahead, off screen).
        let n = self.rows.rows.len();
        let row_h = self.cell_w.max(1.0);
        // The list's own height (a banner above it takes some of the grid's).
        let view_h = match f32::from(self.list.viewport_bounds().size.height) {
            h if h > 0.0 => h,
            _ => self.grid_h,
        };
        if n == 0 || view_h <= 0.0 {
            return false;
        }
        let top = self.scroll_top();
        // Rows on screen at all, and of those the first at least half shown
        // (or the first, when none is).
        let lo = ((top / row_h).floor() as usize).min(n - 1);
        let hi = ((((top + view_h) / row_h).ceil() as usize).saturating_sub(1)).clamp(lo, n - 1);
        // A row's tiles, without the gap under them.
        let shown = |r: usize| {
            let (a, b) = (r as f32 * row_h, (r + 1) as f32 * row_h - theme::TILE_GAP);
            b.min(top + view_h) - a.max(top)
        };
        if self.selected.and_then(|i| self.rows.row_of(i)).is_some_and(|r| (lo..=hi).contains(&r) && shown(r) > 0.0) {
            return false;
        }
        let first = (lo..=hi).find(|&r| shown(r) >= row_h * 0.5).unwrap_or(lo);
        let Some(&i) = self.rows.rows[first].first() else { return false };
        self.selected = Some(i);
        true
    }

    pub(crate) fn step_selection(&mut self, delta: isize) {
        let n = self.rows.order.len();
        if n == 0 || self.select_in_view() {
            return;
        }
        let pos = self.selected.and_then(|i| self.rows.position(i)).unwrap_or(0);
        let next = (pos as isize + delta).clamp(0, n as isize - 1) as usize;
        self.select(self.rows.order[next]);
    }

    /// Up and Down: a row. The first press brings an off-screen selection
    /// into view instead.
    pub(crate) fn vertical_selection(&mut self, rows: isize) {
        if self.select_in_view() {
            return;
        }
        self.move_rows(rows);
    }

    /// Page Up and Down: a screen of rows, from the tiles in view when the
    /// selection is off screen. The view moves by as many rows as the
    /// selection did, so the selection keeps its height on screen (as far
    /// as the list's ends allow); the arrows still scroll only to reveal.
    pub(crate) fn page_selection(&mut self, rows: isize) {
        self.select_in_view();
        let Some(cur) = self.selected.or_else(|| self.rows.order.first().copied()) else { return };
        let next = self.rows.vertical_clamped(cur, rows);
        let (Some(from), Some(to)) = (self.rows.row_of(cur), self.rows.row_of(next)) else {
            self.select(next);
            return;
        };
        let h = self.cell_w.max(1.0);
        let view = match f32::from(self.list.viewport_bounds().size.height) {
            v if v > 0.0 => v,
            _ => self.grid_h,
        };
        let max_top = (self.rows.rows.len() as f32 * h - view).max(0.0);
        let top = (self.scroll_top() + (to as f32 - from as f32) * h).clamp(0.0, max_top);
        let (item_ix, offset) = grid::row_offset(top, h);
        self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
        self.select(next);
    }

    fn move_rows(&mut self, rows: isize) {
        let Some(cur) = self.selected.or_else(|| self.rows.order.first().copied()) else { return };
        let next = self.rows.vertical_clamped(cur, rows);
        self.select(next);
    }

    /// Selects the first (`last` false) or last tile.
    pub(crate) fn select_end(&mut self, last: bool) {
        let end = if last { self.rows.order.last() } else { self.rows.order.first() };
        if let Some(&i) = end {
            self.select(i);
        }
    }

    pub(crate) fn page_rows(&self) -> usize {
        ((self.grid_h / self.cell_w.max(1.0)).floor() as usize).max(1)
    }

    // ---- Split view ------------------------------------------------------

    /// Rebuilds pane `ix`'s list after the library changed: from its source,
    /// or for a list opened from the library the files of `kept` still
    /// there. The pane stays on `current`; when that is gone, on what took
    /// its place. Returns whether the pane now shows another file.
    fn refresh_pane_items(&mut self, ix: usize, current: Option<PathBuf>, kept: Option<Vec<usize>>) -> bool {
        let Some(source) = self.panes[ix].source.clone() else { return false };
        let items = match kept {
            Some(items) if self.panes[ix].listed => items,
            _ => self.lib.items_for(&source),
        };
        let found = current.as_ref().and_then(|p| items.iter().position(|&k| self.lib.entries[k].path == *p));
        self.panes[ix].replace_items(items, found, current.is_some())
    }

    /// Plays entry `i` in pane `ix`, with the rest of its folder (or of the
    /// favorites, when picked from there) queued around it.
    pub(crate) fn play_in_pane(&mut self, ix: usize, i: usize, cx: &mut Context<Self>) {
        self.play(ix, i, false, cx);
    }

    /// Plays entry `i`, a file given from outside (the command line, or
    /// dropped on the window), in pane `ix` with the rest of its folder:
    /// what the library happens to list has nothing to do with it, and
    /// right after start the library lists the file alone.
    fn play_file(&mut self, ix: usize, i: usize, cx: &mut Context<Self>) {
        self.play(ix, i, true, cx);
    }

    fn play(&mut self, ix: usize, i: usize, from_outside: bool, cx: &mut Context<Self>) {
        // Chosen after a file dropped from outside, so that one, still
        // being read, does not take the pane when it is.
        if self.open_when_found.as_ref().is_some_and(|(_, j)| *j == ix) {
            self.open_when_found = None;
        }
        let source = if !from_outside && self.scope == Scope::Favorites && self.lib.is_favorite(i) {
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
        let mut items = if from_grid { self.shown.clone() } else { self.lib.items_for(&source) };
        // A hidden file opened from outside: its folder's list leaves it
        // out, but it is the one asked for (folder lists are in path order,
        // as entry indices are).
        if !from_grid
            && let Err(at) = items.binary_search(&i)
            && matches!(source, PaneSource::Folder(_))
        {
            items.insert(at, i);
        }
        let pos = items.iter().position(|&k| k == i).unwrap_or(0);
        // The folder's remembered book view, if it has one; else the pane
        // keeps the one it reads in.
        let remembered = self.lib.path(i).and_then(|p| p.parent()).and_then(|d| self.lib.layouts.get(d)).copied();
        let pane = &mut self.panes[ix];
        if remembered.is_some() {
            pane.folder_layout = remembered;
        }
        pane.source = Some(source);
        pane.items = items;
        pane.unshuffled = None;
        pane.listed = from_grid;
        pane.jump(pos);
        pane.paused = false;
        self.picking_for = None;
        // With picture in picture open, the main window stays on the library
        // so the user can keep sending files to the PiP panes.
        if self.pip.is_none() {
            self.screen = Screen::Split;
        }
        self.set_focus(ix);
        self.resume_videos();
        self.load_current(ix, cx);
        cx.notify();
    }

    /// Opens entry `i` from the grid: into the pane being picked for, or the
    /// focused pane.
    pub(crate) fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        let ix = self.picking_for.unwrap_or(self.focused).min(self.panes.len() - 1);
        self.play_in_pane(ix, i, cx);
    }

    /// A menu's button: opens the menu called `name`, kept in `slot`, for
    /// pane `ix`, or closes it (also when this very press already closed it).
    pub(crate) fn toggle_menu(
        &mut self,
        ev: &gpui::ClickEvent,
        ix: usize,
        name: &'static str,
        slot: fn(&mut Self) -> &mut Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let closed = self.click_closed(ev, name);
        let open = slot(self);
        *open = if *open == Some(ix) || closed { None } else { Some(ix) };
        cx.notify();
    }

    /// Whether a menu is open: language, folder colors, book layout, fit,
    /// speed or tracks.
    pub(crate) fn menu_open(&self) -> bool {
        // The speed and track menus show only over a video: left set after
        // the video ended (the next item a picture), they are not open.
        let over_video = |m: Option<usize>| m.is_some_and(|ix| self.panes.get(ix).is_some_and(|p| p.video.is_some()));
        self.lang_menu
            || self.folder_menu.is_some()
            || self.layout_open
            || self.book_menu.is_some()
            || self.fit_menu.is_some()
            || over_video(self.speed_menu)
            || over_video(self.track_menu)
            || self.bar_more.is_some()
            || self.top_more
    }

    /// Closes the menus the screen, `width` wide, has no place for. Left
    /// open and not drawn, a menu kept every key but Esc.
    pub(crate) fn close_undrawn_menus(&mut self, width: f32) {
        // The folder and language menus belong to the library's sidebar (the
        // language's to the first screen too), the others to the viewer.
        if self.screen != Screen::Browse {
            self.folder_menu = None;
        }
        if self.screen == Screen::Split {
            self.lang_menu = false;
        } else {
            self.fit_menu = None;
            self.book_menu = None;
            self.speed_menu = None;
            self.track_menu = None;
            self.bar_more = None;
        }
        if self.screen != Screen::Split || width >= crate::ui_split::NARROW_W {
            self.top_more = false;
        }
    }

    /// Closes every open menu. Returns whether one was open.
    pub(crate) fn close_menus(&mut self) -> bool {
        let open = self.menu_open();
        self.lang_menu = false;
        self.folder_menu = None;
        self.layout_open = false;
        self.book_menu = None;
        self.fit_menu = None;
        self.speed_menu = None;
        self.track_menu = None;
        self.bar_more = None;
        self.top_more = false;
        open
    }

    /// The menu called `name` closed by `ev`, a press outside it, which may
    /// be on its own button (see `click_closed`).
    pub(crate) fn menu_closed_by(&mut self, ev: &gpui::MouseDownEvent, name: &'static str) {
        self.menu_closed_at = Some((ev.position, name));
    }

    /// Whether `ev`, a click on the button of the menu called `name`, is the
    /// press that just closed that menu: the click then leaves it closed.
    pub(crate) fn click_closed(&mut self, ev: &gpui::ClickEvent, name: &'static str) -> bool {
        let closed = self.menu_closed_at.take();
        matches!(ev, gpui::ClickEvent::Mouse(m) if Some((m.down.position, name)) == closed)
    }

    /// I: opens or closes the info panel in every pane.
    pub(crate) fn toggle_info(&mut self, cx: &mut Context<Self>) {
        self.show_info = !self.show_info;
        if self.show_info {
            for ix in 0..self.panes.len() {
                self.read_info(ix, cx);
            }
        }
        cx.notify();
    }

    /// O: shows or hides the clipping overlay in every pane.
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

    /// Works out, in the background, what the info panel's histogram and
    /// the clipping overlay need for each pane's picture, once for each
    /// picture, while either is on. Videos are left out, and so are the
    /// columns of vertical scroll, which are not one picture.
    pub(crate) fn refresh_tones(&mut self, cx: &mut Context<Self>) {
        if !self.show_info && !self.show_clipping {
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

    /// Reads the Exif lines for what pane `ix` shows, in the background.
    pub(crate) fn read_info(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(i) = self.panes.get(ix).and_then(|p| p.current()) else { return };
        if self.panes[ix].info.as_ref().is_some_and(|(at, _)| *at == i) {
            return;
        }
        let Some(e) = self.lib.entries.get(i).filter(|e| e.kind == Kind::Image) else { return };
        let read_from = e.clone();
        let path = e.path.clone();
        cx.spawn(async move |this, cx| {
            let info = cx
                .background_executor()
                .spawn(async move {
                    let mut info = crate::camera::info(&path);
                    info.generation = crate::ai_meta::read(&path);
                    info
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The file read, where it is now: a rescan meanwhile may
                // have moved it, or found it written over (its details are
                // then read again).
                let Some(i) = this.lib.find(&read_from.path) else { return };
                if !this.lib.entries[i].same_version(&read_from) {
                    return;
                }
                if let Some(p) = this.panes.get_mut(ix).filter(|p| p.current() == Some(i)) {
                    p.info = Some((i, info));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Calls `show_waiting_frame` once the drawing under way is done. Both
    /// windows that draw panes ask for it: the main one, and PiP while the
    /// main one shows the library.
    pub(crate) fn show_waiting_frame_later(rosier: gpui::WeakEntity<Rosier>, generation: u64, cx: &mut gpui::App) {
        cx.defer(move |cx| {
            let _ = rosier.update(cx, |this, cx| this.show_waiting_frame(generation, cx));
        });
    }

    /// Puts the video frame that waited for pane `ix`'s last one to be
    /// drawn on screen, if the pane still shows the same item.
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

    /// A message from pane `ix`'s video. Returns whether to keep listening.
    pub(crate) fn on_video(&mut self, ix: usize, generation: u64, msg: Msg, cx: &mut Context<Self>) -> bool {
        // The pane may have moved (1 pane kept from a split): found by generation.
        let ix = self.pane_of(generation).unwrap_or(ix);
        let Some(pane) = self.panes.get_mut(ix).filter(|p| p.generation == generation) else { return false };
        // Its seek bar and A-B marks are gone with it: one held lets go,
        // as the button let go is never heard there.
        if matches!(msg, Msg::Ended | Msg::Failed)
            && self.slider_held.as_ref().is_some_and(|h| {
                h.as_ref() == format!("seek-{ix}")
                    || h.as_ref() == format!("ab-a-{ix}")
                    || h.as_ref() == format!("ab-b-{ix}")
            })
        {
            self.slider_held = None;
        }
        // So are its volume and what the bar's "…" holds.
        if matches!(msg, Msg::Ended | Msg::Failed) {
            let volume = format!("vol-{ix}");
            self.slider_held.take_if(|h| h.as_ref() == volume);
            self.vol_open.take_if(|open| *open == ix);
            self.bar_more.take_if(|open| *open == ix);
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
                    pane.shown_gen = pane.generation;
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
                if !self.private
                    && !pane.opened_private
                    && let Some(i) = pane.current()
                    && plays_listed(&self.lib, pane, i)
                    && let Some(d) = self.lib.duration(i)
                    && let Some((id, w)) = self.lib.record(i, d, d, now_secs())
                {
                    self.watch_unsaved.insert(id, w);
                }
                // Not a step by hand: in order, the last one stays at its end.
                self.panes[ix].auto_step_next = true;
                self.advance(ix, 1, cx);
                false
            }
            Msg::Failed => {
                if let Some(path) = pane.current().and_then(|i| self.lib.path(i)).map(PathBuf::from)
                    && self.load_failed(ix, &path, cx)
                {
                    return false;
                }
                let path = self.current_path(&self.panes[ix]);
                let p = &mut self.panes[ix];
                p.error = Some(path.map_or_else(
                    || crate::pane::PaneError { reason: "pane.reason_format", name: None },
                    |p| crate::viewer::cannot_open(&p),
                ));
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

    pub(crate) fn set_split(&mut self, n: usize, cx: &mut Context<Self>) {
        // The pane it is over may go, or another take its number.
        self.close_loupe(cx);
        // Back to one pane: the one being looked at stays (moved to the
        // front), not the first. Its loads and its video follow it, found by
        // generation; menus open on either pane close.
        let f = self.focused;
        if n == 1 && f > 0 && self.panes.get(f).is_some_and(|p| p.source.is_some()) {
            self.panes.swap(0, f);
            self.close_menus();
            self.stars_open = None;
            self.vol_open = None;
            self.hover_pane = None;
            self.bar_hover = None;
            self.interval_held = None;
            self.open_when_found = match self.open_when_found.take() {
                Some((what, ix)) if ix == f => Some((what, 0)),
                Some((_, 0)) | None => None,
                other => other,
            };
            self.set_focus(0);
        }
        for slot in [
            &mut self.fit_menu,
            &mut self.book_menu,
            &mut self.speed_menu,
            &mut self.track_menu,
            &mut self.bar_more,
            &mut self.stars_open,
            &mut self.vol_open,
            &mut self.picking_for,
            &mut self.hover_pane,
        ] {
            if slot.is_some_and(|ix| ix >= n) {
                *slot = None;
            }
        }
        if self.interval_held.is_some_and(|(ix, _, _)| ix >= n) {
            self.interval_held = None;
        }
        if self.open_when_found.as_ref().is_some_and(|(_, ix)| *ix >= n) {
            self.open_when_found = None;
        }
        for mut p in self.panes.drain(n.min(self.panes.len())..) {
            drop_images(p.take_images(), cx);
        }
        while self.panes.len() < n {
            let mut p = Pane::empty();
            // In sync, a new pane starts with what the others share.
            if let Some(settings) = self.settings_shared.filter(|_| self.sync_settings) {
                p.take_settings(settings);
            }
            self.panes.push(p);
        }
        if self.focused >= n {
            self.set_focus(0);
        }
        // Point at the first empty pane so the next pick fills it.
        if let Some(empty) = self.panes.iter().position(|p| p.source.is_none()) {
            self.set_focus(empty);
        }
        self.screen = Screen::Split;
        self.load_waiting_panes(cx);
        self.resume_videos();
        cx.notify();
    }

    /// Moves keyboard focus to pane `i`. Every pane keeps its own sound.
    /// Focuses pane `i`, or the last pane when `i` is past them: a click or
    /// a wheel turn on a pane just removed reaches its old listener (gpui
    /// sends mouse events to the frame before).
    pub(crate) fn set_focus(&mut self, i: usize) {
        self.focused = i.min(self.panes.len().saturating_sub(1));
        // The menus of the pane it left close: they went on acting on that
        // pane, or were not drawn and still kept the keys.
        for menu in [
            &mut self.fit_menu,
            &mut self.book_menu,
            &mut self.speed_menu,
            &mut self.track_menu,
            &mut self.bar_more,
            &mut self.stars_open,
            &mut self.vol_open,
        ] {
            menu.take_if(|ix| *ix != self.focused);
        }
    }

    /// Whether a dialog covers the window: the shortcuts, the sponsor page or
    /// the question before a folder is taken out.
    pub(crate) fn dialog_open(&self) -> bool {
        self.show_help || self.show_sponsor || self.confirm_remove.is_some()
    }

    /// The speaker button or M: mutes pane `ix`, or lets it be heard again.
    pub(crate) fn toggle_mute(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        p.toggle_mute();
        cx.notify();
    }

    /// C or A: the next subtitle (then none) or audio track of the video in
    /// pane `ix`, said over the pane by name.
    pub(crate) fn cycle_track(&mut self, ix: usize, kind: crate::mpv::TrackKind, cx: &mut Context<Self>) {
        use crate::mpv::TrackKind;
        let Some(p) = self.panes.get(ix) else { return };
        let mut ids: Vec<Option<i64>> = p.tracks.iter().filter(|t| t.kind == kind).map(|t| Some(t.id)).collect();
        if kind == TrackKind::Sub {
            ids.push(None);
        }
        if ids.len() < 2 {
            return;
        }
        let now = p.tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| t.id);
        let at = ids.iter().position(|&id| id == now).unwrap_or(ids.len() - 1);
        let next = ids[(at + 1) % ids.len()];
        let name = match next.and_then(|id| p.tracks.iter().find(|t| t.kind == kind && t.id == id)) {
            Some(tr) => crate::ui_menus::track_label(tr),
            None => i18n::t("tracks.off").to_string(),
        };
        let what = i18n::t(if kind == TrackKind::Audio { "tracks.audio" } else { "tracks.subs" });
        self.set_track(ix, kind, next, cx);
        self.note_key(ix, format!("{what}: {name}"), cx);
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
                v.set_paused(p.paused);
            }
        }
    }

    /// Opens (or closes) picture in picture: the split view in a small,
    /// chrome-less window kept above others.
    pub(crate) fn toggle_pip(&mut self, cx: &mut Context<Self>) {
        if self.pip_opening {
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
        if self.panes.iter().all(|p| p.source.is_none()) {
            return;
        }
        self.pip_opening = true;
        let me = cx.entity();
        cx.defer(move |app| {
            let opening = pip::open(me.clone(), app);
            app.spawn(async move |cx| {
                let opened = opening.await;
                me.update(cx, |this, cx| {
                    this.pip_opening = false;
                    if let Some(handle) = opened {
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

    /// Whether pane `ix` shows its controls: the pointer is over it and has
    /// moved recently, or the user is dragging.
    pub(crate) fn controls_visible(&self, ix: usize) -> bool {
        // The page alone under the magnifier.
        if self.loupe.is_some() {
            return false;
        }
        // An open menu keeps its controls up.
        [
            self.track_menu,
            self.speed_menu,
            self.fit_menu,
            self.book_menu,
            self.stars_open,
            self.vol_open,
            self.bar_more,
        ]
        .contains(&Some(ix))
            || self.top_more
            // The pointer resting on the filmstrip (it may be scrolling it).
            || self.strip_x.is_some() && self.hover_pane == Some(ix)
            // Or on the bar: a button's tooltip must not vanish with it.
            || self.bar_hover == Some(ix) && self.hover_pane == Some(ix)
            || self.hover_pane == Some(ix)
                && (self.pointer_moved_at.elapsed() < controls_idle()
                    || self.panes.get(ix).is_some_and(|p| p.drag.is_some()))
    }

    /// The interval's - or + is held on pane `ix`: after a moment it keeps
    /// stepping until let go.
    pub(crate) fn hold_interval(&mut self, ix: usize, dir: i32, cx: &mut Context<Self>) {
        // This press only: one let go and pressed again quickly is another.
        let press = (ix, dir, Instant::now());
        self.interval_held = Some(press);
        self.interval_repeated = false;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            loop {
                let go = this
                    .update(cx, |this, cx| {
                        if this.interval_held != Some(press) {
                            return false;
                        }
                        if let Some(p) = this.panes.get_mut(ix) {
                            p.step_interval(dir);
                        }
                        this.interval_repeated = true;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !go {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(110)).await;
            }
        })
        .detach();
    }

    /// Whether the player bar of pane `ix` shows. With several panes there
    /// is one bar, for the chosen pane, up while any pane shows controls.
    pub(crate) fn bar_visible(&self, ix: usize) -> bool {
        if self.panes.len() > 1 {
            self.controls_shown
                || [self.track_menu, self.speed_menu, self.fit_menu, self.book_menu, self.bar_more].contains(&Some(ix))
        } else {
            self.controls_visible(ix)
        }
    }

    /// The pointer has rested as long as the controls wait, so they go now.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn rest_pointer(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = Instant::now().checked_sub(controls_idle()) {
            self.pointer_moved_at = t;
        }
        cx.notify();
    }

    /// Lets go of the slider held, if one is. Returns whether one was.
    pub(crate) fn let_go_of_slider(&mut self) -> bool {
        let held = self.slider_held.take().is_some();
        if held {
            self.slider_let_go = Some(Instant::now());
        }
        held
    }

    /// Records pointer movement over pane `ix`.
    pub(crate) fn pointer_moved(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        let was = ix.map(|i| self.controls_visible(i)).unwrap_or(false);
        self.pointer_moved_at = Instant::now();
        // Over a pane, away from the layout button and its menu.
        // Not while a slider is dragged: the volume stays up when the pointer
        // strays off it.
        // Nor by a move of that drag handed over after the button came up.
        let dragging = self.slider_held.is_some() || self.slider_let_go.is_some_and(|at| at.elapsed() < DRAG_TAIL);
        if !dragging && (self.layout_open || self.stars_open.is_some() || self.vol_open.is_some()) {
            self.layout_open = false;
            self.stars_open = None;
            self.vol_open = None;
            self.star_hover = None;
            cx.notify();
        }
        if ix.is_some() {
            self.hover_pane = ix;
        }
        // The controls come up: the next frames bring their glass.
        if let Some(v) = ix.and_then(|i| self.panes.get(i)).and_then(|p| p.video.as_ref()) {
            v.want_glass(true);
        }
        if !was {
            cx.notify();
        }
    }

    /// From PiP: bring the main window forward on the library, ready to
    /// send a file to the focused PiP pane.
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
        self.lang_menu = false;
        let path = crate::dirs::lang_file(&self.db_path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, i18n::LANGS[i18n::current()].0);
        self.lang_system = false;
        cx.notify();
    }

    /// "Follow the system": forgets the chosen language and uses the
    /// system's, now and from then on.
    pub(crate) fn follow_system_language(&mut self, cx: &mut Context<Self>) {
        i18n::set(i18n::system_language());
        self.lang_menu = false;
        let _ = std::fs::remove_file(crate::dirs::lang_file(&self.db_path));
        self.lang_system = true;
        cx.notify();
    }

    pub(crate) fn go_browse(&mut self, picking_for: Option<usize>, cx: &mut Context<Self>) {
        // Leaving a split with empty panes: the next pick fills the first one.
        self.picking_for = picking_for
            .or_else(|| (self.split() > 1).then(|| self.panes.iter().position(|p| p.source.is_none())).flatten());
        if self.screen == Screen::Split {
            self.leave_player();
            // The selection moves to what the viewer showed last, when the
            // grid has it, so the library picks up where the viewer was.
            // Asked of the list, not of the grid's rows: a rescan while the
            // viewer was open moved the entries, and the rows are rebuilt
            // (revealing the selection) only when the grid draws again.
            let last = self.panes.get(self.focused).and_then(|p| p.current());
            if let Some(i) = last.filter(|i| self.shown.contains(i)) {
                self.select(i);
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
        self.screen = Screen::Split;
        // The time in the library does not count for a slideshow.
        for p in &mut self.panes {
            p.shown_at = std::time::Instant::now();
        }
        self.load_waiting_panes(cx);
        self.resume_videos();
        cx.notify();
    }
}

/// The window closed before the app quit (from the system, as on Windows):
/// where the videos are is given to the writer here, which the quit then
/// waits for.
impl Drop for Rosier {
    fn drop(&mut self) {
        self.save_video_places();
        self.save_session();
        self.forget_private_sources();
    }
}

impl Render for Rosier {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let light =
            theme::pinned_light().or(self.scheme_choice).unwrap_or_else(|| theme::system_light(window.appearance()));
        theme::set_light(self.screen != Screen::Split && light);
        #[cfg(feature = "devtools")]
        crate::optrace::frame(window, cx);
        // rosier draws its own title bar (see ui::decorations).
        let csd = ui::own_titlebar(window);
        self.titlebar_h = if csd { ui::TITLEBAR_H } else { 0.0 };
        if self.screen != Screen::Split {
            self.let_go_of_strip();
        }
        // The key or button let go over another window is not heard.
        if self.loupe.is_some()
            && (self.screen != Screen::Split || self.window_was_active && !window.is_window_active())
        {
            self.close_loupe(cx);
        }
        self.window_was_active = window.is_window_active();
        // The search box is drawn on the library only: a picture opened
        // while it had the keys (a drop, a click) would get none of them,
        // Esc and the arrows included, until a click.
        if self.screen != Screen::Browse && self.search.read(cx).is_focused(window) {
            window.focus(&self.focus, cx);
        }
        self.close_undrawn_menus(f32::from(window.viewport_size().width));
        if self.screen == Screen::Split {
            self.refresh_tones(cx);
        }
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
        let help = self.show_help.then(|| self.render_help(cx));
        let sponsor = self.show_sponsor.then(|| self.render_sponsor(cx));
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
        let root = div().id("rosier");
        #[cfg(feature = "devtools")]
        let root = root.child(crate::optrace::input_layer());
        root.track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_key_up(cx.listener(|this, ev: &gpui::KeyUpEvent, _, cx| {
                if ev.keystroke.key == "x" {
                    this.loupe_down(HeldBy::Key, cx);
                }
            }))
            .child(self.side_buttons(cx))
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
                let search = browse.then(|| self.search.clone().into_any_element());
                ui::titlebar(window, browse, search, cx.listener(|this, _, _, cx| this.toggle_help(cx)))
            }))
            // The overlays cover the body only: the title bar stays usable.
            .child(
                div()
                    .relative()
                    .flex_grow_1()
                    .min_h_0()
                    .child(body)
                    .children(alert)
                    .children(help)
                    .children(sponsor)
                    .children(confirm),
            )
            .children(ui::own_resize_edges(window).then(|| ui::resize_edges(window)).into_iter().flatten())
    }
}

/// How long after a slider is let go a move still counts as part of its
/// drag. Windows can hand over the last moves after the button came up.
const DRAG_TAIL: Duration = Duration::from_millis(150);

/// Whether item `id`, taken off Continue watching at a place kept in
/// `dropped`, still stands there at `at` (within a second, or on the same
/// page), so its place is not noted again. Moved on, it counts again and
/// the kept place is let go.
fn still_dropped(dropped: &mut HashMap<i64, f64>, id: Option<i64>, at: f64) -> bool {
    let Some(id) = id else { return false };
    let Some(&kept) = dropped.get(&id) else { return false };
    if (at - kept).abs() < 1.0 {
        return true;
    }
    dropped.remove(&id);
    false
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::probe_with_retry;

    #[test]
    fn a_failed_length_read_is_tried_once_more_after_a_pause() {
        let calls = Cell::new(0);
        let paused = Cell::new(false);
        let d = probe_with_retry(
            || {
                calls.set(calls.get() + 1);
                (calls.get() > 1).then_some(1.5)
            },
            || paused.set(true),
        );
        assert_eq!(d, Some(1.5));
        assert_eq!(calls.get(), 2);
        assert!(paused.get());
    }

    #[test]
    fn a_read_that_works_is_not_repeated_and_two_failures_give_up() {
        let calls = Cell::new(0);
        let d = probe_with_retry(
            || {
                calls.set(calls.get() + 1);
                Some(2.0)
            },
            || panic!("no pause after a read that worked"),
        );
        assert_eq!((d, calls.get()), (Some(2.0), 1));

        calls.set(0);
        let d = probe_with_retry(
            || {
                calls.set(calls.get() + 1);
                None
            },
            || {},
        );
        assert_eq!((d, calls.get()), (None, 2));
    }
}
