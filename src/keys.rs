//! Keyboard shortcuts. The full list is in the help sheet (`ui_help`).

use std::time::{Duration, Instant};

use gpui::{Context, KeyDownEvent, Modifiers, Window};

use crate::app::{Rosier, Screen};
use crate::i18n;
use crate::mpv::TrackKind;
use crate::viewer::loupe::HeldBy;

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

impl Rosier {
    /// Handles the mouse's side buttons. Back goes to the previous file or page
    /// of the focused pane, forward to the next, whichever way a book reads.
    pub(crate) fn nav_button(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.screen == Screen::Split && !self.dialog_open() && self.viewer.panes.get(self.viewer.focused).is_some() {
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
                        if !this.dialog_open() {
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

    /// Whether `ev` is a key held down that repeats. X11 says so of none, and tells no key
    /// up between, so one that comes again at once without that repeats too. It goes
    /// for all windows, as one may open or close another.
    fn repeats(&mut self, ev: &KeyDownEvent) -> bool {
        // The longest that X11 is set to wait for the first repeat, more or less.
        const AGAIN: Duration = Duration::from_millis(700);
        let now = Instant::now();
        let last = self.input.key_down.replace((ev.keystroke.key.clone(), now));
        // Until any key was heard to go up, that cannot be told.
        ev.is_held
            || self.input.keys_go_up
                && last.is_some_and(|(key, at)| key == ev.keystroke.key && now.duration_since(at) < AGAIN)
    }

    /// Hears a key go down in any window, before whatever it is for. One press may come to
    /// more than one, as those the board beside the library leaves.
    pub(crate) fn key_goes_down(&mut self, ev: &KeyDownEvent) {
        self.input.key_repeats = self.repeats(ev);
    }

    /// Hears that a key went up, in any window.
    pub(crate) fn key_went_up(&mut self) {
        (self.input.key_down, self.input.keys_go_up) = (None, true);
    }

    /// Whether the board or a text box takes `key`. The few shortcuts that work inside a box run
    /// here.
    fn key_is_anothers(
        &mut self,
        key: &str,
        mods: &gpui::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The board beside the library has its own. Those of the window go on.
        if let Some(board) = &self.boards.dock
            && self.screen == Screen::Browse
            && !self.dialog_open()
            && board.read(cx).has_keys(window, cx)
        {
            let writes = board.read(cx).writes();
            let of_window = matches!(key, "g" | "f11") && !writes
                || shortcut(mods) && matches!(key, "f" | "b" | ",")
                || shortcut(mods) && mods.shift && key == "n";
            if !of_window {
                return true;
            }
        }
        // Letters typed in the search box are its text, not shortcuts.
        // The box handles its own keys (Esc, Enter) before this.
        // A dialog opened while the box had the keys takes them back.
        let covered = self.dialog_open();
        if self.browser.search.read(cx).is_focused(window) {
            if covered {
                window.focus(&self.window.focus, cx);
            } else {
                if key == "f" && shortcut(mods) {
                    self.focus_search(window, cx);
                }
                if key == "," && shortcut(mods) {
                    window.focus(&self.window.focus, cx);
                    self.open_settings(cx);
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
        let key = ev.keystroke.key.as_str();
        let mods = &ev.keystroke.modifiers;
        if self.key_is_anothers(key, mods, window, cx) {
            return;
        }
        // For the E2E shots where keys came in and changed nothing (macOS,
        // the library after a sidebar click): what could have held them. What is typed
        // into a box, such as a password in the settings, is in no log.
        if self.window.focus.is_focused(window) {
            log::info!(
                "key {key} on {:?}: help {} settings {} remove {} menus layout {} pane {:?} top {}",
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
        if self.key_over(ev, window, cx) || self.key_on_library(key, mods, cx) {
            return;
        }
        // Ctrl+1 to 5 rate the selected file (or the focused pane's), Ctrl+0
        // takes the stars away. Plain 1, 2 and 4 pick the panes.
        if shortcut(mods)
            && let Some(stars) = key.parse::<u8>().ok().filter(|&n| n <= 5)
            && self.screen != Screen::Onboarding
        {
            self.rate_by_key(stars, cx);
            return;
        }
        // What was copied elsewhere goes on the board that is seen, whichever has the keys.
        if key == "v" && shortcut(mods) && self.board_seen() {
            if !ev.is_held {
                self.paste_on_board(None, cx);
                // What comes next, such as undoing it, is meant for the board too.
                self.board_takes_keys(cx);
            }
            return;
        }
        // Private mode, on any screen but the first.
        if key == "n" && shortcut(mods) && mods.shift && self.screen != Screen::Onboarding {
            self.toggle_private(cx);
            return;
        }
        // The first screen has no sidebar to hide.
        if key == "b" && shortcut(mods) && self.screen != Screen::Onboarding {
            self.browser.sidebar.visible = !self.browser.sidebar.visible;
            self.browser.sidebar.cursor = None;
            cx.notify();
            return;
        }
        if self.screen == Screen::Onboarding {
            // Enter presses the button that wears it: "Add folder…" until a
            // folder is there, then "Open".
            if key == "enter" && !mods.modified() {
                if self.ingest.pending_sources.is_empty() {
                    self.add_folders(cx);
                } else {
                    self.finish_folder_step(cx);
                }
            }
            return;
        }
        // A letter, digit or sign held with Ctrl (Command on macOS) or Alt
        // is no plain key: Ctrl+S started a slideshow, Ctrl+C turned the
        // subtitles, Command+H went back. Only the turn (Ctrl+R), bringing a
        // hidden file back (Ctrl+Z) and the column's width (Ctrl+plus and
        // minus) take them below.
        let held = mods.control || mods.platform || mods.alt;
        if held && key.chars().count() == 1 && !(shortcut(mods) && matches!(key, "r" | "z" | "=" | "+" | "-")) {
            return;
        }
        // An empty pane plays nothing: what these set went unseen and held
        // for the picture chosen next.
        let plays = matches!(
            key,
            "space" | "s" | "m" | "r" | "z" | "=" | "+" | "-" | "<" | ">" | "," | "." | "backspace" | "[" | "]"
        );
        if self.screen == Screen::Split
            && plays
            && !shortcut(mods)
            && self.viewer.panes[self.viewer.focused].current().is_none()
        {
            return;
        }
        if self.screen == Screen::Split && !mods.modified() && self.recent_key(key, cx) {
            return;
        }
        match key {
            "z" if shortcut(mods) => self.unhide_last(cx),
            "1" => self.set_split(1, cx),
            "2" => {
                // Pressing 2 again flips stacked / side by side.
                if self.split() == 2 && self.screen == Screen::Split {
                    self.viewer.split_side = !self.viewer.split_side;
                }
                self.set_split(2, cx);
            }
            "4" => self.set_split(4, cx),
            "p" => self.toggle_pip(cx),
            "g" if mods.shift && self.screen == Screen::Split => self.pane_to_board(self.viewer.focused, cx),
            "g" if mods.shift && !self.browser.picks.files.is_empty() => {
                self.drop_tiles(&self.picked_tiles(), None, cx);
                if !self.board_open() {
                    self.bring_board(cx);
                }
            }
            "g" if mods.shift => {
                if let Some(i) = self.browser.selected {
                    self.tile_to_board(i, cx);
                }
            }
            "g" => self.toggle_board(cx),
            "t" if self.screen == Screen::Browse && !mods.modified() => self.open_tags(window, cx),
            "t" if self.screen == Screen::Split && !mods.modified() => {
                self.open_pane_tags(self.viewer.focused, window, cx);
            }
            _ => {
                let known = match self.screen {
                    Screen::Split => self.viewer_key(key, mods, window, cx),
                    _ => self.library_key(key, mods, cx),
                };
                if !known {
                    return;
                }
            }
        }
        cx.notify();
    }

    /// The keys while something lies over the screen, which keeps them from what
    /// is behind it, and those that open or close that. Whether `ev` was one.
    fn key_over(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = ev.keystroke.key.as_str();
        let mods = &ev.keystroke.modifiers;
        if self.shell.settings_window.is_some() && key != "f11" {
            self.settings_key(ev, window, cx);
            return true;
        }
        if self.screen == Screen::Browse
            && key == "f"
            && shortcut(mods)
            && !self.menu_open()
            && !self.shell.show_help
            && self.shell.confirm_remove.is_none()
            && self.shell.folder_menu.is_none()
        {
            self.focus_search(window, cx);
            return true;
        }
        // Keys that turn something on and off act once for each press. Held
        // down they repeat, and flipped it back and forth. Delete held would
        // hide one file after another, and stars go to the file that took the
        // place of one gone from the list. Escape goes one step back.
        const TOGGLES: [&str; 26] = [
            "f11", "?", "space", "p", "f", "m", "2", "i", "o", "y", "v", "s", "r", "z", "b", "d", "n", "c", "a", "x",
            "e", "delete", "escape", "0", "g", "t",
        ];
        let stars = shortcut(mods) && key.parse::<u8>().is_ok();
        if ev.is_held && (stars || TOGGLES.contains(&key) || key == "h" && mods.shift) {
            return true;
        }
        // The remove dialog takes the keys while it is open: Enter removes,
        // Esc keeps the folder, the rest do nothing behind it.
        if self.shell.confirm_remove.is_some() {
            match key {
                "enter" => self.confirm_remove_source(cx),
                "escape" => self.cancel_remove_source(cx),
                _ => {}
            }
            return true;
        }
        if key == "f11"
            || (key == "escape"
                && window.is_fullscreen()
                && !self.shell.show_help
                && !self.menu_open()
                && !self.shell.layout_open)
        {
            // A menu may have no place in the other layout.
            self.close_menus();
            window.toggle_fullscreen();
            cx.notify();
            return true;
        }
        if key == "?" || (key == "/" && mods.shift) || (self.shell.show_help && key == "escape") {
            self.toggle_help(cx);
            return true;
        }
        // The shortcut sheet covers the screen: the keys stay with it
        // instead of acting on what is behind. It scrolls with the keys that
        // page through a list.
        if self.shell.show_help {
            if self.scroll_help(key) {
                cx.notify();
            }
            return true;
        }
        // A menu open: Esc closes it, and only it; the other keys stay with
        // it rather than moving or opening what is behind it. In the folder
        // menu they also move through its rows and pick one.
        if key == "escape" && self.close_menus() {
            cx.notify();
            return true;
        }
        if self.shell.folder_menu.is_some() {
            self.folder_menu_key(key, cx);
            return true;
        }
        if self.browser.tagging.open.is_some() || self.browser.tagging.menu.is_some() {
            self.tags_key(key, window, cx);
            return true;
        }
        // The fit menu shows the keys of some of its rows.
        let of_row = key == "0" && !mods.modified()
            || key == "r" && shortcut(mods)
            || key == "h" && mods.shift && !shortcut(mods);
        let of_menu = of_row && self.shell.pane_menu.is_some_and(|(_, menu)| menu == crate::app::PaneMenu::Fit);
        if self.menu_open() && !of_menu {
            return true;
        }
        if key == "," && shortcut(mods) {
            self.open_settings(cx);
            return true;
        }
        false
    }

    /// Whether `key` went to the sidebar, or picked a tile in view for what acts on
    /// the selection.
    fn key_on_library(&mut self, key: &str, mods: &Modifiers, cx: &mut Context<Self>) -> bool {
        // Tab gives the keys to the sidebar. There the arrows, Home, End and
        // Enter move through its rows, and the rest act as on the tiles.
        if self.screen == Screen::Browse && !mods.modified() {
            if key == "tab" {
                self.toggle_side_focus();
                cx.notify();
                return true;
            }
            if self.browser.sidebar.cursor.is_some() && self.sidebar_drawn() && self.side_key(key, cx) {
                cx.notify();
                return true;
            }
        }
        // The library scrolled away from the selection: the first F, Enter
        // or Ctrl+digit selects a tile in view (as the arrows do), so it
        // never acts on a file off screen.
        let acts_on_selection = (!mods.modified() && matches!(key, "f" | "enter" | "t"))
            || (shortcut(mods) && key.parse::<u8>().is_ok_and(|n| n <= 5));
        // Those picked are meant wherever they are.
        let of_picked = key != "enter" && !self.browser.picks.files.is_empty();
        if self.screen == Screen::Browse && acts_on_selection && !of_picked && self.select_in_view() {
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

    /// The keys of the library. Whether `key` is one.
    fn library_key(&mut self, key: &str, mods: &Modifiers, cx: &mut Context<Self>) -> bool {
        match key {
            // Only a pane that asked for a file has something to take back.
            "escape" if self.viewer.picking_for.is_some() && self.viewer.pick_asked => self.go_split(cx),
            _ if self.browser.scope == crate::library::Scope::Boards => return self.board_list_key(key, cx),
            _ if self.browser.scope == crate::library::Scope::Scenes => return self.scene_list_key(key, cx),
            "right" | "l" => self.step_selection(1),
            "left" | "h" => self.step_selection(-1),
            "down" | "j" => self.vertical_selection(1),
            "up" | "k" => self.vertical_selection(-1),
            "pagedown" => self.page_selection(self.page_rows() as isize),
            "pageup" => self.page_selection(-(self.page_rows() as isize)),
            "home" => self.select_end(false),
            "end" => self.select_end(true),
            "enter" => {
                if let Some(i) = self.browser.selected {
                    self.open(i, cx);
                }
            }
            "f" if !mods.modified() => self.toggle_favorites_picked(cx),
            "escape" if !self.browser.picks.files.is_empty() => self.pick_no_tiles(),
            _ => return false,
        }
        true
    }

    /// The keys of the viewer, for the chosen pane. Whether `key` is one.
    fn viewer_key(&mut self, key: &str, mods: &Modifiers, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let f = self.viewer.focused;
        match key {
            "i" => self.toggle_info(cx),
            "o" if !mods.modified() => self.toggle_clipping(cx),
            "y" => self.toggle_sync_view(cx),
            "e" if !mods.modified() => self.toggle_sync_settings(cx),
            // The magnifier, up until X is let go.
            "x" if !mods.modified() => self.loupe_at(window.mouse_position(), HeldBy::Key, cx),
            "v" if !mods.modified() => self.cycle_sphere(self.viewer.focused, cx),
            "escape" => self.go_browse(None, cx),
            "enter" if self.viewer.panes[f].reel.is_some() => self.leave_scenes(f, cx),
            "tab" => self.set_focus((f + 1) % self.viewer.panes.len()),
            // A book read right to left turns its pages the other way.
            "right" | "l" => self.step_by_hand(f, self.screen_step(f, true), cx),
            "h" if mods.shift && !shortcut(mods) => self.turn_picture(f, crate::turn::MIRROR, cx),
            "left" | "h" => self.step_by_hand(f, self.screen_step(f, false), cx),
            // Images: Space starts the slideshow, then pauses/resumes it.
            // Video and animation: play/pause.
            "space" => self.viewer.panes[f].play_pause(),
            "0" => self.toggle_actual_size(f, cx),
            "s" => self.viewer.panes[f].toggle_slideshow(),
            // Ctrl+R turns the picture a quarter clockwise, with Shift back.
            "r" if shortcut(mods) => self.turn_picture(f, if mods.shift { 3 } else { 1 }, cx),
            "r" => self.cycle_play_order(f, cx),
            "delete" if !mods.modified() => self.hide_shown(f, cx),
            "z" => self.toggle_lock_view(f, cx),
            "b" if mods.shift && !shortcut(mods) => self.shift_pages(f, cx),
            "d" if !mods.modified() => self.toggle_bookmark(f, cx),
            "b" if !shortcut(mods) => self.toggle_book(f, cx),
            "m" => {
                self.toggle_mute(f, cx);
                if self.viewer.panes[f].video.is_some() {
                    self.note_volume(f, cx);
                }
            }
            "f" if !mods.modified() => {
                if let Some(i) = self.mark_target(f) {
                    self.toggle_favorite(i, cx);
                }
            }
            // Vertical scroll: the arrows move the column a little.
            "up" | "down" if self.strip_at(f).is_some() => {
                let step = self.viewer.panes[f].rect.3 * ARROW_SCROLL;
                let at = |p: &crate::pane::Pane| (p.page, p.pos, p.column.scroll);
                let before = at(&self.viewer.panes[f]);
                self.scroll_strip(f, if key == "down" { step } else { -step }, cx);
                // Scrolled back from the end, a slideshow glides on (as with
                // the wheel); still at the end, its wait goes on.
                if at(&self.viewer.panes[f]) != before {
                    self.viewer.panes[f].column.stopped = false;
                }
            }
            // Pictures and books: Page Up/Down step like Left/Right (a
            // screen in vertical scroll), Home/End go to the first or last.
            // A playing video keeps them for chapters.
            "pageup" | "pagedown" if self.viewer.panes[f].video.is_none() => {
                self.step_by_hand(f, if key == "pagedown" { 1 } else { -1 }, cx);
            }
            "home" | "end" if self.viewer.panes[f].video.is_none() => self.end_by_hand(f, key == "end", cx),
            // The volume is a video's: over a picture, Up and Down do nothing.
            "up" | "down" if self.viewer.panes[f].video.is_some() => {
                let p = &mut self.viewer.panes[f];
                p.set_volume(p.volume + if key == "up" { 5.0 } else { -5.0 });
                self.note_volume(f, cx);
            }
            // Ctrl + plus and minus: a column of pages wider or narrower.
            "=" | "+" | "-" if shortcut(mods) => {
                if self.strip_at(f).is_some() {
                    self.zoom_strip(f, if key == "-" { 1.0 / 1.15 } else { 1.15 }, cx);
                }
            }
            "=" | "+" => self.viewer.panes[f].step_interval(1),
            "-" => self.viewer.panes[f].step_interval(-1),
            // Shifted "," and "." ("<" and ">") change the speed; Backspace
            // goes back to normal. Unshifted, they step one frame.
            "<" | ">" | "," | "." if mods.shift || key == "<" || key == ">" => {
                self.viewer.panes[f].step_speed(if key == ">" || key == "." { 1 } else { -1 });
                self.note_speed(f, cx);
            }
            "backspace" => {
                self.viewer.panes[f].step_speed(0);
                self.note_speed(f, cx);
            }
            "," | "." => self.viewer.panes[f].frame_step(key == "."),
            "pageup" | "pagedown" => self.step_chapter(f, if key == "pagedown" { 1 } else { -1 }, cx),
            "c" | "a" if self.viewer.panes[f].video.is_some() => {
                self.cycle_track(f, if key == "a" { TrackKind::Audio } else { TrackKind::Sub }, cx);
            }
            "]" | "[" => self.viewer.panes[f].seek_by(if key == "]" { 10.0 } else { -10.0 }),
            _ => return false,
        }
        true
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
                let into = |start: &f64| v.status().0 - start > crate::video::INTO_CHAPTER;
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
