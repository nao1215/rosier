//! The button that puts a page of the settings back to how rosier comes, and
//! takes that back.

use gpui::{Context, Stateful, prelude::*};

use super::Page;
use super::pages::small_button;
use crate::app::{Base, Rosier};
use crate::i18n::{self, t};
use crate::prefs::Settings;
use crate::viewer::Viewer;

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
        let usual = Settings::default();
        let mut new = self;
        let s = &mut new.settings;
        match page {
            Page::General => {
                (s.start_in_library, s.save_memory) = (usual.start_in_library, usual.save_memory);
                (new.language, new.light) = (None, None);
            }
            Page::Viewer => {
                s.wheel_zooms = usual.wheel_zooms;
                s.magnifier = usual.magnifier;
                s.sharp_photos = usual.sharp_photos;
                (s.filmstrip, s.filmstrip_size) = (usual.filmstrip, usual.filmstrip_size);
            }
            Page::Books => {
                s.first_book = usual.first_book;
                s.sharp_books = usual.sharp_books;
                (new.crop_margins, new.split_wide) = (false, false);
            }
            Page::Library => {
                (s.video_tiles, s.book_tiles) = (usual.video_tiles, usual.book_tiles);
                s.scenes = usual.scenes;
                (s.raw_with_jpeg, s.stack_bursts) = (usual.raw_with_jpeg, usual.stack_bursts);
            }
            Page::Privacy => {
                (s.blur_thumbs, s.blur_strength) = (usual.blur_thumbs, usual.blur_strength);
                (s.hide_file_names, s.hide_folder_names) = (usual.hide_file_names, usual.hide_folder_names);
                (s.background, s.own_background) = (usual.background, usual.own_background);
                s.lock_after = usual.lock_after;
            }
            Page::Search | Page::Support | Page::About => return None,
        }
        Some(new)
    }
}

impl Viewer {
    pub(super) fn kept(&self, base: &Base) -> Kept {
        Kept {
            language: (!base.window.lang_system()).then(i18n::current),
            light: base.window.scheme(),
            crop_margins: self.look().crop_margins,
            split_wide: self.look().split_wide,
            settings: base.settings,
        }
    }
}

impl Rosier {
    fn put_back(&mut self, to: Kept, cx: &mut Context<Self>) {
        let now = self.viewer.kept(&self.base);
        if now.language != to.language {
            match to.language {
                Some(language) => self.base.set_language(language, cx),
                None => self.base.follow_system_language(cx),
            }
        }
        self.base.window.choose_scheme(to.light);
        // A picture for the lock screen that is still read is not to come after this.
        self.shell.lock.pick_anew();
        if now.crop_margins != to.crop_margins {
            self.viewer.toggle_crop(&mut self.base, cx);
        }
        if now.split_wide != to.split_wide {
            self.viewer.toggle_split_wide(&mut self.base, cx);
        }
        self.base.settings = to.settings;
        self.apply_memory(cx);
        let stacks = |s: &Settings| (s.raw_with_jpeg, s.stack_bursts);
        if stacks(&now.settings) != stacks(&to.settings) {
            self.browser.reshow(&mut self.base);
        }
        if now.settings.scenes != to.settings.scenes {
            self.scenes_switched(cx);
        }
        if now.settings.first_book != to.settings.first_book {
            self.viewer.set_first_book(&mut self.base, to.settings.first_book, cx);
        }
        self.browser.tile_player(&mut self.base).hover(None, (0, 0), cx);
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
