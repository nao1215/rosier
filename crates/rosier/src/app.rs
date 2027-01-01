//! The main view's state and everything the user can do to it.
//!
//! `Rosier` is the library screen (`browser`), the panes (`viewer`), the boards and what opens
//! over them (`shell`), on a `Base` that all four may use. Each is a module with its state, what is
//! done to it and how it is drawn, and its fields are its own. A method of one gets the `Base` and
//! not the others. What takes several of them is a method of `Rosier`.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{Context, MouseButton, Window, div, prelude::*, px};

#[cfg(feature = "devtools")]
mod busy;
mod clock;
pub(crate) mod marks;
mod menus;
pub(crate) mod presses;
mod restore;

pub(crate) use crate::browser::Browser;
pub(crate) use crate::ingest::{Dropped, Ingest};
pub(crate) use crate::input::Input;
pub(crate) use crate::pictures::Pictures;
pub(crate) use crate::saver::{Order, Saver};
pub(crate) use crate::shell::Shell;
pub(crate) use crate::viewer::Viewer;
pub(crate) use crate::window::MainWindow;

#[cfg(feature = "devtools")]
pub(crate) use busy::report_busy;

pub(crate) use crate::shell::Over;
pub(crate) use crate::viewer::PaneMenu;
pub(crate) use menus::keep_from_tiles;

#[cfg(test)]
pub(crate) use crate::viewer::video_moved;

use crate::boards::Boards;
use crate::both::Screens;
use crate::jobs;
use crate::library::Library;
use crate::navigation::{Enter, Screen, To};
use crate::note::Said;
use crate::viewer::loupe::HeldBy;
use crate::{i18n, theme, thumbpool, ui};

/// How long a note such as "3 new" stays in the status bar.
const NOTE_SHOWN: Duration = Duration::from_secs(6);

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
pub(crate) fn no_backdrop() -> bool {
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
pub(crate) fn wait_at_quit<T: 'static>(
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

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

pub(crate) fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// What the wheel or the touchpad scrolls by whole notches, by the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WheelOver {
    Picture(usize),
    Magnifier(usize),
    SeekBar(usize),
    Volume(usize),
    /// A slider that has no wheel of its own (see `slider`).
    Slider(crate::viewer::Slider),
}

/// How long a picture at full size is kept once the view does not need it.
pub(crate) const FULL_KEPT: Duration = Duration::from_secs(10);

/// What every part of the screen may use. None of these knows the parts that do.
pub(crate) struct Base {
    pub(crate) nav: crate::navigation::Navigation,
    pub(crate) lib: Library,
    /// What the settings window sets.
    pub(crate) settings: crate::prefs::Chosen,
    pub(crate) pictures: Pictures,
    pub(crate) input: Input,
    pub(crate) window: MainWindow,
    pub(crate) ingest: Ingest,
    /// What is kept of what the user did, and private mode, which says what may be.
    pub(crate) record: crate::record::Record,
    /// Where the library and its small files are.
    pub(crate) home: crate::home::Home,
    pub(crate) tagging: crate::tagging::Tagging,
    /// The last step that can be undone, while it can.
    pub(crate) undo: crate::undo::Undo,
}

/// Keeps `step` to be undone for as long as it can be, in place of the one before of its kind.
pub(crate) fn keep_undo(undo: &mut crate::undo::Undo, step: crate::undo::Undoable, cx: &mut Context<Rosier>) {
    let (lasts, kept) = undo.keep(step);
    jobs::later(cx, lasts, move |this, cx| {
        // Unless another of its kind was kept since.
        if this.base.undo.expire(kept) {
            cx.notify();
        }
    });
}

impl Base {
    /// What files and folders are called on the screen now.
    pub(crate) fn names(&self) -> crate::names::Names<'_> {
        crate::names::Names { lib: &self.lib, settings: &self.settings }
    }
}

/// The whole of the main window, with the library, the panes and what is open over them.
pub struct Rosier {
    pub(crate) base: Base,
    pub(crate) boards: Boards,
    pub(crate) browser: Browser,
    pub(crate) viewer: Viewer,
    pub(crate) shell: Shell,
}

impl Base {
    /// Tells of a failed save over the viewer. In the library the status bar does.
    fn save_alert(&self) -> Option<gpui::Div> {
        self.record.saver().save_error().cloned().filter(|_| self.nav.in_player()).map(|note| {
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

impl Viewer {
    /// Starts the slideshow count anew as the panes are about to show again.
    /// The time they were out of sight in the library does not count.
    pub(crate) fn count_slides_anew(&mut self, base: &mut Base) {
        if !self.panes_show(&base.nav) {
            self.panes.iter_mut().for_each(|p| p.play_mut().count_slide_anew());
        }
    }

    /// Ends what is held down when the window loses focus, as it does not hear the key or button
    /// let go over another window.
    fn let_go_with_the_window(&mut self, base: &mut Base, window: &Window, cx: &mut Context<Rosier>) {
        let lost = base.window.lost_keys(window);
        if self.magnifier.is_up() && (!base.nav.in_player() || lost) {
            self.magnifier.close(cx);
        }
        if lost {
            self.controls.let_go_of_interval();
        }
    }
}

impl Rosier {
    pub fn new(
        db_path: PathBuf,
        initial: Vec<PathBuf>,
        early: Option<crate::viewer::Early>,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(test)]
        crate::probe::start();
        clock::spawn_clock(cx);
        crate::render_images::give_back(cx);
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let (pool, thumbs_made) = thumbpool::Pool::start(cores.saturating_sub(4).max(2));
        let made = thumbs_made.clone();
        jobs::listen(cx, made, move |this, d, cx| {
            if this.take_thumbs(Some(d), cx) {
                cx.notify();
            }
            true
        });
        let home = crate::home::Home::at(db_path);
        let marks = marks::start_marks(home.db().to_path_buf(), cx);
        let lang_system = !home.lang().exists();
        let focus = cx.focus_handle();
        let search =
            cx.new(|cx| crate::search::SearchInput::new(i18n::t("search.placeholder").into(), focus.clone(), cx));
        cx.subscribe(&search, |this, _, ev, cx| {
            this.browser.on_search(
                &this.base.lib,
                &this.base.settings,
                &mut this.base.record,
                &mut this.base.tagging,
                ev,
                cx,
            );
            if matches!(ev, crate::search::SearchEvent::Changed) {
                this.queues().read_prompts(cx);
            }
        })
        .detach();
        Self::watch_keys(cx);
        let mut this = Self {
            base: Base {
                nav: Default::default(),
                lib: Library::default(),
                settings: Default::default(),
                pictures: Pictures::new(pool, thumbs_made),
                input: Input::new(),
                window: MainWindow::new(lang_system, focus),
                ingest: Ingest::new(),
                record: crate::record::Record::new(Saver::new(&home, marks, cx)),
                home,
                tagging: Default::default(),
                undo: Default::default(),
            },
            boards: Boards::default(),
            browser: Browser::new(search, crate::browser::Colors::new(crate::browser::start_color_writer(cx))),
            viewer: Viewer::new(early),
            shell: Shell::new(),
        };
        this.take_last_session(cx);
        this.take_given(&initial);
        // A folder given is only looked at, unless the library holds it already
        // (see `load_library`).
        let folders: Vec<PathBuf> = initial.iter().filter(|p| p.is_dir()).cloned().collect();
        this.shell.lock.keep_password(crate::lock::read(&this.base.home));
        this.shell.lock.check_picture(&this.base.home, cx);
        if this.shell.lock.has_password() {
            this.shell.lock.start(&this.base.settings, &mut this.base.window, &this.base.home, cx);
        }
        this.load_library(folders, cx);
        this.show_early(cx);
        this
    }

    // ---- Library -------------------------------------------------------

    // ---- Thumbnails ----------------------------------------------------

    // ---- Grid selection --------------------------------------------------

    // ---- Split view ------------------------------------------------------

    /// Settles what has changed since the last frame, before the window is drawn.
    fn before_drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blur_thumbs(cx);
        self.take_thumbs(None, cx);
        self.boards.rest_board_plays(&self.base.nav);
        self.base.window.measure(window, cx);
        self.viewer.panes.foresee(&self.base.window, window);
        self.base.pictures.settle_viewer_thumbs(&self.base.settings, &self.base.nav, self.base.window.scale());
        if !self.base.nav.in_player() {
            self.offers().close(cx);
            self.viewer.strip.let_go();
        }
        self.viewer.let_go_with_the_window(&mut self.base, window, cx);
        if self.base.window.take_keys_back() {
            window.focus(self.base.window.focus(), cx);
        }
        let on = self.shell.tiles_move(&self.base.settings, &self.base.nav, &self.base.window);
        self.browser
            .tile_player(&self.base.lib, &self.base.settings, &self.base.nav, &self.base.window, &self.base.pictures)
            .stop_unwanted(on, cx);
        if self.shell.lock.covers() {
            return self.name_window(window);
        }
        self.give_keys_back(window, cx);
        if self.base.nav.in_player() {
            self.viewer.details.refresh_tones(&mut self.viewer.panes, &self.base.lib, &self.base.settings, cx);
        }
        self.name_window(window);
        // The language may have changed since the box was made. A dialog
        // over the library keeps the box from taking clicks and text.
        let covered = self.shell.dialog_open();
        self.browser.search.input().update(cx, |s, _| {
            s.set_placeholder(i18n::t("search.placeholder").into());
            s.set_enabled(!covered);
        });
    }

    /// Settles what goes by the places the library or the panes were just drawn at.
    fn after_body_drawn(&mut self, cx: &mut Context<Self>) {
        if !self.base.nav.in_library() {
            self.boards.gallery.drop_faces();
        }
        // Picture in picture shows the panes over the library.
        if self.viewer.panes_show(&self.base.nav) {
            self.viewer.refresh_crisps(&self.base.lib, &self.base.settings, cx);
        }
    }

    pub(crate) fn go_split(&mut self, cx: &mut Context<Self>) {
        self.viewer.stop_picking();
        self.show_panes(cx);
    }

    /// Brings the player up, with every pane going on where it was.
    pub(crate) fn show_panes(&mut self, cx: &mut Context<Self>) {
        self.screens().go(To::Player(Enter::Back), cx);
        self.viewer.resume_videos(self.shell.lock.unlocked());
        cx.notify();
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
        self.base.record.saver().finish_session();
        self.base.record.forget_private_sources();
        self.base.ingest.forget_prompts_at_quit(&self.base.settings, &self.base.record);
    }
}

impl Rosier {
    /// Tells the system what the window is called, for the task bar and for the
    /// title bar some desktops draw.
    ///
    /// It is the file shown, but in private mode and locked only rosier.
    fn name_window(&mut self, window: &mut Window) {
        let app = i18n::t("app.title");
        let name = match self
            .viewer
            .title(&self.base.lib, &self.base.settings, &self.base.nav)
            .filter(|_| !self.base.record.private().on() && !self.shell.lock.covers())
        {
            Some((name, Some(place))) => format!("{name} — {place} — {app}"),
            Some((name, None)) => format!("{name} — {app}"),
            None => app.to_string(),
        };
        self.base.window.call(name, window);
    }
}

impl Rosier {
    /// Has the thumbnails blurred as the settings say.
    fn blur_thumbs(&mut self, cx: &mut Context<Self>) {
        let dragged = self.viewer.controls.drags_blur();
        if dragged && self.base.pictures.blurred_just_now() {
            return;
        }
        let blur = self.base.settings.blur();
        if self.base.pictures.grid().blur() != blur {
            self.boards.blur_boards(&self.base.lib, &self.base.settings, &self.base.home, cx);
        }
        self.base.pictures.set_blur(blur, dragged);
        self.shell.blur_sample(&self.base.settings);
    }
}

impl Rosier {
    /// Gives the keys back to the window when what had them is no longer on screen.
    fn give_keys_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The search box is drawn on the library only: a picture opened
        // while it had the keys (a drop, a click) would get none of them,
        // Esc and the arrows included, until a click.
        if !self.base.nav.in_library() && self.browser.search.has_keys(window, cx) {
            window.focus(self.base.window.focus(), cx);
        }
        // Nor has the board beside the library the keys where it is not on screen, or
        // under a dialog.
        let covered = !self.base.nav.in_library() || self.shell.dialog_open();
        if covered && self.boards.stand.dock_has_keys(window, cx) {
            window.focus(self.base.window.focus(), cx);
        }
        self.close_undrawn_menus(f32::from(window.viewport_size().width));
        self.settle_keeping(window, cx);
        // What was written just closed with what it was for.
        if self.base.window.take_keys_back() {
            window.focus(self.base.window.focus(), cx);
        }
    }
}

impl Render for Rosier {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        ui::forget_drawn();
        crate::render_images::main_drawn();
        let light = self.base.window.light_scheme(window);
        theme::set_light(!self.base.nav.in_player() && light);
        #[cfg(feature = "devtools")]
        crate::optrace::frame(window, cx);
        self.before_drawn(window, cx);
        if self.shell.lock.covers() {
            return self.shell.lock.render(self.base.window.focus(), window, cx);
        }
        let browse = self.base.nav.in_library();
        let csd = ui::own_titlebar(window);
        let body = match self.base.nav.screen() {
            Screen::Onboarding => self.render_onboarding(cx),
            Screen::Browse => self.render_browse(window, cx),
            Screen::Split => self.render_split(window, cx),
        };
        self.after_body_drawn(cx);
        let help = self.shell.help_open().then(|| self.render_help(f32::from(window.viewport_size().width), cx));
        let settings = self.render_settings(window, cx);
        let confirm = self.shell.render_confirm_remove(self.base.names(), cx);
        let alert = self.base.save_alert();
        // One hidden last from the viewer, which has come back to the library.
        let hidden = (browse && self.base.undo.hidden().is_some())
            .then(|| crate::viewer::ui::hidden_note_at(64.0, f32::from(window.viewport_size().width), cx));
        let root = div().id("rosier");
        #[cfg(feature = "devtools")]
        let root = root.child(crate::optrace::input_layer());
        root.track_focus(self.base.window.focus())
            .capture_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, _| this.base.input.key_goes_down(ev)))
            .on_key_down(cx.listener(Self::on_key))
            .on_key_up(cx.listener(|this, ev: &gpui::KeyUpEvent, _, cx| {
                this.base.input.key_went_up();
                if crate::command::is_magnifier(&ev.keystroke.key) {
                    this.viewer.magnifier.let_go(HeldBy::Key, cx);
                }
            }))
            // First, so it hears a press before what the press closes.
            .child(crate::shell::lock_screen::watch_mouse(cx.entity().downgrade()))
            .child(presses::second_press(cx))
            .child(ui::files_after_a_key())
            .child(crate::keys::side_buttons(cx))
            .child(crate::boards::tile_let_go(cx))
            .child(crate::keys::loupe_follower(cx))
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                this.viewer.dropped(
                    this.base.record.private(),
                    &mut this.base.input,
                    &mut this.base.ingest,
                    paths.paths(),
                    None,
                    cx,
                );
            }))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                this.browser
                    .tile_player(
                        &this.base.lib,
                        &this.base.settings,
                        &this.base.nav,
                        &this.base.window,
                        &this.base.pictures,
                    )
                    .pointer_seen(cx);
                // A slider or a button no longer drawn does not hear the
                // button let go.
                if ev.pressed_button != Some(MouseButton::Left)
                    && (this.viewer.controls.let_go_of_slider() | this.viewer.controls.let_go_of_interval())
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
            .when(browse, |d| d.child(self.base.window.browse_backdrop()))
            .children(csd.then(|| {
                let search = browse.then(|| self.browser.search.render(&self.base.lib, self.browser.listing(), cx));
                let panels = browse.then(|| self.panel_buttons(cx));
                ui::titlebar(
                    window,
                    browse,
                    self.viewer.title(&self.base.lib, &self.base.settings, &self.base.nav),
                    search,
                    panels,
                    Some(Box::new(cx.listener(|this, _, _, cx| this.toggle_help(cx)))),
                )
            }))
            // The overlays cover the body only: the title bar stays usable.
            .child(
                div()
                    .relative()
                    .flex_grow_1()
                    .min_h_0()
                    .child(body)
                    .children(self.boards.stand.place_to_go_back())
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

impl Base {
    /// The library, or the first screen while the library has no folder (a
    /// file opened from outside it shows meanwhile).
    pub(crate) fn library_screen(&self) -> Screen {
        if self.ingest.is_loaded() && self.lib.sources().is_empty() { Screen::Onboarding } else { Screen::Browse }
    }

    /// Shows `note` in the status bar for a few seconds.
    pub(crate) fn flash_note(&mut self, note: String, cx: &mut Context<Rosier>) {
        flash_note(&mut self.ingest, note, cx);
    }
}

/// Says that a save failed, in the library's status bar and over the viewer.
pub(crate) fn save_failed(
    record: &mut crate::record::Record,
    ingest: &mut Ingest,
    note: String,
    cx: &mut Context<Rosier>,
) {
    let said = record.say_save_error(note.clone());
    take_back_later(Notes::SaveError, said, cx);
    flash_note(ingest, note, cx);
}

/// Shows `note` in the status bar for a few seconds.
pub(crate) fn flash_note(ingest: &mut Ingest, note: String, cx: &mut Context<Rosier>) {
    let said = ingest.say_note(note);
    take_back_later(Notes::Sync, said, cx);
}

/// Takes back what was `said` in `notes` in a few seconds, unless another one was said there since.
fn take_back_later(notes: Notes, said: Said, cx: &mut Context<Rosier>) {
    cx.notify();
    jobs::later(cx, NOTE_SHOWN, move |this: &mut Rosier, cx| {
        if notes.take_back(&mut this.base, said) {
            cx.notify();
        }
    });
}

/// Where a note is said, each kept by its owner.
#[derive(Clone, Copy)]
enum Notes {
    /// The library's status bar, of the ingest.
    Sync,
    /// The failed save the record tells of, over the viewer.
    SaveError,
}

impl Notes {
    fn take_back(self, base: &mut Base, said: Said) -> bool {
        match self {
            Self::Sync => base.ingest.take_back_note(said),
            Self::SaveError => base.record.take_back_save_error(said),
        }
    }
}

impl Screens<'_> {
    /// Pauses the videos and saves where they are, as the player is left for
    /// the library.
    ///
    /// The timer that saves places runs only while the videos show. With
    /// picture in picture open they play on.
    /// Changes the screen. The one place that does, with what leaving and coming
    /// each way needs.
    pub(crate) fn go(&mut self, to: To, cx: &mut Context<Rosier>) {
        let screen = match to {
            To::Back | To::BesidePip => self.base.library_screen(),
            To::Browse => Screen::Browse,
            To::FirstRun => Screen::Onboarding,
            To::Player(_) => Screen::Split,
        };
        if matches!(to, To::Player(Enter::Back | Enter::Opening)) {
            self.viewer.count_slides_anew(self.base);
        }
        let went = self.base.nav.go(screen);
        // Picture in picture plays the panes on, so they are not left.
        if went.left_player && to != To::BesidePip {
            self.leave_player();
            self.base.pictures.forget_page_thumbs();
            // The selection moves to what the viewer showed last, when the
            // grid has it, so the library picks up where the viewer was.
            // Asked of the list, not of the grid's rows: a rescan while the
            // viewer was open moved the entries, and the rows are rebuilt
            // (revealing the selection) only when the grid draws again.
            self.browser.forget_left();
            if let Some(i) = self.viewer.panes.focused_item().and_then(|i| self.browser.tiles.listed_tile_of(i)) {
                self.browser.select(i);
                self.browser.come_back_to(self.base.lib.entries()[i].id);
            }
        }
        match to {
            To::Back | To::Browse | To::BesidePip => self.viewer.controls.leave_bar(),
            To::FirstRun | To::Player(Enter::Opening) => {}
            To::Player(Enter::Restored) => self.viewer.load_waiting_panes(
                &mut self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &self.base.nav,
                &mut self.base.ingest,
                &self.base.home,
                &mut self.base.window,
                &mut self.base.tagging,
                cx,
            ),
            To::Player(Enter::Back) => {
                self.viewer.load_waiting_panes(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    cx,
                );
                // One zoomed in may have let go of its full size.
                (0..self.viewer.panes.len()).for_each(|ix| {
                    self.viewer
                        .sight_of(
                            &mut self.base.lib,
                            &self.base.settings,
                            &mut self.base.record,
                            &self.base.nav,
                            &mut self.base.ingest,
                            &self.base.home,
                            &mut self.base.window,
                            &mut self.base.tagging,
                            ix,
                        )
                        .update_detail(cx);
                });
            }
        }
    }

    pub(crate) fn leave_player(&mut self) {
        self.viewer.panes.note_video_places(&mut self.base.lib, &mut self.base.record);
        self.browser.save_watch(self.base);
        self.viewer.pause_videos();
    }

    pub(crate) fn browse(&mut self, picking_for: Option<usize>, cx: &mut Context<Rosier>) {
        // Leaving a split with empty panes: the next pick fills the first one.
        let waits = picking_for.or_else(|| self.viewer.panes.first_empty());
        self.viewer.pick_for(waits, picking_for.is_some());
        // Back from a file looked at with nothing in the library yet, the
        // first screen shows, to add folders.
        self.go(To::Back, cx);
        if self.viewer.pip.is_open() {
            self.viewer.aim_pip_at_waiting(&mut self.base.tagging, &mut self.base.window, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
