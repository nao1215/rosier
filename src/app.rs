//! The main view's state and everything the user can do to it. Drawing is
//! in the `ui_*` modules and key handling in `keys`; the rules for what the
//! library shows live in `library`, and pane behavior in `pane`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Context, FocusHandle, ListAlignment, ListOffset, ListState, PathPromptOptions, RenderImage, Window, div,
    prelude::*, px,
};

use crate::library::{Index, KindFilter, Library, Scope, SortBy};
use crate::media::{Entry, Kind};
use crate::pane::{Pane, PaneSource, Rng};
use crate::session::{PaneState, Session};
use crate::thumbcache::ThumbCache;
use crate::turbo::Bgra;
use crate::video::{Msg, Video};
use crate::{db, desktop, glass, grid, i18n, pip, session, theme, thumb, thumbpool, ui, watch};

/// How long the pointer rests on a video tile before it starts playing.
pub(crate) const TILE_PLAY_DELAY: Duration = Duration::from_millis(450);

/// A video playing muted in its library tile.
pub(crate) struct TilePlay {
    pub entry: usize,
    _video: Video,
    pub frame: Option<Arc<RenderImage>>,
}

/// How long a note such as "3 new" stays in the status bar.
const NOTE_SHOWN: Duration = Duration::from_secs(6);

/// How long a picture takes to fade into the next.
pub const FADE: Duration = Duration::from_millis(350);

/// Player controls fade out after this long without pointer movement.
pub const CONTROLS_IDLE: Duration = Duration::from_millis(2500);

pub(crate) fn to_render_image(b: Bgra) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(b.width, b.height, b.pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

/// A decoded picture for the renderer: one frame, or every frame of an
/// animation with its delay (gpui plays those by itself).
pub(crate) fn render_decoded(d: thumb::Decoded) -> Option<Arc<RenderImage>> {
    if d.frames.is_empty() {
        return to_render_image(d.image);
    }
    let frames = d
        .frames
        .into_iter()
        .map(|(b, delay)| {
            let buf = image::RgbaImage::from_raw(b.width, b.height, b.pixels)?;
            Some(image::Frame::from_parts(buf, 0, 0, image::Delay::from_saturating_duration(delay)))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Arc::new(RenderImage::new(frames)))
}

/// Puts `new` in `slot` and hands the image it replaces back to the renderer.
pub(crate) fn swap_image(slot: &mut Option<Arc<RenderImage>>, new: Arc<RenderImage>, cx: &mut gpui::App) {
    if let Some(old) = slot.replace(new) {
        cx.drop_image(old, None);
    }
}

/// For the screenshot tests (scripts/screens): keeps ROSIER_BUSY_FILE
/// saying "busy" or "idle", so a step can wait until rosier has settled.
#[cfg(feature = "devtools")]
pub fn report_busy(view: &gpui::Entity<Rosier>, cx: &mut gpui::App) {
    let Some(path) = std::env::var_os("ROSIER_BUSY_FILE").map(PathBuf::from) else { return };
    let view = view.downgrade();
    cx.spawn(async move |cx| {
        let mut last = None;
        // A file next to it ending in .quit asks rosier to close as if the
        // user had: a coverage build writes its counts only when the
        // process exits normally, not when the screenshot script kills it.
        let quit = path.with_extension("quit");
        loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            if quit.exists() {
                let _ = cx.update(|cx| cx.quit());
                return;
            }
            let Ok(reason) = view.read_with(cx, |r, _| r.busy_reason()) else { return };
            if last != Some(reason) {
                let _ = std::fs::write(&path, reason.map_or("idle".to_string(), |r| format!("busy: {r}")));
                last = Some(reason);
            }
        }
    })
    .detach();
}

/// Screenshot tests leave the backdrop out (ROSIER_NO_BACKDROP, devtools
/// builds): it is a small picture stretched over the window, and gpui
/// samples its edges together with whatever sits next to it in the texture
/// atlas, which depends on the order thumbnails arrived in, so it differs
/// slightly from run to run.
fn no_backdrop() -> bool {
    #[cfg(feature = "devtools")]
    {
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *OFF.get_or_init(|| std::env::var_os("ROSIER_NO_BACKDROP").is_some())
    }
    #[cfg(not(feature = "devtools"))]
    false
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
thread_local! {
    pub(crate) static DROPPED_IMAGES: std::cell::RefCell<Vec<gpui::ImageId>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn drop_images(images: Vec<Arc<RenderImage>>, cx: &mut gpui::App) {
    // During an event the active window is outside App's window map.
    // Wait until it is back so its atlas is freed along with the others.
    cx.defer(move |cx| {
        for image in images {
            #[cfg(test)]
            DROPPED_IMAGES.with_borrow_mut(|v| v.push(image.id));
            cx.drop_image(image, None);
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    /// First run: pick the folders.
    Onboarding,
    Browse,
    Split,
}

/// Where the chosen display language is kept: beside the library database.
pub fn lang_file(db_path: &std::path::Path) -> PathBuf {
    db_path.with_file_name("lang")
}

pub struct Rosier {
    #[cfg(test)]
    pub(crate) test_prefetch_completed: usize,
    #[cfg(test)]
    pub(crate) test_seek_requests: usize,
    #[cfg(test)]
    pub(crate) test_gates: HashMap<&'static str, async_channel::Receiver<()>>,
    pub(crate) db_path: PathBuf,
    pub(crate) lib: Library,
    /// True once the index has been read the first time.
    pub(crate) loaded: bool,
    /// True while the database is read or sources are rescanned.
    pub(crate) indexing: bool,
    /// Another rescan was asked for while one ran.
    rescan_again: bool,
    /// A rescan wrote changes to the database but left the library as it
    /// was, because another rescan was queued: that one must rebuild the
    /// library even when it finds nothing new on disk.
    index_stale: bool,
    /// Watches the sources for changes on disk.
    watch: Option<watch::Watch>,
    /// Folders picked during onboarding, not yet added.
    pub(crate) pending_sources: Vec<PathBuf>,
    pub(crate) sync_note: Option<String>,

    pub(crate) screen: Screen,
    // Browse.
    pub(crate) scope: Scope,
    pub(crate) kind: KindFilter,
    pub(crate) sort: SortBy,
    /// Target tile width in logical pixels (status bar slider).
    pub(crate) tile_size: f32,
    /// Entry indices the grid shows, in display order.
    pub(crate) shown: Vec<usize>,
    pub(crate) rows: grid::Layout,
    /// Set when `rows` must be rebuilt (filters, entries or columns changed).
    pub(crate) rows_dirty: bool,
    rows_cols: usize,
    pub(crate) list: ListState,
    pub(crate) selected: Option<usize>,
    /// Tile resize keeps this entry under the pointer: (entry, where in the
    /// tile the pointer was as a fraction of its height, pointer y in the list).
    resize_anchor: Option<(usize, f32, f32)>,
    /// Dragging the grid's scrollbar: where on the thumb it was grabbed.
    pub(crate) scroll_drag: Option<f32>,
    pub(crate) cols: usize,
    pub(crate) cell_w: f32,
    pub(crate) grid_h: f32,
    /// Whether the shortcut sheet (?) is open.
    pub(crate) show_help: bool,
    /// Whether the sponsor dialog is open.
    pub(crate) show_sponsor: bool,
    /// Whether the library sidebar is shown (Ctrl+B).
    pub(crate) sidebar_visible: bool,
    /// Dates taken are being read in the background.
    reading_taken: bool,
    /// Slideshow pictures cross-fade into the next one (a toggle in the
    /// controls).
    pub(crate) fade: bool,
    /// The info panel (I) is open in every pane showing a picture.
    pub(crate) show_info: bool,
    /// Book view per folder or book, as the user left it (a folder with no
    /// entry is shown one item at a time; a book with none, as a spread
    /// read right to left).
    pub(crate) layouts: HashMap<PathBuf, crate::book::Layout>,
    /// Pages of each book, once counted (for the tiles).
    pub(crate) book_pages: HashMap<PathBuf, usize>,
    counting_pages: bool,
    /// Pane whose book menu is open.
    pub(crate) book_menu: Option<usize>,
    /// Zooming or panning one pane does the same in the others showing a
    /// picture (Y, or the link in the toolbar), to compare them side by side.
    pub(crate) sync_view: bool,
    /// Split pane waiting for the user to pick something in the grid.
    pub(crate) picking_for: Option<usize>,

    pub(crate) thumbs: ThumbCache<Arc<RenderImage>>,
    pool: thumbpool::Pool,

    /// Onboarding: add rosier to the app menu when done.
    pub(crate) register_app: bool,
    /// Height of rosier's own title bar: 0 unless the desktop leaves window
    /// decorations to the app (GNOME on Wayland).
    pub(crate) titlebar_h: f32,
    /// The language list in the sidebar is open.
    pub(crate) lang_menu: bool,
    /// The main window, so PiP can bring it forward.
    pub(crate) main_window: Option<gpui::AnyWindowHandle>,
    /// The picture-in-picture window, if one is open.
    pub(crate) pip: Option<gpui::WindowHandle<pip::PipView>>,
    /// Pane under the pointer and when the pointer last moved; controls
    /// and the cursor hide after CONTROLS_IDLE without movement.
    pub(crate) hover_pane: Option<usize>,
    /// Touchpad scrolling not yet worth a whole wheel notch.
    pub(crate) wheel_rest: f32,
    /// Where the press that last closed a menu from outside went down.
    /// A press on the menu's own button closes it that way first; its
    /// click must not open it again.
    menu_closed_at: Option<gpui::Point<gpui::Pixels>>,
    pointer_moved_at: Instant,
    /// Whether controls were drawn in the last frame (for the idle timer).
    pub(crate) controls_shown: bool,
    /// Where the pointer is over the filmstrip (window x), for its
    /// magnification; None when it is elsewhere.
    pub(crate) strip_x: Option<f32>,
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
    /// The star under the pointer in the open row: the rating a click gives.
    pub(crate) star_hover: Option<u8>,
    /// The layout menu under the top bar's layout button is open.
    pub(crate) layout_open: bool,
    /// The slideshow interval button held down (pane, -1 or 1): repeats.
    pub(crate) interval_held: Option<(usize, i32, Instant)>,
    /// Whether the press of the interval's - or + held now (or last) has
    /// repeated: its click then adds nothing more.
    pub(crate) interval_repeated: bool,
    pub(crate) split: usize,
    /// Two panes side by side instead of stacked (stacked fits wide video better).
    pub(crate) split_side: bool,
    pub(crate) panes: Vec<Pane>,
    pub(crate) focused: usize,
    pub(crate) rng: Rng,

    /// Blurred image of the selection, behind the glass panels.
    pub(crate) ambient: Option<Arc<RenderImage>>,
    ambient_for: Option<usize>,
    /// The backdrop for `ambient_for` is being made.
    ambient_loading: bool,
    /// `ambient_for`'s thumbnail was not cached yet: try again when it is.
    ambient_missing: bool,

    /// The last session, waiting for the library to put the panes back.
    restore: Option<Session>,
    /// A dropped file outside the library: opened once its folder is read.
    open_when_found: Option<(PathBuf, usize)>,
    /// The command line's picture, decoding since startup (see `Early`).
    pub(crate) early: Option<crate::viewer::Early>,
    /// The session as last written, so it is written only when it changes.
    saved_session: String,
    ticks: u32,
    /// Video positions noted since the last save, by item id.
    watch_unsaved: HashMap<i64, db::Watch>,
    /// Videos whose watch profile changed since the last save.
    heat_unsaved: HashSet<i64>,
    /// The video tile under the pointer in the library, playing muted once
    /// the pointer has rested on it: its entry, the player, the newest frame.
    pub(crate) tile_play: Option<TilePlay>,
    /// The library tile under the pointer, if it is a video.
    pub(crate) tile_hovered: Option<usize>,
    /// Counts tile hovers, so a late start for a tile already left is dropped.
    tile_hover_seq: u64,
    /// The pane whose audio and subtitle menu is open.
    pub(crate) track_menu: Option<usize>,
    /// The pane whose speed menu is open.
    pub(crate) speed_menu: Option<usize>,
    /// The pane whose fit menu is open.
    pub(crate) fit_menu: Option<usize>,
    /// Whether video lengths are being read in the background.
    probing: bool,
    /// Videos whose length could not be read, not tried again this run.
    probe_failed: HashSet<i64>,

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
        let mut this = Self {
            #[cfg(test)]
            test_prefetch_completed: 0,
            #[cfg(test)]
            test_seek_requests: 0,
            #[cfg(test)]
            test_gates: HashMap::new(),
            db_path,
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
            tile_size: theme::TILE_DEFAULT,
            shown: Vec::new(),
            rows: grid::Layout::default(),
            rows_dirty: true,
            rows_cols: 0,
            // Overdraw doubles as prefetch: rows this far past the screen are
            // laid out, so their thumbnails are requested early.
            list: ListState::new(0, ListAlignment::Top, px(1600.0)),
            selected: None,
            resize_anchor: None,
            scroll_drag: None,
            cols: 1,
            cell_w: theme::TILE_DEFAULT,
            grid_h: 600.0,
            show_help: false,
            show_sponsor: false,
            sidebar_visible: true,
            fade: true,
            show_info: false,
            layouts: HashMap::new(),
            book_pages: HashMap::new(),
            counting_pages: false,
            book_menu: None,
            sync_view: false,
            reading_taken: false,
            picking_for: None,
            thumbs: ThumbCache::new(),
            pool,
            lang_menu: false,
            titlebar_h: 0.0,
            register_app: true,
            main_window: None,
            pip: None,
            hover_pane: None,
            wheel_rest: 0.0,
            menu_closed_at: None,
            pointer_moved_at: Instant::now(),
            controls_shown: false,
            strip_x: None,
            strip_shift: (0, 0, 0.0),
            strip_edge: (0, Instant::now(), Instant::now()),
            strip_slots: 1,
            stars_open: None,
            star_hover: None,
            layout_open: false,
            interval_held: None,
            interval_repeated: false,
            split: 1,
            split_side: false,
            panes: vec![Pane::empty()],
            focused: 0,
            rng: Rng::seeded(),
            ambient: None,
            ambient_for: None,
            ambient_loading: false,
            ambient_missing: false,
            restore: None,
            open_when_found: None,
            early,
            saved_session: String::new(),
            ticks: 0,
            watch_unsaved: HashMap::new(),
            heat_unsaved: HashSet::new(),
            tile_play: None,
            tile_hovered: None,
            tile_hover_seq: 0,
            track_menu: None,
            speed_menu: None,
            fit_menu: None,
            probing: false,
            probe_failed: HashSet::new(),
            focus: cx.focus_handle(),
        };
        if let Some(s) = Session::load(&session::file(&this.db_path), this.session()) {
            this.saved_session = s.to_text();
            this.apply_view(&s);
            this.restore = Some(s);
        }
        // A file on the command line (a double-click) opens in the viewer
        // once its folder is indexed, instead of the last session's panes.
        let file = initial
            .iter()
            .find(|p| p.is_file() && crate::media::kind_of(p).is_some())
            .map(|f| f.canonicalize().unwrap_or_else(|_| f.clone()));
        let mut folders: Vec<PathBuf> = initial.iter().filter(|p| p.is_dir()).cloned().collect();
        if let Some(f) = file {
            folders.extend(f.parent().map(PathBuf::from));
            this.restore = None;
            this.open_when_found = Some((f, 0));
        }
        this.load_library(folders, cx);
        this
    }

    /// What to remember of this run (see `session`).
    pub(crate) fn session(&self) -> Session {
        let panes = self
            .panes
            .iter()
            .map(|p| {
                Some(PaneState {
                    source: p.source.clone()?,
                    file: self.current_path(p),
                    shuffle: p.shuffle,
                    lock_view: p.lock_view,
                    fit: p.fit,
                    muted: p.muted,
                    interval: p.interval,
                    volume: p.volume,
                    speed: p.speed,
                })
            })
            .collect();
        Session {
            scope: self.scope.clone(),
            kind: self.kind,
            sort: self.sort,
            tile_size: self.tile_size,
            sidebar: self.sidebar_visible,
            fade: self.fade,
            sync_view: self.sync_view,
            split: self.split,
            split_side: self.split_side,
            in_player: self.screen == Screen::Split,
            focused: self.focused,
            panes,
        }
    }

    /// Writes the session when it changed since the last write.
    pub(crate) fn save_session(&mut self) {
        if !self.loaded || self.screen == Screen::Onboarding || self.restore.is_some() {
            return;
        }
        let text = self.session().to_text();
        if text != self.saved_session {
            let path = session::file(&self.db_path);
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if std::fs::write(path, &text).is_ok() {
                self.saved_session = text;
            }
        }
    }

    /// The library settings of a session; the panes wait for the library.
    fn apply_view(&mut self, s: &Session) {
        self.scope = s.scope.clone();
        self.kind = s.kind;
        self.sort = s.sort;
        self.tile_size = s.tile_size.clamp(theme::TILE_MIN, theme::TILE_MAX);
        self.sidebar_visible = s.sidebar;
        self.fade = s.fade;
        self.sync_view = s.sync_view;
        self.split = s.split;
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
        for (ix, state) in s.panes.into_iter().enumerate() {
            let (Some(state), Some(pane)) = (state, self.panes.get_mut(ix)) else { continue };
            let items = self.lib.items_for(&state.source);
            if items.is_empty() {
                continue;
            }
            let entries = &self.lib.entries;
            pane.pos = state.file.and_then(|f| items.iter().position(|&k| entries[k].path == f)).unwrap_or(0);
            pane.items = items;
            pane.source = Some(state.source);
            pane.shuffle = state.shuffle;
            pane.lock_view = state.lock_view;
            pane.fit = state.fit;
            pane.muted = state.muted;
            pane.interval = state.interval;
            pane.volume = state.volume;
            pane.speed = state.speed;
            // What was playing comes back paused: a video starting by itself
            // on launch is a surprise.
            pane.paused = true;
        }
        if s.in_player && self.panes.iter().any(|p| p.source.is_some()) {
            self.screen = Screen::Split;
            self.load_waiting_panes(cx);
        }
        self.set_focus(self.focused);
    }

    /// Loads what panes restored from the last session show, the first time
    /// the player is on screen.
    fn load_waiting_panes(&mut self, cx: &mut Context<Self>) {
        for ix in 0..self.panes.len() {
            let p = &self.panes[ix];
            if p.frame.is_none() && p.video.is_none() && p.error.is_none() && p.current().is_some() {
                self.load_current(ix, cx);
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

    pub(crate) fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks.is_multiple_of(5) {
            self.save_session();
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
            self.hover_tile(None, 0, cx);
        }
        let now = now_secs();
        for p in &mut self.panes {
            if let Some(v) = &p.video {
                if !p.paused {
                    v.keep_playing();
                }
                let (pos, dur, vol) = v.status();
                // Playback since the last tick counts toward the profile;
                // a jump (a seek) does not.
                let last = p.time.0;
                if (0.0..2.0).contains(&(pos - last))
                    && pos > last
                    && let Some(i) = p.current()
                    && let Some(id) = self.lib.add_watched(i, last, dur, pos - last)
                {
                    self.heat_unsaved.insert(id);
                }
                p.time = (pos, dur);
                let tracks = v.tracks();
                if tracks != p.tracks {
                    p.tracks = tracks;
                }
                if p.chapters.is_empty() {
                    p.chapters = v.chapters();
                }
                p.volume = vol;
                changed = true;
                // A just-started video reads 0 until it reaches its resume
                // point; that must not wipe the point.
                if pos > 0.5
                    && let Some(i) = p.current()
                    && let Some((id, w)) = self.lib.record(i, pos, dur, now)
                {
                    self.watch_unsaved.insert(id, w);
                }
            }
        }
        if self.ticks.is_multiple_of(25) {
            self.save_watch(cx);
        }
        let due: Vec<usize> = (0..self.panes.len()).filter(|&i| self.panes[i].slide_due()).collect();
        for i in due {
            self.panes[i].auto_step_next = true;
            self.advance(i, 1, cx);
        }
        if self.controls_shown && self.pointer_moved_at.elapsed() >= CONTROLS_IDLE {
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
                let Some(p) = this.panes.get_mut(ix) else { return };
                if p.generation != generation {
                    return;
                }
                p.preview_busy = false;
                if let Some(image) = grabbed.ok().and_then(to_render_image)
                    && let Some((_, old)) = p.preview.replace((key, image))
                {
                    cx.drop_image(old, None);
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
    pub(crate) fn hover_tile(&mut self, i: Option<usize>, side_px: u32, cx: &mut Context<Self>) {
        self.tile_hover_seq += 1;
        if let Some(old) = self.tile_play.take()
            && let Some(f) = old.frame
        {
            cx.drop_image(f, None);
            cx.notify();
        }
        let i = i.filter(|&i| self.lib.entries.get(i).is_some_and(|e| e.kind == Kind::Video));
        self.tile_hovered = i;
        let Some(i) = i else { return };
        let seq = self.tile_hover_seq;
        let path = self.lib.entries[i].path.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TILE_PLAY_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.tile_hover_seq == seq
                    && this.screen == Screen::Browse
                    && this.lib.path(i) == Some(path.as_path())
                {
                    this.start_tile_play(i, side_px, cx);
                }
            });
        })
        .detach();
    }

    fn start_tile_play(&mut self, i: usize, side_px: u32, cx: &mut Context<Self>) {
        let path = self.lib.entries[i].path.clone();
        // From where the tile's still was taken, so the picture moves on.
        let start = self.lib.duration(i).map_or(0.0, |d| d * 0.1);
        let Ok((video, rx)) = Video::start(&path, true, true, 0.0, 1.0, start) else { return };
        video.set_target(side_px.max(2), side_px.max(2));
        let seq = self.tile_hover_seq;
        self.tile_play = Some(TilePlay { entry: i, _video: video, frame: None });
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

    /// What the screenshot tests are waiting for, if anything.
    #[cfg(feature = "devtools")]
    pub(crate) fn busy_reason(&self) -> Option<&'static str> {
        let waiting_pane = self.panes.iter().any(|p| p.current().is_some() && p.frame.is_none() && p.error.is_none());
        // The selected tile is on show with its thumbnail, but not yet its
        // backdrop (a selection the filters hide gets none).
        let backdrop = !no_backdrop()
            && self.selected.is_some_and(|i| {
                self.screen == Screen::Browse
                    && self.ambient_for != Some(i)
                    && !self.thumbs.failed(i)
                    && self.shown.contains(&i)
            });
        [
            (self.indexing, "indexing"),
            (self.probing, "video lengths"),
            (self.reading_taken, "dates taken"),
            (self.counting_pages, "book pages"),
            (self.ambient_loading || backdrop, "backdrop"),
            (self.thumbs.pending > 0, "thumbnails"),
            (waiting_pane, "pane picture"),
            (self.panes.iter().any(|p| p.detail_busy || p.full_res_loading.is_some()), "full resolution"),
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

    /// Writes the video positions noted since the last save.
    pub(crate) fn save_watch(&mut self, cx: &mut Context<Self>) {
        if self.watch_unsaved.is_empty() && self.heat_unsaved.is_empty() {
            return;
        }
        let batch = std::mem::take(&mut self.watch_unsaved);
        let heat: Vec<(i64, Vec<f32>)> = std::mem::take(&mut self.heat_unsaved)
            .into_iter()
            .filter_map(|id| Some((id, self.lib.heat.get(&id)?.clone())))
            .collect();
        let path = self.db_path.clone();
        cx.background_executor()
            .spawn(async move {
                if let Ok(conn) = db::open(&path) {
                    for (id, w) in batch {
                        let _ = db::set_position(&conn, id, &w);
                    }
                    for (id, bins) in heat {
                        let _ = db::set_heat(&conn, id, &bins);
                    }
                }
            })
            .detach();
        if self.scope == Scope::Continue {
            self.recompute_shown();
        }
    }

    /// Reads, in the background, the length of every video that does not
    /// have one yet, for the tiles.
    fn probe_durations(&mut self, cx: &mut Context<Self>) {
        if self.probing {
            return;
        }
        let todo: Vec<Entry> =
            self.lib.without_duration().into_iter().filter(|e| !self.probe_failed.contains(&e.id)).collect();
        if todo.is_empty() {
            return;
        }
        self.probing = true;
        let path = self.db_path.clone();
        let (tx, rx) = async_channel::unbounded::<(i64, Option<f64>)>();
        cx.background_executor()
            .spawn(async move {
                // libmpv is loaded only once there are videos to measure,
                // and here: loading it takes the main thread tens of ms.
                if !crate::mpv::can_load() {
                    return;
                }
                let conn = db::open(&path).ok();
                for e in todo {
                    let d = crate::mpv::probe_duration(&e.path).ok();
                    if let (Some(c), Some(d)) = (&conn, d) {
                        let _ = db::set_duration(c, e.id, d);
                    }
                    if tx.send((e.id, d)).await.is_err() {
                        return;
                    }
                }
            })
            .detach();
        cx.spawn(async move |this, cx| {
            while let Ok((id, d)) = rx.recv().await {
                let alive = this
                    .update(cx, |this, cx| {
                        match d {
                            Some(d) => this.lib.set_duration(id, d),
                            None => _ = this.probe_failed.insert(id),
                        }
                        cx.notify();
                    })
                    .is_ok();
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
            for batch in todo.chunks(256).map(<[Entry]>::to_vec) {
                let path = path.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        let dates: Vec<(i64, i64)> =
                            batch.iter().map(|e| (e.id, crate::exif::taken(&e.path).unwrap_or(0))).collect();
                        if let Ok(conn) = db::open(&path) {
                            let _ = conn.execute_batch("BEGIN");
                            for &(id, at) in &dates {
                                let _ = db::set_taken(&conn, id, at);
                            }
                            let _ = conn.execute_batch("COMMIT");
                        }
                        dates
                    })
                    .await;
                let alive = this
                    .update(cx, |this, cx| {
                        this.lib.taken.extend(read);
                        if this.sort == SortBy::Taken {
                            this.recompute_shown();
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
                // Files that arrived while reading get their turn.
                this.read_taken(cx);
            });
        })
        .detach();
    }

    /// Counts the pages of books the tiles do not know yet, in the
    /// background (only each archive's directory is read).
    fn count_pages(&mut self, cx: &mut Context<Self>) {
        if self.counting_pages {
            return;
        }
        let todo: Vec<PathBuf> = self
            .lib
            .entries
            .iter()
            .filter(|e| e.kind == Kind::Book && !self.book_pages.contains_key(&e.path))
            .map(|e| e.path.clone())
            .collect();
        if todo.is_empty() {
            return;
        }
        self.counting_pages = true;
        cx.spawn(async move |this, cx| {
            let counted = cx
                .background_executor()
                .spawn(async move {
                    todo.into_iter()
                        .map(|p| {
                            let n = crate::book::pages(&p).map_or(0, |v| v.len());
                            (p, n)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.book_pages.extend(counted);
                this.counting_pages = false;
                // Books that arrived while counting get their turn.
                this.count_pages(cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ---- Library -------------------------------------------------------

    /// Registers `add` as sources, shows the indexed files right away, then
    /// rescans every source in the background.
    fn load_library(&mut self, add: Vec<PathBuf>, cx: &mut Context<Self>) {
        let db_path = self.db_path.clone();
        // The file waiting to open goes in first, so it shows without
        // waiting for the scan of its folder.
        let file = self.open_when_found.as_ref().map(|(f, _)| f.clone());
        self.indexing = true;
        // A picture waiting to open shows before the rest of the library is
        // read: in a library of a few hundred thousand files that read takes
        // longer than the picture's decode and the window together.
        let (first_tx, first_rx) = async_channel::bounded(1);
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                let conn = db::open(&db_path)?;
                for p in &add {
                    db::add_source(&conn, p)?;
                }
                if let Some(f) = &file {
                    db::add_file(&conn, f)?;
                    if let Some(e) = db::visible_item(&conn, f)?.filter(|e| e.kind == Kind::Image) {
                        let sources = db::sources(&conn)?;
                        let index = Index::build(&sources, vec![e]);
                        let _ = first_tx.send((sources, index, db::favorites(&conn)?, db::excluded(&conn)?)).await;
                    }
                }
                drop(first_tx);
                let sources = db::sources(&conn)?;
                let index = Index::build(&sources, db::visible_items(&conn)?);
                let watch = (db::watch(&conn)?, db::heat(&conn)?, db::ratings(&conn)?, db::taken(&conn)?);
                let layouts = db::layouts(&conn)?;
                Ok::<_, anyhow::Error>((sources, index, db::favorites(&conn)?, db::excluded(&conn)?, (watch, layouts)))
            });
            // Closed without a message when there is no such picture.
            if let Ok((sources, index, favs, excluded)) = first_rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if this.open_when_found.is_some() {
                        this.replace_library(|lib| lib.replace(sources, index, favs, excluded), cx);
                    }
                });
            }
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                let first = !std::mem::replace(&mut this.loaded, true);
                this.indexing = false;
                match read {
                    Ok((sources, index, favs, excluded, (watch, layouts))) => {
                        this.layouts =
                            layouts.into_iter().map(|(p, b)| (p, crate::book::Layout::from_bits(b))).collect();
                        if first && sources.is_empty() {
                            this.screen = Screen::Onboarding;
                            this.restore = None;
                        }
                        this.replace_library(
                            |lib| {
                                lib.replace(sources, index, favs, excluded);
                                (lib.watch, lib.heat, lib.ratings, lib.taken) = watch;
                            },
                            cx,
                        );
                        this.restore_panes(cx);
                        this.watch_sources(cx);
                        this.rescan(cx);
                    }
                    Err(e) => {
                        this.sync_note = Some(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Shows `note` in the status bar for a few seconds.
    fn flash_note(&mut self, note: String, cx: &mut Context<Self>) {
        self.sync_note = Some(note.clone());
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

    /// Rescans every source in the background and refreshes the library if
    /// anything changed on disk. A request while a scan runs queues one more.
    pub(crate) fn rescan(&mut self, cx: &mut Context<Self>) {
        if self.indexing {
            self.rescan_again = true;
            return;
        }
        self.indexing = true;
        let (db_path, sources, stale) = (self.db_path.clone(), self.lib.sources.clone(), self.index_stale);
        let watch_ready = self.watch.as_ref().map(watch::Watch::ready);
        cx.spawn(async move |this, cx| {
            // A change made while the folders were still being registered
            // would be missed if the scan had already passed it.
            if let Some(ready) = watch_ready {
                let _ = ready.recv().await;
            }
            let synced = cx
                .background_executor()
                .spawn(async move {
                    let mut conn = db::open(&db_path)?;
                    let mut total = db::SyncStats::default();
                    for src in &sources {
                        let s = db::sync_source(&mut conn, src)?;
                        total.added += s.added;
                        total.changed += s.changed;
                        total.missing += s.missing;
                    }
                    let index = if total.is_empty() && !stale {
                        None
                    } else {
                        Some(Index::build(&sources, db::visible_items(&conn)?))
                    };
                    Ok::<_, anyhow::Error>((total, index))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.indexing = false;
                match synced {
                    Ok((total, index)) => {
                        if total.added + total.missing > 0 {
                            let note = i18n::tf(
                                "status.rescan",
                                &[("added", total.added.to_string()), ("gone", total.missing.to_string())],
                            );
                            this.flash_note(note, cx);
                        }
                        // The sources may have changed while this ran; the
                        // queued rescan then reads them again.
                        if let Some(index) = index {
                            if this.rescan_again {
                                this.index_stale = true;
                            } else {
                                this.index_stale = false;
                                this.replace_library(|lib| lib.set_index(index), cx);
                            }
                        }
                    }
                    Err(e) => this.sync_note = Some(i18n::tf("status.rescan_error", &[("error", format!("{e:#}"))])),
                }
                if std::mem::take(&mut this.rescan_again) {
                    this.rescan(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Watches the source folders, rescanning when files appear, change or
    /// go away (pictures from an image generator show up as they are saved).
    fn watch_sources(&mut self, cx: &mut Context<Self>) {
        let dirs: Vec<PathBuf> = self.lib.sources.iter().map(|s| s.path.clone()).collect();
        if self.watch.as_ref().is_some_and(|w| w.dirs() == dirs.as_slice()) {
            return;
        }
        self.watch = None;
        if dirs.is_empty() {
            return;
        }
        let (watch, changed) = watch::Watch::start(dirs);
        self.watch = Some(watch);
        cx.spawn(async move |this, cx| {
            while changed.recv().await.is_ok() {
                if this.update(cx, |this, cx| this.rescan(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Applies `update` to the library. The selection and the panes keep
    /// pointing at the same files.
    pub(crate) fn replace_library(&mut self, update: impl FnOnce(&mut Library), cx: &mut Context<Self>) {
        self.hover_tile(None, 0, cx);
        let old_current: Vec<Option<PathBuf>> = self.panes.iter().map(|p| self.current_path(p)).collect();
        let old_items: Vec<Option<Vec<PathBuf>>> = self
            .panes
            .iter()
            .map(|p| p.listed.then(|| p.items.iter().filter_map(|&k| self.lib.path(k)).map(PathBuf::from).collect()))
            .collect();
        let old_selected = self.selected.and_then(|i| self.lib.path(i)).map(PathBuf::from);
        let old = self.lib.entries.clone();
        update(&mut self.lib);
        // Thumbnails follow their files to their new places; a file that
        // changed on disk gets a new one.
        let lib = &self.lib;
        drop_images(
            self.thumbs.remap(|i| {
                let e = &old[i];
                let k = lib.find(&e.path)?;
                let n = &lib.entries[k];
                (n.size == e.size && n.mtime == e.mtime).then_some(k)
            }),
            cx,
        );
        self.selected = old_selected.and_then(|p| self.lib.find(&p));
        let found = self.open_when_found.as_ref().and_then(|(f, ix)| Some((self.lib.find(f)?, *ix)));
        for (ix, (current, kept)) in old_current.into_iter().zip(old_items).enumerate() {
            let shown = self.panes[ix].shown.and_then(|i| old.get(i)).map(|e| e.path.clone());
            drop_images(self.panes[ix].clear_ready(), cx);
            let moved = self.refresh_pane_items(ix, current, kept);
            let p = &mut self.panes[ix];
            p.shown = shown.and_then(|path| self.lib.find(&path));
            // The file shown went: show what took its place. Otherwise the
            // pictures decoded ahead were dropped with the old list; the
            // next one is decoded again.
            if moved {
                p.shown = None;
                self.load_current(ix, cx);
            } else if p.shown.is_some() {
                self.prefetch(ix, cx);
            }
        }
        self.recompute_shown();
        self.probe_durations(cx);
        self.read_taken(cx);
        self.count_pages(cx);
        if let Some((i, ix)) = found {
            self.open_when_found = None;
            self.play_file(ix.min(self.panes.len() - 1), i, cx);
        }
        cx.notify();
    }

    /// Files or folders dropped on the window, or on pane `pane`. A folder
    /// is shown in the library (added first if it is new); a picture or
    /// video plays, in `pane` or the focused one, its folder added first
    /// when it is not in the library yet.
    pub(crate) fn dropped(&mut self, paths: &[PathBuf], pane: Option<usize>, cx: &mut Context<Self>) {
        // Sources and files are kept by their canonical path (/private/var
        // on macOS, \\?\C:\ on Windows), so dropped ones are looked up the
        // same way. The onboarding list shows them as the user dropped them.
        let paths: Vec<PathBuf> = if self.screen == Screen::Onboarding {
            paths.to_vec()
        } else {
            paths.iter().map(|p| p.canonicalize().unwrap_or_else(|_| p.clone())).collect()
        };
        let dirs: Vec<PathBuf> = paths.iter().filter(|p| p.is_dir()).cloned().collect();
        let file = paths.iter().find(|p| p.is_file() && crate::media::kind_of(p).is_some());
        let covered = |p: &std::path::Path| self.lib.sources.iter().any(|s| p.starts_with(&s.path));
        let mut add: Vec<PathBuf> = dirs.iter().filter(|d| !covered(d)).cloned().collect();
        if self.screen == Screen::Onboarding {
            add.extend(file.and_then(|f| f.parent()).map(PathBuf::from));
            self.folders_picked(add, cx);
            return;
        }
        if let Some(f) = file {
            let ix = pane.unwrap_or(self.focused);
            match self.lib.find(f) {
                Some(i) => self.play_file(ix, i, cx),
                None => {
                    if let Some(dir) = f.parent().filter(|d| !covered(d)) {
                        add.push(dir.to_path_buf());
                    }
                    self.open_when_found = Some((f.clone(), ix));
                }
            }
        } else if let Some(dir) = dirs.first() {
            self.screen = Screen::Browse;
            self.picking_for = pane;
            self.set_scope(Scope::Folder(dir.clone()), cx);
        }
        if !add.is_empty() {
            self.load_library(add, cx);
        }
        cx.notify();
    }

    fn current_path(&self, p: &Pane) -> Option<PathBuf> {
        p.current().and_then(|i| self.lib.path(i)).map(PathBuf::from)
    }

    /// Recomputes which files the grid shows from scope, kind and sort.
    pub(crate) fn recompute_shown(&mut self) {
        self.shown = self.lib.shown(&self.scope, self.kind, self.sort);
        self.rows_dirty = true;
    }

    pub(crate) fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.scope != scope {
            self.scope = scope;
            self.recompute_shown();
            self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.0) });
            self.selected = None;
        }
        cx.notify();
    }

    /// Rebuilds grid rows when filters, entries or the column count changed.
    pub(crate) fn ensure_rows(&mut self) {
        if !self.rows_dirty && self.rows_cols == self.cols {
            return;
        }
        self.rows = grid::build(&self.lib.entries, &self.shown, self.cols);
        self.rows_cols = self.cols;
        self.rows_dirty = false;
        self.list.reset(self.rows.rows.len());
        match self.selected {
            Some(i) if self.rows.contains(i) => self.reveal(i),
            _ => self.selected = self.rows.order.first().copied(),
        }
        if let Some((entry, frac, py)) = self.resize_anchor.take()
            && let Some(row) = self.rows.row_of(entry)
        {
            let h = self.cell_w.max(1.0);
            let (item_ix, offset) = grid::row_offset(row as f32 * h + frac * h - py, h);
            self.list.scroll_to(ListOffset { item_ix, offset_in_item: px(offset) });
        }
    }

    /// How far down the grid list is scrolled, in pixels.
    pub(crate) fn scroll_top(&self) -> f32 {
        let top = self.list.logical_scroll_top();
        top.item_ix as f32 * self.cell_w.max(1.0) + f32::from(top.offset_in_item)
    }

    /// The entry at (x, y) in the grid list's coordinates, with where in its
    /// tile the point falls (fraction of the row height) and y itself.
    fn anchor_at(&self, x: f32, y: f32) -> Option<(usize, f32, f32)> {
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
    pub(crate) fn set_rating(&mut self, i: usize, stars: u8, cx: &mut Context<Self>) {
        let Some((id, stars)) = self.lib.set_rating(i, stars) else { return };
        if self.scope == Scope::Rated {
            self.recompute_shown();
        }
        let path = self.db_path.clone();
        cx.background_executor()
            .spawn(async move {
                if let Ok(conn) = db::open(&path) {
                    let _ = db::set_rating(&conn, id, stars);
                }
            })
            .detach();
        cx.notify();
    }

    pub(crate) fn toggle_favorite(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some((id, on)) = self.lib.toggle_favorite(i) else { return };
        if self.scope == Scope::Favorites {
            self.recompute_shown();
        }
        for ix in 0..self.panes.len() {
            if self.panes[ix].source == Some(PaneSource::Favorites) {
                let cur = self.current_path(&self.panes[ix]);
                if self.refresh_pane_items(ix, cur, None) {
                    self.panes[ix].shown = None;
                    self.load_current(ix, cx);
                }
            }
        }
        let path = self.db_path.clone();
        cx.background_executor()
            .spawn(async move {
                if let Ok(conn) = db::open(&path) {
                    let _ = db::set_favorite(&conn, id, on);
                }
            })
            .detach();
        cx.notify();
    }

    // ---- Thumbnails ----------------------------------------------------

    /// Switches thumbnail resolution (after a tile resize or a move to a screen
    /// with another scale factor) and drops the ones made at the old size.
    pub(crate) fn set_thumb_side(&mut self, side: u32, cx: &mut Context<Self>) {
        drop_images(self.thumbs.set_side(side), cx);
    }

    /// Refreshes the ambient backdrop when the selection moves.
    pub(crate) fn update_ambient(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.selected else { return };
        if self.ambient_for == Some(i) || self.ambient_loading || no_backdrop() {
            return;
        }
        self.ambient_for = Some(i);
        self.ambient_loading = true;
        self.ambient_missing = false;
        let Some(entry) = self.lib.entries.get(i).cloned() else { return };
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { thumb::cached(&entry, thumb::SQUARE_PX).map(|b| glass::ambient(&b)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.ambient_loading = false;
                // The selection moved on meanwhile: make the one for it.
                if this.selected != Some(i) {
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
                        if let Some(old) = this.ambient.take() {
                            cx.drop_image(old, None);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Hands this frame's wanted tiles to the workers, replacing older work.
    pub(crate) fn flush_wanted(&mut self) {
        self.pool.set_wanted(self.thumbs.jobs(&self.lib.entries));
    }

    fn on_thumb(&mut self, d: thumbpool::Done, cx: &mut Context<Self>) {
        // An image the renderer cannot take counts as unreadable.
        let image = d.image.and_then(to_render_image);
        let (used, evicted) = self.thumbs.finish(d.i, d.side, d.epoch, image);
        drop_images(evicted, cx);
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

    fn reveal(&mut self, i: usize) {
        if let Some(row) = self.rows.row_of(i) {
            if row < self.list.logical_scroll_top().item_ix {
                self.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.0) });
            } else {
                self.list.scroll_to_reveal_item(row);
            }
        }
    }

    pub(crate) fn step_selection(&mut self, delta: isize) {
        let n = self.rows.order.len();
        if n == 0 {
            return;
        }
        let pos = self.selected.and_then(|i| self.rows.position(i)).unwrap_or(0);
        let next = (pos as isize + delta).clamp(0, n as isize - 1) as usize;
        self.select(self.rows.order[next]);
    }

    pub(crate) fn vertical_selection(&mut self, rows: isize) {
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
    fn refresh_pane_items(&mut self, ix: usize, current: Option<PathBuf>, kept: Option<Vec<PathBuf>>) -> bool {
        let Some(source) = self.panes[ix].source.clone() else { return false };
        let items = match kept {
            Some(paths) if self.panes[ix].listed => paths.iter().filter_map(|p| self.lib.find(p)).collect(),
            _ => self.lib.items_for(&source),
        };
        let found = current.as_ref().and_then(|p| items.iter().position(|&k| self.lib.entries[k].path == *p));
        let pane = &mut self.panes[ix];
        let pos = found.unwrap_or(pane.pos).min(items.len().saturating_sub(1));
        pane.items = items;
        // An open book's entry moved with it, or went.
        if pane.book.is_some() {
            match found {
                Some(_) => pane.book.as_mut().unwrap().0 = pane.items[pos],
                None => pane.book = None,
            }
        }
        if found.is_some() {
            pane.pos = pos;
            pane.upcoming_reset();
            false
        } else {
            pane.jump(pos);
            current.is_some()
        }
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
        // next picture is the next tile. Otherwise the picture's folder.
        let from_grid = !from_outside
            && self.screen == Screen::Browse
            && !matches!(source, PaneSource::Favorites)
            && self.shown.contains(&i);
        let items = if from_grid { self.shown.clone() } else { self.lib.items_for(&source) };
        let pos = items.iter().position(|&k| k == i).unwrap_or(0);
        // The folder's remembered book view, if it has one; else the pane
        // keeps the one it reads in.
        let remembered = self.lib.path(i).and_then(|p| p.parent()).and_then(|d| self.layouts.get(d)).copied();
        let pane = &mut self.panes[ix];
        if remembered.is_some() {
            pane.folder_layout = remembered;
        }
        pane.source = Some(source);
        pane.items = items;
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

    /// A menu's button: opens the menu `slot` names for pane `ix`, or
    /// closes it (also when this very press already closed it).
    pub(crate) fn toggle_menu(
        &mut self,
        ev: &gpui::ClickEvent,
        ix: usize,
        slot: fn(&mut Self) -> &mut Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let closed = self.click_closed_a_menu(ev);
        let open = slot(self);
        *open = if *open == Some(ix) || closed { None } else { Some(ix) };
        cx.notify();
    }

    /// A menu closed by a press outside it notes where the press went down.
    pub(crate) fn menu_closed_by(&mut self, ev: &gpui::MouseDownEvent) {
        self.menu_closed_at = Some(ev.position);
    }

    /// Whether `ev`, a click on a menu's button, is the press that just
    /// closed that menu: the click then leaves it closed.
    pub(crate) fn click_closed_a_menu(&mut self, ev: &gpui::ClickEvent) -> bool {
        let closed = self.menu_closed_at.take();
        matches!(ev, gpui::ClickEvent::Mouse(m) if Some(m.down.position) == closed)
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

    /// Reads the Exif lines for what pane `ix` shows, in the background.
    pub(crate) fn read_info(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(i) = self.panes.get(ix).and_then(|p| p.current()) else { return };
        if self.panes[ix].info.as_ref().is_some_and(|(at, _)| *at == i) {
            return;
        }
        let Some(e) = self.lib.entries.get(i).filter(|e| e.kind == Kind::Image) else { return };
        let path = e.path.clone();
        cx.spawn(async move |this, cx| {
            let info = cx.background_executor().spawn(async move { crate::exif::info(&path) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this.panes.get_mut(ix).filter(|p| p.current() == Some(i)) {
                    p.info = Some((i, info));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A message from pane `ix`'s video. Returns whether to keep listening.
    pub(crate) fn on_video(&mut self, ix: usize, generation: u64, msg: Msg, cx: &mut Context<Self>) -> bool {
        let Some(pane) = self.panes.get_mut(ix).filter(|p| p.generation == generation) else { return false };
        match msg {
            Msg::Frame {
                image: b,
                strip: s,
                #[cfg(feature = "devtools")]
                epoch,
            } => {
                if let Some(image) = to_render_image(b) {
                    swap_image(&mut pane.frame, image, cx);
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
                if let Some(i) = pane.current()
                    && let Some(d) = self.lib.duration(i)
                    && let Some((id, w)) = self.lib.record(i, d, d, now_secs())
                {
                    self.watch_unsaved.insert(id, w);
                }
                self.advance(ix, 1, cx);
                false
            }
            Msg::Failed => {
                pane.error = Some(i18n::t("pane.error").into());
                cx.notify();
                false
            }
        }
    }

    pub(crate) fn set_split(&mut self, n: usize, cx: &mut Context<Self>) {
        self.split = n;
        for slot in [
            &mut self.fit_menu,
            &mut self.book_menu,
            &mut self.speed_menu,
            &mut self.track_menu,
            &mut self.stars_open,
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
            self.panes.push(Pane::empty());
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
    pub(crate) fn set_focus(&mut self, i: usize) {
        self.focused = i;
    }

    /// The speaker button or M: mutes pane `ix`, or lets it be heard again.
    pub(crate) fn toggle_mute(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        p.muted = !p.muted;
        if let Some(v) = &p.video {
            v.set_muted(p.muted);
        }
        cx.notify();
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
        let me = cx.entity();
        cx.defer(move |app| {
            if let Some(handle) = pip::open(me.clone(), app) {
                me.update(app, |this, cx| {
                    this.pip = Some(handle);
                    this.resume_videos();
                    cx.notify();
                });
            }
        });
    }

    /// Whether pane `ix` shows its controls: the pointer is over it and has
    /// moved recently, or the user is dragging.
    pub(crate) fn controls_visible(&self, ix: usize) -> bool {
        // An open menu keeps its controls up.
        [self.track_menu, self.speed_menu, self.fit_menu, self.book_menu, self.stars_open].contains(&Some(ix))
            // The pointer resting on the filmstrip (it may be scrolling it).
            || self.strip_x.is_some() && self.hover_pane == Some(ix)
            || self.hover_pane == Some(ix)
                && (self.pointer_moved_at.elapsed() < CONTROLS_IDLE
                    || self.panes.get(ix).is_some_and(|p| p.drag.is_some()))
    }

    /// The filmstrip's scroll for pane `ix`, in pictures: kept while its
    /// picture stays.
    pub(crate) fn strip_shift(&self, ix: usize) -> f32 {
        let (pane, pos, shift) = self.strip_shift;
        if pane == ix && self.panes.get(ix).is_some_and(|p| p.pos == pos) { shift } else { 0.0 }
    }

    /// The pointer rests on an end of the filmstrip (`edge` -1 or 1), or on
    /// neither (0).
    pub(crate) fn rest_on_strip_edge(&mut self, edge: i8) {
        if self.strip_edge.0 != edge {
            let now = Instant::now();
            self.strip_edge = (edge, now, now);
        }
    }

    /// Moves pane `ix`'s filmstrip on while the pointer rests on one of its
    /// ends: smoothly, a frame at a time, slow at first and faster the longer
    /// it rests, up to the ends of the folder. True while it is moving.
    pub(crate) fn tick_strip(&mut self, ix: usize) -> bool {
        let (edge, since, last) = self.strip_edge;
        let Some(p) = self.panes.get(ix) else { return false };
        if edge == 0 || self.strip_x.is_none() {
            return false;
        }
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        let held = now.duration_since(since).as_secs_f32();
        // Pictures a second: 2 at first, then faster and faster (the gain
        // itself grows), at most 24.
        let speed = (2.0 + 4.0 * held + 3.0 * held * held).min(24.0);
        // Kept where the strip can show it, so going back moves at once.
        let shift = self.strip_shift(ix) + edge as f32 * speed * dt;
        let (centre, _, _) = crate::ui_controls::strip_window(p.pos, p.items.len(), self.strip_slots, shift);
        self.strip_shift = (ix, p.pos, centre - p.pos as f32);
        self.strip_edge.2 = now;
        true
    }

    /// Forgets the pointer over the filmstrip, for when the strip is no
    /// longer drawn: it stops sliding and the controls can hide.
    pub(crate) fn let_go_of_strip(&mut self) {
        self.strip_x = None;
        self.strip_edge.0 = 0;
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
            self.controls_shown || [self.track_menu, self.speed_menu, self.fit_menu, self.book_menu].contains(&Some(ix))
        } else {
            self.controls_visible(ix)
        }
    }

    /// Records pointer movement over pane `ix`.
    pub(crate) fn pointer_moved(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        let was = ix.map(|i| self.controls_visible(i)).unwrap_or(false);
        self.pointer_moved_at = Instant::now();
        // Over a pane, away from the layout button and its menu.
        if self.layout_open || self.stars_open.is_some() {
            self.layout_open = false;
            self.stars_open = None;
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
        self.screen = Screen::Browse;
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
        let path = lang_file(&self.db_path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, i18n::LANGS[i18n::current()].0);
        cx.notify();
    }

    pub(crate) fn go_browse(&mut self, picking_for: Option<usize>, cx: &mut Context<Self>) {
        // Leaving a split with empty panes: the next pick fills the first one.
        self.picking_for = picking_for
            .or_else(|| (self.split > 1).then(|| self.panes.iter().position(|p| p.source.is_none())).flatten());
        self.screen = Screen::Browse;
        self.pause_videos();
        cx.notify();
    }

    pub(crate) fn go_split(&mut self, cx: &mut Context<Self>) {
        self.picking_for = None;
        self.screen = Screen::Split;
        self.load_waiting_panes(cx);
        self.resume_videos();
        cx.notify();
    }
}

impl Render for Rosier {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "devtools")]
        crate::optrace::frame(window, cx);
        // rosier draws its own title bar (see ui::decorations).
        let csd = ui::own_titlebar(window);
        self.titlebar_h = if csd { ui::TITLEBAR_H } else { 0.0 };
        if self.screen != Screen::Split {
            self.let_go_of_strip();
        }
        let body = match self.screen {
            Screen::Onboarding => self.render_onboarding(cx),
            Screen::Browse => self.render_browse(window, cx),
            Screen::Split => self.render_split(window, cx),
        };
        let help = self.show_help.then(|| self.render_help(cx));
        let sponsor = self.show_sponsor.then(|| self.render_sponsor(cx));
        let root = div().id("rosier");
        #[cfg(feature = "devtools")]
        let root = root.child(crate::optrace::input_layer());
        root.track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| this.dropped(paths.paths(), None, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_color(theme::text())
            .children(csd.then(|| {
                ui::titlebar(
                    window,
                    cx.listener(|this, _, _, cx| {
                        this.show_help = !this.show_help;
                        cx.notify();
                    }),
                )
            }))
            // The overlays cover the body only: the title bar stays usable.
            .child(div().relative().flex_grow().min_h_0().child(body).children(help).children(sponsor))
            .children(ui::own_resize_edges(window).then(|| ui::resize_edges(window)).into_iter().flatten())
    }
}
