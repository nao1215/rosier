//! Keyboard shortcuts. The full list is in the help sheet (`ui_help`).

use std::time::{Duration, Instant};

use gpui::{Context, KeyDownEvent, Modifiers, Window};

use crate::app::{Over, Rosier, Screen};
use crate::command::{self, Command, Press, Viewing};
use crate::i18n;
use crate::viewer::loupe::HeldBy;
use rosier_media::mpv::TrackKind;

/// How far Up and Down move a vertical scroll, as a part of the pane's height.
const ARROW_SCROLL: f32 = 0.15;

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
        if self.screen == Screen::Split
            && !self.shell.dialog_open()
            && self.viewer.panes.get(self.viewer.focused).is_some()
        {
            self.step_by_hand(self.viewer.focused, if forward { 1 } else { -1 }, cx);
        }
    }

    /// Listens for the side buttons over the whole window. On the root they
    /// were not heard over the filmstrip or an open menu, which keep the
    /// pointer from what is under them.
    pub(crate) fn side_buttons(&self, cx: &mut Context<Self>) -> impl gpui::IntoElement + use<> {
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
    pub(crate) fn loupe_follower(&self, cx: &mut Context<Self>) -> impl gpui::IntoElement + use<> {
        let view = cx.entity().downgrade();
        crate::ui::on_window(move |window| {
            let moved = view.clone();
            window.on_mouse_event(move |ev: &gpui::MouseMoveEvent, phase, _, app| {
                if phase == gpui::DispatchPhase::Bubble {
                    let _ =
                        moved.update(app, |this, cx| this.loupe_moved(ev.position, ev.pressed_button.is_some(), cx));
                }
            });
            window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, _, app| {
                if phase == gpui::DispatchPhase::Bubble && ev.button == gpui::MouseButton::Right {
                    let _ = view.update(app, |this, cx| this.loupe_down(HeldBy::Button, cx));
                }
            });
        })
    }

    /// Whether the board or a text box takes `press`. The few shortcuts that work inside a box
    /// run here.
    fn key_is_anothers(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // The board beside the library has its own. Those of the window go on.
        if let Some(board) = &self.boards.dock
            && self.screen == Screen::Browse
            && !self.shell.dialog_open()
            && board.read(cx).has_keys(window, cx)
            && !command::passes_board(press, board.read(cx).writes())
        {
            return true;
        }
        // Letters typed in the search box are its text, not shortcuts.
        // The box handles its own keys (Esc, Enter) before this.
        // A dialog opened while the box had the keys takes them back.
        let covered = self.shell.dialog_open();
        if self.browser.search.read(cx).is_focused(window) {
            if covered {
                window.focus(&self.window.focus, cx);
            } else {
                match command::over_all(press) {
                    Some(Command::Search) => self.focus_search(window, cx),
                    Some(Command::Settings) => {
                        window.focus(&self.window.focus, cx);
                        self.open_settings(cx);
                    }
                    _ => {}
                }
                return true;
            }
        }
        // So are those of a tag's name.
        let names = self.browser.tagging.writing.as_ref().map(|(_, i)| i).into_iter();
        let mut names = names.chain(self.browser.keeping.writing.as_ref().map(|(_, i)| i));
        names.any(|input| input.read(cx).is_focused(window))
    }

    pub(crate) fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ev = &KeyDownEvent { is_held: self.input.key_repeats, ..ev.clone() };
        if self.shell.locked.is_some() {
            return self.locked_key(ev, window, cx);
        }
        let press = press_of(ev);
        if self.key_is_anothers(press, window, cx) {
            return;
        }
        // For the E2E shots where keys came in and changed nothing (macOS,
        // the library after a sidebar click): what could have held them. What is typed
        // into a box, such as a password in the settings, is in no log.
        if self.window.focus.is_focused(window) {
            log::info!(
                "key {} on {:?}: help {} settings {} remove {} menus layout {} pane {:?} top {}",
                press.key,
                self.screen,
                self.shell.show_help,
                self.shell.settings_window.is_some(),
                self.shell.confirm_remove.is_some(),
                self.shell.layout_open,
                self.shell.pane_menu,
                self.shell.top_more
            );
        }
        // Over whatever is open, but not while a letter goes into a box.
        if crate::ui_lock::is_lock_key(&ev.keystroke) && self.window.focus.is_focused(window) {
            if !ev.is_held {
                self.lock(cx);
            }
            return;
        }
        if self.key_over(ev, window, cx) || self.key_on_library(press, cx) {
            return;
        }
        let first = self.screen == Screen::Onboarding;
        let asked = command::of_window(press, self.board_seen());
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
        let viewing = self.screen == Screen::Split;
        if viewing && command::is_for_playing(press) && self.viewer.panes[self.viewer.focused].current().is_none() {
            return;
        }
        if viewing && press.plain && self.recent_key(press.key, cx) {
            return;
        }
        if let Some(asked) = command::of_both(press) {
            self.run(asked, window, cx);
        } else if viewing {
            let Some(asked) = command::of_viewer(press, self.viewing()) else { return };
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
            if self.ingest.pending_sources.is_empty() {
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
        if self.shell.settings_window.is_some() && asked != Some(Command::Fullscreen) {
            self.settings_key(ev, window, cx);
            return true;
        }
        let over = self.over();
        if asked == Some(Command::Search) && self.screen == Screen::Browse && over == Over::Nothing {
            self.focus_search(window, cx);
            return true;
        }
        if ev.is_held && press.acts_once() {
            return true;
        }
        if over == Over::Remove {
            // Enter removes, Esc keeps the folder, the rest do nothing behind it.
            match asked {
                Some(Command::Close) => self.cancel_remove_source(cx),
                _ if command::of_library(press, false) == Some(Command::Open) => self.confirm_remove_source(cx),
                _ => {}
            }
            return true;
        }
        match asked {
            Some(Command::Fullscreen) => self.run(Command::Fullscreen, window, cx),
            Some(Command::Close) if window.is_fullscreen() && over == Over::Nothing && !self.shell.layout_open => {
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
            _ if over == Over::Menu && !(self.shell.fit_menu_open() && command::is_in_fit_menu(press)) => {}
            Some(Command::Settings) => self.run(Command::Settings, window, cx),
            _ => return false,
        }
        true
    }

    /// Whether `press` went to the sidebar, or picked a tile in view for what acts on
    /// the selection.
    fn key_on_library(&mut self, press: Press, cx: &mut Context<Self>) -> bool {
        if self.screen != Screen::Browse {
            return false;
        }
        // In the sidebar the arrows, Home, End and Enter move through its rows, and the rest
        // act as on the tiles.
        if command::is_to_sidebar(press) {
            self.toggle_side_focus();
            cx.notify();
            return true;
        }
        let in_sidebar = press.plain && self.browser.sidebar.cursor.is_some() && self.browser.sidebar_drawn();
        if in_sidebar && self.side_key(press.key, cx) {
            cx.notify();
            return true;
        }
        // The library scrolled away from the selection: the first F, Enter
        // or Ctrl+digit selects a tile in view (as the arrows do), so it
        // never acts on a file off screen.
        // Those picked are meant wherever they are.
        let opens = command::of_library(press, false) == Some(Command::Open);
        let of_picked = !opens && !self.browser.picks.files.is_empty();
        if command::acts_on_selected(press) && !of_picked && self.select_in_view() {
            cx.notify();
            return true;
        }
        false
    }

    /// Gives the file the keys are for `stars`. 0 takes them away.
    fn rate_by_key(&mut self, stars: u8, cx: &mut Context<Self>) {
        if self.screen != Screen::Split && !self.browser.picks.files.is_empty() {
            return self.set_ratings(&self.tiles_to_mark(), stars, cx);
        }
        let target = match self.screen {
            Screen::Split => self.mark_target(self.viewer.focused),
            _ => self.browser.selected,
        };
        if let Some(i) = target {
            let had = self.lib.rating(i);
            self.set_rating(i, stars, cx);
            // Ctrl+0 is also "actual size" elsewhere: say what it did.
            if stars == 0 && had > 0 {
                let text = match self.lib.path(i).and_then(|p| self.file_name_of(p)) {
                    Some(name) => i18n::tf("note.unrated", &[("name", name)]),
                    None => i18n::t("note.unrated-unnamed").to_string(),
                };
                match self.screen {
                    Screen::Split => self.note_key(self.viewer.focused, text, cx),
                    _ => self.flash_note(text, cx),
                }
            }
        }
    }

    /// The keys of the library's list. Whether `press` is one.
    fn key_on_list(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Only a pane that asked for a file has something to take back.
        let picking = self.viewer.picking_for.is_some() && self.viewer.pick_asked;
        if picking && command::over_all(press) == Some(Command::Close) {
            self.go_split(cx);
            return true;
        }
        match self.browser.scope {
            crate::library::Scope::Boards => return self.board_list_key(press.key, cx),
            crate::library::Scope::Scenes => return self.scene_list_key(press.key, cx),
            _ => {}
        }
        let Some(asked) = command::of_library(press, !self.browser.picks.files.is_empty()) else { return false };
        self.run(asked, window, cx);
        true
    }

    /// What the chosen pane has that keys go by.
    fn viewing(&self) -> Viewing {
        let p = &self.viewer.panes[self.viewer.focused];
        Viewing {
            video: p.video.is_some(),
            scenes: p.reel.is_some(),
            column: self.strip_at(self.viewer.focused).is_some(),
        }
    }

    /// Does what a key asked for. In the viewer it is for the chosen pane.
    fn run(&mut self, asked: Command, window: &mut Window, cx: &mut Context<Self>) {
        let f = self.viewer.focused;
        let viewing = self.screen == Screen::Split;
        match asked {
            Command::Fullscreen => {
                // A menu may have no place in the other layout.
                self.close_menus();
                window.toggle_fullscreen();
                cx.notify();
            }
            Command::Help => self.toggle_help(cx),
            Command::Settings => self.open_settings(cx),
            Command::Search => self.focus_search(window, cx),
            Command::Close => _ = self.close_menus(),
            Command::Stars(stars) => self.rate_by_key(stars, cx),
            // What was copied elsewhere goes on the board that is seen, whichever has the keys.
            Command::PasteOnBoard => {
                self.paste_on_board(None, cx);
                // What comes next, such as undoing it, is meant for the board too.
                self.board_takes_keys(cx);
            }
            Command::Private => self.toggle_private(cx),
            Command::Sidebar => {
                self.browser.sidebar.toggle();
                self.browser.sidebar.give_keys_back();
                cx.notify();
            }
            Command::Unhide => self.unhide_last(cx),
            Command::Split(n) => {
                // Pressing 2 again flips stacked / side by side.
                if n == 2 && self.viewer.split() == 2 && viewing {
                    self.viewer.put_side_by_side(!self.viewer.split_side);
                }
                self.set_split(n, cx);
            }
            Command::LittleWindow => self.toggle_pip(cx),
            Command::AddToBoard if viewing => self.pane_to_board(f, cx),
            Command::AddToBoard if !self.browser.picks.files.is_empty() => {
                self.drop_tiles(&self.picked_tiles(), None, cx);
                if !self.board_open() {
                    self.bring_board(cx);
                }
            }
            Command::AddToBoard => {
                if let Some(i) = self.browser.selected {
                    self.tile_to_board(i, cx);
                }
            }
            Command::Board => self.toggle_board(cx),
            Command::Tags if viewing => self.open_pane_tags(f, window, cx),
            Command::Tags => self.open_tags(window, cx),
            Command::Move(by) => self.step_selection(by),
            Command::MoveRow(by) => self.vertical_selection(by),
            Command::MovePage(by) => self.page_selection(by * self.browser.page_rows() as isize),
            Command::MoveEnd(last) => self.select_end(last),
            Command::Open => {
                if let Some(i) = self.browser.selected {
                    self.open(i, cx);
                }
            }
            Command::FavoritePicked => self.toggle_favorites_picked(cx),
            Command::PickNone => self.browser.pick_no_tiles(),
            Command::Info => self.toggle_info(cx),
            Command::Clipping => self.toggle_clipping(cx),
            Command::SyncView => self.toggle_sync_view(cx),
            Command::SyncSettings => self.toggle_sync_settings(cx),
            // Up until X is let go.
            Command::Magnifier => self.loupe_at(window.mouse_position(), HeldBy::Key, cx),
            Command::Sphere => self.cycle_sphere(f, cx),
            Command::Library => self.go_browse(None, cx),
            Command::LeaveScenes => self.leave_scenes(f, cx),
            Command::NextPane => self.set_focus((f + 1) % self.viewer.panes.len()),
            // A book read right to left turns its pages the other way.
            Command::Step { right } => self.step_by_hand(f, self.screen_step(f, right), cx),
            Command::Mirror => self.turn_picture(f, rosier_media::turn::MIRROR, cx),
            // A quarter clockwise, or three.
            Command::Turn { back } => self.turn_picture(f, if back { 3 } else { 1 }, cx),
            // Over a picture it starts the slideshow, then pauses and resumes it.
            Command::PlayPause => self.viewer.panes[f].play_pause(),
            Command::ActualSize => self.toggle_actual_size(f, cx),
            Command::Slideshow => self.viewer.panes[f].toggle_slideshow(),
            Command::Order => self.cycle_play_order(f, cx),
            Command::Hide => self.hide_shown(f, cx),
            Command::LockView => self.toggle_lock_view(f, cx),
            Command::ShiftPairs => self.shift_pages(f, cx),
            Command::BookView => self.toggle_book(f, cx),
            Command::Bookmark => self.toggle_bookmark(f, cx),
            Command::Mute => {
                self.toggle_mute(f, cx);
                if self.viewer.panes[f].video.is_some() {
                    self.note_volume(f, cx);
                }
            }
            Command::Favorite => {
                if let Some(i) = self.mark_target(f) {
                    self.toggle_favorite(i, cx);
                }
            }
            Command::Scroll { down } => self.scroll_by_key(f, down, cx),
            Command::Page(by) => self.step_by_hand(f, by, cx),
            Command::End(last) => self.end_by_hand(f, last, cx),
            Command::Volume { up } => {
                let p = &mut self.viewer.panes[f];
                p.set_volume(p.volume + if up { 5.0 } else { -5.0 });
                self.note_volume(f, cx);
            }
            Command::ColumnWidth { wider } => {
                if self.strip_at(f).is_some() {
                    self.zoom_strip(f, if wider { 1.15 } else { 1.0 / 1.15 }, cx);
                }
            }
            Command::Interval(by) => self.viewer.panes[f].step_interval(by),
            Command::Speed(by) => {
                self.viewer.panes[f].step_speed(by);
                self.note_speed(f, cx);
            }
            Command::Frame { forward } => self.viewer.panes[f].frame_step(forward),
            Command::Chapter(by) => self.step_chapter(f, by, cx),
            Command::NextTrack { audio } => {
                self.cycle_track(f, if audio { TrackKind::Audio } else { TrackKind::Sub }, cx);
            }
            Command::Seek(by) => self.viewer.panes[f].seek_by(by),
        }
    }

    /// Moves the column of pane `f` a little.
    fn scroll_by_key(&mut self, f: usize, down: bool, cx: &mut Context<Self>) {
        let step = self.viewer.panes[f].rect.3 * ARROW_SCROLL;
        let at = |p: &crate::pane::Pane| (p.page, p.pos, p.column.scroll);
        let before = at(&self.viewer.panes[f]);
        self.scroll_strip(f, if down { step } else { -step }, cx);
        // Scrolled back from the end, a slideshow glides on, as with
        // the wheel. Still at the end, its wait goes on.
        if at(&self.viewer.panes[f]) != before {
            self.viewer.panes[f].column.go_on();
        }
    }

    /// Goes `delta` chapters on in the video of pane `f`.
    ///
    /// Without chapters it is the next or previous file, as over a picture. Until
    /// mpv has read the file (no duration yet), whether it has chapters is
    /// unknown, and the key does nothing. A lone video stays (see `advance`), and
    /// only the panes in sync with it go on.
    fn step_chapter(&mut self, f: usize, delta: isize, cx: &mut Context<Self>) {
        let p = &self.viewer.panes[f];
        if p.reel.is_some() {
            return self.step_by_hand(f, delta, cx);
        }
        let chapters = p.video.as_ref().map_or_default(|v| v.chapters());
        match &p.video {
            Some(v) if !chapters.is_empty() => {
                // The chapter it goes to: from the one mpv plays now.
                // Guessed from the time shown, a step just before a
                // chapter was taken for one a chapter further.
                let now = v.chapter().unwrap_or(0) as isize;
                // Back from well into a chapter is to its start.
                let into = |start: &f64| v.status().0 - start > rosier_media::video::INTO_CHAPTER;
                let to_start = delta < 0 && usize::try_from(now).is_ok_and(|k| chapters.get(k).is_some_and(into));
                let to = if to_start { now } else { now + delta };
                v.step_chapter(delta as i32);
                if (0..chapters.len() as isize).contains(&to) {
                    let text =
                        i18n::tf("note.chapter", &[("n", (to + 1).to_string()), ("total", chapters.len().to_string())]);
                    // A chapter past B leaves the A-B loop, as any
                    // seek past it does.
                    self.viewer.panes[f].leave_ab_past(chapters[to as usize]);
                    self.note_key(f, text, cx);
                }
            }
            Some(_) if p.time.1 <= 0.0 => {}
            _ => self.step_by_hand(f, delta, cx),
        }
    }
}

impl Rosier {
    /// Says the speed of a video or animation over its pane: "1.5×".
    fn note_speed(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.viewer.panes[ix].video.is_some() || self.viewer.panes[ix].is_animation() {
            let text = i18n::times(self.viewer.panes[ix].speed);
            self.note_key(ix, text, cx);
        }
    }

    /// Says a video's volume over its pane, or that it is muted.
    fn note_volume(&mut self, ix: usize, cx: &mut Context<Self>) {
        let p = &self.viewer.panes[ix];
        let text = if p.muted {
            i18n::t("note.muted").to_string()
        } else {
            i18n::tf("note.volume", &[("n", format!("{:.0}", p.volume))])
        };
        self.note_key(ix, text, cx);
    }
}

impl crate::app::Input {
    /// Whether `ev` is a key held down that repeats. X11 says so of none, and tells no key
    /// up between, so one that comes again at once without that repeats too. It goes
    /// for all windows, as one may open or close another.
    fn repeats(&mut self, ev: &KeyDownEvent) -> bool {
        // The longest that X11 is set to wait for the first repeat, more or less.
        const AGAIN: Duration = Duration::from_millis(700);
        let now = Instant::now();
        let last = self.key_down.replace((ev.keystroke.key.clone(), now));
        // Until any key was heard to go up, that cannot be told.
        ev.is_held
            || self.keys_go_up
                && last.is_some_and(|(key, at)| key == ev.keystroke.key && now.duration_since(at) < AGAIN)
    }

    /// Hears a key go down in any window, before whatever it is for. One press may come to
    /// more than one, as those the board beside the library leaves.
    pub(crate) fn key_goes_down(&mut self, ev: &KeyDownEvent) {
        self.key_repeats = self.repeats(ev);
    }

    /// Hears that a key went up, in any window.
    pub(crate) fn key_went_up(&mut self) {
        (self.key_down, self.keys_go_up) = (None, true);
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
