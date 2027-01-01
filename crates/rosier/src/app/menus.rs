//! The menus over the library and the viewer, with which are open and what
//! closes them.

use gpui::Context;

use super::{Over, Rosier};
use crate::browser::Browser;
use crate::navigation::Navigation;
use crate::prefs::Settings;
use crate::shell::Shell;
use crate::tagging::Tagging;
use crate::viewer::Viewer;
use crate::window::MainWindow;

/// The menus and lists that open over the library and the viewer. It borrows those that have one,
/// and the window, which gets the keys back as a name being written closes.
pub(crate) struct Overlays<'a> {
    pub(crate) nav: &'a Navigation,
    pub(crate) settings: &'a Settings,
    pub(crate) tagging: &'a mut Tagging,
    pub(crate) window: &'a mut MainWindow,
    pub(crate) shell: &'a mut Shell,
    pub(crate) browser: &'a mut Browser,
    pub(crate) viewer: &'a mut Viewer,
}

impl Rosier {
    pub(crate) fn overlays(&mut self) -> Overlays<'_> {
        Overlays {
            nav: &self.nav,
            settings: &self.settings,
            tagging: &mut self.tagging,
            window: &mut self.window,
            shell: &mut self.shell,
            browser: &mut self.browser,
            viewer: &mut self.viewer,
        }
    }
}

/// Whether a menu that has the keys is open: folder, recently opened, the top bar's "…" or a
/// pane's. The layouts open under the pointer in passing, and leave them.
pub(crate) fn menu_open(
    viewer: &Viewer,
    settings: &Settings,
    shell: &Shell,
    tagging: &Tagging,
    browser: &Browser,
) -> bool {
    viewer.menu_open(settings.filmstrip) || shell.menus.any_open() || tagging.is_open() || browser.search.is_open()
}

impl Overlays<'_> {
    /// What lies over the screen and has the keys, the topmost of it. The settings, which have a
    /// window of their own, come before it all.
    pub(crate) fn over(&self) -> Over {
        self.shell.over(self.tagging.is_open(), self.menu_open())
    }

    /// Whether a menu that has the keys is open (see `menu_open`).
    pub(crate) fn menu_open(&self) -> bool {
        menu_open(self.viewer, self.settings, self.shell, self.tagging, self.browser)
    }

    /// Closes the menus the screen, `width` wide, has no place for, but those of the tags (see
    /// `Marker::settle_tagging`). Left open and not drawn, a menu kept every key but Esc.
    pub(crate) fn close_undrawn(&mut self, width: f32) {
        let split = self.nav.in_player();
        self.viewer.close_undrawn_menus(split, split && width < crate::viewer::ui::NARROW_W);
    }

    /// Closes every open menu. Returns whether one was open.
    pub(crate) fn close_menus(&mut self) -> bool {
        let open = self.menu_open() || self.viewer.controls.lists_layouts();
        self.shell.menus.close_all();
        self.viewer.close_menus();
        self.browser.close_lists(self.tagging);
        open
    }

    /// Forgets what is open, held or under the pointer over the panes, because
    /// they change places.
    pub(crate) fn forget_over_panes(&mut self) {
        self.close_menus();
        self.viewer.close_over_panes(self.tagging, self.window, |_| true);
        self.viewer.controls.forget_pointer();
    }
}

/// Keeps the press that closes a menu of the library from doing anything
/// else. On a tile it opened the file as well.
pub(crate) fn keep_from_tiles(ev: &gpui::MouseDownEvent, cx: &mut Context<crate::app::Rosier>) {
    if ev.button == gpui::MouseButton::Left {
        cx.stop_propagation();
    }
}
