//! The window itself, and how it looks.

use gpui::{App, Context, FocusHandle, Window};

use crate::home::Home;
use crate::{i18n, theme, ui};

mod backdrop;

pub(crate) struct MainWindow {
    /// Height of rosier's own title bar. It is 0 unless the desktop leaves
    /// window decorations to the app (GNOME on Wayland).
    titlebar_h: f32,
    /// The main window, so PiP can bring it forward.
    main: Option<gpui::AnyWindowHandle>,
    was_active: bool,
    /// What the system was last told the window is called.
    name: String,
    /// Whether any of the window can be seen (it is not minimized, say).
    visible: bool,
    /// The physical pixels in one of the window's, as it was drawn last.
    scale: f32,
    /// Light or dark as chosen in the settings; None follows the system.
    scheme_choice: Option<bool>,
    /// The display language follows the system's (none was chosen).
    lang_system: bool,
    /// Onboarding: add rosier to the app menu when done.
    register_app: bool,
    backdrop: backdrop::Backdrop,
    ticks: u32,
    focus: FocusHandle,
    /// A box that had the keys is gone, so they go back to the window.
    keys_back: bool,
    /// Where the window is, and whether it is maximized, as it was drawn last. One in full
    /// screen comes back maximized.
    place: Option<crate::session::WindowPlace>,
    /// Where the window was drawn last, and whether maximized, to look its screen up as it moves.
    seen: Option<([i32; 4], bool)>,
    /// Frames drawn, to look the screen up again every `SCREEN_AGAIN` of them.
    frames: u32,
}

/// How large the window first opens.
const FIRST: gpui::Size<gpui::Pixels> = gpui::size(gpui::px(1440.0), gpui::px(920.0));

/// One screen as the window may open on it: where it is, the id to open it with, and the id that
/// lasts from one start to the next.
pub(crate) type Screen<D> = (gpui::Bounds<gpui::Pixels>, D, Option<String>);

/// Where the main window opens: where it was `last`, maximized if it was, or in the middle of the
/// main screen (`centered`). It goes on the one of the `screens` it was on, by that one's lasting
/// id, or else on the one its title bar is on. One on none of them now (a screen taken away) opens
/// in the middle at its size, no larger than the main screen (`main`).
pub(crate) fn opening<D: Copy>(
    last: Option<&crate::session::WindowPlace>,
    screens: &[Screen<D>],
    main: Option<gpui::Size<gpui::Pixels>>,
    centered: impl Fn(gpui::Size<gpui::Pixels>) -> gpui::Bounds<gpui::Pixels>,
) -> (gpui::WindowBounds, Option<D>) {
    use gpui::{Bounds, WindowBounds, point, px, size};
    let Some(last) = last else { return (WindowBounds::Windowed(centered(FIRST)), None) };
    let [x, y, w, h] = last.at;
    let was = Bounds { origin: point(px(x as f32), px(y as f32)), size: size(px(w as f32), px(h as f32)) };
    // The middle of its title bar, by which it is moved.
    let bar = point(was.center().x, was.top() + px(TITLE_BAR / 2.0));
    // Its own screen first, if its title bar is still on it.
    let on_it = |s: &&Screen<D>| s.0.contains(&bar);
    let same = |s: &&Screen<D>| last.screen.is_some() && s.2 == last.screen && on_it(s);
    // A screen it names that is gone, or that it is off now, is not another's place.
    let by_place = || if last.screen.is_none() { screens.iter().find(on_it) } else { None };
    let (bounds, on) = match screens.iter().find(same).or_else(by_place) {
        Some(&(_, display, _)) => (was, Some(display)),
        None => {
            let fits = main.map_or(was.size, |m| size(was.size.width.min(m.width), was.size.height.min(m.height)));
            (centered(fits), None)
        }
    };
    (if last.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }, on)
}

/// Every how many frames the screen of a window that did not move is looked up again.
const SCREEN_AGAIN: u32 = 60;

/// How tall the title bar is, for where the window can be held.
const TITLE_BAR: f32 = 32.0;

impl MainWindow {
    /// Chooses the light or the dark scheme, or with None the system's.
    pub(crate) fn choose_scheme(&mut self, light: Option<bool>) {
        self.scheme_choice = light;
    }

    pub(crate) fn new(lang_system: bool, focus: FocusHandle) -> Self {
        Self {
            titlebar_h: 0.0,
            main: None,
            was_active: false,
            name: String::new(),
            visible: true,
            scale: 1.0,
            scheme_choice: None,
            lang_system,
            register_app: true,
            backdrop: Default::default(),
            ticks: 0,
            focus,
            keys_back: false,
            place: None,
            seen: None,
            frames: 0,
        }
    }

    /// Whether the library is drawn light.
    pub(crate) fn light_scheme(&self, window: &Window) -> bool {
        theme::pinned_light().or(self.scheme_choice).unwrap_or_else(|| theme::system_light(window.appearance()))
    }

    /// The height of rosier's own title bar. It is 0 unless the desktop leaves
    /// window decorations to the app (GNOME on Wayland).
    pub(crate) fn titlebar_h(&self) -> f32 {
        self.titlebar_h
    }

    /// The physical pixels in one of the window's, as it was drawn last.
    pub(crate) fn scale(&self) -> f32 {
        self.scale
    }

    /// Takes over how `window` is drawn now.
    pub(crate) fn measure(&mut self, window: &Window, cx: &gpui::App) {
        // rosier draws its own title bar (see ui::decorations).
        self.titlebar_h = if ui::own_titlebar(window) { ui::TITLEBAR_H } else { 0.0 };
        self.scale = window.scale_factor();
        // Maximized or in full screen it keeps the place it had, and comes back maximized. Not every
        // system says where a maximized window goes back to.
        let maximized = window.is_fullscreen() || window.is_maximized();
        let bounds = match window.window_bounds() {
            gpui::WindowBounds::Windowed(b) | gpui::WindowBounds::Maximized(b) | gpui::WindowBounds::Fullscreen(b) => b,
        };
        let px = |p: gpui::Pixels| f32::from(p).round() as i32;
        let at = [px(bounds.origin.x), px(bounds.origin.y), px(bounds.size.width), px(bounds.size.height)];
        let moved = self.seen.replace((at, maximized)) != Some((at, maximized));
        // Looked up as it moves, and now and then besides: macOS gives the same place on each
        // screen.
        self.frames = self.frames.wrapping_add(1);
        if !moved && !self.frames.is_multiple_of(SCREEN_AGAIN) {
            return;
        }
        let screen = window.display(cx).and_then(|d| d.uuid().ok()).map(|id| id.to_string());
        if !moved && self.place.as_ref().is_some_and(|p| p.screen == screen) {
            return;
        }
        match &mut self.place {
            Some(place) if maximized => {
                // Moved to another screen maximized, it goes back there, at the size it had but
                // no larger than that screen.
                if place.screen != screen {
                    place.at = [at[0], at[1], place.at[2].min(at[2]), place.at[3].min(at[3])];
                }
                (place.maximized, place.screen) = (true, screen);
            }
            _ => self.place = Some(crate::session::WindowPlace { at, maximized, screen }),
        }
    }

    /// Takes where the window was in the last session, for the size a window that starts
    /// maximized goes back to.
    pub(crate) fn was_placed(&mut self, last: Option<crate::session::WindowPlace>) {
        if let Some(last) = last.filter(|_| self.place.as_ref().is_none_or(|p| p.maximized)) {
            let maximized = self.place.as_ref().is_some_and(|p| p.maximized) || last.maximized;
            let screen = self.place.as_ref().and_then(|p| p.screen.clone()).or(last.screen);
            self.place = Some(crate::session::WindowPlace { maximized, screen, ..last });
        }
    }

    /// Where the window is, for the session.
    pub(crate) fn place(&self) -> Option<crate::session::WindowPlace> {
        self.place.clone()
    }

    /// Takes over whether `window` has the keys. Returns whether it just lost them.
    pub(crate) fn lost_keys(&mut self, window: &Window) -> bool {
        let had = std::mem::replace(&mut self.was_active, window.is_window_active());
        had && !self.was_active
    }

    /// The main window, so PiP can bring it forward.
    pub(crate) fn main(&self) -> Option<gpui::AnyWindowHandle> {
        self.main
    }

    /// Brings the main window to the front, once what is under way is over.
    pub(crate) fn to_front(&self, cx: &mut App) {
        if let Some(main) = self.main {
            cx.defer(move |app| {
                let _ = main.update(app, |_, window, _| window.activate_window());
            });
        }
    }

    pub(crate) fn opened_as(&mut self, main: gpui::AnyWindowHandle) {
        self.main = Some(main);
    }

    /// What has the keys when no text box or menu does.
    pub(crate) fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    /// Gives the keys back to the window at the next frame.
    pub(crate) fn give_keys_back(&mut self) {
        self.keys_back = true;
    }

    /// Whether the window gets the keys back now.
    pub(crate) fn take_keys_back(&mut self) -> bool {
        std::mem::take(&mut self.keys_back)
    }

    /// Tells the system that the window is called `name`, if it was not told so already.
    pub(crate) fn call(&mut self, name: String, window: &mut Window) {
        if name != self.name {
            window.set_window_title(&name);
            self.name = name;
        }
    }

    /// Whether any of the window can be seen (it is not minimized, say).
    pub(crate) fn visible(&self) -> bool {
        self.visible
    }

    pub(crate) fn seen(&mut self, visible: bool) {
        self.visible = visible;
    }

    /// Light or dark as chosen in the settings, or None to follow the system.
    pub(crate) fn scheme(&self) -> Option<bool> {
        self.scheme_choice
    }

    /// Whether the display language follows the system's (none was chosen).
    pub(crate) fn lang_system(&self) -> bool {
        self.lang_system
    }

    /// Switches the display language and remembers it beside the library in `home` for next time.
    pub(crate) fn set_language<V: 'static>(&mut self, lang: usize, home: &Home, cx: &mut Context<V>) {
        i18n::set(lang);
        let path = home.lang();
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
    pub(crate) fn follow_system_language<V: 'static>(&mut self, home: &Home, cx: &mut Context<V>) {
        i18n::set(i18n::system_language());
        let _ = std::fs::remove_file(home.lang());
        self.lang_system = true;
        crate::ui_app_menu::show(cx);
        cx.notify();
    }

    /// Whether rosier is added to the app menu once the first screen is done.
    pub(crate) fn registers_app(&self) -> bool {
        self.register_app
    }

    pub(crate) fn toggle_registering(&mut self) {
        self.register_app = !self.register_app;
    }

    /// Another tick of the clock.
    pub(crate) fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
    }

    /// How often the clock ticked, five times a second.
    pub(crate) fn ticks(&self) -> u32 {
        self.ticks
    }
}

#[cfg(test)]
impl MainWindow {
    pub(crate) fn ticked(&mut self, ticks: u32) {
        self.ticks = ticks;
    }

    pub(crate) fn name(&self) -> &String {
        &self.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, WindowBounds, point, px, size};

    fn centered(s: gpui::Size<gpui::Pixels>) -> Bounds<gpui::Pixels> {
        Bounds { origin: point(px(0.0), px(0.0)), size: s }
    }

    /// Where it was, maximized if it was; in the middle without a place, and in the middle at a
    /// size the main screen holds when its screen is gone.
    fn place(at: [i32; 4], maximized: bool, screen: Option<&str>) -> crate::session::WindowPlace {
        crate::session::WindowPlace { at, maximized, screen: screen.map(str::to_string) }
    }

    #[test]
    fn the_window_opens_where_it_was_while_that_is_on_a_screen() {
        let screen = Bounds { origin: point(px(0.0), px(0.0)), size: size(px(1920.0), px(1080.0)) };
        let other = Bounds { origin: point(px(1920.0), px(0.0)), size: size(px(2560.0), px(1440.0)) };
        let screens = [(screen, 1, Some("a".to_string())), (other, 2, Some("b".to_string()))];
        let main = Some(screen.size);
        let at = |x: f32, w: f32, h: f32| Bounds { origin: point(px(x), px(40.0)), size: size(px(w), px(h)) };
        assert_eq!(opening(None, &screens, main, centered), (WindowBounds::Windowed(centered(FIRST)), None));
        let there = place([300, 40, 1200, 800], false, None);
        assert_eq!(
            opening(Some(&there), &screens, main, centered),
            (WindowBounds::Windowed(at(300.0, 1200.0, 800.0)), Some(1))
        );
        let maximized = place([300, 40, 1200, 800], true, None);
        let then = (WindowBounds::Maximized(at(300.0, 1200.0, 800.0)), Some(1));
        assert_eq!(opening(Some(&maximized), &screens, main, centered), then);
        // On the second screen, it goes there.
        let second = place([2200, 40, 1200, 800], false, None);
        let then = (WindowBounds::Windowed(at(2200.0, 1200.0, 800.0)), Some(2));
        assert_eq!(opening(Some(&second), &screens, main, centered), then);
        // A screen it names goes first, as macOS gives places from each screen's own corner, where
        // both have theirs at (0, 0).
        let both = [(screen, 1, Some("a".to_string())), (screen, 2, Some("b".to_string()))];
        let named = place([300, 40, 1200, 800], false, Some("b"));
        assert_eq!(opening(Some(&named), &both, main, centered).1, Some(2));
        // Its screen there, but the title bar off it now (a smaller screen), it opens in the middle.
        let off = place([300, 2000, 1200, 800], false, Some("b"));
        assert_eq!(opening(Some(&off), &both, main, centered).1, None);
        // Its screen gone, it does not take the place on another one.
        let away = place([300, 40, 1200, 800], false, Some("c"));
        assert_eq!(opening(Some(&away), &both, main, centered).1, None);
        // Its screen gone, or only a corner of it on one, it opens in the middle.
        let fits = centered(size(px(1920.0), px(1080.0)));
        let gone = place([5000, 40, 2560, 1400], false, Some("c"));
        assert_eq!(opening(Some(&gone), &[(screen, 1, None)], main, centered), (WindowBounds::Windowed(fits), None));
        let corner = place([-1150, 40, 1200, 800], false, None);
        assert_eq!(
            opening(Some(&corner), &[(screen, 1, None)], main, centered).1,
            None,
            "its title bar is off the screen"
        );
    }
}
