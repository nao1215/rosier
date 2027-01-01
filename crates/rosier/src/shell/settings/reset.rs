//! The button that puts a page of the settings back to how rosier comes, and
//! takes that back.

use gpui::{Context, Stateful, prelude::*};

use super::Page;
use super::pages::small_button;
use crate::app::Rosier;
use crate::i18n::{self, t};
use crate::prefs::{Group, Settings};
use crate::session::SETTINGS;
use crate::viewer::Viewer;
use crate::window::MainWindow;

/// All that a page can put back.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Kept {
    /// None follows the system, as the next does.
    language: Option<usize>,
    light: Option<bool>,
    crop_margins: bool,
    split_wide: bool,
    settings: Settings,
}

impl Kept {
    /// This with what is on `page` as rosier comes. None for a page without the
    /// button.
    ///
    /// The search has one switch, which deletes the prompts read. A password, a
    /// picture for the lock screen and private mode are no settings to lose
    /// with the others.
    fn as_it_comes(self, page: Page) -> Option<Kept> {
        let mut new = self;
        let group = match page {
            Page::General => {
                (new.language, new.light) = (None, None);
                Group::General
            }
            Page::Viewer => Group::Viewer,
            Page::Books => {
                (new.crop_margins, new.split_wide) = (false, false);
                Group::Books
            }
            Page::Library => Group::Library,
            Page::Privacy => Group::Privacy,
            Page::Search | Page::Support | Page::About => return None,
        };
        SETTINGS.iter().filter(|l| l.page == Some(group)).for_each(|l| (l.reset)(&mut new.settings));
        Some(new)
    }
}

impl Viewer {
    pub(super) fn kept(&self, window: &MainWindow, settings: &Settings) -> Kept {
        Kept {
            language: (!window.lang_system()).then(i18n::current),
            light: window.scheme(),
            crop_margins: self.look().crop_margins,
            split_wide: self.look().split_wide,
            settings: *settings,
        }
    }
}

impl Rosier {
    fn put_back(&mut self, to: Kept, cx: &mut Context<Self>) {
        let now = self.viewer.kept(&self.base.window, &self.base.settings);
        if now.language != to.language {
            match to.language {
                Some(language) => self.base.window.set_language(language, &self.base.home, cx),
                None => self.base.window.follow_system_language(&self.base.home, cx),
            }
        }
        self.base.window.choose_scheme(to.light);
        // A picture for the lock screen that is still read is not to come after this.
        self.shell.lock.pick_anew();
        if now.crop_margins != to.crop_margins {
            self.viewer.toggle_crop(
                &mut self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &self.base.nav,
                &mut self.base.ingest,
                &self.base.home,
                &mut self.base.window,
                &mut self.base.tagging,
                cx,
            );
        }
        if now.split_wide != to.split_wide {
            self.viewer.toggle_split_wide(
                &mut self.base.lib,
                &self.base.settings,
                &mut self.base.record,
                &self.base.nav,
                &mut self.base.ingest,
                &self.base.home,
                &mut self.base.window,
                &mut self.base.tagging,
                cx,
            );
        }
        self.set_settings(|s| *s = to.settings, cx);
        self.browser
            .tile_player(&self.base.lib, &self.base.settings, &self.base.nav, &self.base.window, &self.base.pictures)
            .hover(None, (0, 0), cx);
        cx.notify();
    }
}

impl super::SettingsWindow {
    /// The button for the page that is open, if anything on it is not as rosier
    /// comes. Pressed, it takes that back until something else is set.
    pub(super) fn reset_button(&self, now: Kept, cx: &mut Context<Rosier>) -> Option<Stateful<gpui::Div>> {
        let new = now.as_it_comes(self.page)?;
        let (label, to, undo) = match self.undo {
            _ if new != now => (t("settings.reset"), new, Some(now)),
            Some(before) => (t("settings.undo"), before, None),
            None => return None,
        };
        Some(small_button("settings-reset", label).flex_none().on_click(cx.listener(move |this, _, _, cx| {
            this.put_back(to, cx);
            if let Some(window) = &mut this.shell.settings_window {
                window.undo = undo;
            }
        })))
    }
}
