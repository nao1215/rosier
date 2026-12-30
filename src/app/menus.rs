//! The menus over the library and the viewer, with which are open and what
//! closes them.

use gpui::Context;

use super::tags::TagsOf;
use super::{Rosier, Screen};

/// A menu that belongs to one pane. Only one is open at a time, and a press
/// outside it closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneMenu {
    /// How the picture fills the pane.
    Fit,
    /// Book view and bookmarks.
    Book,
    /// A book's table of contents.
    Contents,
    /// A page of the filmstrip.
    Page,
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
            PaneMenu::Contents => "contents-menu",
            PaneMenu::Page => "page-menu",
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

/// What lies over the screen, from the top down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Over {
    /// The question before a folder is taken out.
    Remove,
    Help,
    /// The menu of a folder in the sidebar.
    Folder,
    /// The list of tags, or the menu of one.
    Tags,
    /// Any other menu.
    Menu,
    Nothing,
}

impl Rosier {
    /// Opens `menu` for pane `ix` from its button, or closes it (also when this
    /// very press already closed it).
    pub(crate) fn toggle_menu(&mut self, ev: &gpui::ClickEvent, ix: usize, menu: PaneMenu, cx: &mut Context<Self>) {
        let closed = self.click_closed(ev, menu.id());
        self.shell.top_more = false;
        self.shell.pane_menu = if self.menu_of(ix, menu) || closed { None } else { Some((ix, menu)) };
        cx.notify();
    }

    /// Whether `menu` is open for pane `ix`.
    pub(crate) fn menu_of(&self, ix: usize, menu: PaneMenu) -> bool {
        self.shell.pane_menu == Some((ix, menu))
    }

    /// What lies over the screen and has the keys, the topmost of it. The settings, which have a
    /// window of their own, come before it all.
    pub(crate) fn over(&self) -> Over {
        if self.shell.confirm_remove.is_some() {
            Over::Remove
        } else if self.shell.show_help {
            Over::Help
        } else if self.shell.folder_menu.is_some() {
            Over::Folder
        } else if self.browser.tagging.open.is_some() || self.browser.tagging.menu.is_some() {
            Over::Tags
        } else if self.menu_open() {
            Over::Menu
        } else {
            Over::Nothing
        }
    }

    pub(crate) fn fit_menu_open(&self) -> bool {
        self.shell.pane_menu.is_some_and(|(_, menu)| menu == PaneMenu::Fit)
    }

    /// Whether a menu that has the keys is open: folder, recently
    /// opened, the top bar's "…" or a pane's. The layouts open under the
    /// pointer in passing, and leave them.
    pub(crate) fn menu_open(&self) -> bool {
        // The speed and track menus show only over a video: left set after
        // the video ended (the next item a picture), they are not open.
        let of_pane = self.shell.pane_menu.is_some_and(|(ix, menu)| match menu {
            PaneMenu::Speed => self.viewer.panes.get(ix).is_some_and(|p| p.video.is_some() || p.is_animation()),
            PaneMenu::Tracks => self.viewer.panes.get(ix).is_some_and(|p| p.video.is_some()),
            // Nor this one over another book, without a table.
            PaneMenu::Contents => self.has_contents(ix),
            PaneMenu::Page => self.settings.filmstrip && self.viewer.panes.get(ix).is_some_and(|p| p.book.is_some()),
            _ => true,
        });
        self.shell.folder_menu.is_some()
            || self.shell.filter_menu.is_some()
            || self.shell.recent_menu.is_some()
            || self.browser.tagging.open.is_some()
            || self.browser.tagging.menu.is_some()
            || self.browser.keeping.open
            || self.browser.keeping.writing.is_some()
            || self.shell.top_more
            || of_pane
    }

    /// Closes the menus the screen, `width` wide, has no place for. Left
    /// open and not drawn, a menu kept every key but Esc.
    pub(crate) fn close_undrawn_menus(&mut self, width: f32) {
        // The folder menu belongs to the library's sidebar, the others to the
        // viewer.
        if self.screen != Screen::Browse {
            self.shell.folder_menu = None;
            self.shell.filter_menu = None;
        }
        if self.screen != Screen::Split {
            self.shell.pane_menu = None;
            self.shell.layout_open = false;
        }
        self.settle_tagging();
        // What came after a video or an animation may need no "…".
        self.shell.pane_menu.take_if(|(ix, menu)| {
            *menu == PaneMenu::More && !self.viewer.panes.get(*ix).is_some_and(crate::ui_controls::bar_has_more)
        });
        if self.screen != Screen::Split || width >= crate::ui_split::NARROW_W {
            self.shell.top_more = false;
        }
    }

    /// Closes every open menu. Returns whether one was open.
    pub(crate) fn close_menus(&mut self) -> bool {
        let open = self.menu_open() || self.shell.layout_open;
        self.shell.folder_menu = None;
        self.shell.filter_menu = None;
        self.shell.recent_menu = None;
        self.browser.tagging.close();
        self.browser.keeping.close();
        self.shell.layout_open = false;
        self.shell.pane_menu = None;
        self.shell.top_more = false;
        open
    }

    /// Closes what is open over the panes `goes` picks, which is their menu,
    /// stars, tags and volume. Left open, they still acted on that pane, or were not
    /// drawn and kept the keys.
    pub(super) fn close_over_panes(&mut self, goes: impl Fn(usize) -> bool) {
        self.shell.pane_menu.take_if(|(ix, _)| goes(*ix));
        self.viewer.controls.stars.take_if(|ix| goes(*ix));
        self.viewer.controls.volume.take_if(|ix| goes(*ix));
        if matches!(&self.browser.tagging.open, Some(TagsOf::Pane(ix, _)) if goes(*ix)) {
            self.drop_tag_list();
        }
    }

    /// Forgets what is open, held or under the pointer over the panes, because
    /// they change places.
    pub(super) fn forget_over_panes(&mut self) {
        self.close_menus();
        self.close_over_panes(|_| true);
        self.viewer.controls.pane = None;
        self.viewer.controls.on_bar = None;
        self.viewer.controls.interval = None;
    }

    /// Takes note that `ev`, a press outside the menu called `name`, closed it.
    /// The press may be on the menu's own button (see `click_closed`).
    pub(crate) fn menu_closed_by(&mut self, ev: &gpui::MouseDownEvent, name: &'static str) {
        self.shell.menu_closed_at = Some((ev.position, name));
    }

    /// Keeps the press that closes a menu of the library from doing anything
    /// else. On a tile it opened the file as well.
    pub(crate) fn keep_from_tiles(&self, ev: &gpui::MouseDownEvent, cx: &mut Context<Self>) {
        if ev.button == gpui::MouseButton::Left {
            cx.stop_propagation();
        }
    }

    /// Whether `ev`, a click on the button of the menu called `name`, is the
    /// press that just closed that menu. The click then leaves it closed.
    pub(crate) fn click_closed(&mut self, ev: &gpui::ClickEvent, name: &'static str) -> bool {
        let closed = self.shell.menu_closed_at.take();
        matches!(ev, gpui::ClickEvent::Mouse(m) if Some((m.down.position, name)) == closed)
    }
}
