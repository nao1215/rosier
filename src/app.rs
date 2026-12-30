//! The main view's state and everything the user can do to it.
//!
//! Drawing is in the `ui_*` modules and key handling in `keys`. The rules for
//! what the library shows live in `library`, and pane behavior in `pane`.

#[cfg(test)]
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, MouseButton, Window, div, prelude::*, px};

mod backdrop;
pub(crate) mod boards;
mod browser;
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
mod ingest;
mod input;
mod library;
mod little_window;
mod marks;
mod menus;
mod names;
mod page_thumbs;
mod picks;
mod pictures;
mod playing;
mod presses;
mod private;
pub(crate) mod readers;
mod recent;
mod rescan;
mod restore;
pub(crate) mod saved;
mod saver;
pub(crate) mod scenes;
mod shell;
pub(crate) mod sidebar;
mod sources;
mod split;
pub(crate) mod tags;
pub(crate) mod tile_play;
mod tiles;
mod viewer;
mod window;
mod writer;

pub(crate) use given::Dropped;
use given::Opening;

#[cfg(feature = "devtools")]
pub(crate) use busy::report_busy;

pub(crate) use controls::Slider;
pub(crate) use marks::plays_listed;
pub(crate) use menus::{Over, PaneMenu};
pub(crate) use recent::{Fan, RecentRow};

pub(crate) use folder_colors::FolderMenu;

#[cfg(test)]
pub(crate) use clock::video_moved;
#[cfg(test)]
pub(crate) use gates::AT_START as GATES_AT_START;

use crate::library::Library;
use crate::viewer::loupe::HeldBy;
use crate::{db, i18n, theme, thumbpool, ui};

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
    pub(crate) lib: Library,
    pub(crate) screen: Screen,
    /// What the settings window sets.
    pub(crate) settings: crate::prefs::Settings,
    pub(crate) boards: boards::Boards,
    pub(crate) scenes: scenes::Scenes,
    pub(crate) browser: browser::Browser,
    pub(crate) viewer: viewer::Viewer,
    pub(crate) pictures: pictures::Pictures,
    pub(crate) shell: shell::Shell,
    pub(crate) input: input::Input,
    pub(crate) window: window::MainWindow,
    pub(crate) ingest: ingest::Ingest,
    pub(crate) saver: saver::Saver,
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
    /// Set by tests to make rescans wait, to see what happens before the
    /// library notices.
    #[cfg(test)]
    pub(crate) hold_rescans: bool,
    /// Set by tests so that columns glide only when a test moves them. gpui
    /// draws again at once in tests, so a slideshow would glide to the end of
    /// its column in one step.
    #[cfg(test)]
    pub(crate) hold_glides: bool,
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
            test_gates: gates::AT_START.take(),
            lib: Library::default(),
            screen: Screen::Browse,
            settings: Default::default(),
            boards: boards::Boards::default(),
            scenes: scenes::Scenes::default(),
            #[cfg(test)]
            hold_rescans: false,
            #[cfg(test)]
            hold_glides: false,
            browser: browser::Browser::new(search, folder_colors::Colors::new(Self::start_color_writer(cx))),
            viewer: viewer::Viewer::new(early),
            pictures: pictures::Pictures::new(pool, thumbs_made),
            shell: shell::Shell::new(),
            input: input::Input::new(),
            window: window::MainWindow::new(lang_system, focus),
            ingest: ingest::Ingest::new(),
            saver: saver::Saver::new(db_path, marks),
        };
        this.take_last_session(cx);
        this.take_given(&initial);
        // A folder given is only looked at, unless the library holds it already
        // (see `load_library`).
        let folders: Vec<PathBuf> = initial.iter().filter(|p| p.is_dir()).cloned().collect();
        this.shell.password = crate::lock::read(&this.saver.db_path);
        this.check_lock_picture(cx);
        if this.shell.password.is_some() {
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
        if self.ingest.loaded && self.lib.sources.is_empty() { Screen::Onboarding } else { Screen::Browse }
    }

    /// Whether the library is drawn light.
    pub(crate) fn light_scheme(&self, window: &Window) -> bool {
        theme::pinned_light().or(self.window.scheme_choice).unwrap_or_else(|| theme::system_light(window.appearance()))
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
        self.show_a_while(|r| &mut r.ingest.sync_note, note, cx);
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
        self.viewer.panes.len()
    }

    /// Focuses pane `i`, or the last pane when `i` is past them.
    ///
    /// A click or a wheel turn on a pane just removed reaches its old listener,
    /// as gpui sends mouse events to the frame before.
    pub(crate) fn set_focus(&mut self, i: usize) {
        self.viewer.focused = i.min(self.viewer.panes.len().saturating_sub(1));
        let focused = self.viewer.focused;
        self.close_over_panes(|ix| ix != focused);
    }

    /// Settles what has changed since the last frame, before the window is drawn.
    fn before_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blur_thumbs(cx);
        self.take_thumbs(None, cx);
        self.rest_board_plays();
        // rosier draws its own title bar (see ui::decorations).
        self.window.titlebar_h = if ui::own_titlebar(window) { ui::TITLEBAR_H } else { 0.0 };
        self.foresee_panes(window);
        self.window.scale = window.scale_factor();
        self.settle_viewer_thumbs(self.window.scale, cx);
        if self.screen != Screen::Split {
            self.close_recent(cx);
            self.let_go_of_strip();
        }
        self.let_go_with_the_window(window, cx);
        if std::mem::take(&mut self.shell.keys_back) {
            window.focus(&self.window.focus, cx);
        }
        self.stop_unwanted_tiles(cx);
        if self.shell.locked.is_some() {
            return self.name_window(window);
        }
        self.give_keys_back(window, cx);
        if self.screen == Screen::Split {
            self.refresh_tones(cx);
        }
        self.name_window(window);
        // The language may have changed since the box was made. A dialog
        // over the library keeps the box from taking clicks and text.
        let covered = self.dialog_open();
        self.browser.search.update(cx, |s, _| {
            s.set_placeholder(i18n::t("search.placeholder").into());
            s.set_enabled(!covered);
        });
    }

    /// Settles what goes by the places the library or the panes were just drawn at.
    fn after_body_drawn(&mut self, cx: &mut Context<Self>) {
        if self.screen != Screen::Browse {
            self.drop_faces(cx);
        }
        // Picture in picture shows the panes over the library.
        if self.screen == Screen::Split || self.viewer.pip.is_some() {
            self.refresh_crisps(cx);
        }
    }

    /// Whether a dialog covers the window: the shortcuts, the settings or
    /// the question before a folder is taken out.
    pub(crate) fn dialog_open(&self) -> bool {
        self.shell.show_help || self.shell.settings_window.is_some() || self.shell.confirm_remove.is_some()
    }

    /// Switches the display language and remembers it for next time.
    pub(crate) fn set_language(&mut self, lang: usize, cx: &mut Context<Self>) {
        i18n::set(lang);
        let path = crate::dirs::lang_file(&self.saver.db_path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, i18n::LANGS[i18n::current()].0);
        self.window.lang_system = false;
        crate::ui_app_menu::show(cx);
        cx.notify();
    }

    /// Forgets the chosen language and uses the system's, now and at the next
    /// starts.
    pub(crate) fn follow_system_language(&mut self, cx: &mut Context<Self>) {
        i18n::set(i18n::system_language());
        let _ = std::fs::remove_file(crate::dirs::lang_file(&self.saver.db_path));
        self.window.lang_system = true;
        crate::ui_app_menu::show(cx);
        cx.notify();
    }

    pub(crate) fn go_browse(&mut self, picking_for: Option<usize>, cx: &mut Context<Self>) {
        self.viewer.pick_asked = picking_for.is_some();
        // Leaving a split with empty panes: the next pick fills the first one.
        self.viewer.picking_for = picking_for.or_else(|| {
            (self.split() > 1).then(|| self.viewer.panes.iter().position(|p| p.source.is_none())).flatten()
        });
        if self.screen == Screen::Split {
            self.leave_player();
            self.forget_page_thumbs(cx);
            // The selection moves to what the viewer showed last, when the
            // grid has it, so the library picks up where the viewer was.
            // Asked of the list, not of the grid's rows: a rescan while the
            // viewer was open moved the entries, and the rows are rebuilt
            // (revealing the selection) only when the grid draws again.
            self.browser.left_at = None;
            let last = self.viewer.panes.get(self.viewer.focused).and_then(|p| p.current());
            if let Some(i) = last.map(|i| self.browser.stacks.tile_of(i)).filter(|i| self.browser.shown.contains(i)) {
                self.select(i);
                // The window may have another height now, which is known once it is drawn.
                self.browser.reveal_again = true;
                self.browser.left_at = Some((self.lib.entries[i].id, self.list_shown()));
                // Where the grid was when a rescan came is not where to go
                // back to: the rebuild reveals the file chosen here.
                self.browser.packing.let_go();
            }
        }
        // Back from a file looked at with nothing in the library yet, the
        // first screen shows, to add folders.
        self.screen = self.library_screen();
        self.viewer.controls.on_bar = None;
        cx.notify();
    }

    pub(crate) fn go_split(&mut self, cx: &mut Context<Self>) {
        self.viewer.picking_for = None;
        self.show_panes(cx);
    }

    /// Brings the player up, with every pane going on where it was.
    fn show_panes(&mut self, cx: &mut Context<Self>) {
        self.count_slides_anew();
        self.screen = Screen::Split;
        self.load_waiting_panes(cx);
        // One zoomed in may have let go of its full size.
        (0..self.viewer.panes.len()).for_each(|ix| self.update_detail(ix, cx));
        self.resume_videos();
        cx.notify();
    }

    /// Starts the slideshow count anew as the panes are about to show again.
    /// The time they were out of sight in the library does not count.
    pub(crate) fn count_slides_anew(&mut self) {
        if self.screen != Screen::Split && self.viewer.pip.is_none() {
            for p in &mut self.viewer.panes {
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
        // A second panic here would abort the other tests too.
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
        let name = match self.title().filter(|_| !self.saver.private && self.shell.locked.is_none()) {
            Some((name, Some(place))) => format!("{name} — {place} — {app}"),
            Some((name, None)) => format!("{name} — {app}"),
            None => app.to_string(),
        };
        if name != self.window.window_name {
            window.set_window_title(&name);
            self.window.window_name = name;
        }
    }
}

/// How often the thumbnails are made anew at most while the slider of their blur
/// is dragged. At each move none would be done before the next.
const BLUR_STEP: Duration = Duration::from_millis(120);

impl Rosier {
    /// Has the thumbnails blurred as the settings say.
    fn blur_thumbs(&mut self, cx: &mut Context<Self>) {
        let dragged = self.viewer.controls.slider == Some(Slider::Blur);
        if dragged && self.pictures.blurred_at.is_some_and(|at| at.elapsed() < BLUR_STEP) {
            return;
        }
        let blur = self.settings.blur();
        if self.pictures.thumbs.blur() != blur {
            self.blur_boards(cx);
        }
        let gone = self.pictures.thumbs.set_blur(blur);
        self.pictures.blurred_at = dragged.then(Instant::now);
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
        if self.viewer.loupe.is_some()
            && (self.screen != Screen::Split || self.window.window_was_active && !window.is_window_active())
        {
            self.close_loupe(cx);
        }
        if self.window.window_was_active && !window.is_window_active() {
            self.viewer.controls.interval = None;
        }
        self.window.window_was_active = window.is_window_active();
    }

    /// Gives the keys back to the window when what had them is no longer on screen.
    fn give_keys_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The search box is drawn on the library only: a picture opened
        // while it had the keys (a drop, a click) would get none of them,
        // Esc and the arrows included, until a click.
        if self.screen != Screen::Browse && self.browser.search.read(cx).is_focused(window) {
            window.focus(&self.window.focus, cx);
        }
        // Nor has the board beside the library the keys where it is not on screen, or
        // under a dialog.
        let covered = self.screen != Screen::Browse || self.dialog_open();
        if covered && self.boards.dock.as_ref().is_some_and(|b| b.read(cx).has_keys(window, cx)) {
            window.focus(&self.window.focus, cx);
        }
        self.close_undrawn_menus(f32::from(window.viewport_size().width));
        self.settle_keeping(window, cx);
        // What was written just closed with what it was for.
        if std::mem::take(&mut self.shell.keys_back) {
            window.focus(&self.window.focus, cx);
        }
    }

    /// Tells of a failed save over the viewer. In the library the status bar does.
    fn save_alert(&self) -> Option<gpui::Div> {
        self.saver.save_error.clone().filter(|_| self.screen == Screen::Split).map(|note| {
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
        self.before_drawn(window, cx);
        if self.shell.locked.is_some() {
            return self.render_locked(window, cx);
        }
        let browse = self.screen == Screen::Browse;
        let csd = ui::own_titlebar(window);
        let body = match self.screen {
            Screen::Onboarding => self.render_onboarding(cx),
            Screen::Browse => self.render_browse(window, cx),
            Screen::Split => self.render_split(window, cx),
        };
        self.after_body_drawn(cx);
        let help = self.shell.show_help.then(|| self.render_help(f32::from(window.viewport_size().width), cx));
        let settings = self.render_settings(window, cx);
        let confirm = self.render_confirm_remove(cx);
        let alert = self.save_alert();
        // One hidden last from the viewer, which has come back to the library.
        let hidden = (browse && self.browser.just_hidden.is_some())
            .then(|| self.hidden_note_at(64.0, f32::from(window.viewport_size().width), cx));
        let root = div().id("rosier");
        #[cfg(feature = "devtools")]
        let root = root.child(crate::optrace::input_layer());
        root.track_focus(&self.window.focus)
            .capture_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, _| this.key_goes_down(ev)))
            .on_key_down(cx.listener(Self::on_key))
            .on_key_up(cx.listener(|this, ev: &gpui::KeyUpEvent, _, cx| {
                this.key_went_up();
                if crate::command::is_magnifier(&ev.keystroke.key) {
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
                    && (this.let_go_of_slider() | this.viewer.controls.interval.take().is_some())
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
