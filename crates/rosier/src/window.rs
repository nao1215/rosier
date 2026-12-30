//! The window itself, and how it looks.

use gpui::{App, FocusHandle, Window};

use crate::{theme, ui};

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
}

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
    pub(crate) fn measure(&mut self, window: &Window) {
        // rosier draws its own title bar (see ui::decorations).
        self.titlebar_h = if ui::own_titlebar(window) { ui::TITLEBAR_H } else { 0.0 };
        self.scale = window.scale_factor();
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

    pub(crate) fn follow_lang_of_system(&mut self, follow: bool) {
        self.lang_system = follow;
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
