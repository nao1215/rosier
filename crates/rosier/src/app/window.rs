//! The window itself, and how it looks.

use gpui::FocusHandle;

use super::backdrop;

pub(crate) struct MainWindow {
    /// Height of rosier's own title bar. It is 0 unless the desktop leaves
    /// window decorations to the app (GNOME on Wayland).
    pub(crate) titlebar_h: f32,
    /// The main window, so PiP can bring it forward.
    pub(crate) main_window: Option<gpui::AnyWindowHandle>,
    pub(super) window_was_active: bool,
    /// What the system was last told the window is called.
    pub(crate) window_name: String,
    /// Whether any of the window can be seen (it is not minimized, say).
    pub(crate) window_visible: bool,
    /// The physical pixels in one of the window's, as it was drawn last.
    pub(crate) scale: f32,
    /// Light or dark as chosen in the settings; None follows the system.
    pub(crate) scheme_choice: Option<bool>,
    /// The display language follows the system's (none was chosen).
    pub(crate) lang_system: bool,
    /// Onboarding: add rosier to the app menu when done.
    pub(crate) register_app: bool,
    pub(crate) backdrop: backdrop::Backdrop,
    pub(crate) ticks: u32,
    pub(crate) focus: FocusHandle,
}

impl MainWindow {
    /// Chooses the light or the dark scheme, or with None the system's.
    pub(crate) fn choose_scheme(&mut self, light: Option<bool>) {
        self.scheme_choice = light;
    }

    pub(super) fn new(lang_system: bool, focus: FocusHandle) -> Self {
        Self {
            titlebar_h: 0.0,
            main_window: None,
            window_was_active: false,
            window_name: String::new(),
            window_visible: true,
            scale: 1.0,
            scheme_choice: None,
            lang_system,
            register_app: true,
            backdrop: Default::default(),
            ticks: 0,
            focus,
        }
    }
}
