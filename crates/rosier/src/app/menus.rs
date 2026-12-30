//! The menus over the library and the viewer, with which are open and what
//! closes them.

use gpui::Context;

use super::{Over, PaneMenu, Rosier, Screen};

impl crate::shell::Shell {
    /// Opens `menu` for pane `ix` from its button, or closes it (also when this
    /// very press already closed it).
    pub(crate) fn toggle_menu(&mut self, ev: &gpui::ClickEvent, ix: usize, menu: PaneMenu, cx: &mut Context<Rosier>) {
        self.toggle_pane_menu(ev, ix, menu);
        cx.notify();
    }
}

impl Rosier {
    /// What lies over the screen and has the keys, the topmost of it. The settings, which have a
    /// window of their own, come before it all.
    pub(crate) fn over(&self) -> Over {
        self.shell.over(self.browser.tags_open(), self.menu_open())
    }

    /// Whether a menu that has the keys is open: folder, recently
    /// opened, the top bar's "…" or a pane's. The layouts open under the
    /// pointer in passing, and leave them.
    pub(crate) fn menu_open(&self) -> bool {
        // The speed and track menus show only over a video: left set after
        // the video ended (the next item a picture), they are not open.
        let drawn = |ix: usize, menu| match menu {
            PaneMenu::Speed => self.viewer.pane(ix).is_some_and(|p| p.video.is_some() || p.is_animation()),
            PaneMenu::Tracks => self.viewer.pane(ix).is_some_and(|p| p.video.is_some()),
            // Nor this one over another book, without a table.
            PaneMenu::Contents => self.viewer.has_contents(ix),
            PaneMenu::Page => self.base.settings.filmstrip && self.viewer.pane(ix).is_some_and(|p| p.book.is_some()),
            _ => true,
        };
        self.shell.menu_open(drawn) || self.browser.tags_open() || self.browser.searches_open()
    }

    /// Closes the menus the screen, `width` wide, has no place for. Left
    /// open and not drawn, a menu kept every key but Esc.
    pub(crate) fn close_undrawn_menus(&mut self, width: f32) {
        // The folder menu belongs to the library's sidebar, the others to the
        // viewer.
        if self.base.screen != Screen::Browse {
            self.shell.close_menus_of_library();
        }
        if self.base.screen != Screen::Split {
            self.shell.close_pane_menu();
            self.shell.close_layouts();
        }
        self.settle_tagging();
        // What came after a video or an animation may need no "…".
        self.shell.close_pane_menu_if(|ix, menu| {
            menu == PaneMenu::More && !self.viewer.pane(ix).is_some_and(crate::viewer::ui::controls::bar_has_more)
        });
        // Nor does one of a speed or a track come back with the next video.
        self.shell.close_pane_menu_if(|ix, menu| {
            let on_screen = self.viewer.pane(ix).filter(|p| p.on_screen());
            on_screen.is_some_and(|p| match menu {
                PaneMenu::Speed => p.video.is_none() && !p.is_animation(),
                PaneMenu::Tracks => p.video.is_none(),
                _ => false,
            })
        });
        if self.base.screen != Screen::Split || width >= crate::viewer::ui::NARROW_W {
            self.shell.close_top_more();
        }
    }

    /// Closes every open menu. Returns whether one was open.
    pub(crate) fn close_menus(&mut self) -> bool {
        let open = self.menu_open() || self.shell.layouts_open();
        self.shell.close_menus();
        self.browser.close_lists();
        open
    }

    /// Closes what is open over the panes `goes` picks, which is their menu,
    /// stars, tags and volume. Left open, they still acted on that pane, or were not
    /// drawn and kept the keys.
    pub(crate) fn close_over_panes(&mut self, goes: impl Fn(usize) -> bool) {
        self.shell.close_pane_menu_if(|ix, _| goes(ix));
        self.viewer.close_over_panes(&goes);
        if self.browser.pane_with_tags().is_some_and(goes) {
            self.drop_tag_list();
        }
    }

    /// Forgets what is open, held or under the pointer over the panes, because
    /// they change places.
    pub(crate) fn forget_over_panes(&mut self) {
        self.close_menus();
        self.close_over_panes(|_| true);
        self.viewer.forget_pointer();
    }

    /// Keeps the press that closes a menu of the library from doing anything
    /// else. On a tile it opened the file as well.
    pub(crate) fn keep_from_tiles(&self, ev: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        if ev.button == gpui::MouseButton::Left {
            cx.stop_propagation();
        }
    }
}
