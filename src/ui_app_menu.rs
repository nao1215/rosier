//! The app menu in the macOS menu bar. Other systems have no such menu, and
//! nothing here runs there.

use gpui::{App, KeyBinding, Menu, MenuItem, actions};

use crate::i18n;

actions!(rosier, [Quit]);

/// Adds the menu and Command+Q. macOS gives an app neither by itself.
pub(crate) fn init(cx: &mut App) {
    if cfg!(target_os = "macos") {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        show(cx);
    }
}

/// Writes the menu in the language in use.
pub(crate) fn show(cx: &App) {
    if cfg!(target_os = "macos") {
        cx.set_menus([Menu::new(i18n::t("app.title")).items([MenuItem::action(i18n::t("app.quit"), Quit)])]);
    }
}
