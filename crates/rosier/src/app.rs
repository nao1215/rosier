//! The main view's state and everything the user can do to it.
//!
//! `Rosier` holds the owners of the state: the library screen (`browser`), the panes (`viewer`), the
//! boards, what opens over them (`shell`) and what they share, such as the library and the record.
//! Each is a module with its state, what is done to it and how it is drawn, and its fields are its
//! own. A function that changes several of them borrows each it uses, alone or in a type that lends
//! them together for one kind of work (`Screens`, `Queues`). A change of marks borrows the library
//! and the record alone (`marks::Edit`), and what it shows in after.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{Context, MouseButton, Window, div, prelude::*, px};

#[cfg(feature = "devtools")]
mod busy;
mod clock;
mod intake;
pub(crate) use intake::{Learned, dropped, open_given, pack_for_shapes, read_prompts, shapes_wanted};
pub(crate) mod marks;
mod menus;
mod offers;
pub(crate) mod presses;
mod queues;
mod restore;
mod screens;

pub(crate) use crate::browser::Browser;
pub(crate) use crate::ingest::{Dropped, Ingest};
pub(crate) use crate::input::Input;
pub(crate) use crate::pictures::Pictures;
pub(crate) use crate::saver::{Order, Saver};
pub(crate) use crate::shell::Shell;
pub(crate) use crate::viewer::Viewer;
pub(crate) use crate::window::MainWindow;

#[cfg(feature = "devtools")]
pub(crate) use busy::{QUIT_ASKED, report_busy};
pub(crate) use menus::Overlays;
#[cfg(test)]
pub(crate) use menus::menu_open;
pub(crate) use offers::Offers;
pub(crate) use queues::Queues;
pub(crate) use screens::Screens;

pub(crate) use crate::shell::Over;
pub(crate) use crate::viewer::PaneMenu;
pub(crate) use menus::keep_from_tiles;

#[cfg(test)]
pub(crate) use crate::viewer::video_moved;

use crate::boards::Boards;
use crate::home::Home;
use crate::jobs;
use crate::library::Library;
use crate::names::Names;
use crate::navigation::{Navigation, Screen};
use crate::note::Said;
use crate::record::Record;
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
///
/// A wait of more than a second is told on stderr, with `what` it waited for.
pub(crate) fn wait_at_quit<T: 'static>(
    what: &'static str,
    given: async_channel::Sender<T>,
    done: std::sync::mpsc::Receiver<()>,
    cx: &mut Context<Rosier>,
) {
    #[cfg(not(test))]
    {
        let app: &mut gpui::App = cx;
        app.on_app_quit(move |_| {
            given.close();
            let started = std::time::Instant::now();
            let _ = done.recv_timeout(Duration::from_secs(5));
            tell_slow_quit(what, started);
            async {}
        })
        .detach();
    }
    #[cfg(test)]
    let _ = (what, given, done, cx);
}

/// Tells on stderr that quitting spent more than a second on `what` since `started`.
/// The screenshot tests give rosier 10 s to quit, and the log shows which part took them.
pub(crate) fn tell_slow_quit(what: &str, started: std::time::Instant) {
    let took = started.elapsed();
    if took > Duration::from_secs(1) {
        eprintln!("rosier: quitting took {:.1} s for {what}", took.as_secs_f64());
    }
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

/// Keeps `step` to be undone for as long as it can be, in place of the one before of its kind.
pub(crate) fn keep_undo(undo: &mut crate::undo::Undo, step: crate::undo::Undoable, cx: &mut Context<Rosier>) {
    let (lasts, kept) = undo.keep(step);
    jobs::later(cx, lasts, move |this, cx| {
        // Unless another of its kind was kept since.
        if this.undo.expire(kept) {
            cx.notify();
        }
    });
}

/// The whole of the main window, with the library, the panes and what is open over them.
///
/// Each field is an owner of a part of the state. What is done to several of them borrows each
/// that it uses on its own.
pub struct Rosier {
    pub(crate) nav: Navigation,
    pub(crate) lib: Library,
    /// What the settings window sets.
    pub(crate) settings: crate::prefs::Chosen,
    pub(crate) pictures: Pictures,
    pub(crate) input: Input,
    pub(crate) window: MainWindow,
    pub(crate) ingest: Ingest,
    /// What is kept of what the user did, and private mode, which says what may be.
    pub(crate) record: Record,
    /// Where the library and its small files are.
    pub(crate) home: Home,
    /// The lists of tags that are open, and a name being written.
    pub(crate) tagging: crate::tagging::Tagging,
    /// The last step that can be undone, while it can.
    pub(crate) undo: crate::undo::Undo,
    pub(crate) boards: Boards,
    pub(crate) browser: Browser,
    pub(crate) viewer: Viewer,
    pub(crate) shell: Shell,
}

/// Tells of a failed save over the viewer. In the library the status bar does.
fn save_alert(record: &Record, nav: &Navigation) -> Option<gpui::Div> {
    record.save_error().cloned().filter(|_| nav.in_player()).map(|note| {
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

impl Viewer {
    /// Starts the slideshow count anew as the panes are about to show again.
    /// The time they were out of sight in the library does not count.
    pub(crate) fn count_slides_anew(&mut self, nav: &Navigation) {
        if !self.panes_show(nav) {
            self.panes.iter_mut().for_each(|p| p.play_mut().count_slide_anew());
        }
    }

    /// Ends what is held down when the window loses focus, as it does not hear the key or button
    /// let go over another window.
    fn let_go_with_the_window(
        &mut self,
        main: &mut MainWindow,
        nav: &Navigation,
        window: &Window,
        cx: &mut Context<Rosier>,
    ) {
        let lost = main.lost_keys(window);
        if self.magnifier.is_up() && (!nav.in_player() || lost) {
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
            this.browser.on_search(&this.lib, &this.settings, &mut this.record, &mut this.tagging, ev, cx);
            if matches!(ev, crate::search::SearchEvent::Changed) {
                this.queues().read_prompts(cx);
            }
        })
        .detach();
        Self::watch_keys(cx);
        let mut this = Self {
            nav: Default::default(),
            lib: Library::default(),
            settings: Default::default(),
            pictures: Pictures::new(pool, thumbs_made),
            input: Input::new(),
            window: MainWindow::new(lang_system, focus),
            ingest: Ingest::new(),
            record: Record::new(Saver::new(&home, marks, cx)),
            home,
            tagging: Default::default(),
            undo: Default::default(),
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
        this.shell.lock.keep_password(crate::lock::read(&this.home));
        this.shell.lock.check_picture(&this.home, cx);
        if this.shell.lock.has_password() {
            this.shell.lock.start(&this.settings, &mut this.window, &this.home, cx);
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
        self.boards.rest_board_plays(&self.nav);
        self.window.measure(window, cx);
        self.viewer.panes.foresee(&self.window, window);
        self.pictures.settle_viewer_thumbs(&self.settings, &self.nav, self.window.scale());
        if !self.nav.in_player() {
            self.offers().close(cx);
            self.viewer.strip.let_go();
        }
        self.viewer.let_go_with_the_window(&mut self.window, &self.nav, window, cx);
        if self.window.take_keys_back() {
            window.focus(self.window.focus(), cx);
        }
        let on = self.shell.tiles_move(&self.settings, &self.nav, &self.window);
        self.browser
            .tile_player(&self.lib, &self.settings, &self.nav, &self.window, &self.pictures)
            .stop_unwanted(on, cx);
        if self.shell.lock.covers() {
            return self.name_window(window);
        }
        self.give_keys_back(window, cx);
        if self.nav.in_player() {
            self.viewer.details.refresh_tones(&mut self.viewer.panes, &self.lib, &self.settings, cx);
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
        if !self.nav.in_library() {
            self.boards.gallery.drop_faces();
        }
        // Picture in picture shows the panes over the library.
        if self.viewer.panes_show(&self.nav) {
            self.viewer.refresh_crisps(&self.lib, &self.settings, cx);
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
        self.record.saver().finish_session();
        self.record.forget_private_sources();
        self.ingest.forget_prompts_at_quit(&self.settings, &self.record);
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
            .title(&self.lib, &self.settings, &self.nav)
            .filter(|_| !self.record.private().on() && !self.shell.lock.covers())
        {
            Some((name, Some(place))) => format!("{name} — {place} — {app}"),
            Some((name, None)) => format!("{name} — {app}"),
            None => app.to_string(),
        };
        self.window.call(name, window);
    }
}

impl Rosier {
    /// Has the thumbnails blurred as the settings say.
    fn blur_thumbs(&mut self, cx: &mut Context<Self>) {
        let dragged = self.viewer.controls.drags_blur();
        if dragged && self.pictures.blurred_just_now() {
            return;
        }
        let blur = self.settings.blur();
        if self.pictures.grid().blur() != blur {
            self.boards.blur_boards(&self.lib, &self.settings, &self.home, cx);
        }
        self.pictures.set_blur(blur, dragged);
        self.shell.blur_sample(&self.settings);
    }
}

impl Rosier {
    /// Gives the keys back to the window when what had them is no longer on screen.
    fn give_keys_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The search box is drawn on the library only: a picture opened
        // while it had the keys (a drop, a click) would get none of them,
        // Esc and the arrows included, until a click.
        if !self.nav.in_library() && self.browser.search.has_keys(window, cx) {
            window.focus(self.window.focus(), cx);
        }
        // Nor has the board beside the library the keys where it is not on screen, or
        // under a dialog.
        let covered = !self.nav.in_library() || self.shell.dialog_open();
        if covered && self.boards.stand.dock_has_keys(window, cx) {
            window.focus(self.window.focus(), cx);
        }
        // Closes the menus the screen has no place for. Left open and not drawn, a menu kept every
        // key but Esc. The folder menu belongs to the library's sidebar, the others to the viewer.
        if !self.nav.in_library() {
            self.shell.menus.close_all();
        }
        marks::settle_tagging(self);
        self.overlays().close_undrawn(f32::from(window.viewport_size().width));
        self.settle_keeping(window, cx);
        // What was written just closed with what it was for.
        if self.window.take_keys_back() {
            window.focus(self.window.focus(), cx);
        }
    }
}

impl Render for Rosier {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        ui::forget_drawn();
        crate::render_images::main_drawn();
        let light = self.window.light_scheme(window);
        theme::set_light(!self.nav.in_player() && light);
        #[cfg(feature = "devtools")]
        crate::optrace::frame(window, cx);
        self.before_drawn(window, cx);
        if self.shell.lock.covers() {
            return self.shell.lock.render(self.window.focus(), window, cx);
        }
        let browse = self.nav.in_library();
        let csd = ui::own_titlebar(window);
        let body = match self.nav.screen() {
            Screen::Onboarding => self.render_onboarding(cx),
            Screen::Browse => self.render_browse(window, cx),
            Screen::Split => self.render_split(window, cx),
        };
        self.after_body_drawn(cx);
        let help = self.shell.help_open().then(|| self.render_help(f32::from(window.viewport_size().width), cx));
        let settings = self.render_settings(window, cx);
        let confirm = self.shell.render_confirm_remove(Names { lib: &self.lib, settings: &self.settings }, cx);
        let alert = save_alert(&self.record, &self.nav);
        // One hidden last from the viewer, which has come back to the library.
        let hidden = (browse && self.undo.hidden().is_some())
            .then(|| crate::viewer::ui::hidden_note_at(64.0, f32::from(window.viewport_size().width), cx));
        let root = div().id("rosier");
        #[cfg(feature = "devtools")]
        let root = root.child(crate::optrace::input_layer());
        root.track_focus(self.window.focus())
            .capture_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, _| this.input.key_goes_down(ev)))
            .on_key_down(cx.listener(Self::on_key))
            .on_key_up(cx.listener(|this, ev: &gpui::KeyUpEvent, _, cx| {
                this.input.key_went_up();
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
                crate::app::dropped(this, paths.paths(), None, cx);
            }))
            .on_mouse_move(cx.listener(|this, ev: &gpui::MouseMoveEvent, _, cx| {
                this.browser
                    .tile_player(&this.lib, &this.settings, &this.nav, &this.window, &this.pictures)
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
            .when(browse, |d| d.child(self.window.browse_backdrop()))
            .children(csd.then(|| {
                let search = browse.then(|| self.browser.search.render(&self.lib, self.browser.listing(), cx));
                let panels = browse.then(|| self.panel_buttons(cx));
                ui::titlebar(
                    window,
                    browse,
                    self.viewer.title(&self.lib, &self.settings, &self.nav),
                    search,
                    panels,
                    Some(Box::new(cx.listener(|this, _, _, cx| this.overlays().toggle_help(cx)))),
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

/// The library, or the first screen while the library has no folder (a file opened from outside
/// it shows meanwhile).
fn library_screen(ingest: &Ingest, lib: &Library) -> Screen {
    if ingest.is_loaded() && lib.sources().is_empty() { Screen::Onboarding } else { Screen::Browse }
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
        if notes.take_back(&mut this.ingest, &mut this.record, said) {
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
    fn take_back(self, ingest: &mut Ingest, record: &mut Record, said: Said) -> bool {
        match self {
            Self::Sync => ingest.take_back_note(said),
            Self::SaveError => record.take_back_save_error(said),
        }
    }
}

#[cfg(test)]
mod tests;
