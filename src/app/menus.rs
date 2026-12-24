//! The menus over the library and the viewer: which are open, and what
//! closes them.

use gpui::Context;

use super::{Rosier, Screen};

/// A menu that belongs to one pane. One is open at a time: a press outside
/// the open one closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneMenu {
    /// How the picture fills the pane.
    Fit,
    /// Book view and bookmarks.
    Book,
    /// A video's speed.
    Speed,
    /// A video's audio and subtitles.
    Tracks,
    /// The "…" of a narrow player bar.
    More,
}

impl PaneMenu {
    pub(crate) fn id(self) -> &'static str {
        match self {
            PaneMenu::Fit => "fit-menu",
            PaneMenu::Book => "book-menu",
            PaneMenu::Speed => "speed-menu",
            PaneMenu::Tracks => "track-menu",
            PaneMenu::More => "more-menu",
        }
    }

    /// Whether it hangs from the top bar, not over the player bar.
    pub(crate) fn below_top_bar(self) -> bool {
        matches!(self, PaneMenu::Fit | PaneMenu::Book)
    }
}

impl Rosier {
    /// A menu's button: opens `menu` for pane `ix`, or closes it (also when
    /// this very press already closed it).
    pub(crate) fn toggle_menu(&mut self, ev: &gpui::ClickEvent, ix: usize, menu: PaneMenu, cx: &mut Context<Self>) {
        let closed = self.click_closed(ev, menu.id());
        self.top_more = false;
        self.pane_menu = if self.menu_of(ix, menu) || closed { None } else { Some((ix, menu)) };
        cx.notify();
    }

    /// Whether `menu` is open for pane `ix`.
    pub(crate) fn menu_of(&self, ix: usize, menu: PaneMenu) -> bool {
        self.pane_menu == Some((ix, menu))
    }

    /// Whether a menu that has the keys is open: language, folder colors or a
    /// pane's. The layouts open under the pointer in passing, and leave them.
    pub(crate) fn menu_open(&self) -> bool {
        // The speed and track menus show only over a video: left set after
        // the video ended (the next item a picture), they are not open.
        let of_pane = self.pane_menu.is_some_and(|(ix, menu)| match menu {
            PaneMenu::Speed | PaneMenu::Tracks => self.panes.get(ix).is_some_and(|p| p.video.is_some()),
            _ => true,
        });
        self.lang_menu || self.folder_menu.is_some() || self.recent_menu.is_some() || self.top_more || of_pane
    }

    /// Closes the menus the screen, `width` wide, has no place for. Left
    /// open and not drawn, a menu kept every key but Esc.
    pub(crate) fn close_undrawn_menus(&mut self, width: f32) {
        // The folder and language menus belong to the library's sidebar (the
        // language's to the first screen too), the others to the viewer.
        if self.screen != Screen::Browse {
            self.folder_menu = None;
        }
        if self.screen == Screen::Split {
            self.lang_menu = false;
        } else {
            self.pane_menu = None;
            self.layout_open = false;
        }
        if self.screen != Screen::Split || width >= crate::ui_split::NARROW_W {
            self.top_more = false;
        }
    }

    /// Closes every open menu. Returns whether one was open.
    pub(crate) fn close_menus(&mut self) -> bool {
        let open = self.menu_open() || self.layout_open;
        self.lang_menu = false;
        self.folder_menu = None;
        self.recent_menu = None;
        self.layout_open = false;
        self.pane_menu = None;
        self.top_more = false;
        open
    }

    /// Closes what is open over the panes `goes` picks: their menu, stars and
    /// volume. Left open, they acted on that pane still, or were not drawn
    /// and kept the keys.
    pub(super) fn close_over_panes(&mut self, goes: impl Fn(usize) -> bool) {
        self.pane_menu.take_if(|(ix, _)| goes(*ix));
        self.stars_open.take_if(|ix| goes(*ix));
        self.vol_open.take_if(|ix| goes(*ix));
    }

    /// Forgets what is open, held or under the pointer over the panes: they
    /// change places.
    pub(super) fn forget_over_panes(&mut self) {
        self.close_menus();
        self.close_over_panes(|_| true);
        self.hover_pane = None;
        self.bar_hover = None;
        self.interval_held = None;
    }

    /// The menu called `name` closed by `ev`, a press outside it, which may
    /// be on its own button (see `click_closed`).
    pub(crate) fn menu_closed_by(&mut self, ev: &gpui::MouseDownEvent, name: &'static str) {
        self.menu_closed_at = Some((ev.position, name));
    }

    /// The press that closes a menu of the library does only that. On a tile
    /// it opened the file as well.
    pub(crate) fn keep_from_tiles(&self, ev: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        if ev.button == gpui::MouseButton::Left {
            cx.stop_propagation();
        }
    }

    /// Whether `ev`, a click on the button of the menu called `name`, is the
    /// press that just closed that menu: the click then leaves it closed.
    pub(crate) fn click_closed(&mut self, ev: &gpui::ClickEvent, name: &'static str) -> bool {
        let closed = self.menu_closed_at.take();
        matches!(ev, gpui::ClickEvent::Mouse(m) if Some((m.down.position, name)) == closed)
    }
}
