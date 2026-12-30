//! The menus over the library and the viewer, with which are open and what
//! closes them.

use gpui::Context;

use super::tags::TagsOf;
use super::{Over, PaneMenu, Rosier, Screen};

impl Rosier {
    /// Opens `menu` for pane `ix` from its button, or closes it (also when this
    /// very press already closed it).
    pub(crate) fn toggle_menu(&mut self, ev: &gpui::ClickEvent, ix: usize, menu: PaneMenu, cx: &mut Context<Self>) {
        self.shell.toggle_pane_menu(ev, ix, menu);
        cx.notify();
    }

    /// What lies over the screen and has the keys, the topmost of it. The settings, which have a
    /// window of their own, come before it all.
    pub(crate) fn over(&self) -> Over {
        let tags = self.browser.tagging.open.is_some() || self.browser.tagging.menu.is_some();
        self.shell.over(tags, self.menu_open())
    }

    /// Whether a menu that has the keys is open: folder, recently
    /// opened, the top bar's "…" or a pane's. The layouts open under the
    /// pointer in passing, and leave them.
    pub(crate) fn menu_open(&self) -> bool {
        // The speed and track menus show only over a video: left set after
        // the video ended (the next item a picture), they are not open.
        let drawn = |ix: usize, menu| match menu {
            PaneMenu::Speed => self.viewer.panes.get(ix).is_some_and(|p| p.video.is_some() || p.is_animation()),
            PaneMenu::Tracks => self.viewer.panes.get(ix).is_some_and(|p| p.video.is_some()),
            // Nor this one over another book, without a table.
            PaneMenu::Contents => self.viewer.has_contents(ix),
            PaneMenu::Page => self.settings.filmstrip && self.viewer.panes.get(ix).is_some_and(|p| p.book.is_some()),
            _ => true,
        };
        self.shell.menu_open(drawn)
            || self.browser.tagging.open.is_some()
            || self.browser.tagging.menu.is_some()
            || self.browser.keeping.open
            || self.browser.keeping.writing.is_some()
    }

    /// Closes the menus the screen, `width` wide, has no place for. Left
    /// open and not drawn, a menu kept every key but Esc.
    pub(crate) fn close_undrawn_menus(&mut self, width: f32) {
        // The folder menu belongs to the library's sidebar, the others to the
        // viewer.
        if self.screen != Screen::Browse {
            self.shell.close_menus_of_library();
        }
        if self.screen != Screen::Split {
            self.shell.close_pane_menu();
            self.shell.close_layouts();
        }
        self.settle_tagging();
        // What came after a video or an animation may need no "…".
        self.shell.close_pane_menu_if(|ix, menu| {
            menu == PaneMenu::More && !self.viewer.panes.get(ix).is_some_and(crate::ui_controls::bar_has_more)
        });
        if self.screen != Screen::Split || width >= crate::ui_split::NARROW_W {
            self.shell.close_top_more();
        }
    }

    /// Closes every open menu. Returns whether one was open.
    pub(crate) fn close_menus(&mut self) -> bool {
        let open = self.menu_open() || self.shell.layouts_open();
        self.shell.close_menus();
        self.browser.tagging.close();
        self.browser.keeping.close();
        open
    }

    /// Closes what is open over the panes `goes` picks, which is their menu,
    /// stars, tags and volume. Left open, they still acted on that pane, or were not
    /// drawn and kept the keys.
    pub(crate) fn close_over_panes(&mut self, goes: impl Fn(usize) -> bool) {
        self.shell.close_pane_menu_if(|ix, _| goes(ix));
        self.viewer.controls.stars.take_if(|ix| goes(*ix));
        self.viewer.controls.volume.take_if(|ix| goes(*ix));
        if matches!(&self.browser.tagging.open, Some(TagsOf::Pane(ix, _)) if goes(*ix)) {
            self.drop_tag_list();
        }
    }

    /// Forgets what is open, held or under the pointer over the panes, because
    /// they change places.
    pub(crate) fn forget_over_panes(&mut self) {
        self.close_menus();
        self.close_over_panes(|_| true);
        self.viewer.controls.forget_pointer();
    }

    /// Keeps the press that closes a menu of the library from doing anything
    /// else. On a tile it opened the file as well.
    pub(crate) fn keep_from_tiles(&self, ev: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        if ev.button == gpui::MouseButton::Left {
            cx.stop_propagation();
        }
    }
}
