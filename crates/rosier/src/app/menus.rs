//! The menus over the library and the viewer, with which are open and what
//! closes them.

use gpui::Context;

use super::{Over, Rosier};

impl Rosier {
    /// What lies over the screen and has the keys, the topmost of it. The settings, which have a
    /// window of their own, come before it all.
    pub(crate) fn over(&self) -> Over {
        self.shell.over(self.base.tagging.is_open(), self.menu_open())
    }

    /// Whether a menu that has the keys is open: folder, recently
    /// opened, the top bar's "…" or a pane's. The layouts open under the
    /// pointer in passing, and leave them.
    pub(crate) fn menu_open(&self) -> bool {
        self.viewer.menu_open(self.base.settings.filmstrip)
            || self.shell.menus.any_open()
            || self.base.tagging.is_open()
            || self.browser.search.is_open()
    }

    /// Closes the menus the screen, `width` wide, has no place for. Left
    /// open and not drawn, a menu kept every key but Esc.
    pub(crate) fn close_undrawn_menus(&mut self, width: f32) {
        // The folder menu belongs to the library's sidebar, the others to the
        // viewer.
        if !self.base.nav.in_library() {
            self.shell.menus.close_all();
        }
        self.marker().settle_tagging();
        let split = self.base.nav.in_player();
        self.viewer.close_undrawn_menus(split, split && width < crate::viewer::ui::NARROW_W);
    }

    /// Closes every open menu. Returns whether one was open.
    pub(crate) fn close_menus(&mut self) -> bool {
        let open = self.menu_open() || self.viewer.controls.lists_layouts();
        self.shell.menus.close_all();
        self.viewer.close_menus();
        self.browser.close_lists(&mut self.base.tagging);
        open
    }

    /// Forgets what is open, held or under the pointer over the panes, because
    /// they change places.
    pub(crate) fn forget_over_panes(&mut self) {
        self.close_menus();
        self.viewer.close_over_panes(&mut self.base.tagging, &mut self.base.window, |_| true);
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
