//! Keyboard shortcuts. The full list is in the help sheet (`shell::help`).

use gpui::{Context, KeyDownEvent, Modifiers, Window};

use crate::app::{Over, Rosier};
use crate::both::Marker;
use crate::command::{self, Command, Press};
use crate::features::{On, Stars};
use crate::i18n;
use crate::navigation::Screen;
use crate::viewer::loupe::HeldBy;
use rosier_media::mpv::TrackKind;

/// Whether the key rosier's shortcuts use is held, which is Command on macOS,
/// as in Mac apps, and Control elsewhere. The help sheet names it
/// (`ui::shortcut_key`).
pub(crate) fn shortcut(mods: &Modifiers) -> bool {
    shortcut_on(mods, cfg!(target_os = "macos"))
}

fn shortcut_on(mods: &Modifiers, mac: bool) -> bool {
    if mac { mods.platform } else { mods.control }
}

fn press_of(ev: &KeyDownEvent) -> Press<'_> {
    let mods = &ev.keystroke.modifiers;
    Press {
        key: &ev.keystroke.key,
        shortcut: shortcut(mods),
        shift: mods.shift,
        held_with: mods.control || mods.platform || mods.alt,
        plain: !mods.modified(),
    }
}

impl Rosier {
    /// Handles the mouse's side buttons. Back goes to the previous file or page
    /// of the focused pane, forward to the next, whichever way a book reads.
    pub(crate) fn nav_button(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.base.nav.in_player()
            && !self.shell.dialog_open()
            && self.viewer.panes.get(self.viewer.panes.focused()).is_some()
        {
            self.viewer
                .stepper_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    self.viewer.panes.focused(),
                )
                .by_hand(if forward { 1 } else { -1 }, cx);
        }
    }

    /// Whether the board or a text box takes `press`. The few shortcuts that work inside a box
    /// run here.
    fn key_is_anothers(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.dock_takes_key(press, window, cx) {
            return true;
        }
        // Letters typed in the search box are its text, not shortcuts.
        // The box handles its own keys (Esc, Enter) before this.
        // A dialog opened while the box had the keys takes them back.
        let covered = self.shell.dialog_open();
        if self.browser.search.has_keys(window, cx) {
            if covered {
                window.focus(self.base.window.focus(), cx);
            } else {
                match command::over_all(press) {
                    Some(Command::Search) => self.browser.focus_search(window, cx),
                    Some(Command::Settings) => {
                        window.focus(self.base.window.focus(), cx);
                        self.open_settings(cx);
                    }
                    _ => {}
                }
                return true;
            }
        }
        // So are those of a tag's name.
        self.browser.name_has_keys(&self.base.tagging, window, cx)
    }

    pub(crate) fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ev = &KeyDownEvent { is_held: self.base.input.repeats_now(), ..ev.clone() };
        if self.shell.lock.covers() {
            return self.locked_key(ev, window, cx);
        }
        let press = press_of(ev);
        if self.key_is_anothers(press, window, cx) {
            return;
        }
        // For the E2E shots where keys came in and changed nothing (macOS,
        // the library after a sidebar click): what could have held them. What is typed
        // into a box, such as a password in the settings, is in no log.
        if self.base.window.focus().is_focused(window) {
            log::info!("key {} on {:?}: {}", press.key, self.base.nav.screen(), self.shell.in_words());
            log::info!("the menu of a pane: {:?}", self.viewer.controls.menu());
        }
        // Over whatever is open, but not while a letter goes into a box.
        if crate::shell::lock_screen::is_lock_key(&ev.keystroke) && self.base.window.focus().is_focused(window) {
            if !ev.is_held {
                self.lock(cx);
            }
            return;
        }
        if self.key_over(ev, window, cx) || self.key_on_library(press, cx) {
            return;
        }
        let first = self.base.nav.onboarding();
        let asked = command::of_window(press, self.boards.stand.is_seen(&self.base.nav));
        // The first screen has no library to act on yet.
        if let Some(asked) = asked.filter(|asked| !first || *asked == Command::PasteOnBoard) {
            if asked != Command::PasteOnBoard || !ev.is_held {
                self.run(asked, window, cx);
            }
            return;
        }
        if first {
            return self.key_on_first_screen(press, cx);
        }
        if command::is_of_no_screen(press) {
            return;
        }
        let viewing = self.base.nav.in_player();
        if viewing && command::is_for_playing(press) && self.viewer.panes.focused_pane().current().is_none() {
            return;
        }
        if viewing && press.plain && self.recent_key(press.key, cx) {
            return;
        }
        if let Some(asked) = command::of_both(press) {
            self.run(asked, window, cx);
        } else if viewing {
            let Some(asked) = command::of_viewer(press, self.viewer.viewing(&self.base.lib)) else { return };
            self.run(asked, window, cx);
        } else if !self.key_on_list(press, window, cx) {
            return;
        }
        cx.notify();
    }

    /// Enter presses the button that wears it. That is "Add folder…" until a folder is there,
    /// then "Open".
    fn key_on_first_screen(&mut self, press: Press, cx: &mut Context<Self>) {
        if press.plain && command::of_library(press, false) == Some(Command::Open) {
            if self.base.ingest.picked_folders().is_empty() {
                self.add_folders(cx);
            } else {
                self.finish_folder_step(cx);
            }
        }
    }

    /// The keys while something lies over the screen, which keeps them from what
    /// is behind it, and those that open or close that. Whether `ev` was one.
    fn key_over(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let press = press_of(ev);
        let asked = command::over_all(press);
        if self.shell.settings_open() && asked != Some(Command::Fullscreen) {
            self.shell.settings_key(&mut self.base.window, &self.base.home, ev, window, cx);
            return true;
        }
        let over = self.over();
        if asked == Some(Command::Search) && self.base.nav.in_library() && over == Over::Nothing {
            self.browser.focus_search(window, cx);
            return true;
        }
        if ev.is_held && press.acts_once(self.base.nav.in_library()) {
            return true;
        }
        if over == Over::Remove {
            // Enter removes, Esc keeps the folder, the rest do nothing behind it.
            match asked {
                Some(Command::Close) => self.shell.cancel_remove_source(cx),
                _ if command::of_library(press, false) == Some(Command::Open) => self.confirm_remove_source(cx),
                _ => {}
            }
            return true;
        }
        match asked {
            Some(Command::Fullscreen) => self.run(Command::Fullscreen, window, cx),
            Some(Command::Close)
                if window.is_fullscreen() && over == Over::Nothing && !self.viewer.controls.lists_layouts() =>
            {
                self.run(Command::Fullscreen, window, cx);
            }
            Some(Command::Help) => self.run(Command::Help, window, cx),
            Some(Command::Close) if over == Over::Help => self.run(Command::Help, window, cx),
            // The shortcut sheet scrolls with the keys that page through a list.
            _ if over == Over::Help => {
                if self.shell.scroll_help(press.key) {
                    cx.notify();
                }
            }
            // Esc closes a menu, and only it.
            Some(Command::Close) if self.close_menus() => cx.notify(),
            // The other keys stay with it. They move through the rows of some and pick one.
            _ if over == Over::Folder => self.folder_menu_key(press.key, cx),
            _ if over == Over::Tags => self.tags_key(press.key, window, cx),
            // The fit menu shows the keys of some of its rows.
            _ if over == Over::Menu
                && !(self.viewer.controls.menu().is_some_and(|(_, menu)| menu == crate::app::PaneMenu::Fit)
                    && command::is_in_fit_menu(press)) => {}
            Some(Command::Settings) => self.run(Command::Settings, window, cx),
            _ => return false,
        }
        true
    }

    /// Whether `press` went to the sidebar, or picked a tile in view for what acts on
    /// the selection.
    fn key_on_library(&mut self, press: Press, cx: &mut Context<Self>) -> bool {
        if !self.base.nav.in_library() {
            return false;
        }
        // In the sidebar the arrows, Home, End and Enter move through its rows, and the rest
        // act as on the tiles.
        if command::is_to_sidebar(press) {
            self.toggle_side_focus();
            cx.notify();
            return true;
        }
        let in_sidebar = press.plain && self.browser.sidebar.has_keys();
        if in_sidebar && self.side_key(press.key, cx) {
            cx.notify();
            return true;
        }
        // The library scrolled away from the selection: the first F, Enter
        // or Ctrl+digit selects a tile in view (as the arrows do), so it
        // never acts on a file off screen.
        // Those picked are meant wherever they are.
        let opens = command::of_library(press, false) == Some(Command::Open);
        let of_picked = !opens && self.browser.tiles.picked_any();
        // A key of a feature turned off does nothing, nor moves the selection.
        let asked = [command::of_library(press, false), command::of_both(press), command::of_window(press, false)];
        let features = self.base.settings.features();
        let off = asked.into_iter().flatten().any(|c| c.feature().is_some_and(|f| !features.has(f)));
        if command::acts_on_selected(press) && !of_picked && !off && self.browser.select_in_view(&self.base.lib) {
            cx.notify();
            return true;
        }
        false
    }

    /// The keys of the library's list. Whether `press` is one.
    fn key_on_list(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Only a pane that asked for a file has something to take back.
        let picking = self.viewer.picking_for().is_some() && self.viewer.pick_asked();
        if picking && command::over_all(press) == Some(Command::Close) {
            self.go_split(cx);
            return true;
        }
        match self.browser.listing().scope {
            crate::library::Scope::Boards => return self.board_list_key(press.key, cx),
            crate::library::Scope::Scenes => return self.scene_list_key(press.key, cx),
            _ => {}
        }
        let Some(asked) = command::of_library(press, self.browser.tiles.picked_any()) else { return false };
        self.run(asked, window, cx);
        true
    }

    /// Does what a key asked for. In the viewer it is for the chosen pane.
    fn run(&mut self, asked: Command, window: &mut Window, cx: &mut Context<Self>) {
        // A feature turned off has no keys. Those of one on have its proof.
        let features = self.base.settings.features();
        if asked.feature().is_some_and(|feature| !features.has(feature)) {
            return;
        }
        let f = self.viewer.panes.focused();
        let viewing = self.base.nav.in_player();
        match asked {
            Command::Fullscreen => {
                // A menu may have no place in the other layout.
                self.close_menus();
                window.toggle_fullscreen();
                cx.notify();
            }
            Command::Help => self.toggle_help(cx),
            Command::Settings => self.open_settings(cx),
            Command::Search => self.browser.focus_search(window, cx),
            Command::Close => _ = self.close_menus(),
            Command::Stars(stars) => {
                if let Some(on) = features.stars() {
                    self.marker().rate(on, stars, cx);
                }
            }
            // What was copied elsewhere goes on the board that is seen, whichever has the keys.
            Command::PasteOnBoard => {
                self.boards.paste(
                    &self.base.lib,
                    &self.base.settings,
                    &mut self.base.ingest,
                    &self.base.record,
                    &self.base.home,
                    None,
                    cx,
                );
                // What comes next, such as undoing it, is meant for the board too.
                self.boards.stand.take_keys(cx);
            }
            Command::Private => self.toggle_private(cx),
            Command::Sidebar => {
                self.browser.sidebar.toggle_by_key();
                cx.notify();
            }
            Command::Unhide => self.marker().unhide_last(cx),
            Command::Split(n) => {
                // Pressing 2 again flips stacked / side by side.
                if n == 2 && self.viewer.panes.len() == 2 && viewing {
                    self.viewer.panes.put_side_by_side(!self.viewer.look().side_by_side);
                }
                self.set_split(n, cx);
            }
            Command::LittleWindow => self.toggle_pip(cx),
            Command::AddToBoard => {
                let Some(on) = features.boards() else { return };
                if viewing {
                    self.pane_to_board(on, f, cx);
                } else if self.browser.tiles.picked_any() {
                    self.drop_tiles(on, &self.browser.tiles.picked_tiles(&self.base.lib), None, cx);
                    if !self.boards.stand.is_open() {
                        self.board_place().bring(on, cx);
                    }
                } else if let Some(i) = self.browser.tiles.selected() {
                    self.tile_to_board(on, i, cx);
                }
            }
            Command::Board => self.toggle_board(cx),
            Command::Tags => {
                if let Some(on) = features.tags() {
                    match viewing {
                        true => self.open_pane_tags(on, f, window, cx),
                        false => self.open_tags(on, window, cx),
                    }
                }
            }
            Command::Move(by) => self.browser.step_selection(&self.base.lib, by),
            Command::MoveRow(by) => self.browser.vertical_selection(&self.base.lib, by),
            Command::MovePage(by) => {
                self.browser.page_selection(&self.base.lib, by * self.browser.grid.page_rows() as isize);
            }
            Command::MoveEnd(last) => self.browser.select_end(&self.base.lib, last),
            Command::Open => {
                if let Some(i) = self.browser.tiles.selected() {
                    self.open(i, cx);
                }
            }
            Command::FavoritePicked => {
                if let Some(on) = features.favorites() {
                    self.marker().toggle_favorites_picked(on, cx);
                }
            }
            Command::PickNone => self.browser.tiles.pick_no_tiles(),
            Command::Info => self.viewer.details.toggle_info(&self.viewer.panes, &self.base.lib, cx),
            Command::Clipping => self.viewer.details.toggle_clipping(&mut self.viewer.panes, cx),
            Command::SyncView => self.viewer.toggle_sync_view(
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
            Command::SyncSettings => self.viewer.toggle_sync_settings(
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
            // Up until X is let go.
            Command::Magnifier => self.loupe_at(window.mouse_position(), HeldBy::Key, cx),
            Command::Sphere => self
                .viewer
                .sight_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    f,
                )
                .cycle_sphere(cx),
            Command::Library => self.screens().browse(None, cx),
            Command::LeaveScenes => self.leave_scenes(f, cx),
            Command::NextPane => {
                self.viewer.set_focus(&mut self.base.tagging, &mut self.base.window, (f + 1) % self.viewer.panes.len());
            }
            // A book read right to left turns its pages the other way.
            Command::Step { right } => self
                .viewer
                .stepper_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    f,
                )
                .sideways(right, cx),
            Command::Mirror => self.marker().turn(f, rosier_media::turn::MIRROR, cx),
            // A quarter clockwise, or three.
            Command::Turn { back } => self.marker().turn(f, if back { 3 } else { 1 }, cx),
            // Over a picture it starts the slideshow, then pauses and resumes it.
            Command::PlayPause => self.viewer.panes.focused_pane_mut().play_pause(),
            Command::ActualSize => self
                .viewer
                .sight_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    f,
                )
                .toggle_actual_size(cx),
            Command::Slideshow => self.viewer.panes.focused_pane_mut().play_mut().toggle_slideshow(),
            Command::Order => self
                .viewer
                .stepper_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    f,
                )
                .cycle_play_order(cx),
            Command::Hide => self.marker().hide_shown(f, cx),
            Command::LockView => {
                self.viewer.panes[f].view_mut().toggle_lock();
                cx.notify();
            }
            Command::ShiftPairs => self
                .viewer
                .reader_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    f,
                )
                .shift_pages(cx),
            Command::BookView => self
                .viewer
                .reader_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    f,
                )
                .toggle(cx),
            Command::Bookmark => self
                .viewer
                .reader_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    f,
                )
                .toggle_bookmark(cx),
            Command::Mute => {
                self.viewer.panes[f].play_mut().toggle_mute();
                cx.notify();
                if self.viewer.panes.focused_pane().play.video.is_some() {
                    self.viewer
                        .film_of(
                            &mut self.base.lib,
                            &self.base.settings,
                            &mut self.base.record,
                            &self.base.nav,
                            &mut self.base.ingest,
                            &self.base.home,
                            &mut self.base.window,
                            &mut self.base.tagging,
                            &mut self.base.input,
                            f,
                        )
                        .note_volume(cx);
                }
            }
            Command::Favorite => {
                let target = self.viewer.panes.pages(&self.base.lib, f).and_then(|p| p.mark_target());
                if let Some((on, i)) = features.favorites().zip(target) {
                    self.marker().toggle_favorite(on, i, cx);
                }
            }
            Command::Scroll { down } => self
                .viewer
                .hand_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    &mut self.base.input,
                    f,
                )
                .scroll(down, cx),
            Command::Page(by) => self
                .viewer
                .stepper_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    f,
                )
                .by_hand(by, cx),
            Command::End(last) => self
                .viewer
                .stepper_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    f,
                )
                .end_by_hand(last, cx),
            Command::Volume { up } => {
                let p = self.viewer.panes.focused_pane_mut();
                let volume = p.play.volume + if up { 5.0 } else { -5.0 };
                p.play_mut().set_volume(volume);
                self.viewer
                    .film_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        &mut self.base.input,
                        f,
                    )
                    .note_volume(cx);
            }
            Command::ColumnWidth { wider } => {
                if self.viewer.panes.in_column(&self.base.lib, f) {
                    self.viewer
                        .strip_of(
                            &mut self.base.lib,
                            &self.base.settings,
                            &mut self.base.record,
                            &self.base.nav,
                            &mut self.base.ingest,
                            &self.base.home,
                            &mut self.base.window,
                            &mut self.base.tagging,
                            f,
                        )
                        .zoom(if wider { 1.15 } else { 1.0 / 1.15 }, cx);
                }
            }
            Command::Interval(by) => self.viewer.panes.focused_pane_mut().play_mut().step_interval(by),
            Command::Speed(by) => {
                self.viewer.panes.focused_pane_mut().play_mut().step_speed(by);
                self.viewer
                    .film_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        &mut self.base.input,
                        f,
                    )
                    .note_speed(cx);
            }
            Command::Frame { forward } => self.viewer.panes.focused_pane_mut().frame_step(forward),
            Command::Chapter(by) => self
                .viewer
                .film_of(
                    &mut self.base.lib,
                    &self.base.settings,
                    &mut self.base.record,
                    &self.base.nav,
                    &mut self.base.ingest,
                    &self.base.home,
                    &mut self.base.window,
                    &mut self.base.tagging,
                    &mut self.base.input,
                    f,
                )
                .step_chapter(by, cx),
            Command::NextTrack { audio } => {
                self.viewer
                    .film_of(
                        &mut self.base.lib,
                        &self.base.settings,
                        &mut self.base.record,
                        &self.base.nav,
                        &mut self.base.ingest,
                        &self.base.home,
                        &mut self.base.window,
                        &mut self.base.tagging,
                        &mut self.base.input,
                        f,
                    )
                    .cycle_track(if audio { TrackKind::Audio } else { TrackKind::Sub }, cx);
            }
            Command::Seek(by) => self.viewer.panes.focused_pane_mut().seek_by(by),
        }
    }
}

/// Listens for the side buttons over the whole window. On the root they
/// were not heard over the filmstrip or an open menu, which keep the
/// pointer from what is under them.
pub(crate) fn side_buttons(cx: &mut Context<Rosier>) -> impl gpui::IntoElement + use<> {
    let view = cx.entity().downgrade();
    crate::ui::on_window(move |window| {
        window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, _, app| {
            let gpui::MouseButton::Navigate(to) = ev.button else { return };
            if phase == gpui::DispatchPhase::Bubble {
                let forward = to == gpui::NavigationDirection::Forward;
                let _ = view.update(app, |this, cx| {
                    if !this.shell.dialog_open() {
                        this.nav_button(forward, cx);
                    }
                });
            }
        });
    })
}

/// Listens over the whole window for the magnifier's pointer and for the
/// right button let go, wherever that is.
pub(crate) fn loupe_follower(cx: &mut Context<Rosier>) -> impl gpui::IntoElement + use<> {
    let view = cx.entity().downgrade();
    crate::ui::on_window(move |window| {
        let moved = view.clone();
        window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, _, app| {
            if phase == gpui::DispatchPhase::Bubble {
                let _ = moved.update(app, |this, cx| {
                    this.viewer.magnifier.moved(
                        &this.viewer.panes,
                        &this.viewer.books,
                        &this.base.lib,
                        &this.base.settings,
                        &this.base.nav,
                        &this.base.window,
                        ev.position,
                        ev.pressed_button.is_some(),
                        cx,
                    );
                });
            }
        });
        window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, _, app| {
            if phase == gpui::DispatchPhase::Bubble && ev.button == gpui::MouseButton::Right {
                let _ = view.update(app, |this, cx| this.viewer.magnifier.let_go(HeldBy::Button, cx));
            }
        });
    })
}

impl Marker<'_> {
    /// Gives the file the keys are for `stars`. 0 takes them away.
    fn rate(&mut self, on: On<Stars>, stars: u8, cx: &mut Context<Rosier>) {
        if !self.base.nav.in_player() && self.browser.tiles.picked_any() {
            let tiles = self.browser.tiles.tiles_to_mark(&self.base.lib);
            return self.browser.set_ratings(on, self.base, &tiles, stars, cx);
        }
        let target = match self.base.nav.screen() {
            Screen::Split => {
                self.viewer.panes.pages(&self.base.lib, self.viewer.panes.focused()).and_then(|p| p.mark_target())
            }
            _ => self.browser.tiles.selected(),
        };
        if let Some(i) = target {
            let had = self.base.lib.rating(i);
            self.browser.set_rating(on, self.base, i, stars, cx);
            // Ctrl+0 is also "actual size" elsewhere: say what it did.
            if stars == 0 && had > 0 {
                let text = match self.base.lib.path(i).and_then(|p| self.base.names().file_name_of(p)) {
                    Some(name) => i18n::tf("note.unrated", &[("name", name)]),
                    None => i18n::t("note.unrated-unnamed").to_string(),
                };
                match self.base.nav.screen() {
                    Screen::Split => self.viewer.note_key(self.viewer.panes.focused(), text, cx),
                    _ => self.base.flash_note(text, cx),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shortcut_on;
    use gpui::Modifiers;

    #[test]
    fn shortcuts_take_command_on_macos_and_control_elsewhere() {
        let (control, command) = (Modifiers { control: true, ..Default::default() }, Modifiers::command());
        assert!(shortcut_on(&command, true) && !shortcut_on(&control, true), "macOS");
        assert!(shortcut_on(&control, false) && !shortcut_on(&command, false), "Windows and Linux");
    }
}
